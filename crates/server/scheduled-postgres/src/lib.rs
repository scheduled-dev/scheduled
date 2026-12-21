//! PostgreSQL storage for the Scheduled server.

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
