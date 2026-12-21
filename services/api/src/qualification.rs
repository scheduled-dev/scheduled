use crate::{enrollment, gateway};
use http_body_util::{BodyExt, Full};
use hyper::{Request, StatusCode, body::Bytes};
use hyper_util::rt::TokioIo;
use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair};
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use scheduled_postgres::tenant::{Actor, Tenant};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use uuid::Uuid;

const DEADLINE: Duration = Duration::from_secs(5);
#[path = "../../../tests/authority/four_company.rs"]
mod four_company;
#[path = "../../../tests/authority/seed_payloads.rs"]
mod seed_payloads;

fn fixture_cipher() -> scheduled_postgres::payload::PayloadCipher {
    let path = std::env::var_os("SCHEDULED_NOTE_ENCRYPTION_KEY_FILE").expect("fixture key path");
    let file = std::fs::read_to_string(path).expect("fixture key file");
    scheduled_postgres::payload::PayloadCipher::from_hex(&file).expect("fixture key")
}

#[tokio::test]
async fn problem_responses_keep_backend_diagnostics_private() {
    use scheduled_contracts::failure::Failure;
    let response = gateway::storage_problem(sqlx::Error::Protocol(
        "fixture-provider-stack\nfixture-raw-payload".into(),
    ));
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response.headers()["content-type"],
        "application/problem+json"
    );
    let raw = response.into_body().collect().await.unwrap().to_bytes();
    let text = std::str::from_utf8(&raw).unwrap();
    assert!(!text.contains("fixture-provider-stack"));
    assert!(!text.contains("fixture-raw-payload"));
    let outcome: scheduled_contracts::gateway::Problem = serde_json::from_slice(&raw).unwrap();
    assert_eq!(
        outcome.remedy,
        scheduled_contracts::gateway::ProblemRemedy::Wait
    );
    let notice = gateway::problem(Failure::StaleResource);
    assert_eq!(notice.status(), StatusCode::PRECONDITION_FAILED);
    let body = notice.into_body().collect().await.unwrap().to_bytes();
    let stale: scheduled_contracts::gateway::Problem = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        stale.remedy,
        scheduled_contracts::gateway::ProblemRemedy::Refresh
    );
}

async fn fixture_pool(key: &str) -> sqlx::PgPool {
    let path = std::env::var_os(key).expect("fixture configuration");
    let database = std::fs::read_to_string(path).expect("fixture database profile");
    scheduled_postgres::connect(database.trim(), NonZeroU32::new(2).unwrap(), DEADLINE)
        .await
        .expect("fixture PostgreSQL connection")
}

fn issuer() -> (String, Issuer<'static, KeyPair>) {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let certificate = params.self_signed(&key).unwrap().pem();
    let issuer = Issuer::from_ca_cert_pem(&certificate, key).unwrap();
    (certificate, issuer)
}

fn client(root: &str, pair: Option<(&str, &KeyPair)>) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    for certificate in gateway::certificates(root.as_bytes()).unwrap() {
        roots.add(certificate).unwrap();
    }
    let builder = ClientConfig::builder_with_provider(gateway::crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots);
    let configuration = match pair {
        Some((cert, key)) => builder
            .with_client_auth_cert(
                gateway::certificates(cert.as_bytes()).unwrap(),
                gateway::key(key.serialize_pem().as_bytes()).unwrap(),
            )
            .unwrap(),
        None => builder.with_no_client_auth(),
    };
    TlsConnector::from(std::sync::Arc::new(configuration))
}

async fn request(
    connector: TlsConnector,
    address: SocketAddr,
    headers: &str,
) -> std::io::Result<String> {
    let server_name = ServerName::try_from("localhost").unwrap();
    let mut stream = connector
        .connect(server_name, TcpStream::connect(address).await?)
        .await?;
    let body = r#"{"protocol":1,"clientBuild":"fixture"}"#;
    let request = format!(
        "POST /api/v1/session HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nIdempotency-Key: local-fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n{}",
        body.len(),
        headers,
        body,
    );
    stream.write_all(request.as_bytes()).await?;
    let mut output = String::new();
    stream.read_to_string(&mut output).await?;
    Ok(output)
}

#[tokio::test]
#[ignore = "requires the isolated enrollment fixture"]
async fn operator_pairs_once_and_certified_device_recovers_a_scoped_session() {
    exercise_operator(false).await;
}

async fn exercise_operator(four_companies: bool) {
    assert_eq!(
        std::env::var("SCHEDULED_ENVIRONMENT").as_deref(),
        Ok("test")
    );
    assert_eq!(
        std::env::var("SCHEDULED_EXTERNAL_EGRESS_ENABLED").as_deref(),
        Ok("false")
    );
    let installation = Uuid::from_u128(1);
    let principal = Uuid::from_u128(0x11);
    let app_pool = fixture_pool("SCHEDULED_DATABASE_URL_FILE").await;
    let enrollment_pool = fixture_pool("SCHEDULED_ENROLLMENT_DATABASE_URL_FILE").await;
    let (client_ca, client_issuer) = issuer();
    let (server_ca, server_issuer) = issuer();
    let server_key = KeyPair::generate().unwrap();
    let mut server = CertificateParams::new(vec!["localhost".into()]).unwrap();
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_certificate = server.signed_by(&server_key, &server_issuer).unwrap().pem();

    let socket_dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(socket_dir.path(), PermissionsExt::from_mode(0o700)).unwrap();
    let operator_uid = socket_dir.path().metadata().unwrap().uid();
    let path = socket_dir.path().join("pair.sock");
    let admin = enrollment::bind(&path, operator_uid).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let tls = gateway::mutual_tls(
        client_ca.as_bytes(),
        server_certificate.as_bytes(),
        server_key.serialize_pem().as_bytes(),
    )
    .unwrap();
    let web = tokio::spawn(gateway::serve(
        listener,
        gateway::Gateway {
            pool: app_pool.clone(),
            note_cipher: std::sync::Arc::new(fixture_cipher()),
            installation,
            session_seconds: 900,
            request_timeout: DEADLINE,
            revocation_poll: Duration::from_millis(100),
            feed_cursor_ttl: 600,
            max_connections: 8,
            body_limit: 2048,
        },
        tls,
    ));
    let operator = tokio::spawn(enrollment::serve(
        admin,
        enrollment::Enrollment {
            pool: enrollment_pool,
            installation,
            operator_uid,
            ticket_seconds: 60,
            timeout: DEADLINE,
            issuer: client_issuer,
        },
    ));

    let denied_transport = timeout(DEADLINE, request(client(&server_ca, None), address, ""))
        .await
        .unwrap();
    assert!(denied_transport.is_err() || denied_transport.as_ref().is_ok_and(String::is_empty));
    let invite = enrollment::submit(&path, enrollment::Request::Invite { principal })
        .await
        .unwrap();
    let enrollment::Reply::Invited { ticket } = invite else {
        panic!("no pairing ticket");
    };
    let client_key = KeyPair::generate().unwrap();
    let csr = CertificateParams::default()
        .serialize_request(&client_key)
        .unwrap()
        .pem()
        .unwrap();
    let invalid = enrollment::submit(
        &path,
        enrollment::Request::Pair {
            ticket,
            csr: "not a CSR".into(),
        },
    )
    .await
    .unwrap();
    assert!(matches!(invalid, enrollment::Reply::Denied));
    let response = enrollment::submit(
        &path,
        enrollment::Request::Pair {
            ticket,
            csr: csr.clone(),
        },
    )
    .await
    .unwrap();
    let enrollment::Reply::Paired {
        certificate,
        device,
    } = response
    else {
        panic!("operator could not pair device");
    };
    let replay = enrollment::submit(&path, enrollment::Request::Pair { ticket, csr })
        .await
        .unwrap();
    assert!(matches!(replay, enrollment::Reply::Denied));

    let connector = client(&server_ca, Some((&certificate, &client_key)));
    let response = timeout(DEADLINE, request(connector.clone(), address, ""))
        .await
        .unwrap()
        .unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    let message = response.split_once("\r\n\r\n").unwrap().1;
    let body: serde_json::Value = serde_json::from_str(message).unwrap();
    assert_eq!(body["device"], device.to_string());
    assert_eq!(body["principal"], principal.to_string());
    assert_eq!(
        body["workspaces"].as_array().unwrap().len(),
        if four_companies { 4 } else { 1 }
    );
    if four_companies {
        four_company::switch(address, connector.clone(), device).await;
    }

    let unsigned = timeout(
        DEADLINE,
        request(
            connector.clone(),
            address,
            "X-Scheduled-Principal: signed-claim\r\n",
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(unsigned.starts_with("HTTP/1.1 401"));
    assert!(!unsigned.contains("signed-claim"));
    guest_note(address, &server_ca, &path).await;
    revocation(
        address,
        connector,
        &path,
        app_pool,
        Actor {
            tenant: Tenant {
                installation,
                workspace: Uuid::from_u128(1),
            },
            principal,
            device,
            membership_epoch: 2,
            device_epoch: 1,
        },
    )
    .await;
    web.abort();
    operator.abort();
}

async fn revocation(
    address: SocketAddr,
    connector: TlsConnector,
    path: &std::path::Path,
    pool: sqlx::PgPool,
    actor: Actor,
) {
    let obligation = Uuid::from_u128(0x83);
    assert!(
        scheduled_postgres::revocation::start(&pool, actor, obligation)
            .await
            .unwrap()
    );
    let rejected = enrollment::submit(
        path,
        enrollment::Request::RevokeMembership {
            workspace: actor.tenant.workspace,
            principal: actor.principal,
            expected_epoch: 2,
        },
    )
    .await
    .unwrap();
    assert!(matches!(rejected, enrollment::Reply::Denied));

    let stream = connector
        .clone()
        .connect(
            ServerName::try_from("localhost").unwrap(),
            TcpStream::connect(address).await.unwrap(),
        )
        .await
        .unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    let driver = tokio::spawn(async move {
        let _ = connection.await;
    });
    let session = Request::post("/api/v1/session")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("idempotency-key", "revoke-fixture")
        .body(Full::new(Bytes::from_static(
            br#"{"protocol":1,"clientBuild":"fixture"}"#,
        )))
        .unwrap();
    let recovered = sender.send_request(session).await.unwrap();
    assert_eq!(recovered.status(), StatusCode::OK);
    recovered.into_body().collect().await.unwrap();

    let note_path = format!("/api/v1/workspaces/{}/notes", actor.tenant.workspace);
    let create = || {
        Request::post(&note_path)
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("idempotency-key", "fixture-http-command")
            .body(Full::new(Bytes::from_static(
                br#"{"body":"fixture private note"}"#,
            )))
            .unwrap()
    };
    let first = sender.send_request(create()).await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let accepted = first.into_body().collect().await.unwrap().to_bytes();
    let replay = sender.send_request(create()).await.unwrap();
    assert_eq!(replay.status(), StatusCode::OK);
    assert_eq!(
        replay.into_body().collect().await.unwrap().to_bytes(),
        accepted
    );
    let accepted: serde_json::Value = serde_json::from_slice(&accepted).unwrap();
    let rejected = Request::post(&note_path)
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("idempotency-key", "fixture-rejected-secret-canary")
        .body(Full::new(Bytes::from_static(
            br#"{"body":"fixture-rejected-message-canary","unexpected":true}"#,
        )))
        .unwrap();
    let rejected = sender.send_request(rejected).await.unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
    let body = rejected.into_body().collect().await.unwrap().to_bytes();
    let problem: scheduled_contracts::gateway::Problem = serde_json::from_slice(&body).unwrap();
    assert!(Uuid::parse_str(&problem.trace_id).is_ok());
    assert!(!std::str::from_utf8(&body).unwrap().contains("canary"));
    let query = Request::get(format!(
        "/api/v1/workspaces/{}/changes?cursor={}",
        actor.tenant.workspace,
        accepted["cursor"].as_str().unwrap()
    ))
    .header("host", "localhost")
    .body(Full::<Bytes>::default())
    .unwrap();
    let response = sender.send_request(query).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == accepted["operation"])
    );

    let events = Request::get(format!(
        "/api/v1/workspaces/{}/events",
        actor.tenant.workspace
    ))
    .header("host", "localhost")
    .header("accept", "text/event-stream")
    .header("last-event-id", body["next"].as_str().unwrap())
    .body(Full::<Bytes>::default())
    .unwrap();
    let response = sender.send_request(events).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut events = response.into_body();
    let first = timeout(DEADLINE, events.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let frame = first.into_data().unwrap();
    assert!(frame.starts_with(b":ready") || frame.starts_with(b": ready"));

    let revoked = enrollment::submit(
        path,
        enrollment::Request::RevokeDevice {
            device: actor.device,
            expected_epoch: 1,
        },
    )
    .await
    .unwrap();
    let enrollment::Reply::Revoked { stranded } = revoked else {
        panic!("operator did not revoke fixture device");
    };
    assert_eq!(stranded, [obligation]);
    assert!(timeout(DEADLINE, events.frame()).await.unwrap().is_none());
    assert!(
        !scheduled_postgres::revocation::finish(&pool, actor, obligation, Uuid::from_u128(0x84))
            .await
            .unwrap()
    );
    let response = request(connector, address, "").await.unwrap();
    assert!(response.starts_with("HTTP/1.1 401"));
    driver.abort();
}

async fn guest_note(address: SocketAddr, server_ca: &str, path: &std::path::Path) {
    let principal = Uuid::from_u128(0x33);
    let invite = enrollment::submit(path, enrollment::Request::Invite { principal })
        .await
        .unwrap();
    let enrollment::Reply::Invited { ticket } = invite else {
        panic!("no guest ticket");
    };
    let key = KeyPair::generate().unwrap();
    let csr = CertificateParams::default()
        .serialize_request(&key)
        .unwrap()
        .pem()
        .unwrap();
    let paired = enrollment::submit(path, enrollment::Request::Pair { ticket, csr })
        .await
        .unwrap();
    let enrollment::Reply::Paired { certificate, .. } = paired else {
        panic!("guest enrollment failed");
    };
    let stream = client(server_ca, Some((&certificate, &key)))
        .connect(
            ServerName::try_from("localhost").unwrap(),
            TcpStream::connect(address).await.unwrap(),
        )
        .await
        .unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    let driver = tokio::spawn(async move {
        let _ = connection.await;
    });
    let session = Request::post("/api/v1/session")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("idempotency-key", "guest-fixture")
        .body(Full::new(Bytes::from_static(
            br#"{"protocol":1,"clientBuild":"guest"}"#,
        )))
        .unwrap();
    let recovered = sender.send_request(session).await.unwrap();
    assert_eq!(recovered.status(), StatusCode::OK);
    recovered.into_body().collect().await.unwrap();
    let workspace = Uuid::from_u128(1);
    for (identifier, expected) in [
        (0x55, StatusCode::OK),
        (1, StatusCode::NOT_FOUND),
        (0x66, StatusCode::NOT_FOUND),
    ] {
        let note = Uuid::from_u128(identifier);
        let request = Request::get(format!("/api/v1/workspaces/{workspace}/notes/{note}"))
            .header("host", "localhost")
            .body(Full::<Bytes>::default())
            .unwrap();
        let response = sender.send_request(request).await.unwrap();
        assert_eq!(response.status(), expected);
        let output = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&output).unwrap();
        if expected == StatusCode::OK {
            assert_eq!(body["body"], "Shared excerpt");
        } else {
            assert_eq!(body["code"], "concealed");
        }
    }
    driver.abort();
}
