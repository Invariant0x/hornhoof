//! The V2 enrollment identity is SHA-256(Ed25519 public key). The v1 wire
//! format below is specific to the Rust transport. A signed invitation pins
//! the endpoint before the first request, and replies echo the request nonce.
use super::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{self, Ed25519KeyPair, KeyPair},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io;

use super::super::Dir;

pub const REQUEST: &str = "hornhoof.machine/1/request";
pub const REPLY: &str = "hornhoof.machine/1/reply";
pub const WINDOW: u64 = 90;
/// The most bytes of a thing a machine sends up in one packet of those that go in parts.
pub const UP_CHUNK: usize = 64 * 1024;

pub use app_core::clock::now_secs as now;
pub fn nonce() -> Result<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::STORAGE)?;
    Ok(B64.encode(bytes))
}
/// The 32 raw bytes of the key of the project, from the text the book keeps (`nonce()`: base64 URL_SAFE_NO_PAD). Any other length is a book that
/// is not whole.
pub fn project_key_bytes(text: &str) -> Result<[u8; 32]> {
    B64.decode(text)
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or(Error::STORAGE)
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
    /// The key lives in the slice's own private folder (grant `identity`); a link or anything but a small
    /// owner-only file there is refused, and a new key is written only if the name is free.
    pub fn load(dir: &Dir) -> Result<Self> {
        let file = "identity.pk8";
        let bytes = match dir.stat(file) {
            Ok(m) if m.is_file() && m.len <= 256 && m.mode & 0o077 == 0 => dir.read(file)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                    .map_err(|_| Error::STORAGE)?;
                dir.write_new(file, bytes.as_ref(), 0o600)?;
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

/// The most bytes that the orders of one answer to a poll may take, as JSON with the commas between them, so that the signed reply the
/// machine gets is within `transport::LIMIT`: the limit less what the envelope and the receipt take with no order, the body being base64.
pub fn orders_room() -> usize {
    // The longest such a reply can be: the id of a machine, and the nonce of its packet (43 bytes) each written as six.
    let bare = Receipt {
        to: "0".repeat(64),
        nonce: "\u{1}".repeat(43),
        status: 200,
        data: serde_json::json!({"orders": []}),
    };
    // The envelope: a key of 32 bytes and a signature of 64 around the body, all three in base64.
    let envelope = Envelope {
        key: B64.encode([0; 32]),
        data: String::new(),
        signature: B64.encode([0; 64]),
    };
    let size = |made: serde_json::Result<Vec<u8>>| made.map_or(usize::MAX, |bytes| bytes.len());
    let around = size(serde_json::to_vec(&envelope));
    // Three bytes of a body are four of its base64: the longest body the rest of the limit takes, less the receipt itself.
    (super::transport::LIMIT.saturating_sub(around) * 3 / 4)
        .saturating_sub(size(serde_json::to_vec(&(REPLY, &bare))))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub to: String,
    pub origin: String,
    /// Always empty now: it stays because machines of an earlier version send it, and unknown fields are refused.
    pub grant: String,
    pub nonce: String,
    pub issued: u64,
    pub command: Command,
}
/// A turn a machine has in hand: its order and the agent it is of.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Held {
    pub order: String,
    pub agent: String,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    /// A computer of the fleet, from itself to the server, signed with its own key (its id is the digest of that key).
    /// Every command but `Join` is accepted from a machine of the fleet only.
    Join {
        code: String,
        name: String,
        share: Share,
        host: Host,
    },
    Hello {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hardware: Option<Hardware>,
        share: Share,
        host: Host,
        /// F96: the version the machine runs, told to a ship that names its own; a machine that says none is an earlier one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    Poll {
        phones: Option<Vec<PhoneReport>>,
        /// The turns the machine has in hand now; a machine not updated yet says nothing of them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        holds: Option<Vec<Held>>,
    },
    Reply {
        order: String,
        status: String,
        data: Value,
    },
    /// The machine asks the model for the call `box` names (the id of its session), with its token. What
    /// is asked, as the line of the machine made it, comes in parts under the id `ask`: base64, in order from offset 0, at most `UP_CHUNK` bytes
    /// each, `done` with the last one, which is answered with the first piece of the answer.
    Model {
        r#box: String,
        token: String,
        ask: String,
        offset: u64,
        data: String,
        done: bool,
    },
    /// F64: the list of the ship's vault, or with `name` a taking from it, for an agent that has a turn of this server on the machine.
    Vault {
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// F99: the agent's own notes instead: true to read them, or their new text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<Value>,
        /// F70: what a line asks of the ship's phones instead: `{line, ask}`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phone: Option<Value>,
        /// What a line asks of the ship's files instead (`do: list | get | put`), a piece at a time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<Value>,
        /// F104: what a line asks of the computers with full access instead: `{line, ask}`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computer: Option<Value>,
    },
    /// F104: the channel of full access, as `carry` of this computer gave it; answered by the ship's `carry`.
    Access {
        channel: Value,
    },
    /// The next piece, from `offset`, of an answer of the model that did not fit one.
    Answer {
        r#box: String,
        token: String,
        ask: String,
        offset: u64,
    },
    /// The machine asks for a piece of the package of the task its call works on, from `offset`, by the session and token of that call.
    Fetch {
        session: String,
        token: String,
        offset: u64,
        /// The head the machine already has, or none (`""`).
        have: String,
    },
    /// A chunk of what the machine made for the call `session` (base64, in order from offset 0); `done` is the head commit of the task's branch
    /// in the bundle, on the last chunk.
    Package {
        session: String,
        token: String,
        offset: u64,
        data: String,
        done: Option<String>,
    },
    /// `Fetch` of the task of a turn of the core's program open on this computer: there is no call, the ship
    /// knows the turn by its own record.
    TaskFetch {
        task: String,
        offset: u64,
        have: String,
    },
    /// `Package` of the same.
    TaskPackage {
        task: String,
        offset: u64,
        data: String,
        done: Option<String>,
    },
    /// From a computer the ship has disconnected: a chunk of the work its copy of `task` still has, as in
    /// `Package`.
    Farewell {
        task: String,
        offset: u64,
        data: String,
        done: Option<String>,
    },
    /// A chunk of the picture a machine took for its order `order` (a capture): base64, in order from offset 0, at most `UP_CHUNK` bytes each; the order is
    /// answered after the last one, by a Reply that names the picture.
    Frame {
        order: String,
        offset: u64,
        data: String,
    },
    Leave,
}
impl Command {
    /// The name of the command as it is on the wire, for the journal.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Join { .. } => "join",
            Self::Hello { .. } => "hello",
            Self::Poll { .. } => "poll",
            Self::Reply { .. } => "reply",
            Self::Model { .. } => "model",
            Self::Vault { .. } => "vault",
            Self::Access { .. } => "access",
            Self::Answer { .. } => "answer",
            Self::Fetch { .. } => "fetch",
            Self::Package { .. } => "package",
            Self::Farewell { .. } => "farewell",
            Self::TaskFetch { .. } => "task-fetch",
            Self::TaskPackage { .. } => "task-package",
            Self::Frame { .. } => "frame",
            Self::Leave => "leave",
        }
    }
}

/// How much of a computer it gives to the agents the crew puts on it, in percent (10–100).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Share {
    pub cpu_percent: u8,
    pub ram_percent: u8,
}
/// Hardware of the physical host, distinct from the Docker engine's capacity.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Hardware {
    pub host_cpus: u32,
    pub host_memory: u64,
    pub processor: String,
}

impl Hardware {
    pub fn valid(&self) -> bool {
        self.host_cpus > 0
            && self.host_memory > 0
            && self.processor.len() <= 128
            && !self.processor.chars().any(char::is_control)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Host {
    pub cpus: u32,
    pub mem_bytes: u64,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Usb,
    Wifi,
}
/// A phone as its computer reports it: only a fingerprint (never a serial, an address or a port).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhoneReport {
    pub hardware_key: String,
    pub model: String,
    pub transport: Transport,
    pub status: String,
    /// The keyed mark of the hardware serial of a ready phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_mark: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub to: String,
    pub nonce: String,
    pub status: u16,
    pub data: Value,
}
