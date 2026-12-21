use crate::tenant::{Actor, Purpose, Tenant, authority_lock, device_lock, member_lock};
use crate::trust::enrollment_tx;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub enum Target {
    Device(Uuid),
    Membership { workspace: Uuid, principal: Uuid },
}

pub async fn start(pool: &PgPool, actor: Actor, obligation: Uuid) -> Result<bool, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualWrite).await? else {
        return Ok(false);
    };
    let inserted = sqlx::query(
        "INSERT INTO scheduled_tenants.processing_obligation
             (installation_id, workspace_id, id, principal_id, device_id, membership_epoch, device_epoch, state)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending') ON CONFLICT DO NOTHING",
    ).bind(actor.tenant.installation).bind(actor.tenant.workspace).bind(obligation)
        .bind(actor.principal).bind(actor.device).bind(actor.membership_epoch).bind(actor.device_epoch)
        .execute(&mut *tx).await?.rows_affected() == 1;
    tx.commit().await?;
    Ok(inserted)
}

pub async fn finish(
    pool: &PgPool,
    actor: Actor,
    obligation: Uuid,
    result: Uuid,
) -> Result<bool, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualWrite).await? else {
        return Ok(false);
    };
    let updated = sqlx::query(
        "UPDATE scheduled_tenants.processing_obligation SET state = 'accepted', result_ref = $4
         WHERE (installation_id, workspace_id, id) = ($1, $2, $3) AND state = 'pending'",
    )
    .bind(actor.tenant.installation)
    .bind(actor.tenant.workspace)
    .bind(obligation)
    .bind(result)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    tx.commit().await?;
    Ok(updated)
}

pub async fn revoke(
    pool: &PgPool,
    installation: Uuid,
    target: Target,
    expected: i64,
) -> Result<Option<Vec<Uuid>>, sqlx::Error> {
    if !(1..i64::MAX).contains(&expected) {
        return Ok(None);
    }
    let mut tx = enrollment_tx(pool, installation).await?;
    let affected = match target {
        Target::Device(device) => revoke_device(&mut tx, installation, device, expected).await?,
        Target::Membership {
            workspace,
            principal,
        } => {
            revoke_member(
                &mut tx,
                Tenant {
                    installation,
                    workspace,
                },
                principal,
                expected,
            )
            .await?
        }
    };
    let Some(mut ids) = affected else {
        tx.rollback().await?;
        return Ok(None);
    };
    sqlx::query("SELECT pg_notify('scheduled_authority_changed', '')")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    ids.sort_unstable();
    Ok(Some(ids))
}

async fn revoke_device(
    tx: &mut Transaction<'_, Postgres>,
    installation: Uuid,
    device: Uuid,
    expected: i64,
) -> Result<Option<Vec<Uuid>>, sqlx::Error> {
    authority_lock(tx, &device_lock(installation, device), false).await?;
    let changed = sqlx::query(
        "UPDATE scheduled_tenants.device SET epoch = epoch + 1, revoked_at = clock_timestamp()
         WHERE (installation_id, id, epoch) = ($1, $2, $3) AND revoked_at IS NULL",
    )
    .bind(installation)
    .bind(device)
    .bind(expected)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(None);
    }
    let ids = sqlx::query_scalar(
        "UPDATE scheduled_tenants.processing_obligation SET state = 'stranded'
         WHERE (installation_id, device_id) = ($1, $2) AND state = 'pending' RETURNING id",
    )
    .bind(installation)
    .bind(device)
    .fetch_all(&mut **tx)
    .await?;
    Ok(Some(ids))
}

async fn revoke_member(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Tenant,
    principal: Uuid,
    expected: i64,
) -> Result<Option<Vec<Uuid>>, sqlx::Error> {
    let scope = format!(
        "scheduled:workspace:{}:{}",
        tenant.installation, tenant.workspace
    );
    authority_lock(tx, &scope, false).await?;
    authority_lock(tx, &member_lock(tenant, principal), false).await?;
    let changed = sqlx::query(
        "UPDATE scheduled_tenants.membership AS target SET epoch = epoch + 1, active = false
         WHERE (installation_id, workspace_id, principal_id, epoch) = ($1, $2, $3, $4) AND active
           AND (role <> 'owner' OR EXISTS (SELECT FROM scheduled_tenants.membership AS successor
               WHERE (successor.installation_id, successor.workspace_id) = ($1, $2)
                 AND successor.principal_id <> $3 AND successor.role = 'owner' AND successor.active))",
    ).bind(tenant.installation).bind(tenant.workspace).bind(principal).bind(expected)
        .execute(&mut **tx).await?.rows_affected();
    if changed == 0 {
        return Ok(None);
    }
    let ids = sqlx::query_scalar(
        "UPDATE scheduled_tenants.processing_obligation SET state = 'stranded'
         WHERE (installation_id, workspace_id, principal_id) = ($1, $2, $3) AND state = 'pending' RETURNING id",
    ).bind(tenant.installation).bind(tenant.workspace).bind(principal).fetch_all(&mut **tx).await?;
    Ok(Some(ids))
}
