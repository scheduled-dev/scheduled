use rcgen::{
    CertificateParams, CertificateSigningRequestParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
use scheduled_postgres::revocation::Target;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;
use time::OffsetDateTime;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::timeout;
use uuid::Uuid;

const MAX_REQUEST: u64 = 32 * 1024;

pub(crate) struct Enrollment {
    pub pool: PgPool,
    pub installation: Uuid,
    pub operator_uid: u32,
    pub ticket_seconds: i32,
    pub timeout: Duration,
    pub issuer: Issuer<'static, KeyPair>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Invite {
        principal: Uuid,
    },
    Pair {
        ticket: Uuid,
        csr: String,
    },
    RevokeDevice {
        device: Uuid,
        expected_epoch: i64,
    },
    RevokeMembership {
        workspace: Uuid,
        principal: Uuid,
        expected_epoch: i64,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum Reply {
    Invited { ticket: Uuid },
    Paired { device: Uuid, certificate: String },
    Revoked { stranded: Vec<Uuid> },
    Denied,
}

impl Enrollment {
    async fn admit(&self, request: Request) -> Result<Reply, Box<dyn std::error::Error>> {
        match request {
            Request::Invite { principal } => {
                let ticket = Uuid::new_v4();
                let digest = Sha256::digest(ticket.as_bytes()).into();
                let admitted = scheduled_postgres::trust::issue_pairing_ticket(
                    &self.pool,
                    self.installation,
                    principal,
                    &digest,
                    self.ticket_seconds,
                )
                .await?;
                Ok(if admitted {
                    Reply::Invited { ticket }
                } else {
                    Reply::Denied
                })
            }
            Request::Pair { ticket, csr } => {
                let digest = Sha256::digest(ticket.as_bytes()).into();
                let Some(pairing) = scheduled_postgres::trust::claim_pairing(
                    &self.pool,
                    self.installation,
                    &digest,
                )
                .await?
                else {
                    return Ok(Reply::Denied);
                };
                let request = CertificateSigningRequestParams::from_pem(&csr)?;
                let device = Uuid::new_v4();
                let mut distinguished_name = DistinguishedName::new();
                distinguished_name.push(DnType::CommonName, device.to_string());
                let not_before = OffsetDateTime::now_utc();
                let not_after = not_before + time::Duration::days(30);
                let mut parameters = CertificateParams::default();
                parameters.distinguished_name = distinguished_name;
                parameters.not_before = not_before;
                parameters.not_after = not_after;
                parameters.is_ca = IsCa::ExplicitNoCa;
                parameters.key_usages = vec![KeyUsagePurpose::DigitalSignature];
                parameters.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
                let certificate = parameters.signed_by(&request.public_key, &self.issuer)?;
                let fingerprint = Sha256::digest(certificate.der().as_ref()).into();
                pairing
                    .register(device, &fingerprint, not_after.unix_timestamp())
                    .await?;
                Ok(Reply::Paired {
                    device,
                    certificate: certificate.pem(),
                })
            }
            Request::RevokeDevice {
                device,
                expected_epoch,
            } => self.revoke(Target::Device(device), expected_epoch).await,
            Request::RevokeMembership {
                workspace,
                principal,
                expected_epoch,
            } => {
                self.revoke(
                    Target::Membership {
                        workspace,
                        principal,
                    },
                    expected_epoch,
                )
                .await
            }
        }
    }

    async fn revoke(
        &self,
        target: Target,
        epoch: i64,
    ) -> Result<Reply, Box<dyn std::error::Error>> {
        let stranded =
            scheduled_postgres::revocation::revoke(&self.pool, self.installation, target, epoch)
                .await?;
        Ok(stranded.map_or(Reply::Denied, |stranded| Reply::Revoked { stranded }))
    }

    async fn handle(&self, mut incoming: UnixStream) -> io::Result<()> {
        if incoming.peer_cred()?.uid() != self.operator_uid {
            return Ok(());
        }
        let mut bytes = Vec::new();
        let count = BufReader::new(&mut incoming)
            .take(MAX_REQUEST + 1)
            .read_until(b'\n', &mut bytes)
            .await?;
        let response = match serde_json::from_slice(&bytes) {
            Ok(request) if count as u64 <= MAX_REQUEST && bytes.ends_with(b"\n") => {
                self.admit(request).await.unwrap_or(Reply::Denied)
            }
            _ => Reply::Denied,
        };
        let mut encoded = serde_json::to_vec(&response)?;
        encoded.push(b'\n');
        incoming.write_all(&encoded).await
    }
}

pub(crate) fn bind(socket: &Path, operator_uid: u32) -> io::Result<UnixListener> {
    let parent = socket
        .parent()
        .filter(|path| socket.is_absolute() && !path.as_os_str().is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid enrollment socket path",
            )
        })?;
    let metadata = parent.symlink_metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != operator_uid
        || metadata.permissions().mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "enrollment directory is not private",
        ));
    }
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, PermissionsExt::from_mode(0o600))?;
    Ok(listener)
}

pub(crate) async fn serve(listener: UnixListener, enrollment: Enrollment) -> io::Result<()> {
    loop {
        let (incoming, _) = listener.accept().await?;
        let _ = timeout(enrollment.timeout, enrollment.handle(incoming)).await;
    }
}

pub(crate) async fn submit(socket: &Path, request: Request) -> io::Result<Reply> {
    let mut connection = UnixStream::connect(socket).await?;
    let mut encoded = serde_json::to_vec(&request)?;
    encoded.push(b'\n');
    connection.write_all(&encoded).await?;
    let mut bytes = Vec::new();
    BufReader::new(connection)
        .take(MAX_REQUEST + 1)
        .read_until(b'\n', &mut bytes)
        .await?;
    serde_json::from_slice(&bytes).map_err(Into::into)
}
