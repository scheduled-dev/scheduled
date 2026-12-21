use scheduled_postgres::budget::{self, Priority, Settlement, State, Unit};
use scheduled_postgres::feed::{self, NoteCommand, Outcome, Read};
use scheduled_postgres::payload::PayloadCipher;
use scheduled_postgres::processors::{self, Admission, Decision, Destination};
use scheduled_postgres::tenant::{Actor, Purpose, Tenant};
use sqlx::{PgConnection, PgPool};
use std::num::NonZeroU32;
use std::time::Duration;
use uuid::Uuid;

fn cipher() -> PayloadCipher {
    let path = std::env::var_os("SCHEDULED_NOTE_ENCRYPTION_KEY_FILE").unwrap();
    PayloadCipher::from_hex(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn scope(installation: u128, workspace: u128) -> Tenant {
    Tenant {
        installation: Uuid::from_u128(installation),
        workspace: Uuid::from_u128(workspace),
    }
}

async fn pool() -> PgPool {
    pool_with_limit(1).await
}

async fn pool_with_limit(limit: u32) -> PgPool {
    assert_eq!(
        std::env::var("SCHEDULED_ENVIRONMENT").as_deref(),
        Ok("test")
    );
    assert_eq!(
        std::env::var("SCHEDULED_EXTERNAL_EGRESS_ENABLED").as_deref(),
        Ok("false")
    );
    let path = std::env::var_os("SCHEDULED_DATABASE_URL_FILE").unwrap();
    let database_url = std::fs::read_to_string(path).unwrap();
    scheduled_postgres::connect(
        database_url.trim(),
        NonZeroU32::new(limit).unwrap(),
        Duration::from_secs(3),
    )
    .await
    .expect("fixture database available")
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn parallel_reservations_preserve_live_capacity_and_unknown_billing() {
    let pool = pool_with_limit(6).await;
    let actor = Actor {
        tenant: scope(1, 1),
        principal: Uuid::from_u128(0x11),
        device: Uuid::from_u128(0x11),
        membership_epoch: 2,
        device_epoch: 4,
    };
    let ids = [
        Uuid::from_u128(0xa1),
        Uuid::from_u128(0xa2),
        Uuid::from_u128(0xa3),
    ];
    let background = [(Unit::NanoUsd, 35), (Unit::ModelTokens, 20)];
    let (a, b, c) = tokio::join!(
        budget::reserve(&pool, actor, ids[0], Priority::Background, &background),
        budget::reserve(&pool, actor, ids[1], Priority::Background, &background),
        budget::reserve(&pool, actor, ids[2], Priority::Background, &background),
    );
    let admitted = ids
        .into_iter()
        .zip([a, b, c])
        .filter_map(|(id, result)| (result.unwrap() == State::Reserved).then_some(id))
        .collect::<Vec<_>>();
    assert_eq!(admitted.len(), 2);
    let live_id = Uuid::from_u128(0xa4);
    let live = [(Unit::NanoUsd, 30), (Unit::ModelTokens, 10)];
    assert_eq!(
        budget::reserve(&pool, actor, live_id, Priority::Live, &live)
            .await
            .unwrap(),
        State::Reserved
    );
    assert_eq!(
        budget::reserve(&pool, actor, live_id, Priority::Live, &live)
            .await
            .unwrap(),
        State::Reserved
    );
    assert_eq!(
        budget::reserve(&pool, actor, live_id, Priority::Live, &background)
            .await
            .unwrap(),
        State::Conflict
    );

    assert_eq!(
        budget::settle(
            &pool,
            actor,
            admitted[0],
            Settlement::Confirmed(&[(Unit::NanoUsd, 36), (Unit::ModelTokens, 20)]),
        )
        .await
        .unwrap(),
        State::Unknown
    );
    assert_eq!(
        budget::settle(&pool, actor, admitted[0], Settlement::BillingUnknown)
            .await
            .unwrap(),
        State::Unknown
    );
    assert_eq!(
        budget::settle(&pool, actor, admitted[0], Settlement::Cancel)
            .await
            .unwrap(),
        State::Unknown
    );
    assert_eq!(
        budget::settle(&pool, actor, admitted[1], Settlement::Cancel)
            .await
            .unwrap(),
        State::Cancelled
    );
    assert!(
        scheduled_postgres::notes::read(&pool, actor, Uuid::from_u128(1), &cipher())
            .await
            .unwrap()
            .is_some()
    );
    let mut tx = actor
        .begin(&pool, Purpose::ManualRead)
        .await
        .unwrap()
        .unwrap();
    let amounts: Vec<i64> =
        sqlx::query_scalar("SELECT reserved FROM scheduled_tenants.processing_budget ORDER BY id")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    assert_eq!(amounts, [65, 65, 30, 30]);
    let cancelled: bool = sqlx::query_scalar(
        "SELECT cancel_requested FROM scheduled_tenants.budget_reservation WHERE id=$1",
    )
    .bind(admitted[0])
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(cancelled);
}

async fn visible(connection: &mut PgConnection) -> Vec<String> {
    sqlx::query_scalar("SELECT title FROM scheduled_tenants.work_item ORDER BY title")
        .fetch_all(connection)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn pooled_transactions_do_not_retain_tenant_scope() {
    let pool = pool().await;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&pool)
        .await
        .unwrap();
    {
        let mut tx = scheduled_postgres::tenant::begin(&pool, scope(1, 1), Purpose::ManualRead)
            .await
            .unwrap();
        assert_eq!(visible(&mut tx).await, ["A visible"]);
        assert!(sqlx::query("SELECT 1 / 0").execute(&mut *tx).await.is_err());
    }
    let mut unscoped = pool.acquire().await.unwrap();
    let reused: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *unscoped)
        .await
        .unwrap();
    assert_eq!(pid, reused);
    assert!(visible(&mut unscoped).await.is_empty());
    drop(unscoped);

    let mut tx = scheduled_postgres::tenant::begin(&pool, scope(1, 2), Purpose::ManualRead)
        .await
        .unwrap();
    assert_eq!(visible(&mut tx).await, ["B private", "B visible"]);
    tx.commit().await.unwrap();
    let mut tx = scheduled_postgres::tenant::begin(&pool, scope(2, 1), Purpose::ManualRead)
        .await
        .unwrap();
    assert_eq!(visible(&mut tx).await, ["C visible"]);
    tx.rollback().await.unwrap();
    assert!(visible(&mut pool.acquire().await.unwrap()).await.is_empty());
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn ownership_and_composite_constraints_remain_fenced() {
    let pool = pool().await;
    let privilege = sqlx::query("SET ROLE scheduled_schema_owner")
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        privilege.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );

    let target = scope(1, 1);
    let mut tx = scheduled_postgres::tenant::begin(&pool, target, Purpose::ManualRead)
        .await
        .unwrap();
    let denied =
        sqlx::query("INSERT INTO scheduled_tenants.work_item VALUES ($1, $2, $3, 'fixture', 1)")
            .bind(target.installation)
            .bind(target.workspace)
            .bind(Uuid::from_u128(3))
            .execute(&mut *tx)
            .await
            .unwrap_err();
    assert_eq!(
        denied.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );
    tx.rollback().await.unwrap();

    let mut tx = scheduled_postgres::tenant::begin(&pool, target, Purpose::ManualWrite)
        .await
        .unwrap();
    let foreign_key =
        sqlx::query("INSERT INTO scheduled_tenants.work_note VALUES ($1, $2, $3, $4, 'synthetic')")
            .bind(target.installation)
            .bind(target.workspace)
            .bind(Uuid::from_u128(1))
            .bind(Uuid::from_u128(2))
            .execute(&mut *tx)
            .await
            .unwrap_err();
    assert_eq!(
        foreign_key.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn same_display_name_never_grants_another_principals_records() {
    let pool = pool().await;
    let first = Actor {
        tenant: scope(1, 1),
        principal: Uuid::from_u128(0x11),
        device: Uuid::from_u128(0x11),
        membership_epoch: 2,
        device_epoch: 4,
    };
    let second = Actor {
        principal: Uuid::from_u128(0x22),
        device: Uuid::from_u128(0x22),
        membership_epoch: 3,
        device_epoch: 5,
        ..first
    };
    for (actor, expected) in [
        (first, "First Alex private"),
        (second, "Second Alex private"),
    ] {
        let mut tx = actor
            .begin(&pool, Purpose::ManualRead)
            .await
            .unwrap()
            .unwrap();
        let records: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM scheduled_tenants.personal_record WHERE id=$1")
                .bind(Uuid::from_u128(1))
                .fetch_all(&mut *tx)
                .await
                .unwrap();
        assert_eq!(records, [Uuid::from_u128(1)]);
        tx.commit().await.unwrap();
        let note = scheduled_postgres::notes::read(&pool, actor, records[0], &cipher())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(note.body, expected);
    }
    for forged in [
        Actor {
            device: second.device,
            ..first
        },
        Actor {
            membership_epoch: 1,
            ..first
        },
        Actor {
            device_epoch: 3,
            ..first
        },
    ] {
        assert!(
            forged
                .begin(&pool, Purpose::ManualRead)
                .await
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn shares_disclose_only_the_current_named_excerpt() {
    let pool = pool().await;
    let guest = Actor {
        tenant: scope(1, 1),
        principal: Uuid::from_u128(0x33),
        device: Uuid::from_u128(0x33),
        membership_epoch: 1,
        device_epoch: 1,
    };
    let administrator = Actor {
        principal: Uuid::from_u128(0x44),
        device: Uuid::from_u128(0x44),
        ..guest
    };
    let share = Uuid::from_u128(0x55);
    let source = Uuid::from_u128(1);
    let note = scheduled_postgres::notes::read(&pool, guest, share, &cipher())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(note.id, share);
    assert_eq!(note.body, "Shared excerpt");
    assert!(
        scheduled_postgres::notes::read(&pool, guest, source, &cipher())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        scheduled_postgres::notes::read(&pool, guest, Uuid::from_u128(0x66), &cipher())
            .await
            .unwrap()
            .is_none()
    );
    for id in [share, source] {
        assert!(
            scheduled_postgres::notes::read(&pool, administrator, id, &cipher())
                .await
                .unwrap()
                .is_none()
        );
    }
    let mut tx = administrator
        .begin(&pool, Purpose::ManualRead)
        .await
        .unwrap()
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM scheduled_tenants.personal_record")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn processor_admission_requires_current_audited_consent() {
    let pool = pool().await;
    let actor = Actor {
        tenant: scope(1, 1),
        principal: Uuid::from_u128(0x11),
        device: Uuid::from_u128(0x11),
        membership_epoch: 2,
        device_epoch: 4,
    };
    let route = Uuid::from_u128(0x71);
    let destination = |region| Destination {
        route,
        source: Uuid::from_u128(0x73),
        provider: "synthetic",
        region,
        purpose: "extraction",
        data_class: "mail",
    };
    assert!(
        processors::eligible(&pool, actor, destination("canada-fixture"), true)
            .await
            .unwrap()
            .is_none()
    );
    let allow = || Decision::Allow {
        terms_digest: [0xab; 32],
        expires_unix: 4_070_908_800,
    };
    assert!(
        processors::decide(&pool, actor, Uuid::from_u128(0x72), 0, allow())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        processors::decide(&pool, actor, route, 1, allow())
            .await
            .unwrap(),
        Some(2)
    );
    assert_eq!(
        processors::eligible(&pool, actor, destination("canada-fixture"), true)
            .await
            .unwrap(),
        Some(Admission {
            consent_version: 2,
            source_epoch: 9
        })
    );
    assert!(
        processors::eligible(&pool, actor, destination("unknown-region"), true)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        processors::eligible(&pool, actor, destination("canada-fixture"), false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        processors::decide(&pool, actor, route, 1, allow())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        processors::decide(&pool, actor, route, 2, Decision::Revoke)
            .await
            .unwrap(),
        Some(3)
    );
    assert!(
        processors::eligible(&pool, actor, destination("canada-fixture"), true)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        scheduled_postgres::notes::read(&pool, actor, Uuid::from_u128(1), &cipher())
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn note_command_and_feed_publish_one_committed_result() {
    let pool = pool().await;
    let actor = Actor {
        tenant: scope(1, 1),
        principal: Uuid::from_u128(0x11),
        device: Uuid::from_u128(0x11),
        membership_epoch: 2,
        device_epoch: 4,
    };
    let command = |body| NoteCommand {
        key: "fixture-note-command",
        body,
        subject: None,
    };
    let cipher = cipher();
    let mut interrupted = actor
        .begin(&pool, Purpose::ManualWrite)
        .await
        .unwrap()
        .unwrap();
    let Outcome::Accepted(uncommitted) =
        feed::prepare_note(&mut interrupted, actor, command("manual note"), 60, &cipher)
            .await
            .unwrap()
    else {
        panic!("fixture note was not staged");
    };
    interrupted.rollback().await.unwrap();
    assert!(
        scheduled_postgres::notes::read(&pool, actor, uncommitted.resource, &cipher)
            .await
            .unwrap()
            .is_none()
    );
    let outcome = feed::create_note(&pool, actor, command("manual note"), 60, &cipher)
        .await
        .unwrap();
    let Outcome::Accepted(receipt) = outcome else {
        panic!("note command did not commit");
    };
    assert_eq!(
        feed::create_note(&pool, actor, command("manual note"), 60, &cipher)
            .await
            .unwrap(),
        outcome
    );
    assert_eq!(
        feed::create_note(&pool, actor, command("different body"), 60, &cipher)
            .await
            .unwrap(),
        Outcome::Changed
    );
    let Read::Page(page) = feed::changes(&pool, actor, Some(receipt.cursor), 10, 60)
        .await
        .unwrap()
    else {
        panic!("committed cursor did not bind to its viewer");
    };
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].id, receipt.operation);
    assert_eq!(page.rows[0].resource, receipt.resource);
    assert_eq!(page.floor, 1);
    let Read::Page(next) = feed::changes(&pool, actor, page.next, 10, 60)
        .await
        .unwrap()
    else {
        panic!("next cursor did not resolve");
    };
    assert!(next.rows.is_empty());
    let other = Actor {
        principal: Uuid::from_u128(0x22),
        device: Uuid::from_u128(0x22),
        membership_epoch: 3,
        device_epoch: 5,
        ..actor
    };
    assert!(matches!(
        feed::changes(&pool, other, page.next, 10, 60)
            .await
            .unwrap(),
        Read::StaleCursor
    ));

    let mut tx = actor
        .begin(&pool, Purpose::ManualRead)
        .await
        .unwrap()
        .unwrap();
    let audit_and_outbox: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM scheduled_tenants.domain_audit),
                (SELECT count(*) FROM scheduled_tenants.domain_outbox)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(audit_and_outbox, (1, 1));
    tx.commit().await.unwrap();
    let audit = scheduled_postgres::audit::note_transition(&pool, actor, receipt.operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(audit.operation, receipt.operation);
    assert_eq!(audit.resource, receipt.resource);
    assert_eq!(audit.version, receipt.version);
    assert_eq!(audit.device, actor.device);
    assert_eq!(audit.grant_epoch, actor.membership_epoch);
    assert!(audit.queued);
    for viewer in [
        other,
        Actor {
            device_epoch: 3,
            ..actor
        },
    ] {
        assert!(
            scheduled_postgres::audit::note_transition(&pool, viewer, receipt.operation)
                .await
                .unwrap()
                .is_none()
        );
    }
    let mut tx = actor
        .begin(&pool, Purpose::ManualWrite)
        .await
        .unwrap()
        .unwrap();
    let error = sqlx::query("DELETE FROM scheduled_tenants.domain_audit WHERE event_id=$1")
        .bind(receipt.operation)
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );
    tx.rollback().await.unwrap();
    let mut tx = actor
        .begin(&pool, Purpose::ManualRead)
        .await
        .unwrap()
        .unwrap();
    let encrypted: Vec<u8> =
        sqlx::query_scalar("SELECT ciphertext FROM scheduled_tenants.personal_record WHERE id=$1")
            .bind(receipt.resource)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert!(
        !encrypted
            .windows(b"manual note".len())
            .any(|part| part == b"manual note")
    );
    tx.commit().await.unwrap();
    assert!(
        scheduled_postgres::notes::erase_payload(&pool, actor, receipt.resource)
            .await
            .unwrap()
    );
    assert!(
        scheduled_postgres::notes::read(&pool, actor, receipt.resource, &cipher)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        scheduled_postgres::audit::note_transition(&pool, actor, receipt.operation)
            .await
            .unwrap(),
        Some(audit),
    );
}

#[tokio::test]
#[ignore = "requires the isolated authority fixture"]
async fn erased_note_key_conceals_the_source_and_its_excerpt() {
    use scheduled_postgres::notes::{erase_payload, read};
    let pool = pool().await;
    let cipher = cipher();
    let owner = Actor {
        tenant: scope(1, 1),
        principal: Uuid::from_u128(0x11),
        device: Uuid::from_u128(0x11),
        membership_epoch: 2,
        device_epoch: 4,
    };
    let guest = Actor {
        principal: Uuid::from_u128(0x33),
        device: Uuid::from_u128(0x33),
        membership_epoch: 1,
        device_epoch: 1,
        ..owner
    };
    let source = Uuid::from_u128(0x61);
    let excerpt = Uuid::from_u128(0x62);
    assert_eq!(
        read(&pool, guest, excerpt, &cipher)
            .await
            .unwrap()
            .unwrap()
            .body,
        "Erasable excerpt"
    );
    assert!(!erase_payload(&pool, guest, source).await.unwrap());
    assert!(erase_payload(&pool, owner, source).await.unwrap());
    assert!(!erase_payload(&pool, owner, source).await.unwrap());
    assert!(
        read(&pool, guest, excerpt, &cipher)
            .await
            .unwrap()
            .is_none()
    );
    assert!(read(&pool, owner, source, &cipher).await.unwrap().is_none());
}
