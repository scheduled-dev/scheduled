use crate::tenant::{Actor, Purpose};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Eq, PartialEq)]
pub struct NoteTransition {
    pub operation: Uuid,
    pub resource: Uuid,
    pub version: i64,
    pub device: Uuid,
    pub grant_epoch: i64,
    pub queued: bool,
}

pub async fn note_transition(
    pool: &PgPool,
    viewer: Actor,
    operation: Uuid,
) -> Result<Option<NoteTransition>, sqlx::Error> {
    let Some(mut tx) = viewer.begin(pool, Purpose::ManualRead).await? else {
        return Ok(None);
    };
    let transition = sqlx::query_as::<_, (Uuid, Uuid, i64, Uuid, i64, bool)>(
        "SELECT event.id AS operation, event.resource, event.version,
                audit.device_id AS device, audit.membership_epoch AS grant_epoch,
                outbox.event_id IS NOT NULL AS queued
         FROM scheduled_tenants.domain_audit AS audit
         JOIN scheduled_tenants.feed_event AS event
           ON (event.installation_id,event.workspace_id,event.principal_id,event.id)
            = (audit.installation_id,audit.workspace_id,audit.principal_id,audit.event_id)
         LEFT JOIN scheduled_tenants.domain_outbox AS outbox
           ON (outbox.installation_id,outbox.workspace_id,outbox.principal_id,outbox.event_id)
            = (audit.installation_id,audit.workspace_id,audit.principal_id,audit.event_id)
         WHERE (audit.installation_id,audit.workspace_id,audit.principal_id,audit.event_id)
             = ($1,$2,$3,$4)",
    )
    .bind(viewer.tenant.installation)
    .bind(viewer.tenant.workspace)
    .bind(viewer.principal)
    .bind(operation)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(transition.map(
        |(operation, resource, version, device, grant_epoch, queued)| NoteTransition {
            operation,
            resource,
            version,
            device,
            grant_epoch,
            queued,
        },
    ))
}
