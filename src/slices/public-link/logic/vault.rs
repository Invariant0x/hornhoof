use super::{Failure, Result};
use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use app_platform::storage::SliceStore;
use base64::{Engine, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};

const DOCUMENT: &str = "state/public-link.sealed.json";
const PURPOSE: &[u8] = b"hornhoof/public-link/v1";

pub fn valid_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| Failure::LOCAL)?;
    Ok(bytes)
}

// Never derive Debug, expose this object through Json, or include it in errors.
#[derive(Serialize, Deserialize)]
pub struct Binding {
    #[serde(alias = "Name")]
    pub name: String,
    #[serde(alias = "Key")]
    pub key: String,
}

impl Binding {
    pub fn valid(&self) -> bool {
        valid_name(&self.name)
            && (16..=1000).contains(&self.key.len())
            && self
                .key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._~+/=".contains(&c))
    }

    pub fn url(&self) -> String {
        format!("https://{}.hornhoof.org", self.name)
    }
}

#[derive(Deserialize, Serialize)]
struct Sealed {
    nonce: [u8; 12],
    ciphertext: String,
}

pub struct Vault {
    store: SliceStore,
    wrap: Option<Aes256Gcm>,
}

impl Vault {
    pub fn new(store: SliceStore, environment: Option<String>) -> Self {
        let wrap = environment
            .and_then(|s| STANDARD.decode(s.trim()).ok())
            .and_then(|key| Aes256Gcm::new_from_slice(&key).ok());
        Self { store, wrap }
    }

    pub fn load(&self) -> Result<Option<Binding>> {
        let cipher = self.wrap.as_ref().ok_or(Failure::MISSING_KEY)?;
        let value = self
            .store
            .read_json::<Option<Sealed>>(DOCUMENT)
            .map_err(|_| Failure::LOCKED)?;
        let Some(value) = value.flatten() else {
            return Ok(None);
        };
        if value.ciphertext.len() > 4096 {
            return Err(Failure::LOCKED);
        }
        let encrypted = STANDARD
            .decode(value.ciphertext)
            .map_err(|_| Failure::LOCKED)?;
        let decoded = cipher
            .decrypt(
                &Nonce::from(value.nonce),
                Payload {
                    msg: &encrypted,
                    aad: PURPOSE,
                },
            )
            .map_err(|_| Failure::LOCKED)?;
        let binding: Binding = serde_json::from_slice(&decoded).map_err(|_| Failure::LOCKED)?;
        if !binding.valid() {
            return Err(Failure::LOCKED);
        }
        Ok(Some(binding))
    }

    pub fn save(&self, binding: Option<&Binding>) -> Result<()> {
        let cipher = self.wrap.as_ref().ok_or(Failure::MISSING_KEY)?;
        let value = if let Some(binding) = binding {
            let nonce = random::<12>()?;
            let raw = serde_json::to_vec(binding).map_err(|_| Failure::LOCAL)?;
            let encrypted = cipher
                .encrypt(
                    &Nonce::from(nonce),
                    Payload {
                        msg: &raw,
                        aad: PURPOSE,
                    },
                )
                .map_err(|_| Failure::LOCAL)?;
            Some(Sealed {
                nonce,
                ciphertext: STANDARD.encode(encrypted),
            })
        } else {
            None
        };
        self.store
            .write_json(DOCUMENT, &value)
            .map_err(|_| Failure::SAVE)
    }
}

/// Docker keeps the wrapping key on a separate private volume. Never
/// overwrite a key, including a malformed file or a concurrent creation.
pub fn installation_key() -> Option<String> {
    use std::{fs, io::Write};
    if let Ok(value) = std::env::var("HORNHOOF_LINK_WRAP_KEY") {
        return Some(value);
    }
    let path =
        std::path::PathBuf::from(std::env::var_os("HORNHOOF_PRIVATE_DIR")?).join("public-link.key");
    if path.try_exists().ok()? {
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > 80 {
            return None;
        }
        return fs::read_to_string(&path).ok();
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let key = STANDARD.encode(random::<32>().ok()?);
    let mut writer = opts.open(path).ok()?;
    writer.write_all(key.as_bytes()).ok()?;
    writer.sync_all().ok()?;
    Some(key)
}
