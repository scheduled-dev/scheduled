use crate::gateway::{
    Gateway, VerifiedPeer, live_session, problem, resolve_actor, storage_problem, unsigned_identity,
};
use axum::Json;
use axum::extract::{
    Extension, Path, Query, State,
    rejection::{JsonRejection, QueryRejection},
};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use scheduled_contracts::failure::Failure;
use scheduled_postgres::feed::{self, NoteCommand, Outcome, Read};
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::time::timeout;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoteInput {
    body: String,
    subject: Option<Subject>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Subject {
    id: Uuid,
    version: i64,
}

#[derive(Serialize)]
struct CommandResult {
    operation: Uuid,
    resource: Uuid,
    version: i64,
    cursor: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CursorInput {
    cursor: Option<Uuid>,
    limit: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Hint {
    #[serde(rename = "type")]
    kind: &'static str,
    id: Uuid,
    cursor: Uuid,
    resource: Uuid,
    version: i64,
    grant_epoch: i64,
}

#[derive(Serialize)]
struct Change {
    id: Uuid,
    version: i64,
    hint: Hint,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    rows: Vec<Change>,
    read_floor: i64,
    grant_epoch: i64,
    freshness: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    as_of: Option<String>,
}

fn unauthenticated() -> Response {
    problem(Failure::Authentication)
}
fn concealed() -> Response {
    problem(Failure::MissingResource)
}
fn invalid() -> Response {
    problem(Failure::InvalidRequest)
}
pub(crate) async fn create_note(
    State(gateway): State<Gateway>,
    Extension(peer): Extension<VerifiedPeer>,
    Path(workspace): Path<String>,
    headers: HeaderMap,
    input: Result<Json<NoteInput>, JsonRejection>,
) -> Response {
    if unsigned_identity(&headers) || !live_session(&peer).await {
        return unauthenticated();
    }
    let Ok(workspace) = Uuid::parse_str(&workspace) else {
        return concealed();
    };
    let Some(key) = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
    else {
        return invalid();
    };
    let Json(note) = match input {
        Ok(note) => note,
        Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return problem(Failure::TooLarge);
        }
        Err(_) => return invalid(),
    };
    if headers.get_all("idempotency-key").iter().count() != 1 {
        return invalid();
    }
    let outcome = timeout(gateway.request_timeout, async {
        let Some((actor, role)) = resolve_actor(&gateway, &peer, workspace).await? else {
            return Ok(Outcome::Denied);
        };
        if role == "guest" {
            return Ok(Outcome::Denied);
        }
        let command = NoteCommand {
            key,
            body: &note.body,
            subject: note.subject.map(|value| (value.id, value.version)),
        };
        feed::create_note(
            &gateway.pool,
            actor,
            command,
            gateway.feed_cursor_ttl,
            &gateway.note_cipher,
        )
        .await
    })
    .await;
    match outcome {
        Ok(Ok(Outcome::Accepted(result))) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(CommandResult {
                operation: result.operation,
                resource: result.resource,
                version: result.version,
                cursor: result.cursor,
            }),
        )
            .into_response(),
        Ok(Ok(Outcome::Denied)) => concealed(),
        Ok(Ok(Outcome::Invalid)) => invalid(),
        Ok(Ok(Outcome::Changed)) => problem(Failure::Conflict),
        Ok(Ok(Outcome::StaleSubject)) => problem(Failure::StaleResource),
        Err(_) => problem(Failure::UnknownOutcome),
        Ok(Err(error)) => storage_problem(error),
    }
}

pub(crate) async fn changes(
    State(gateway): State<Gateway>,
    Extension(peer): Extension<VerifiedPeer>,
    Path(workspace): Path<String>,
    headers: HeaderMap,
    input: Result<Query<CursorInput>, QueryRejection>,
) -> Response {
    if unsigned_identity(&headers) || !live_session(&peer).await {
        return unauthenticated();
    }
    let Ok(workspace) = Uuid::parse_str(&workspace) else {
        return concealed();
    };
    let Ok(Query(input)) = input else {
        return invalid();
    };
    let limit = input.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return invalid();
    }
    let outcome = timeout(gateway.request_timeout, async {
        let Some((actor, role)) = resolve_actor(&gateway, &peer, workspace).await? else {
            return Ok(None);
        };
        if role == "guest" {
            return Ok(None);
        }
        feed::changes(
            &gateway.pool,
            actor,
            input.cursor,
            limit,
            gateway.feed_cursor_ttl,
        )
        .await
        .map(|page| Some((actor.membership_epoch, page)))
    })
    .await;
    match outcome {
        Ok(Ok(Some((epoch, Read::Page(page))))) => {
            let rows = page
                .rows
                .into_iter()
                .map(|row| {
                    let cursor = page.next.expect("page containing changes has a cursor");
                    Change {
                        id: row.id,
                        version: row.version,
                        hint: Hint {
                            kind: "note.changed.v1",
                            id: row.id,
                            cursor,
                            resource: row.resource,
                            version: row.version,
                            grant_epoch: epoch,
                        },
                    }
                })
                .collect();
            (
                [(header::CACHE_CONTROL, "no-store")],
                Json(Page {
                    rows,
                    read_floor: page.floor,
                    grant_epoch: epoch,
                    freshness: "fresh",
                    next: page.next,
                    as_of: OffsetDateTime::now_utc().format(&Rfc3339).ok(),
                }),
            )
                .into_response()
        }
        Ok(Ok(Some((_, Read::StaleCursor)))) => problem(Failure::StaleCursor),
        Ok(Ok(_)) => concealed(),
        Err(_) => problem(Failure::Deadline),
        Ok(Err(error)) => storage_problem(error),
    }
}
