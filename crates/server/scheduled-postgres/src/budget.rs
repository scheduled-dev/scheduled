use crate::tenant::{Actor, Purpose, authority_lock};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Unit {
    NanoUsd,
    SpeechSeconds,
    JevCalls,
    JevTokens,
    ModelTokens,
    EmbeddingTokens,
    StorageBytes,
    AccountSlots,
    WorkflowSteps,
}

impl Unit {
    fn as_str(self) -> &'static str {
        match self {
            Self::NanoUsd => "nano_usd",
            Self::SpeechSeconds => "speech_seconds",
            Self::JevCalls => "jev_calls",
            Self::JevTokens => "jev_tokens",
            Self::ModelTokens => "model_tokens",
            Self::EmbeddingTokens => "embedding_tokens",
            Self::StorageBytes => "storage_bytes",
            Self::AccountSlots => "account_slots",
            Self::WorkflowSteps => "workflow_steps",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Priority {
    Live,
    Background,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Reserved,
    Unknown,
    Cancelled,
    Settled,
    Denied,
    Conflict,
}

impl State {
    fn from_db(value: &str) -> Result<Self, sqlx::Error> {
        match value {
            "reserved" => Ok(Self::Reserved),
            "unknown" => Ok(Self::Unknown),
            "cancelled" => Ok(Self::Cancelled),
            "settled" => Ok(Self::Settled),
            _ => Err(sqlx::Error::Protocol(
                "invalid budget reservation state".into(),
            )),
        }
    }
}

pub enum Settlement<'a> {
    BillingUnknown,
    Cancel,
    Confirmed(&'a [(Unit, i64)]),
}

fn charge_map(charges: &[(Unit, i64)], allow_zero: bool) -> Option<BTreeMap<&'static str, i64>> {
    if charges.is_empty()
        || charges.len() > 9
        || charges
            .iter()
            .any(|(_, amount)| *amount < i64::from(!allow_zero))
    {
        return None;
    }
    let map: BTreeMap<_, _> = charges
        .iter()
        .map(|(unit, amount)| (unit.as_str(), *amount))
        .collect();
    (map.len() == charges.len()).then_some(map)
}

async fn begin_claim(
    pool: &PgPool,
    actor: Actor,
    id: Uuid,
) -> Result<Option<Transaction<'static, Postgres>>, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualWrite).await? else {
        return Ok(None);
    };
    let key = format!(
        "scheduled:budget:{}:{}:{}:{id}",
        actor.tenant.installation, actor.tenant.workspace, actor.principal
    );
    authority_lock(&mut tx, &key, false).await?;
    Ok(Some(tx))
}

async fn existing(
    tx: &mut Transaction<'_, Postgres>,
    actor: Actor,
    id: Uuid,
) -> Result<Option<(Vec<u8>, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT digest,state FROM scheduled_tenants.budget_reservation
        WHERE (installation_id,workspace_id,principal_id,id)=($1,$2,$3,$4)",
    )
    .bind(actor.tenant.installation)
    .bind(actor.tenant.workspace)
    .bind(actor.principal)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
}

pub async fn reserve(
    pool: &PgPool,
    actor: Actor,
    id: Uuid,
    priority: Priority,
    charges: &[(Unit, i64)],
) -> Result<State, sqlx::Error> {
    let Some(charges) = charge_map(charges, false) else {
        return Ok(State::Denied);
    };
    let mut digest = Sha256::new();
    digest.update(match priority {
        Priority::Live => b"live".as_slice(),
        Priority::Background => b"background".as_slice(),
    });
    for (unit, amount) in &charges {
        digest.update(unit.as_bytes());
        digest.update([0]);
        digest.update(amount.to_be_bytes());
    }
    let digest: [u8; 32] = digest.finalize().into();
    let Some(mut tx) = begin_claim(pool, actor, id).await? else {
        return Ok(State::Denied);
    };
    if let Some((claimed, state)) = existing(&mut tx, actor, id).await? {
        tx.commit().await?;
        return if claimed == digest {
            State::from_db(&state)
        } else {
            Ok(State::Conflict)
        };
    }
    let scope = actor.tenant;
    let units = charges.keys().copied().collect::<Vec<_>>();
    let buckets = sqlx::query_as::<_, (Uuid, Option<Uuid>, String, i64, i64)>(
        "SELECT id,principal_id,unit,limit_units-reserved-settled,live_headroom
         FROM scheduled_tenants.processing_budget
         WHERE (installation_id,workspace_id)=($1,$2) AND (principal_id IS NULL OR principal_id=$3)
           AND unit=ANY($4) AND statement_timestamp() >= period_start AND statement_timestamp() < period_end
         ORDER BY id FOR UPDATE",
    ).bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(units).fetch_all(&mut *tx).await?;
    for unit in charges.keys() {
        if !buckets
            .iter()
            .any(|(_, principal, name, _, _)| name == unit && principal.is_none())
            || !buckets.iter().any(|(_, principal, name, _, _)| {
                name == unit && *principal == Some(actor.principal)
            })
        {
            return Ok(State::Denied);
        }
    }
    if buckets.iter().any(|(_, _, unit, available, headroom)| {
        let usable = match priority {
            Priority::Live => *available,
            Priority::Background => available - headroom,
        };
        charges[unit.as_str()] > usable
    }) {
        return Ok(State::Denied);
    }
    sqlx::query("INSERT INTO scheduled_tenants.budget_reservation (installation_id,workspace_id,principal_id,id,digest,state) VALUES ($1,$2,$3,$4,$5,'reserved')")
        .bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(id).bind(digest.as_slice()).execute(&mut *tx).await?;
    for (bucket, _, unit, _, _) in buckets {
        let amount = charges[unit.as_str()];
        sqlx::query("UPDATE scheduled_tenants.processing_budget SET reserved=reserved+$4,version=version+1 WHERE (installation_id,workspace_id,id)=($1,$2,$3)")
            .bind(scope.installation).bind(scope.workspace).bind(bucket).bind(amount).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO scheduled_tenants.budget_allocation VALUES ($1,$2,$3,$4,$5,$6)")
            .bind(scope.installation)
            .bind(scope.workspace)
            .bind(actor.principal)
            .bind(id)
            .bind(bucket)
            .bind(amount)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(State::Reserved)
}

pub async fn settle(
    pool: &PgPool,
    actor: Actor,
    id: Uuid,
    action: Settlement<'_>,
) -> Result<State, sqlx::Error> {
    let Some(mut tx) = begin_claim(pool, actor, id).await? else {
        return Ok(State::Denied);
    };
    let Some((_, current)) = existing(&mut tx, actor, id).await? else {
        return Ok(State::Denied);
    };
    let current = State::from_db(&current)?;
    let scope = actor.tenant;
    if matches!(current, State::Cancelled | State::Settled) {
        return Ok(current);
    }
    let confirmed = match action {
        Settlement::BillingUnknown => None,
        Settlement::Cancel if current == State::Unknown => None,
        Settlement::Cancel => Some(BTreeMap::new()),
        Settlement::Confirmed(charges) => charge_map(charges, true),
    };
    let next = if let Some(confirmed) = confirmed {
        let allocations = sqlx::query_as::<_, (Uuid, String, i64)>(
            "SELECT budget.id,budget.unit,allocation.amount FROM scheduled_tenants.budget_allocation AS allocation
             JOIN scheduled_tenants.processing_budget AS budget
               ON (budget.installation_id,budget.workspace_id,budget.id)=(allocation.installation_id,allocation.workspace_id,allocation.budget_id)
             WHERE (allocation.installation_id,allocation.workspace_id,allocation.principal_id,allocation.reservation_id)=($1,$2,$3,$4)
             ORDER BY budget.id FOR UPDATE OF budget",
        ).bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(id).fetch_all(&mut *tx).await?;
        if !matches!(action, Settlement::Cancel)
            && (confirmed
                .keys()
                .any(|unit| !allocations.iter().any(|(_, existing, _)| existing == unit))
                || allocations.iter().any(|(_, unit, reserved)| {
                    confirmed
                        .get(unit.as_str())
                        .is_none_or(|actual| actual > reserved)
                }))
        {
            "unknown"
        } else {
            for (bucket, unit, amount) in allocations {
                let actual = confirmed.get(unit.as_str()).copied().unwrap_or(0);
                sqlx::query("UPDATE scheduled_tenants.processing_budget SET reserved=reserved-$4,settled=settled+$5,version=version+1 WHERE (installation_id,workspace_id,id)=($1,$2,$3)")
                .bind(scope.installation).bind(scope.workspace).bind(bucket).bind(amount).bind(actual).execute(&mut *tx).await?;
            }
            if matches!(action, Settlement::Cancel) {
                "cancelled"
            } else {
                "settled"
            }
        }
    } else {
        "unknown"
    };
    sqlx::query("UPDATE scheduled_tenants.budget_reservation SET state=$5,cancel_requested=cancel_requested OR $6 WHERE (installation_id,workspace_id,principal_id,id)=($1,$2,$3,$4)")
        .bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(id).bind(next)
        .bind(matches!(action, Settlement::Cancel)).execute(&mut *tx).await?;
    tx.commit().await?;
    State::from_db(next)
}
