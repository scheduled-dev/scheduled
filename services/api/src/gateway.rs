use axum::extract::{DefaultBodyLimit, Extension, Path, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::{
    Json, Router,
    routing::{get, post},
};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{RootCertStore, ServerConfig, server::WebPkiClientVerifier};
use scheduled_postgres::{
    feed,
    tenant::{Actor, Tenant},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::convert::Infallible;
use std::io::{self, BufReader};
use std::sync::Arc;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Notify, Semaphore};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Gateway {
    pub pool: PgPool,
    pub installation: Uuid,
    pub session_seconds: i64,
    pub request_timeout: Duration,
    pub revocation_poll: Duration,
    pub feed_cursor_ttl: i32,
    pub max_connections: usize,
    pub body_limit: usize,
}

#[derive(Clone)]
pub(crate) struct VerifiedPeer {
    fingerprint: [u8; 32],
    ticket: Arc<Mutex<Option<Session>>>,
}

struct Session {
    key: String,
    build: String,
    id: Uuid,
    expiry: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecoverSession {
    protocol: u16,
    client_build: String,
}

#[derive(Serialize)]
struct Workspace {
    id: Uuid,
    version: i64,
}

#[derive(Serialize)]
struct SessionResponse {
    protocol: u16,
    operation: Uuid,
    version: i64,
    cursor: Uuid,
    expires: String,
    device: Uuid,
    principal: Uuid,
    workspaces: Vec<Workspace>,
}

#[derive(Serialize)]
struct NoteResponse {
    id: Uuid,
    owner: Uuid,
    version: i64,
    body: String,
}

pub(crate) fn unsigned_identity(headers: &HeaderMap) -> bool {
    [
        "x-scheduled-principal",
        "x-scheduled-device",
        "x-forwarded-client-cert",
        "x-principal-id",
    ]
    .iter()
    .any(|name| headers.contains_key(*name))
}

fn concealed_note() -> Response {
    problem(
        StatusCode::NOT_FOUND,
        "concealed",
        "check_access",
        "Note unavailable.",
    )
}

pub(crate) async fn resolve_actor(
    gateway: &Gateway,
    peer: &VerifiedPeer,
    workspace: Uuid,
) -> Result<Option<(Actor, String)>, sqlx::Error> {
    let rows = scheduled_postgres::trust::resolve_peer(
        &gateway.pool,
        gateway.installation,
        &peer.fingerprint,
    )
    .await?;
    Ok(rows
        .into_iter()
        .find(|row| row.workspace == workspace)
        .map(|row| {
            (
                Actor {
                    tenant: Tenant {
                        installation: gateway.installation,
                        workspace,
                    },
                    principal: row.principal,
                    device: row.device,
                    membership_epoch: row.membership_epoch,
                    device_epoch: row.device_epoch,
                },
                row.role,
            )
        }))
}

pub(crate) async fn live_session(peer: &VerifiedPeer) -> bool {
    peer.ticket
        .lock()
        .await
        .as_ref()
        .is_some_and(|session| session.expiry > OffsetDateTime::now_utc().unix_timestamp())
}

async fn events(
    State(gateway): State<Gateway>,
    Extension(peer): Extension<VerifiedPeer>,
    Extension(changed): Extension<Arc<Notify>>,
    Path(workspace): Path<String>,
    headers: HeaderMap,
) -> Response {
    if unsigned_identity(&headers) || !live_session(&peer).await {
        return problem(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "sign_in",
            "Device authentication required.",
        );
    }
    if !headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|entry| entry.trim() == "text/event-stream")
        })
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "refresh",
            "Event stream required.",
        );
    }
    let Ok(workspace) = Uuid::parse_str(&workspace) else {
        return problem(
            StatusCode::NOT_FOUND,
            "concealed",
            "check_access",
            "Workspace unavailable.",
        );
    };
    let Ok(Ok(Some((actor, role)))) = timeout(
        gateway.request_timeout,
        resolve_actor(&gateway, &peer, workspace),
    )
    .await
    else {
        return problem(
            StatusCode::NOT_FOUND,
            "concealed",
            "check_access",
            "Workspace unavailable.",
        );
    };
    if role == "guest" {
        return problem(
            StatusCode::NOT_FOUND,
            "concealed",
            "check_access",
            "Workspace unavailable.",
        );
    }
    let cursor = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok());
    let first = timeout(
        gateway.request_timeout,
        feed::changes(&gateway.pool, actor, cursor, 1, gateway.feed_cursor_ttl),
    )
    .await;
    if (headers.contains_key("last-event-id") && cursor.is_none())
        || matches!(first, Ok(Ok(feed::Read::StaleCursor)))
    {
        return problem(
            StatusCode::GONE,
            "expired",
            "resnapshot",
            "Refresh the workspace snapshot.",
        );
    }
    let Ok(Ok(feed::Read::Page(page))) = first else {
        return problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "wait",
            "Try again shortly.",
        );
    };
    let stream = futures_util::stream::unfold(
        (true, cursor, Some(page)),
        move |(initial, mut cursor, mut page)| {
            let gateway = gateway.clone();
            let peer = peer.clone();
            let changed = changed.clone();
            async move {
                if initial {
                    return Some((
                        Ok::<_, Infallible>(Event::default().comment("ready")),
                        (false, cursor, page),
                    ));
                }
                loop {
                    if !live_session(&peer).await {
                        return None;
                    }
                    let live = timeout(
                        gateway.request_timeout,
                        resolve_actor(&gateway, &peer, workspace),
                    )
                    .await;
                    if !matches!(live, Ok(Ok(Some((current, role)))) if current == actor && role != "guest")
                    {
                        return None;
                    }
                    let current = if let Some(page) = page.take() {
                        page
                    } else {
                        let result = timeout(
                            gateway.request_timeout,
                            feed::changes(&gateway.pool, actor, cursor, 1, gateway.feed_cursor_ttl),
                        )
                        .await;
                        let Ok(Ok(feed::Read::Page(current))) = result else {
                            return None;
                        };
                        current
                    };
                    cursor = current.next;
                    if let (Some(change), Some(token)) = (current.rows.first(), cursor) {
                        let hint = serde_json::json!({
                            "type": "note.changed.v1", "id": change.id, "resource": change.resource,
                            "cursor": token, "version": change.version, "grantEpoch": actor.membership_epoch,
                        });
                        let event = Event::default()
                            .id(token.to_string())
                            .event("note.changed.v1")
                            .data(hint.to_string());
                        return Some((Ok(event), (false, cursor, None)));
                    }
                    tokio::select! {
                        _ = changed.notified() => {},
                        _ = tokio::time::sleep(gateway.revocation_poll) => {},
                    }
                }
            }
        },
    );
    ([(header::CACHE_CONTROL, "no-store")], Sse::new(stream)).into_response()
}

async fn note(
    State(gateway): State<Gateway>,
    Extension(peer): Extension<VerifiedPeer>,
    Path((workspace, note)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if unsigned_identity(&headers) || !live_session(&peer).await {
        return problem(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "sign_in",
            "Device authentication required.",
        );
    }
    let (Ok(workspace), Ok(note)) = (Uuid::parse_str(&workspace), Uuid::parse_str(&note)) else {
        return concealed_note();
    };
    let result = timeout(gateway.request_timeout, async {
        let Some((actor, _)) = resolve_actor(&gateway, &peer, workspace).await? else {
            return Ok(None);
        };
        scheduled_postgres::notes::read(&gateway.pool, actor, note).await
    })
    .await;
    match result {
        Ok(Ok(Some(note))) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(NoteResponse {
                id: note.id,
                owner: note.owner,
                version: note.version,
                body: note.body,
            }),
        )
            .into_response(),
        Ok(Ok(None)) => concealed_note(),
        _ => problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "wait",
            "Try again shortly.",
        ),
    }
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
}

pub(crate) fn problem(
    status: StatusCode,
    code: &'static str,
    remedy: &'static str,
    title: &'static str,
) -> Response {
    let response = serde_json::json!({
        "type": format!("urn:scheduled:error:{code}"), "status": status.as_u16(),
        "traceId": Uuid::new_v4(), "retryable": status == StatusCode::SERVICE_UNAVAILABLE,
        "code": code, "remedy": remedy, "title": title,
    });
    (
        status,
        [
            (header::CONTENT_TYPE, "application/problem+json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Json(response),
    )
        .into_response()
}

async fn recover(
    State(gateway): State<Gateway>,
    Extension(peer): Extension<VerifiedPeer>,
    headers: HeaderMap,
    request: Result<Json<RecoverSession>, JsonRejection>,
) -> Response {
    if unsigned_identity(&headers) {
        return problem(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "sign_in",
            "Device authentication required.",
        );
    }
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok());
    let (Some(key), Ok(Json(request))) = (key, request) else {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "refresh",
            "Invalid session request.",
        );
    };
    if headers.get_all("idempotency-key").iter().count() != 1
        || request.protocol != 1
        || !identifier(&request.client_build)
        || !identifier(key)
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "refresh",
            "Invalid session request.",
        );
    }
    let rows = match timeout(
        gateway.request_timeout,
        scheduled_postgres::trust::resolve_peer(
            &gateway.pool,
            gateway.installation,
            &peer.fingerprint,
        ),
    )
    .await
    {
        Ok(Ok(rows)) if !rows.is_empty() && rows.len() <= 100 => rows,
        Ok(Ok(_)) => {
            return problem(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "sign_in",
                "Device authentication required.",
            );
        }
        _ => {
            return problem(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "wait",
                "Try again shortly.",
            );
        }
    };
    let active = &rows[0];
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let expiry = active.expires_epoch.min(now + gateway.session_seconds);
    if expiry <= now {
        return problem(
            StatusCode::UNAUTHORIZED,
            "expired",
            "sign_in",
            "Device authentication expired.",
        );
    }
    let mut ticket = peer.ticket.lock().await;
    if let Some(existing) = &*ticket
        && existing.key == key
        && existing.build != request.client_build
    {
        return problem(
            StatusCode::CONFLICT,
            "conflict",
            "refresh",
            "Session request changed.",
        );
    }
    if ticket
        .as_ref()
        .is_none_or(|value| value.key != key || value.expiry <= now)
    {
        *ticket = Some(Session {
            key: key.into(),
            build: request.client_build,
            id: Uuid::new_v4(),
            expiry,
        });
    }
    let session = ticket.as_ref().expect("session established");
    let Some(expires) = OffsetDateTime::from_unix_timestamp(session.expiry.min(expiry))
        .ok()
        .and_then(|date| date.format(&Rfc3339).ok())
    else {
        return problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "wait",
            "Try again shortly.",
        );
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(SessionResponse {
            protocol: 1,
            operation: session.id,
            version: active.device_epoch,
            cursor: session.id,
            expires,
            device: active.device,
            principal: active.principal,
            workspaces: rows
                .iter()
                .map(|row| Workspace {
                    id: row.workspace,
                    version: row.membership_epoch,
                })
                .collect(),
        }),
    )
        .into_response()
}

pub(crate) fn certificates(pem: &[u8]) -> io::Result<Vec<CertificateDer<'static>>> {
    rustls_pemfile::certs(&mut BufReader::new(pem)).collect()
}

pub(crate) fn key(pem: &[u8]) -> io::Result<PrivateKeyDer<'static>> {
    rustls_pemfile::private_key(&mut BufReader::new(pem))?
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "private key missing"))
}

#[expect(deprecated, reason = "Use the workspace's pinned Rustls provider.")]
pub(crate) fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub(crate) fn mutual_tls(
    ca: &[u8],
    cert: &[u8],
    private_key: &[u8],
) -> Result<TlsAcceptor, Box<dyn std::error::Error>> {
    let roots = certificates(ca)?;
    let mut store = RootCertStore::empty();
    for root in roots {
        store.add(root)?;
    }
    let provider = crypto_provider();
    let verifier =
        WebPkiClientVerifier::builder_with_provider(Arc::new(store), provider.clone()).build()?;
    let mut settings = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(certificates(cert)?, key(private_key)?)?;
    settings.send_tls13_tickets = 0;
    Ok(TlsAcceptor::from(Arc::new(settings)))
}

pub(crate) async fn serve(
    listener: TcpListener,
    gateway: Gateway,
    tls: TlsAcceptor,
) -> io::Result<()> {
    let permit = Arc::new(Semaphore::new(gateway.max_connections));
    let request_timeout = gateway.request_timeout;
    let connection_timeout = Duration::from_secs(gateway.session_seconds as u64);
    let changed = Arc::new(Notify::new());
    let watch_connections = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy_with(gateway.pool.connect_options().as_ref().clone());
    let wake = changed.clone();
    tokio::spawn(async move {
        if let Ok(mut watcher) = sqlx::postgres::PgListener::connect_with(&watch_connections).await
            && watcher
                .listen_all(["scheduled_authority_changed", "scheduled_feed_changed"])
                .await
                .is_ok()
        {
            while watcher.recv().await.is_ok() {
                wake.notify_waiters();
            }
        }
    });
    let routes = Router::new()
        .route("/api/v1/session", post(recover))
        .route(
            "/api/v1/workspaces/{workspace}/notes",
            post(crate::command_http::create_note),
        )
        .route(
            "/api/v1/workspaces/{workspace}/changes",
            get(crate::command_http::changes),
        )
        .route("/api/v1/workspaces/{workspace}/notes/{id}", get(note))
        .route("/api/v1/workspaces/{workspace}/events", get(events))
        .layer(Extension(changed))
        .layer(DefaultBodyLimit::max(gateway.body_limit))
        .with_state(gateway);
    loop {
        let (stream, _) = listener.accept().await?;
        let Ok(lease) = permit.clone().try_acquire_owned() else {
            continue;
        };
        let tls = tls.clone();
        let routes = routes.clone();
        tokio::spawn(async move {
            let _lease = lease;
            let Ok(Ok(connection)) = timeout(request_timeout, tls.accept(stream)).await else {
                return;
            };
            let Some(cert) = connection
                .get_ref()
                .1
                .peer_certificates()
                .and_then(|chain| chain.first())
            else {
                return;
            };
            let peer = VerifiedPeer {
                fingerprint: Sha256::digest(cert.as_ref()).into(),
                ticket: Arc::new(Mutex::new(None)),
            };
            let service = TowerToHyperService::new(routes.layer(Extension(peer)));
            let _ = timeout(
                connection_timeout,
                hyper::server::conn::http1::Builder::new()
                    .timer(hyper_util::rt::TokioTimer::new())
                    .header_read_timeout(request_timeout)
                    .serve_connection(TokioIo::new(connection), service),
            )
            .await;
        });
    }
}
