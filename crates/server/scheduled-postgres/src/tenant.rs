use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tenant {
    pub installation: Uuid,
    pub workspace: Uuid,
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
