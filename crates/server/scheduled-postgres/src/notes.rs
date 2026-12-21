use crate::tenant::{Actor, Purpose};
use sqlx::PgPool;
use uuid::Uuid;

pub struct Note {
    pub id: Uuid,
    pub owner: Uuid,
    pub version: i64,
    pub body: String,
}

pub async fn read(pool: &PgPool, actor: Actor, id: Uuid) -> Result<Option<Note>, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualRead).await? else {
        return Ok(None);
    };
    let row = sqlx::query_as::<_, (Uuid, i64, String)>(
        "SELECT principal_id, version, body FROM scheduled_tenants.personal_record
         WHERE installation_id = $1 AND workspace_id = $2 AND id = $3
         UNION ALL
         SELECT source_owner, source_version, excerpt FROM scheduled_tenants.note_share
         WHERE installation_id = $1 AND workspace_id = $2 AND id = $3
         LIMIT 2",
    )
    .bind(actor.tenant.installation)
    .bind(actor.tenant.workspace)
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    if row.len() != 1 {
        return Ok(None);
    }
    Ok(row.into_iter().next().map(|(owner, version, body)| Note {
        id,
        owner,
        version,
        body,
    }))
}
