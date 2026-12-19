//! The V2 enrollment identity is SHA-256(Ed25519 public key). The v1 wire
//! format below is specific to the Rust transport. A signed invitation pins
//! the endpoint before the first request, and replies echo the request nonce.
use super::{Error, Result};
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{self, Ed25519KeyPair, KeyPair},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub const INVITE: &str = "hornhoof.machine/1/offer";
pub const REQUEST: &str = "hornhoof.machine/1/request";
pub const REPLY: &str = "hornhoof.machine/1/reply";
pub const WINDOW: u64 = 90;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn nonce() -> Result<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::STORAGE)?;
    Ok(B64.encode(bytes))
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f'))
}
pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 64
        && !name.chars().any(char::is_control)
}

pub struct Identity {
    key: Ed25519KeyPair,
    pub id: String,
}
impl Identity {
    pub fn load(dir: &Path) -> Result<Self> {
        let file = dir.join("identity.pk8");
        let bytes = match fs::symlink_metadata(&file) {
            Ok(m) if m.is_file() && m.len() <= 256 && m.permissions().mode() & 0o077 == 0 => {
                fs::read(&file)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                    .map_err(|_| Error::STORAGE)?;
                let mut out = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&file)?;
                out.write_all(bytes.as_ref())?;
                out.sync_all()?;
                bytes.as_ref().to_vec()
            }
            _ => return Err(Error::STORAGE),
        };
        let key = Ed25519KeyPair::from_pkcs8(&bytes).map_err(|_| Error::STORAGE)?;
        Ok(Self {
            id: digest(key.public_key().as_ref()),
            key,
        })
    }
    pub fn sign(&self, domain: &str, message: &impl Serialize) -> Result<Envelope> {
        let body = serde_json::to_vec(&(domain, message)).map_err(|_| Error::INVALID)?;
        Ok(Envelope {
            key: B64.encode(self.key.public_key()),
            data: B64.encode(&body),
            signature: B64.encode(self.key.sign(&body)),
        })
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub key: String,
    pub data: String,
    pub signature: String,
}
impl Envelope {
    pub fn verify<T: DeserializeOwned>(
        &self,
        domain: &str,
        expected: Option<&str>,
    ) -> Result<(String, T)> {
        let decode = |s: &str| B64.decode(s).map_err(|_| Error::DENIED);
        let public = decode(&self.key)?;
        let id = digest(&public);
        if public.len() != 32 || expected.is_some_and(|value| value != id) {
            return Err(Error::DENIED);
        }
        let data = decode(&self.data)?;
        signature::UnparsedPublicKey::new(&signature::ED25519, &public)
            .verify(&data, &decode(&self.signature)?)
            .map_err(|_| Error::DENIED)?;
        let (actual, message): (String, T) =
            serde_json::from_slice(&data).map_err(|_| Error::INVALID)?;
        if actual != domain {
            return Err(Error::DENIED);
        }
        Ok((id, message))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    pub origin: String,
    pub expires: u64,
    pub token: String,
}
impl Invitation {
    pub fn link(&self, signer: &Identity) -> Result<String> {
        let proof = signer.sign(INVITE, self)?;
        let bytes = serde_json::to_vec(&proof).map_err(|_| Error::INVALID)?;
        Ok(format!("{}/#machine={}", self.origin, B64.encode(bytes)))
    }
    pub fn parse(link: &str) -> Result<(String, Self)> {
        let (origin, value) = link
            .trim()
            .split_once("/#machine=")
            .filter(|_| link.len() <= 2048)
            .ok_or(Error::INVALID)?;
        let bytes = B64.decode(value).map_err(|_| Error::INVALID)?;
        let signed: Envelope = serde_json::from_slice(&bytes).map_err(|_| Error::INVALID)?;
        let (id, invite) = signed.verify::<Self>(INVITE, None)?;
        if invite.origin != origin || invite.token.len() != 43 || invite.expires <= now() {
            return Err(Error::INVALID);
        }
        Ok((id, invite))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub to: String,
    pub origin: String,
    pub grant: String,
    pub nonce: String,
    pub issued: u64,
    pub command: Command,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Pair { token: String, name: String },
    Ping,
    Detach,
    Call { path: String, body: Option<Value> },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub to: String,
    pub nonce: String,
    pub status: u16,
    pub data: Value,
}
impl Receipt {
    pub fn response(self) -> Result<(StatusCode, Value)> {
        let status = StatusCode::from_u16(self.status).map_err(|_| Error::UNREACHABLE)?;
        Ok((status, self.data))
    }
}
