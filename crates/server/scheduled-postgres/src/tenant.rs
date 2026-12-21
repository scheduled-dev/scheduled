use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tenant {
    pub installation: Uuid,
    pub workspace: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Actor {
    pub tenant: Tenant,
    pub principal: Uuid,
    pub device: Uuid,
    pub membership_epoch: i64,
    pub device_epoch: i64,
}

impl Actor {
    pub async fn begin(
        self,
        pool: &PgPool,
        purpose: Purpose,
    ) -> Result<Option<Transaction<'static, Postgres>>, sqlx::Error> {
        if self.membership_epoch <= 0 || self.device_epoch <= 0 {
            return Ok(None);
        }
        let mut tx = begin(pool, self.tenant, purpose).await?;
        authority_lock(&mut tx, &self.membership_lock(), true).await?;
        authority_lock(
            &mut tx,
            &device_lock(self.tenant.installation, self.device),
            true,
        )
        .await?;
        sqlx::query(
            "SELECT set_config('scheduled.principal', $1::uuid::text, true),
                    set_config('scheduled.device', $2::uuid::text, true),
                    set_config('scheduled.membership_epoch', $3::bigint::text, true),
                    set_config('scheduled.device_epoch', $4::bigint::text, true)",
        )
        .bind(self.principal)
        .bind(self.device)
        .bind(self.membership_epoch)
        .bind(self.device_epoch)
        .execute(&mut *tx)
        .await?;
        let role: Option<String> = sqlx::query_scalar(
            "SELECT role FROM scheduled_tenants.membership
             WHERE installation_id = $1 AND workspace_id = $2 AND principal_id = $3
               AND scheduled_tenants.active_actor($1, $2, $3)",
        )
        .bind(self.tenant.installation)
        .bind(self.tenant.workspace)
        .bind(self.principal)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(role) = role else {
            tx.rollback().await?;
            return Ok(None);
        };
        sqlx::query("SELECT set_config('scheduled.role', $1, true)")
            .bind(role)
            .execute(&mut *tx)
            .await?;
        Ok(Some(tx))
    }

    fn membership_lock(self) -> String {
        member_lock(self.tenant, self.principal)
    }
}

pub(crate) fn device_lock(installation: Uuid, device: Uuid) -> String {
    format!("scheduled:device:{installation}:{device}")
}

pub(crate) fn member_lock(tenant: Tenant, principal: Uuid) -> String {
    format!(
        "scheduled:member:{}:{}:{principal}",
        tenant.installation, tenant.workspace
    )
}

pub(crate) async fn authority_lock(
    tx: &mut Transaction<'_, Postgres>,
    scope: &str,
    shared: bool,
) -> Result<(), sqlx::Error> {
    let query = if shared {
        "SELECT pg_advisory_xact_lock_shared(hashtextextended($1, 0))"
    } else {
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))"
    };
    sqlx::query(query).bind(scope).execute(&mut **tx).await?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Purpose {
    ManualRead,
    ManualWrite,
}

impl Purpose {
    fn setting(self) -> &'static str {
        match self {
            Self::ManualRead => "manual_read",
            Self::ManualWrite => "manual_write",
        }
    }
}

pub async fn begin(
    pool: &PgPool,
    tenant: Tenant,
    purpose: Purpose,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "SELECT set_config('scheduled.installation', $1::uuid::text, true),
                set_config('scheduled.workspace', $2::uuid::text, true),
                set_config('scheduled.purpose', $3, true)",
    )
    .bind(tenant.installation)
    .bind(tenant.workspace)
    .bind(purpose.setting())
    .execute(&mut *tx)
    .await?;
    Ok(tx)
}
