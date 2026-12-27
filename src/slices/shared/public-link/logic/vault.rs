use super::{Failure, Result};
use app_platform::storage::{SliceStore, seal};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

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

    pub fn host(&self) -> String {
        format!("{}.hornhoof.org", self.name)
    }

    pub fn url(&self) -> String {
        format!("https://{}", self.host())
    }
}

#[derive(Deserialize, Serialize)]
struct Sealed {
    nonce: [u8; 12],
    ciphertext: String,
}

#[derive(Clone)]
pub struct Vault {
    store: SliceStore,
    wrap: Option<[u8; 32]>,
    document: &'static str,
    purpose: &'static [u8],
}

impl Vault {
    pub fn new(store: SliceStore, environment: Option<String>) -> Self {
        let wrap = environment
            .and_then(|s| STANDARD.decode(s.trim()).ok())
            .and_then(|key| key.try_into().ok());
        Self {
            store,
            wrap,
            document: DOCUMENT,
            purpose: PURPOSE,
        }
    }

    pub fn alias(&self) -> Self {
        Self {
            store: self.store.clone(),
            wrap: self.wrap,
            document: "state/public-link.alias.json",
            purpose: b"hornhoof/public-link/alias/v1",
        }
    }

    /// The certificates of the names, their keys and the key of the account at the authority.
    pub fn certificates(&self) -> Self {
        Self {
            store: self.store.clone(),
            wrap: self.wrap,
            document: "state/public-link.certificates.json",
            purpose: b"hornhoof/public-link/certificates/v1",
        }
    }

    pub fn load(&self) -> Result<Option<Binding>> {
        let binding: Option<Binding> = self.open()?;
        if binding.as_ref().is_some_and(|binding| !binding.valid()) {
            return Err(Failure::LOCKED);
        }
        Ok(binding)
    }

    pub fn save(&self, binding: Option<&Binding>) -> Result<()> {
        self.seal(binding)
    }

    /// What the document holds, opened with the installation's key.
    pub fn open<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        let key = self.wrap.as_ref().ok_or(Failure::MISSING_KEY)?;
        let value = self
            .store
            .read_json::<Option<Sealed>>(self.document)
            .map_err(|_| Failure::LOCKED)?;
        let Some(value) = value.flatten() else {
            return Ok(None);
        };
        if value.ciphertext.len() > 1 << 20 {
            return Err(Failure::LOCKED);
        }
        let encrypted = STANDARD
            .decode(value.ciphertext)
            .map_err(|_| Failure::LOCKED)?;
        let sealed = [&value.nonce[..], &encrypted].concat();
        let decoded = seal::open(key, self.purpose, &sealed).ok_or(Failure::LOCKED)?;
        serde_json::from_slice(&decoded)
            .map(Some)
            .map_err(|_| Failure::LOCKED)
    }

    pub fn seal<T: Serialize>(&self, content: Option<&T>) -> Result<()> {
        let key = self.wrap.as_ref().ok_or(Failure::MISSING_KEY)?;
        let value = if let Some(content) = content {
            let raw = serde_json::to_vec(content).map_err(|_| Failure::LOCAL)?;
            let sealed = seal::seal(key, self.purpose, &raw).ok_or(Failure::LOCAL)?;
            let (nonce, encrypted) = sealed.split_first_chunk::<12>().ok_or(Failure::LOCAL)?;
            Some(Sealed {
                nonce: *nonce,
                ciphertext: STANDARD.encode(encrypted),
            })
        } else {
            None
        };
        self.store
            .write_json(self.document, &value)
            .map_err(|_| Failure::SAVE)
    }
}

/// The name of the wrapping key in the private folder (the `private` grant reaches only it and the run folder).
const KEY_FILE: &str = "public-link.key";

/// Docker keeps the wrapping key on a separate private volume. Never
/// overwrite a key, including a malformed file or a concurrent creation.
pub fn installation_key(granted: super::super::Access) -> Option<String> {
    if let Ok(Some(value)) = granted.env("HORNHOOF_LINK_WRAP_KEY")
        && !value.trim().is_empty()
    {
        return Some(value);
    }
    // Without HORNHOOF_PRIVATE_DIR the grant is not found: no key, as before.
    let private = granted.dir("private").ok()?;
    match private.stat(KEY_FILE) {
        Ok(meta) => {
            if !meta.is_file() || meta.len > 80 {
                return None;
            }
            return private.read_to_string(KEY_FILE).ok();
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let key = STANDARD.encode(random::<32>().ok()?);
    // Only if the name is free: a concurrent creation wins and this one is refused.
    private.write_new(KEY_FILE, key.as_bytes(), 0o600).ok()?;
    Some(key)
}
