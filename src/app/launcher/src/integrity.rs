use crate::host_os::{self, HostOs};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

pub const MANIFEST_FILE: &str = "manifest.json";
pub const LAUNCHER_FILE_UNIX: &str = "bin/hornhoof-launcher";
pub const LAUNCHER_FILE_WINDOWS: &str = "bin/hornhoof-launcher.exe";
pub const IMAGE_FILE: &str = concat!(
    "image/hornhoof-trading-",
    env!("CARGO_PKG_VERSION"),
    ".tar.gz"
);

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const BUF_SIZE: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub image_id: String,
    /// The second name of the same image: the classic store knows it by its config, containerd by `image_id`.
    #[serde(default)]
    pub image_config: Option<String>,
    pub image_sha256: String,
    pub launcher_sha256: String,
    #[serde(default)]
    pub launcher_file: Option<String>,
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn hash_reader<R: Read>(mut reader: R) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; BUF_SIZE];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buf[..n]);
    }
    Ok(to_hex(&hasher.finalize()))
}

/// Hash a regular file (rejecting symlinks) and return `(sha256_hex, byte_len)`.
pub fn hash_regular_file(path: &Path, label: &str) -> crate::Result<(String, u64)> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot access {label}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("Expected a regular file at {label}."));
    }
    let file = File::open(path).map_err(|e| format!("Cannot open {label}: {e}"))?;
    let hash = hash_reader(file).map_err(|e| format!("Cannot read {label}: {e}"))?;
    Ok((hash, meta.len()))
}

fn hash_file(root: &Path, rel: &str) -> crate::Result<String> {
    let path = root.join(rel);
    let meta =
        fs::symlink_metadata(&path).map_err(|e| format!("Cannot access kit file {rel}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("Expected a regular file at {rel}."));
    }
    let file = File::open(&path).map_err(|e| format!("Cannot open {rel}: {e}"))?;
    hash_reader(file).map_err(|e| format!("Cannot read {rel}: {e}"))
}

fn read_manifest(root: &Path) -> crate::Result<Manifest> {
    let path = root.join(MANIFEST_FILE);
    let meta =
        fs::symlink_metadata(&path).map_err(|e| format!("Cannot access {MANIFEST_FILE}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{MANIFEST_FILE} must be a regular file."));
    }
    let file = File::open(&path).map_err(|e| format!("Cannot open {MANIFEST_FILE}: {e}"))?;
    let mut data = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Cannot read {MANIFEST_FILE}: {e}"))?;
    if data.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!("{MANIFEST_FILE} is too large."));
    }
    let manifest: Manifest =
        serde_json::from_slice(&data).map_err(|e| format!("Invalid {MANIFEST_FILE}: {e}"))?;

    let id_ok = |id: &String| id.strip_prefix("sha256:").is_some_and(is_hex64);
    if !id_ok(&manifest.image_id) || !manifest.image_config.iter().all(id_ok) {
        return Err(
            "Invalid image_id in manifest.json. Expected sha256: followed by 64 hex digits."
                .to_string(),
        );
    }
    if !is_hex64(&manifest.image_sha256) {
        return Err("Invalid image_sha256 in manifest.json.".to_string());
    }
    if !is_hex64(&manifest.launcher_sha256) {
        return Err("Invalid launcher_sha256 in manifest.json.".to_string());
    }
    Ok(manifest)
}

fn resolved_launcher_file(manifest: &Manifest) -> crate::Result<&str> {
    match manifest.launcher_file.as_deref() {
        None => Ok(host_os::launcher_rel_path_for(HostOs::current())),
        Some(LAUNCHER_FILE_UNIX) => Ok(LAUNCHER_FILE_UNIX),
        Some(LAUNCHER_FILE_WINDOWS) => Ok(LAUNCHER_FILE_WINDOWS),
        Some(_) => Err("Invalid launcher_file in manifest.json.".to_string()),
    }
}

/// Verify both checksums and return the names Docker may give the image, the manifest's first.
pub fn verify(root: &Path) -> crate::Result<Vec<String>> {
    let manifest = read_manifest(root)?;
    let launcher_rel = resolved_launcher_file(&manifest)?;

    let launcher = hash_file(root, launcher_rel)?;
    if !launcher.eq_ignore_ascii_case(&manifest.launcher_sha256) {
        return Err("Launcher checksum mismatch. Download the installer again.".to_string());
    }

    // The archive goes once Docker has the image (`storage_cmd::drop_other_kits`): held to its checksum while
    // it is here, which is whenever it may be loaded.
    if fs::symlink_metadata(root.join(IMAGE_FILE)).is_ok() {
        let image = hash_file(root, IMAGE_FILE)?;
        if !image.eq_ignore_ascii_case(&manifest.image_sha256) {
            return Err("Image checksum mismatch. Download the installer again.".to_string());
        }
    }

    Ok([Some(manifest.image_id), manifest.image_config]
        .into_iter()
        .flatten()
        .map(|id| id.to_ascii_lowercase())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let p = std::env::temp_dir().join(format!(
                "hornhoof-integrity-{}-{}-{}",
                std::process::id(),
                n,
                nanos
            ));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sha(data: &[u8]) -> String {
        hash_reader(Cursor::new(data)).unwrap()
    }

    fn image_id() -> String {
        format!("sha256:{}", "ab".repeat(32))
    }

    const LAUNCHER_FILE: &str = LAUNCHER_FILE_UNIX;

    fn make_kit(root: &Path, launcher: &[u8], image: &[u8]) {
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("image")).unwrap();
        fs::write(root.join(LAUNCHER_FILE), launcher).unwrap();
        fs::write(root.join(IMAGE_FILE), image).unwrap();
        let manifest = serde_json::json!({
            "image_id": image_id(),
            "image_sha256": sha(image),
            "launcher_sha256": sha(launcher),
        });
        fs::write(
            root.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn known_hash_of_empty_input() {
        assert_eq!(
            sha(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn streaming_large_input_matches_one_shot() {
        let data = vec![7u8; BUF_SIZE * 3 + 17];
        let expected = to_hex(&Sha256::digest(&data));
        assert_eq!(sha(&data), expected);
    }

    #[test]
    fn valid_kit_returns_image_id() {
        let t = TempDir::new();
        make_kit(&t.0, b"launcher-bytes", b"image-bytes");
        assert_eq!(verify(&t.0).unwrap(), [image_id()]);

        // A kit names its image for both of Docker's stores.
        let path = t.0.join(MANIFEST_FILE);
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let config = format!("sha256:{}", "CD".repeat(32));
        manifest["image_config"] = config.clone().into();
        fs::write(&path, manifest.to_string()).unwrap();
        assert_eq!(
            verify(&t.0).unwrap(),
            [image_id(), config.to_ascii_lowercase()]
        );
    }

    #[test]
    fn corrupted_image_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"launcher-bytes", b"image-bytes");
        fs::write(t.0.join(IMAGE_FILE), b"image-bytez").unwrap();
        let err = verify(&t.0).unwrap_err();
        assert!(err.contains("Image checksum mismatch"), "{err}");
    }

    #[test]
    fn corrupted_launcher_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"launcher-bytes", b"image-bytes");
        fs::write(t.0.join(LAUNCHER_FILE), b"launcher-bytez").unwrap();
        let err = verify(&t.0).unwrap_err();
        assert!(err.contains("Launcher checksum mismatch"), "{err}");
    }

    #[test]
    fn truncated_image_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"l", b"0123456789");
        fs::write(t.0.join(IMAGE_FILE), b"01234").unwrap();
        assert!(verify(&t.0).is_err());
    }

    #[test]
    fn missing_files_are_rejected() {
        let t = TempDir::new();
        assert!(verify(&t.0).unwrap_err().contains(MANIFEST_FILE));
        make_kit(&t.0, b"l", b"i");
        fs::remove_file(t.0.join(IMAGE_FILE)).unwrap();
        assert!(verify(&t.0).is_ok(), "a loaded kit has no archive");
        make_kit(&t.0, b"l", b"i");
        fs::remove_file(t.0.join(LAUNCHER_FILE)).unwrap();
        assert!(verify(&t.0).unwrap_err().contains(LAUNCHER_FILE));
    }

    #[test]
    fn broken_manifest_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"l", b"i");
        fs::write(t.0.join(MANIFEST_FILE), b"{ not json").unwrap();
        assert!(verify(&t.0).is_err());
    }

    #[test]
    fn manifest_with_bad_image_id_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"l", b"i");
        let manifest = serde_json::json!({
            "image_id": "sha256:xyz",
            "image_sha256": sha(b"i"),
            "launcher_sha256": sha(b"l"),
        });
        fs::write(
            t.0.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        assert!(verify(&t.0).unwrap_err().contains("image_id"));
    }

    #[test]
    fn manifest_with_missing_field_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"l", b"i");
        let manifest = serde_json::json!({ "image_id": image_id() });
        fs::write(
            t.0.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        assert!(verify(&t.0).is_err());
    }

    #[test]
    fn uppercase_hex_in_manifest_is_accepted() {
        let t = TempDir::new();
        make_kit(&t.0, b"l", b"i");
        let manifest = serde_json::json!({
            "image_id": image_id(),
            "image_sha256": sha(b"i").to_uppercase(),
            "launcher_sha256": sha(b"l").to_uppercase(),
        });
        fs::write(
            t.0.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        assert_eq!(verify(&t.0).unwrap(), [image_id()]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_image_is_rejected() {
        let t = TempDir::new();
        make_kit(&t.0, b"l", b"i");
        let target = t.0.join("real.tar.gz");
        fs::rename(t.0.join(IMAGE_FILE), &target).unwrap();
        std::os::unix::fs::symlink(&target, t.0.join(IMAGE_FILE)).unwrap();
        assert!(verify(&t.0).is_err());
    }

    #[test]
    fn windows_launcher_manifest_is_verified_and_traversal_rejected() {
        let t = TempDir::new();
        fs::create_dir_all(t.0.join("bin")).unwrap();
        fs::create_dir_all(t.0.join("image")).unwrap();
        fs::write(t.0.join(LAUNCHER_FILE_WINDOWS), b"win-pe-bytes").unwrap();
        fs::write(t.0.join(IMAGE_FILE), b"img-bytes").unwrap();
        let manifest = serde_json::json!({
            "image_id": image_id(),
            "image_sha256": sha(b"img-bytes"),
            "launcher_sha256": sha(b"win-pe-bytes"),
            "launcher_file": LAUNCHER_FILE_WINDOWS,
        });
        fs::write(
            t.0.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        assert_eq!(verify(&t.0).unwrap(), [image_id()]);

        let bad = serde_json::json!({
            "image_id": image_id(),
            "image_sha256": sha(b"img-bytes"),
            "launcher_sha256": sha(b"win-pe-bytes"),
            "launcher_file": "../evil.exe",
        });
        fs::write(t.0.join(MANIFEST_FILE), serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(verify(&t.0).is_err());
    }
}
