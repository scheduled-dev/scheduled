use crate::tenant::{Actor, Purpose};
use sqlx::PgPool;
use uuid::Uuid;

pub enum Decision {
    Allow {
        terms_digest: [u8; 32],
        expires_unix: i64,
    },
    Revoke,
}

pub struct Destination<'a> {
    pub route: Uuid,
    pub source: Uuid,
    pub provider: &'a str,
    pub region: &'a str,
    pub purpose: &'a str,
    pub data_class: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Admission {
    pub consent_version: i64,
    pub source_epoch: i64,
}

pub async fn decide(
    pool: &PgPool,
    actor: Actor,
    route: Uuid,
    previous_version: i64,
    decision: Decision,
) -> Result<Option<i64>, sqlx::Error> {
    if !(0..9_007_199_254_740_991).contains(&previous_version) {
        return Ok(None);
    }
    let Some(mut tx) = actor.begin(pool, Purpose::ManualWrite).await? else {
        return Ok(None);
    };
    let (allowed, digest, expiry) = match &decision {
        Decision::Allow {
            terms_digest,
            expires_unix,
        } => (true, Some(terms_digest.as_slice()), Some(*expires_unix)),
        Decision::Revoke => (false, None, None),
    };
    let version = sqlx::query_scalar::<_, i64>(
        "WITH decision AS (
            INSERT INTO scheduled_tenants.processor_consent
            SELECT $1, $2, $3, route.id, $5::bigint + 1, $6, route.terms_digest,
                   CASE WHEN $6 THEN to_timestamp($8::bigint::double precision) ELSE clock_timestamp() END
            FROM scheduled_tenants.processor_route AS route
            WHERE (route.installation_id, route.workspace_id, route.id) = ($1, $2, $4)
              AND (NOT $6 OR (route.active AND route.qualified_until > statement_timestamp()
                 AND route.terms_digest = $7 AND to_timestamp($8::bigint::double precision) > statement_timestamp()
                 AND to_timestamp($8::bigint::double precision) <= route.qualified_until))
              AND $5 = COALESCE((SELECT max(version) FROM scheduled_tenants.processor_consent
                  WHERE (installation_id, workspace_id, principal_id, route_id) = ($1, $2, $3, $4)), 0)
            ON CONFLICT DO NOTHING RETURNING version
          )
          INSERT INTO scheduled_tenants.processor_consent_audit
            (installation_id, workspace_id, principal_id, route_id, version, device_id, membership_epoch)
          SELECT $1, $2, $3, $4, version, $9, $10 FROM decision
          RETURNING version",
    ).bind(actor.tenant.installation).bind(actor.tenant.workspace).bind(actor.principal)
        .bind(route).bind(previous_version).bind(allowed).bind(digest).bind(expiry)
        .bind(actor.device).bind(actor.membership_epoch).fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(version)
}

pub async fn eligible(
    pool: &PgPool,
    actor: Actor,
    destination: Destination<'_>,
    outbound_enabled: bool,
) -> Result<Option<Admission>, sqlx::Error> {
    if !outbound_enabled {
        return Ok(None);
    }
    let Some(mut tx) = actor.begin(pool, Purpose::ManualRead).await? else {
        return Ok(None);
    };
    let admitted = sqlx::query_as::<_, (i64, i64)>(
        "SELECT granted.version, source.scope_epoch
         FROM scheduled_tenants.processor_route AS route
         JOIN scheduled_tenants.processor_source_scope AS source
           ON (source.installation_id, source.workspace_id, source.route_id) = (route.installation_id, route.workspace_id, route.id)
         JOIN LATERAL (
             SELECT consent.version, consent.allowed, consent.terms_digest, consent.expires_at
             FROM scheduled_tenants.processor_consent AS consent
             WHERE (consent.installation_id, consent.workspace_id, consent.principal_id, consent.route_id)
                 = (route.installation_id, route.workspace_id, source.principal_id, route.id)
             ORDER BY consent.version DESC LIMIT 1
         ) AS granted ON true
         JOIN scheduled_tenants.processor_consent_audit AS audit
           ON (audit.installation_id, audit.workspace_id, audit.principal_id, audit.route_id, audit.version)
            = (route.installation_id, route.workspace_id, source.principal_id, route.id, granted.version)
         WHERE (route.installation_id, route.workspace_id, route.id) = ($1, $2, $3)
           AND source.principal_id = $4 AND source.source_id = $5
           AND (route.provider, route.region, route.purpose, route.data_class) = ($6, $7, $8, $9)
           AND route.active AND route.qualified_until > statement_timestamp()
           AND source.active AND source.expires_at > statement_timestamp()
           AND granted.allowed AND granted.terms_digest = route.terms_digest AND granted.expires_at > statement_timestamp()
           AND audit.membership_epoch = $10",
    ).bind(actor.tenant.installation).bind(actor.tenant.workspace).bind(destination.route).bind(actor.principal)
        .bind(destination.source).bind(destination.provider).bind(destination.region).bind(destination.purpose)
        .bind(destination.data_class).bind(actor.membership_epoch).fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(admitted.map(|(consent_version, source_epoch)| Admission {
        consent_version,
        source_epoch,
    }))
}
