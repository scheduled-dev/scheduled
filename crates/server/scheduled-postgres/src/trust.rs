use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub struct PeerMembership {
    pub device: Uuid,
    pub principal: Uuid,
    pub device_epoch: i64,
    pub expires_epoch: i64,
    pub workspace: Uuid,
    pub membership_epoch: i64,
    pub role: String,
}

pub async fn resolve_peer(
    pool: &PgPool,
    installation: Uuid,
    digest: &[u8; 32],
) -> Result<Vec<PeerMembership>, sqlx::Error> {
    let rows = sqlx::query_as::<_, (Uuid, Uuid, i64, i64, Uuid, i64, String)>(
        "SELECT * FROM scheduled_tenants.resolve_peer($1, $2)",
    )
    .bind(installation)
    .bind(digest.as_slice())
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                device,
                principal,
                device_epoch,
                expires_epoch,
                workspace,
                membership_epoch,
                role,
            )| {
                PeerMembership {
                    device,
                    principal,
                    device_epoch,
                    expires_epoch,
                    workspace,
                    membership_epoch,
                    role,
                }
            },
        )
        .collect())
}

pub(crate) async fn enrollment_tx(
    pool: &PgPool,
    installation: Uuid,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('scheduled.installation', $1::uuid::text, true)")
        .bind(installation)
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

pub async fn issue_pairing_ticket(
    pool: &PgPool,
    installation: Uuid,
    principal: Uuid,
    digest: &[u8; 32],
    ttl_seconds: i32,
) -> Result<bool, sqlx::Error> {
    let mut tx = enrollment_tx(pool, installation).await?;
    let admitted = sqlx::query(
        "INSERT INTO scheduled_tenants.pairing_ticket
         SELECT $1, $2, $3, clock_timestamp() + make_interval(secs => $4)
         WHERE EXISTS (SELECT FROM scheduled_tenants.membership
                       WHERE installation_id = $1 AND principal_id = $3 AND active)",
    )
    .bind(installation)
    .bind(digest.as_slice())
    .bind(principal)
    .bind(f64::from(ttl_seconds))
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    tx.commit().await?;
    Ok(admitted)
}

pub struct Pairing {
    tx: Transaction<'static, Postgres>,
    installation: Uuid,
    principal: Uuid,
}

pub async fn claim_pairing(
    pool: &PgPool,
    installation: Uuid,
    digest: &[u8; 32],
) -> Result<Option<Pairing>, sqlx::Error> {
    let mut tx = enrollment_tx(pool, installation).await?;
    let principal: Option<Uuid> = sqlx::query_scalar(
        "DELETE FROM scheduled_tenants.pairing_ticket AS ticket
         WHERE ticket.installation_id = $1 AND ticket.digest = $2 AND expires_at > clock_timestamp()
           AND EXISTS (SELECT FROM scheduled_tenants.membership AS membership
                       WHERE membership.installation_id = ticket.installation_id
                         AND membership.principal_id = ticket.principal_id AND membership.active)
         RETURNING principal_id",
    )
    .bind(installation)
    .bind(digest.as_slice())
    .fetch_optional(&mut *tx)
    .await?;
    let Some(principal) = principal else {
        tx.rollback().await?;
        return Ok(None);
    };
    Ok(Some(Pairing {
        tx,
        installation,
        principal,
    }))
}

impl Pairing {
    pub async fn register(
        mut self,
        device: Uuid,
        fingerprint: &[u8; 32],
        certificate_expiry: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO scheduled_tenants.device
                (installation_id, id, principal_id, epoch, fingerprint, enrolled_at, expires_at)
             VALUES ($1, $2, $3, 1, $4, clock_timestamp(), to_timestamp($5::bigint::double precision))",
        )
        .bind(self.installation)
        .bind(device)
        .bind(self.principal)
        .bind(fingerprint.as_slice())
        .bind(certificate_expiry)
        .execute(&mut *self.tx)
        .await?;
        self.tx.commit().await
    }
}
