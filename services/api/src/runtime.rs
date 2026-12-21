use crate::{enrollment, gateway};
use rcgen::{Issuer, KeyPair};
use std::io::Read;
use std::num::NonZeroU32;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::{env, fs, io, path::PathBuf, process::ExitCode, time::Duration};
use tokio::net::TcpListener;
use tokio::time::timeout;
use uuid::Uuid;

type Error = Box<dyn std::error::Error>;

fn setting<T: std::str::FromStr>(name: &'static str) -> Result<T, Error> {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, name).into())
}

fn bounded(name: &'static str, max: u32) -> Result<u32, Error> {
    let value: u32 = setting(name)?;
    if (1..=max).contains(&value) {
        Ok(value)
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, name).into())
    }
}

fn protected(name: &'static str) -> Result<String, Error> {
    let path: PathBuf = setting(name)?;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, name).into());
    }
    let file = fs::File::open(path)?;
    let actual = file.metadata()?;
    if !actual.is_file()
        || actual.dev() != metadata.dev()
        || actual.ino() != metadata.ino()
        || actual.permissions().mode() & 0o077 != 0
    {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, name).into());
    }
    let mut bytes = String::new();
    file.take(262_145).read_to_string(&mut bytes)?;
    if bytes.len() > 262_144 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, name).into());
    }
    Ok(bytes)
}

async fn database(name: &'static str) -> Result<sqlx::PgPool, Error> {
    let url = protected(name)?;
    let max_connections = NonZeroU32::new(bounded("SCHEDULED_DB_MAX_CONNECTIONS", 128)?).unwrap();
    let wait = Duration::from_millis(u64::from(bounded("SCHEDULED_DB_STATEMENT_MS", 60_000)?));
    Ok(scheduled_postgres::connect(url.trim(), max_connections, wait).await?)
}

pub(crate) async fn serve_gateway() -> Result<(), Error> {
    let address = setting::<std::net::SocketAddr>("SCHEDULED_API_BIND")?;
    let tls = gateway::mutual_tls(
        protected("SCHEDULED_CLIENT_CA_FILE")?.as_bytes(),
        protected("SCHEDULED_TLS_CERT_FILE")?.as_bytes(),
        protected("SCHEDULED_TLS_KEY_FILE")?.as_bytes(),
    )?;
    let state = gateway::Gateway {
        note_cipher: std::sync::Arc::new(scheduled_postgres::payload::PayloadCipher::from_hex(
            &protected("SCHEDULED_NOTE_ENCRYPTION_KEY_FILE")?,
        )?),
        installation: setting("SCHEDULED_INSTALLATION_ID")?,
        session_seconds: i64::from(bounded("SCHEDULED_SESSION_TTL_S", 900)?),
        request_timeout: Duration::from_millis(u64::from(bounded(
            "SCHEDULED_IDLE_TIMEOUT_MS",
            300_000,
        )?)),
        revocation_poll: Duration::from_millis(u64::from(bounded(
            "SCHEDULED_REVOCATION_POLL_MS",
            2000,
        )?)),
        feed_cursor_ttl: bounded("SCHEDULED_FEED_CURSOR_TTL_S", 2_592_000)? as i32,
        max_connections: bounded("SCHEDULED_API_CONNECTION_LIMIT", 4096)? as usize,
        body_limit: bounded("SCHEDULED_API_MAX_BYTES", 4_194_304)? as usize,
        pool: database("SCHEDULED_DATABASE_URL_FILE").await?,
    };
    gateway::serve(TcpListener::bind(address).await?, state, tls).await?;
    Ok(())
}

pub(crate) async fn serve_enrollment() -> Result<(), Error> {
    let ca = protected("SCHEDULED_CLIENT_CA_FILE")?;
    let ca_key = KeyPair::from_pem(&protected("SCHEDULED_ENROLLMENT_CA_KEY_FILE")?)?;
    let enrollment = enrollment::Enrollment {
        installation: setting("SCHEDULED_INSTALLATION_ID")?,
        operator_uid: setting("SCHEDULED_ENROLLMENT_OPERATOR_UID")?,
        ticket_seconds: bounded("SCHEDULED_ENROLLMENT_TTL_S", 600)? as i32,
        timeout: Duration::from_millis(u64::from(bounded(
            "SCHEDULED_ENROLLMENT_TIMEOUT_MS",
            60_000,
        )?)),
        issuer: Issuer::from_ca_cert_pem(&ca, ca_key)?,
        pool: database("SCHEDULED_ENROLLMENT_DATABASE_URL_FILE").await?,
    };
    let path = setting::<PathBuf>("SCHEDULED_ENROLLMENT_SOCKET")?;
    enrollment::serve(
        enrollment::bind(&path, enrollment.operator_uid)?,
        enrollment,
    )
    .await?;
    Ok(())
}

pub(crate) async fn operator(args: &[String]) -> Result<ExitCode, Error> {
    let command = match args {
        [operation, principal] if operation == "invite" => enrollment::Request::Invite {
            principal: Uuid::parse_str(principal)?,
        },
        [operation, ticket, csr] if operation == "pair" => {
            let mut value = String::new();
            fs::File::open(csr)?
                .take(16_385)
                .read_to_string(&mut value)?;
            if value.len() > 16_384 {
                return Ok(ExitCode::from(2));
            }
            enrollment::Request::Pair {
                ticket: Uuid::parse_str(ticket)?,
                csr: value,
            }
        }
        [operation, device, epoch] if operation == "revoke-device" => {
            enrollment::Request::RevokeDevice {
                device: Uuid::parse_str(device)?,
                expected_epoch: epoch.parse()?,
            }
        }
        [operation, workspace, principal, epoch] if operation == "revoke-membership" => {
            enrollment::Request::RevokeMembership {
                workspace: Uuid::parse_str(workspace)?,
                principal: Uuid::parse_str(principal)?,
                expected_epoch: epoch.parse()?,
            }
        }
        _ => return Ok(ExitCode::from(2)),
    };
    let path = setting::<PathBuf>("SCHEDULED_ENROLLMENT_SOCKET")?;
    let budget = Duration::from_millis(u64::from(bounded(
        "SCHEDULED_ENROLLMENT_TIMEOUT_MS",
        60_000,
    )?));
    let reply = timeout(budget, enrollment::submit(&path, command)).await??;
    match reply {
        enrollment::Reply::Denied => Ok(ExitCode::from(3)),
        _ => {
            println!("{}", serde_json::to_string(&reply)?);
            Ok(ExitCode::SUCCESS)
        }
    }
}
