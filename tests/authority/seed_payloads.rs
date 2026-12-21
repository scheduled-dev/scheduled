use super::fixture_cipher;
use scheduled_postgres::payload::{EncryptedNote, PayloadCipher, RecordScope};
use scheduled_postgres::tenant::Tenant;
use uuid::Uuid;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn note(cipher: &PayloadCipher, scope: RecordScope, body: &str) -> EncryptedNote {
    let EncryptedNote { key, body } = cipher.encrypt_note(scope, body).unwrap();
    let body_hex = hex(&body);
    let key_hex = hex(&key);
    let Tenant {
        installation,
        workspace,
    } = scope.tenant;
    let owner = scope.owner;
    let note = scope.note;
    println!(
        "SCHEDULED_FIXTURE_SQL INSERT INTO scheduled_tenants.personal_record (installation_id,workspace_id,principal_id,id,ciphertext) VALUES ('{installation}','{workspace}','{owner}','{note}',decode('{body_hex}','hex'));"
    );
    println!(
        "SCHEDULED_FIXTURE_SQL INSERT INTO scheduled_tenants.note_key VALUES ('{installation}','{workspace}','{owner}','{note}',decode('{key_hex}','hex'));"
    );
    EncryptedNote { key, body }
}

#[test]
#[ignore = "requires the isolated fixture key"]
fn render_encrypted_fixtures() {
    assert_eq!(
        std::env::var("SCHEDULED_ENVIRONMENT").as_deref(),
        Ok("test")
    );
    let cipher = fixture_cipher();
    let first = RecordScope {
        tenant: Tenant {
            installation: Uuid::from_u128(1),
            workspace: Uuid::from_u128(1),
        },
        owner: Uuid::from_u128(0x11),
        note: Uuid::from_u128(1),
    };
    println!("SCHEDULED_FIXTURE_SQL BEGIN;");
    let source = note(&cipher, first, "First Alex private");
    note(
        &cipher,
        RecordScope {
            owner: Uuid::from_u128(0x22),
            ..first
        },
        "Second Alex private",
    );
    let disposable = RecordScope {
        note: Uuid::from_u128(0x61),
        ..first
    };
    let disposable_key = note(&cipher, disposable, "Erasable private note").key;
    if std::env::var("SCHEDULED_FIXTURE_FOUR_COMPANY").as_deref() == Ok("true") {
        for (installation, workspace, body) in [
            (1, 2, "Workspace two private"),
            (1, 3, "Workspace three private"),
            (1, 4, "Workspace four private"),
            (2, 1, "Second installation private"),
        ] {
            let scope = RecordScope {
                tenant: Tenant {
                    installation: Uuid::from_u128(installation),
                    workspace: Uuid::from_u128(workspace),
                },
                ..first
            };
            note(&cipher, scope, body);
        }
    }
    for (scope, key, id, body, expires) in [
        (
            first,
            &source.key,
            0x55,
            "Shared excerpt",
            "2099-01-01T00:00:00Z",
        ),
        (
            first,
            &source.key,
            0x66,
            "Expired excerpt",
            "2026-12-20T16:00:00Z",
        ),
        (
            disposable,
            &disposable_key,
            0x62,
            "Erasable excerpt",
            "2099-01-01T00:00:00Z",
        ),
    ] {
        let share = Uuid::from_u128(id);
        let excerpt = hex(&cipher.encrypt_excerpt(scope, key, share, 1, body).unwrap());
        let Tenant {
            installation,
            workspace,
        } = scope.tenant;
        let owner = scope.owner;
        let note = scope.note;
        let grantee = Uuid::from_u128(0x33);
        println!(
            "SCHEDULED_FIXTURE_SQL INSERT INTO scheduled_tenants.note_share (installation_id,workspace_id,id,source_owner,source_note,source_version,source_epoch,grantee,grantee_epoch,purpose,expires_at,ciphertext) VALUES ('{installation}','{workspace}','{share}','{owner}','{note}',1,2,'{grantee}',1,'manual_read','{expires}',decode('{excerpt}','hex'));"
        );
    }
    println!("SCHEDULED_FIXTURE_SQL COMMIT;");
}
