use crate::payload::{PayloadCipher, PayloadKind, RecordScope};
use crate::tenant::{Actor, Purpose};
use sqlx::PgPool;
use uuid::Uuid;

pub struct Note {
    pub id: Uuid,
    pub owner: Uuid,
    pub version: i64,
    pub body: String,
}

pub async fn read(
    pool: &PgPool,
    actor: Actor,
    id: Uuid,
    cipher: &PayloadCipher,
) -> Result<Option<Note>, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualRead).await? else {
        return Ok(None);
    };
    let row = sqlx::query_as::<_, (Uuid, Uuid, i64, bool, Vec<u8>, Vec<u8>)>(
        "SELECT note.principal_id, note.id, note.version, false, note.ciphertext, key.wrapped
         FROM scheduled_tenants.personal_record AS note
         JOIN scheduled_tenants.note_key AS key
           ON (key.installation_id,key.workspace_id,key.principal_id,key.note_id)
            = (note.installation_id,note.workspace_id,note.principal_id,note.id)
         WHERE (note.installation_id,note.workspace_id,note.id) = ($1,$2,$3)
         UNION ALL
         SELECT share.source_owner, share.source_note, share.source_version, true, share.ciphertext, key.wrapped
         FROM scheduled_tenants.note_share AS share
         JOIN scheduled_tenants.note_key AS key
           ON (key.installation_id,key.workspace_id,key.principal_id,key.note_id)
            = (share.installation_id,share.workspace_id,share.source_owner,share.source_note)
         WHERE (share.installation_id,share.workspace_id,share.id) = ($1,$2,$3)
         LIMIT 2",
    )
    .bind(actor.tenant.installation)
    .bind(actor.tenant.workspace)
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    if row.len() != 1 {
        tx.commit().await?;
        return Ok(None);
    }
    let (owner, note, version, excerpt, sealed, key) = row.into_iter().next().unwrap();
    let scope = RecordScope {
        tenant: actor.tenant,
        owner,
        note,
    };
    let kind = if excerpt {
        PayloadKind::Excerpt { share: id, version }
    } else {
        PayloadKind::Note(version)
    };
    let body = cipher
        .decrypt(scope, kind, &key, &sealed)
        .map_err(sqlx::Error::Io)?;
    tx.commit().await?;
    Ok(Some(Note {
        id,
        owner,
        version,
        body,
    }))
}

pub async fn erase_payload(pool: &PgPool, actor: Actor, note: Uuid) -> Result<bool, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualWrite).await? else {
        return Ok(false);
    };
    let result = sqlx::query(
        "DELETE FROM scheduled_tenants.note_key
         WHERE (installation_id,workspace_id,principal_id,note_id) = ($1,$2,$3,$4)",
    )
    .bind(actor.tenant.installation)
    .bind(actor.tenant.workspace)
    .bind(actor.principal)
    .bind(note)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}
