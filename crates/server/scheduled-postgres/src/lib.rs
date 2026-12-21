//! PostgreSQL storage for the Scheduled server.

pub mod audit;
pub mod budget;
pub mod feed;
pub mod notes;
pub mod payload;
pub mod processors;
pub mod revocation;
pub mod tenant;
pub mod trust;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use std::num::NonZeroU32;
use std::time::Duration;

pub async fn connect(
    url: &str,
    max_connections: NonZeroU32,
    timeout: Duration,
) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections.get())
        .acquire_timeout(timeout)
        .connect(url)
        .await
}

pub async fn check_bootstrap(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM scheduled_runtime.bootstrap WHERE revision = 1)",
    )
    .fetch_one(pool)
    .await
}
