use crate::tenant::Tenant;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use std::io;
use uuid::Uuid;
use zeroize::Zeroizing;

pub struct PayloadCipher(LessSafeKey);

#[derive(Clone, Copy)]
pub struct RecordScope {
    pub tenant: Tenant,
    pub owner: Uuid,
    pub note: Uuid,
}

#[derive(Clone, Copy)]
pub enum PayloadKind {
    Note(i64),
    Excerpt { share: Uuid, version: i64 },
}

impl RecordScope {
    fn associated_data(self, kind: Option<PayloadKind>) -> Vec<u8> {
        let mut data = b"scheduled-note-v1".to_vec();
        data.extend_from_slice(self.tenant.installation.as_bytes());
        data.extend_from_slice(self.tenant.workspace.as_bytes());
        data.extend_from_slice(self.owner.as_bytes());
        data.extend_from_slice(self.note.as_bytes());
        match kind {
            None => data.push(0),
            Some(PayloadKind::Note(version)) => {
                data.push(1);
                data.extend_from_slice(&version.to_be_bytes());
            }
            Some(PayloadKind::Excerpt { share, version }) => {
                data.push(2);
                data.extend_from_slice(share.as_bytes());
                data.extend_from_slice(&version.to_be_bytes());
            }
        }
        data
    }
}

pub struct EncryptedNote {
    pub key: Vec<u8>,
    pub body: Vec<u8>,
}

impl PayloadCipher {
    pub fn from_hex(text: &str) -> io::Result<Self> {
        let mut bytes = Zeroizing::new([0; 32]);
        hex::decode_to_slice(text.trim(), bytes.as_mut()).map_err(|_| invalid_payload())?;
        Ok(Self(new_key(bytes.as_ref())?))
    }

    pub fn encrypt_note(&self, scope: RecordScope, body: &str) -> io::Result<EncryptedNote> {
        let mut bytes = Zeroizing::new([0; 32]);
        SystemRandom::new()
            .fill(bytes.as_mut())
            .map_err(|_| invalid_payload())?;
        Ok(EncryptedNote {
            key: seal(&self.0, &scope.associated_data(None), bytes.as_ref())?,
            body: seal(
                &new_key(bytes.as_ref())?,
                &scope.associated_data(Some(PayloadKind::Note(1))),
                body.as_bytes(),
            )?,
        })
    }

    pub fn encrypt_excerpt(
        &self,
        scope: RecordScope,
        wrapped: &[u8],
        share: Uuid,
        version: i64,
        excerpt: &str,
    ) -> io::Result<Vec<u8>> {
        let key = self.unwrap(scope, wrapped)?;
        seal(
            &key,
            &scope.associated_data(Some(PayloadKind::Excerpt { share, version })),
            excerpt.as_bytes(),
        )
    }

    pub fn decrypt(
        &self,
        scope: RecordScope,
        kind: PayloadKind,
        wrapped: &[u8],
        content: &[u8],
    ) -> io::Result<String> {
        let key = self.unwrap(scope, wrapped)?;
        let bytes = open(&key, &scope.associated_data(Some(kind)), content)?;
        String::from_utf8(bytes).map_err(|_| invalid_payload())
    }

    fn unwrap(&self, scope: RecordScope, wrapped: &[u8]) -> io::Result<LessSafeKey> {
        let bytes = Zeroizing::new(open(&self.0, &scope.associated_data(None), wrapped)?);
        new_key(bytes.as_ref())
    }
}

fn new_key(bytes: &[u8]) -> io::Result<LessSafeKey> {
    UnboundKey::new(&AES_256_GCM, bytes)
        .map(LessSafeKey::new)
        .map_err(|_| invalid_payload())
}

fn seal(key: &LessSafeKey, context: &[u8], plaintext: &[u8]) -> io::Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| invalid_payload())?;
    let mut sealed = plaintext.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(context),
        &mut sealed,
    )
    .map_err(|_| invalid_payload())?;
    let mut packet = nonce.to_vec();
    packet.append(&mut sealed);
    Ok(packet)
}

fn open(key: &LessSafeKey, context: &[u8], packet: &[u8]) -> io::Result<Vec<u8>> {
    let (nonce, sealed) = packet
        .split_at_checked(NONCE_LEN)
        .ok_or_else(invalid_payload)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| invalid_payload())?;
    let mut data = sealed.to_vec();
    let size = key
        .open_in_place(nonce, Aad::from(context), &mut data)
        .map_err(|_| invalid_payload())?
        .len();
    data.truncate(size);
    Ok(data)
}

fn invalid_payload() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Private payload could not be processed",
    )
}
