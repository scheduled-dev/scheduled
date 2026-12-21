use crate::tenant::{Actor, Purpose, authority_lock};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub operation: Uuid,
    pub resource: Uuid,
    pub version: i64,
    pub cursor: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Accepted(Receipt),
    Denied,
    Invalid,
    Changed,
    StaleSubject,
}

pub struct NoteCommand<'a> {
    pub key: &'a str,
    pub body: &'a str,
    pub subject: Option<(Uuid, i64)>,
}

pub struct Change {
    pub id: Uuid,
    pub resource: Uuid,
    pub version: i64,
}

pub struct Page {
    pub rows: Vec<Change>,
    pub floor: i64,
    pub next: Option<Uuid>,
}

pub enum Read {
    Page(Page),
    Denied,
    StaleCursor,
}

fn command_digest(command: &NoteCommand<'_>) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"scheduled.note.create.v1\0");
    digest.update((command.body.len() as u64).to_be_bytes());
    digest.update(command.body.as_bytes());
    if let Some((id, version)) = command.subject {
        digest.update([1]);
        digest.update(id.as_bytes());
        digest.update(version.to_be_bytes());
    } else {
        digest.update([0]);
    }
    digest.finalize().into()
}

async fn cursor(
    tx: &mut Transaction<'_, Postgres>,
    actor: Actor,
    sequence: i64,
    ttl: i32,
) -> Result<Uuid, sqlx::Error> {
    let token = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO scheduled_tenants.feed_cursor
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,statement_timestamp()+make_interval(secs=>$9))",
    )
    .bind(actor.tenant.installation)
    .bind(actor.tenant.workspace)
    .bind(actor.principal)
    .bind(actor.device)
    .bind(token)
    .bind(sequence)
    .bind(actor.membership_epoch)
    .bind(actor.device_epoch)
    .bind(f64::from(ttl))
    .execute(&mut **tx)
    .await?;
    Ok(token)
}

pub async fn create_note(
    pool: &PgPool,
    actor: Actor,
    command: NoteCommand<'_>,
    cursor_ttl: i32,
    cipher: &crate::payload::PayloadCipher,
) -> Result<Outcome, sqlx::Error> {
    let Some(mut tx) = actor.begin(pool, Purpose::ManualWrite).await? else {
        return Ok(Outcome::Denied);
    };
    let result = prepare_note(&mut tx, actor, command, cursor_ttl, cipher).await?;
    tx.commit().await?;
    Ok(result)
}

pub async fn prepare_note(
    tx: &mut Transaction<'_, Postgres>,
    actor: Actor,
    command: NoteCommand<'_>,
    cursor_ttl: i32,
    cipher: &crate::payload::PayloadCipher,
) -> Result<Outcome, sqlx::Error> {
    if command.body.is_empty()
        || command.body.chars().count() > 4096
        || command.body.contains('\0')
        || command.key.is_empty()
        || command.key.len() > 256
        || !command.key.bytes().all(|value| {
            value.is_ascii_alphanumeric() || matches!(value, b'.' | b':' | b'-' | b'_')
        })
        || !(1..=2_592_000).contains(&cursor_ttl)
    {
        return Ok(Outcome::Invalid);
    }
    let scope = actor.tenant;
    let role: Option<String> = sqlx::query_scalar("SELECT current_setting('scheduled.role', true)")
        .fetch_one(&mut **tx)
        .await?;
    if role
        .as_deref()
        .is_none_or(|value| value == "guest" || value.is_empty())
    {
        return Ok(Outcome::Denied);
    }
    let lock = format!(
        "scheduled:note:{}:{}:{}:{}:{}",
        scope.installation, scope.workspace, actor.principal, actor.device, command.key
    );
    authority_lock(tx, &lock, false).await?;
    let digest = command_digest(&command);
    if let Some((claimed, operation, resource, version, cursor)) = sqlx::query_as::<_, (Vec<u8>, Uuid, Uuid, i64, Uuid)>(
        "SELECT request_digest, operation, resource, version, cursor FROM scheduled_tenants.note_command
         WHERE (installation_id, workspace_id, principal_id, device_id, key) = ($1,$2,$3,$4,$5)",
    ).bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(actor.device).bind(command.key)
        .fetch_optional(&mut **tx).await?
    {
        return Ok(if claimed == digest { Outcome::Accepted(Receipt { operation, resource, version, cursor }) } else { Outcome::Changed });
    }
    if let Some((id, expected)) = command.subject {
        let actual: Option<i64> = sqlx::query_scalar(
            "SELECT note.version FROM scheduled_tenants.personal_record AS note
             JOIN scheduled_tenants.note_key AS key
               ON (key.installation_id,key.workspace_id,key.principal_id,key.note_id)
                = (note.installation_id,note.workspace_id,note.principal_id,note.id)
             WHERE (note.installation_id,note.workspace_id,note.principal_id,note.id) = ($1,$2,$3,$4)",
        )
        .bind(scope.installation)
        .bind(scope.workspace)
        .bind(actor.principal)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
        if actual != Some(expected) {
            return Ok(Outcome::StaleSubject);
        }
    }
    let resource = Uuid::new_v4();
    let operation = Uuid::new_v4();
    let sealed = cipher
        .encrypt_note(
            crate::payload::RecordScope {
                tenant: scope,
                owner: actor.principal,
                note: resource,
            },
            command.body,
        )
        .map_err(sqlx::Error::Io)?;
    let sequence: i64 = sqlx::query_scalar(
        "INSERT INTO scheduled_tenants.viewer_stream VALUES ($1,$2,$3,1)
         ON CONFLICT (installation_id, workspace_id, principal_id) DO UPDATE SET sequence = viewer_stream.sequence + 1
         RETURNING sequence",
    ).bind(scope.installation).bind(scope.workspace).bind(actor.principal).fetch_one(&mut **tx).await?;
    sqlx::query(
        "INSERT INTO scheduled_tenants.personal_record
           (installation_id,workspace_id,principal_id,id,ciphertext,version,subject_note,subject_version)
         VALUES ($1,$2,$3,$4,$5,1,$6,$7)",
    )
    .bind(scope.installation)
    .bind(scope.workspace)
    .bind(actor.principal)
    .bind(resource)
    .bind(sealed.body)
    .bind(command.subject.map(|(id, _)| id))
    .bind(command.subject.map(|(_, version)| version))
    .execute(&mut **tx)
    .await?;
    sqlx::query("INSERT INTO scheduled_tenants.note_key VALUES ($1,$2,$3,$4,$5)")
        .bind(scope.installation)
        .bind(scope.workspace)
        .bind(actor.principal)
        .bind(resource)
        .bind(sealed.key)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "INSERT INTO scheduled_tenants.feed_event VALUES ($1,$2,$3,$4,$5,$6,1,'note.changed.v1')",
    )
    .bind(scope.installation)
    .bind(scope.workspace)
    .bind(actor.principal)
    .bind(sequence)
    .bind(operation)
    .bind(resource)
    .execute(&mut **tx)
    .await?;
    sqlx::query("INSERT INTO scheduled_tenants.domain_outbox (installation_id,workspace_id,principal_id,event_id) VALUES ($1,$2,$3,$4)")
        .bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(operation).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO scheduled_tenants.domain_audit (installation_id,workspace_id,principal_id,event_id,device_id,membership_epoch) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(scope.installation).bind(scope.workspace).bind(actor.principal).bind(operation).bind(actor.device).bind(actor.membership_epoch)
        .execute(&mut **tx).await?;
    // A command acknowledgment carries no evidence that earlier changes were applied.
    let token = cursor(tx, actor, 0, cursor_ttl).await?;
    sqlx::query("INSERT INTO scheduled_tenants.note_command VALUES ($1,$2,$3,$4,$5,$6,$7,$8,1,$9)")
        .bind(scope.installation)
        .bind(scope.workspace)
        .bind(actor.principal)
        .bind(actor.device)
        .bind(command.key)
        .bind(digest.as_slice())
        .bind(operation)
        .bind(resource)
        .bind(token)
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT pg_notify('scheduled_feed_changed', '')")
        .execute(&mut **tx)
        .await?;
    Ok(Outcome::Accepted(Receipt {
        operation,
        resource,
        version: 1,
        cursor: token,
    }))
}

pub async fn changes(
    pool: &PgPool,
    actor: Actor,
    token: Option<Uuid>,
    limit: u32,
    cursor_ttl: i32,
) -> Result<Read, sqlx::Error> {
    if !(1..=100).contains(&limit) || !(1..=2_592_000).contains(&cursor_ttl) {
        return Ok(Read::Denied);
    }
    let Some(mut tx) = actor.begin(pool, Purpose::ManualRead).await? else {
        return Ok(Read::Denied);
    };
    let scope = actor.tenant;
    let after = if let Some(token) = token {
        let result: Option<i64> = sqlx::query_scalar(
            "SELECT sequence FROM scheduled_tenants.feed_cursor
             WHERE (installation_id,workspace_id,principal_id,device_id,token)=($1,$2,$3,$4,$5)
               AND expires_at > statement_timestamp()",
        )
        .bind(scope.installation)
        .bind(scope.workspace)
        .bind(actor.principal)
        .bind(actor.device)
        .bind(token)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(sequence) = result else {
            return Ok(Read::StaleCursor);
        };
        sequence
    } else {
        0
    };
    let events = sqlx::query_as::<_, (i64, Uuid, Uuid, i64)>(
        "SELECT sequence,id,resource,version FROM scheduled_tenants.feed_event
         WHERE (installation_id,workspace_id,principal_id)=($1,$2,$3) AND sequence > $4
         ORDER BY sequence LIMIT $5",
    )
    .bind(scope.installation)
    .bind(scope.workspace)
    .bind(actor.principal)
    .bind(after)
    .bind(i64::from(limit))
    .fetch_all(&mut *tx)
    .await?;
    let floor = events.last().map_or(after, |row| row.0);
    let next = if floor > after {
        Some(cursor(&mut tx, actor, floor, cursor_ttl).await?)
    } else {
        token
    };
    tx.commit().await?;
    let rows = events
        .into_iter()
        .map(|(_, id, resource, version)| Change {
            id,
            resource,
            version,
        })
        .collect();
    Ok(Read::Page(Page { rows, floor, next }))
}
