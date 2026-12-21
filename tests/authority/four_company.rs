use super::{exercise_operator, fixture_cipher, fixture_pool};
use http_body_util::{BodyExt, Full};
use hyper::{Request, StatusCode, body::Bytes, client::conn::http1::SendRequest};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use scheduled_postgres::tenant::{Actor, Purpose, Tenant};
use serde_json::{Value, json};
use std::net::SocketAddr;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires the four-company fixture"]
async fn companies_keep_authority_separate() {
    exercise_operator(true).await;
}

async fn send(
    sender: &mut SendRequest<Full<Bytes>>,
    path: &str,
    command: Option<(&str, Value)>,
) -> (StatusCode, Value) {
    let request = match command {
        Some((key, body)) => Request::post(path)
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("idempotency-key", key)
            .body(Full::new(Bytes::from(body.to_string()))),
        None => Request::get(path)
            .header("host", "localhost")
            .body(Full::default()),
    }
    .unwrap();
    let response = sender.send_request(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

pub(super) async fn switch(address: SocketAddr, connector: TlsConnector, device: Uuid) {
    let stream = connector
        .connect(
            ServerName::try_from("localhost").unwrap(),
            TcpStream::connect(address).await.unwrap(),
        )
        .await
        .unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    let driver = tokio::spawn(connection);
    let (status, _) = send(
        &mut sender,
        "/api/v1/session",
        Some((
            "switch-session",
            json!({"protocol":1,"clientBuild":"fixture"}),
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let bodies = [
        "First Alex private",
        "Workspace two private",
        "Workspace three private",
        "Workspace four private",
    ];
    let mut previous = None::<(String, String)>;
    for (position, expected) in bodies.iter().enumerate() {
        let workspace = Uuid::from_u128(position as u128 + 1);
        let note = Uuid::from_u128(1);
        let prefix = format!("/api/v1/workspaces/{workspace}");
        let (status, current) = send(&mut sender, &format!("{prefix}/notes/{note}"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(current["body"], *expected);
        if let Some((cursor, prior_note)) = previous {
            let (status, _) = send(
                &mut sender,
                &format!("{prefix}/changes?cursor={cursor}"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::GONE);
            let (status, _) =
                send(&mut sender, &format!("{prefix}/notes/{prior_note}"), None).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
        let (status, receipt) = send(
            &mut sender,
            &format!("{prefix}/notes"),
            Some(("same-key-four-companies", json!({"body":expected}))),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        previous = Some((
            receipt["cursor"].as_str().unwrap().into(),
            receipt["resource"].as_str().unwrap().into(),
        ));
    }
    driver.abort();
    check_connections(device).await;
}

async fn check_connections(device: Uuid) {
    let source = fixture_pool("SCHEDULED_DATABASE_URL_FILE").await;
    let options = source.connect_options();
    let one_connection = || {
        sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.as_ref().clone())
    };
    let pools = [
        one_connection().await.unwrap(),
        one_connection().await.unwrap(),
    ];
    let base = Actor {
        tenant: Tenant {
            installation: Uuid::from_u128(1),
            workspace: Uuid::from_u128(1),
        },
        principal: Uuid::from_u128(0x11),
        device,
        membership_epoch: 2,
        device_epoch: 1,
    };
    for pool in pools {
        let original: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&pool)
            .await
            .unwrap();
        for (workspace, expected) in [(1, 9), (2, 10)] {
            let actor = Actor {
                tenant: Tenant {
                    workspace: Uuid::from_u128(workspace),
                    ..base.tenant
                },
                ..base
            };
            let mut tx = actor
                .begin(&pool, Purpose::ManualRead)
                .await
                .unwrap()
                .unwrap();
            let rows: Vec<i64> = sqlx::query_scalar(
                "SELECT scope_epoch FROM scheduled_tenants.processor_source_scope WHERE source_id=$1",
            ).bind(Uuid::from_u128(0x73)).fetch_all(&mut *tx).await.unwrap();
            assert_eq!(rows, [expected]);
            assert!(sqlx::query("SELECT 1/0").execute(&mut *tx).await.is_err());
            tx.rollback().await.unwrap();
            let (pid, count): (i32, i64) = sqlx::query_as(
                "SELECT pg_backend_pid(), (SELECT count(*) FROM scheduled_tenants.personal_record)",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            assert_eq!((pid, count), (original, 0));
        }
        let foreign = Actor {
            tenant: Tenant {
                installation: Uuid::from_u128(2),
                ..base.tenant
            },
            ..base
        };
        assert!(
            foreign
                .begin(&pool, Purpose::ManualRead)
                .await
                .unwrap()
                .is_none()
        );
        let foreign = Actor {
            device: Uuid::from_u128(0x11),
            device_epoch: 4,
            ..foreign
        };
        let note =
            scheduled_postgres::notes::read(&pool, foreign, Uuid::from_u128(1), &fixture_cipher())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(note.body, "Second installation private");
    }
}
