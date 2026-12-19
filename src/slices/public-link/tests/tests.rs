use super::*;
use app_core::access::Principal;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tower::ServiceExt;

const SECRET: &str = "synthetic-binding-credential";

fn fixture() -> Binding {
    Binding {
        name: "team-8".into(),
        key: SECRET.into(),
    }
}

struct Data(PathBuf);
impl Data {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "hh-link-check-{}",
            URL_SAFE_NO_PAD.encode(vault::random::<12>().unwrap())
        )))
    }

    fn vault(&self, key: Option<u8>) -> Vault {
        Vault::new(
            Store::new(self.0.clone(), 1_048_576)
                .for_slice(SLICE_ID)
                .unwrap(),
            key.map(|b| STANDARD.encode([b; 32])),
        )
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn encrypted_at_rest_and_private_during_start() {
    let data = Data::new();
    let vault = data.vault(Some(81));
    let binding = fixture();
    vault.save(Some(&binding)).unwrap();
    let record = data.0.join("state/public-link.sealed.json");
    let saved = fs::read_to_string(&record).unwrap();
    assert!(!saved.contains(SECRET));
    assert!(!saved.contains(&binding.name));
    assert!(data.vault(None).load().is_err());
    assert!(data.vault(Some(82)).load().is_err());
    vault.save(Some(&binding)).unwrap();
    assert_ne!(saved, fs::read_to_string(&record).unwrap());
    assert_eq!(vault.load().unwrap().unwrap().name, binding.name);
    let run = data.0.join("run");
    let file = tunnel::Config::create_in(&run, &binding, 9911).unwrap();
    let path = file.path().to_path_buf();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("localIP = \"127.0.0.1\""));
    assert!(text.contains("localPort = 9911"));
    assert!(text.contains("transport.protocol = \"wss\""));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    drop(file);
    assert!(!path.exists());
    assert!(
        tunnel::Config::create_in(
            &run,
            &Binding {
                name: "x\n".into(),
                key: SECRET.into()
            },
            9911
        )
        .is_err()
    );
    vault.save(None).unwrap();
    assert!(vault.load().unwrap().is_none());
}

#[tokio::test]
async fn requires_a_proxy_acknowledgement_not_only_a_login() {
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    tunnel::observe(
        &b"login to server success\nstart proxy success\ncontrol connection closed\n"[..],
        tx,
    )
    .await;
    assert!(rx.recv().await == Some(tunnel::Signal::Ready));
    assert!(rx.recv().await == Some(tunnel::Signal::Failed));
    assert!(rx.recv().await.is_none());
}

#[derive(Default)]
struct Example {
    registered: AtomicUsize,
    released: AtomicUsize,
    no_client: AtomicBool,
    refuse_release: AtomicBool,
    /// The client starts and then ends by itself, as when the connection drops.
    drops: AtomicBool,
}

impl Gateway for Arc<Example> {
    fn available(&self) -> bool {
        true
    }
    async fn reserve(&self, name: &str) -> Result<Binding> {
        self.registered.fetch_add(1, Ordering::Relaxed);
        if name != fixture().name {
            return Err(Failure(StatusCode::CONFLICT, "Адрес занят."));
        }
        Ok(fixture())
    }
    async fn start(&self, binding: &Binding, publication: Publication) -> Result<Running> {
        if self.no_client.load(Ordering::Relaxed) {
            return Err(Failure::START);
        }
        let drops = self.drops.load(Ordering::Relaxed);
        Ok(Running::monitor(
            publication,
            binding.url(),
            move |rx| async move {
                if drops {
                    return true;
                }
                let _ = rx.await;
                false
            },
        ))
    }
    async fn release(&self, _: &Binding) -> Result<()> {
        self.released.fetch_add(1, Ordering::Relaxed);
        if self.refuse_release.load(Ordering::Relaxed) {
            Err(Failure::REMOTE)
        } else {
            Ok(())
        }
    }
}

fn access(external: bool, owner: bool) -> Access {
    Access {
        external,
        user: Some(Principal {
            id: "captain".into(),
            name: "Мира".into(),
            email: "captain@example.test".into(),
            owner,
        }),
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
async fn call(app: &Router, method: &str, path: &str, body: Value, actor: Access) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app
        .clone()
        .layer(Extension(actor))
        .oneshot(request)
        .await
        .unwrap();
    let code = response.status().as_u16();
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(SECRET));
    (code, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn owner_only_manual_restore_and_fail_closed_release() {
    let data = Data::new();
    let publication = Publication::new(9817, None);
    let fake = Arc::new(Example::default());
    let app = routes(fake.clone(), data.vault(Some(15))).layer(Extension(publication.clone()));
    let create = || {
        call(
            &app,
            "POST",
            "/",
            json!({"name":"team-8"}),
            access(false, true),
        )
    };
    let status = || call(&app, "GET", "/", Value::Null, access(false, true));
    let release = || call(&app, "DELETE", "/", Value::Null, access(false, true));
    assert_eq!(
        call(&app, "GET", "/", Value::Null, access(true, true))
            .await
            .0,
        403
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "/",
            json!({"name":"team-8"}),
            access(false, false)
        )
        .await
        .0,
        403
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "/",
            json!({"name":"bad--name"}),
            access(false, true)
        )
        .await
        .0,
        400
    );
    assert_eq!(status().await.1["state"], "off");
    assert_eq!(fake.registered.load(Ordering::Relaxed), 0);
    fake.no_client.store(true, Ordering::Relaxed);
    assert_eq!(create().await.0, 503);
    assert!(publication.origin().is_none());
    assert_eq!(status().await.1["state"], "saved");
    fake.no_client.store(false, Ordering::Relaxed);
    let restored = call(&app, "POST", "/restore", Value::Null, access(false, true)).await;
    assert_eq!(restored.1["url"], fixture().url());
    assert_eq!(publication.origin().unwrap(), fixture().url());
    assert_eq!(fake.registered.load(Ordering::Relaxed), 1);
    fake.refuse_release.store(true, Ordering::Relaxed);
    assert_eq!(release().await.0, 502);
    assert!(publication.origin().is_none());
    assert_eq!(status().await.1["state"], "saved");
    fake.refuse_release.store(false, Ordering::Relaxed);
    assert_eq!(release().await.1["state"], "off");
    assert!(data.vault(Some(15)).load().unwrap().is_none());
}

#[tokio::test]
async fn no_key_and_fixed_origin_never_reserve_or_start_a_client() {
    let data = Data::new();
    let fake = Arc::new(Example::default());
    for fixed in [None, Some("https://team.example.test".to_owned())] {
        let app = routes(fake.clone(), data.vault(None))
            .layer(Extension(Publication::new(9488, fixed.clone())));
        let status = call(&app, "GET", "/", Value::Null, access(false, true))
            .await
            .1;
        let code = call(
            &app,
            "POST",
            "/",
            json!({"name":"team-8"}),
            access(false, true),
        )
        .await
        .0;
        if let Some(url) = fixed {
            assert_eq!(status["url"], url);
            assert_eq!(code, 409);
        } else {
            assert_eq!(status["state"], "unavailable");
            assert_eq!(code, 503);
        }
    }
    assert_eq!(fake.registered.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn storage_failure_rolls_back_the_reservation_and_no_url_survives_exit() {
    let data = Data::new();
    let fake = Arc::new(Example::default());
    let publication = Publication::new(9817, None);
    let vault = Vault::new(
        Store::new(data.0.clone(), 1).for_slice(SLICE_ID).unwrap(),
        Some(STANDARD.encode([7; 32])),
    );
    let app = routes(fake.clone(), vault).layer(Extension(publication.clone()));
    let result = call(
        &app,
        "POST",
        "/",
        json!({"name":"team-8"}),
        access(false, true),
    )
    .await;
    assert_eq!(result.0, 507);
    assert_eq!(fake.released.load(Ordering::Relaxed), 1);
    assert!(publication.origin().is_none());
    let running = Running::monitor(publication.clone(), fixture().url(), |_| async { false });
    tokio::task::yield_now().await;
    running.shutdown().await;
    assert!(publication.origin().is_none());
}

#[test]
fn the_client_settings_live_in_a_private_directory_and_leftovers_are_swept() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let data = Data::new();
    let run = data.0.join("run");
    let binding = fixture();
    let file = tunnel::Config::create_in(&run, &binding, 9911).unwrap();
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&run), 0o700, "owner-only directory");
    assert_eq!(mode(file.path()), 0o600);
    assert_eq!(file.path().parent().unwrap(), run);
    // A server that stopped while a client was starting leaves its settings: the next start removes
    // them, and only files of that name; other files and directories stay.
    let stale = run.join("hh-link-stale.toml");
    fs::write(&stale, "key").unwrap();
    fs::write(run.join("keep.toml"), "x").unwrap();
    fs::create_dir(run.join("hh-link-dir.toml")).unwrap();
    let owner = fs::metadata(&run).unwrap().uid();
    tunnel::sweep(&run, owner);
    assert!(!stale.exists());
    assert!(
        !file.path().exists(),
        "the settings of an earlier run are gone too"
    );
    assert!(run.join("keep.toml").exists());
    assert!(run.join("hh-link-dir.toml").is_dir());
    // Files of another user are never touched.
    fs::write(&stale, "key").unwrap();
    tunnel::sweep(&run, owner.wrapping_add(1));
    assert!(stale.exists());
}

#[tokio::test]
async fn a_lost_connection_is_reported_and_restoring_or_releasing_still_works() {
    let data = Data::new();
    let publication = Publication::new(9817, None);
    let fake = Arc::new(Example::default());
    let app = routes(fake.clone(), data.vault(Some(15))).layer(Extension(publication.clone()));
    let owner = || access(false, true);
    let status = || call(&app, "GET", "/", Value::Null, owner());
    // The client starts, then drops by itself.
    fake.drops.store(true, Ordering::Relaxed);
    let created = call(&app, "POST", "/", json!({"name":"team-8"}), owner()).await;
    assert_eq!(created.0, 200);
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    let lost = status().await.1;
    assert_eq!(lost["state"], "lost", "{lost}");
    assert_eq!(lost["name"], "team-8");
    assert!(
        lost.get("url").is_none(),
        "no address while the connection is lost"
    );
    assert!(
        publication.origin().is_none(),
        "the external entrance is closed"
    );
    // Restore brings it back, and a stop by the owner is never reported as a loss.
    fake.drops.store(false, Ordering::Relaxed);
    let restored = call(&app, "POST", "/restore", Value::Null, owner()).await;
    assert_eq!(restored.1["state"], "active");
    assert_eq!(status().await.1["state"], "active");
    let released = call(&app, "DELETE", "/", Value::Null, owner()).await;
    assert_eq!(released.1["state"], "off");
    assert_eq!(status().await.1["state"], "off");
    // Releasing from the lost state works as well.
    fake.drops.store(true, Ordering::Relaxed);
    call(&app, "POST", "/", json!({"name":"team-8"}), owner()).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(status().await.1["state"], "lost");
    assert_eq!(
        call(&app, "DELETE", "/", Value::Null, owner()).await.1["state"],
        "off"
    );
    assert_eq!(status().await.1["state"], "off");
}

#[tokio::test]
async fn nothing_is_changed_from_the_external_address_even_with_the_owners_session() {
    let data = Data::new();
    let publication = Publication::new(9817, None);
    let fake = Arc::new(Example::default());
    let app = routes(fake.clone(), data.vault(Some(15))).layer(Extension(publication.clone()));
    let remote = || access(true, true);
    for (method, path, body) in [
        ("GET", "/", Value::Null),
        ("POST", "/", json!({"name":"team-8"})),
        ("POST", "/restore", Value::Null),
        ("DELETE", "/", Value::Null),
    ] {
        let (code, _) = call(&app, method, path, body, remote()).await;
        assert_eq!(code, 403, "{method} {path}");
    }
    assert_eq!(fake.registered.load(Ordering::Relaxed), 0);
    assert_eq!(fake.released.load(Ordering::Relaxed), 0);
    assert!(publication.origin().is_none());
    assert!(data.vault(Some(15)).load().unwrap().is_none());
}

#[cfg(debug_assertions)]
#[test]
fn a_debug_stand_is_loopback_only_and_nothing_else_is_ever_reached() {
    let ok = tunnel::stand("http://127.0.0.1:18081/api/v1/bindings", "127.0.0.1:17000").unwrap();
    assert_eq!(ok.api, "http://127.0.0.1:18081/api/v1/bindings");
    assert_eq!(
        (ok.host.as_str(), ok.port, ok.secure),
        ("127.0.0.1", 17000, false)
    );
    assert!(tunnel::stand("http://localhost:1/x", "localhost:2").is_some());
    for (api, frps) in [
        ("https://hornhoof.org/api/v1/bindings", "127.0.0.1:1"),
        ("http://hornhoof.org/api/v1/bindings", "127.0.0.1:1"),
        ("http://127.0.0.1:1/x", "hornhoof.org:443"),
        ("http://10.0.0.5:1/x", "127.0.0.1:1"),
        ("http://127.0.0.1:1/x", "192.168.1.2:1"),
        ("http://localhost.evil.test/x", "127.0.0.1:1"),
        ("http://127.0.0.1@evil.test/x", "127.0.0.1:1"),
        ("http://127.0.0.1:1/x", "127.0.0.1"),
        ("http://127.0.0.1:1/x", "127.0.0.1:99999"),
        ("ftp://127.0.0.1/x", "127.0.0.1:1"),
        ("not a url", "127.0.0.1:1"),
    ] {
        assert!(tunnel::stand(api, frps).is_none(), "{api} {frps}");
    }
}

#[test]
fn without_a_stand_the_service_and_the_relay_are_hornhoof_org_over_tls() {
    // The override variables are not set in the test environment.
    let endpoint = tunnel::endpoint().unwrap();
    assert_eq!(endpoint.api, "https://hornhoof.org/api/v1/bindings");
    assert_eq!(
        (endpoint.host.as_str(), endpoint.port, endpoint.secure),
        ("hornhoof.org", 443, true)
    );
}

/// The server's own start (`router()`, which `build()` calls) removes what an earlier run left in
/// the private run directory, and nothing else. It reads the process environment, so it runs in a
/// process of its own.
#[test]
fn building_the_router_sweeps_the_leftovers_of_an_earlier_run_and_only_those() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    const MARKER: &str = "HORNHOOF_PUBLIC_LINK_SWEEP";
    let Some(root) = std::env::var_os(MARKER).map(PathBuf::from) else {
        let data = Data::new();
        let root = data.0.join("sweep");
        fs::create_dir_all(&root).unwrap();
        let name = std::thread::current().name().unwrap().to_string();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(&name)
            .env_clear()
            .env(MARKER, &root)
            .env("HOME", &root)
            .env("APP_DATA_DIR", root.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", root.join("private"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(root.join("passed").exists());
        return;
    };
    let run = root.join("private").join("public-link-run");
    fs::create_dir_all(&run).unwrap();
    fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
    let stale = run.join("hh-link-leftover.toml");
    fs::write(&stale, "key").unwrap();
    fs::set_permissions(&stale, fs::Permissions::from_mode(0o644)).unwrap();
    // Not ours to remove: another name, a directory of that name, a link to a file elsewhere.
    let outside = root.join("outside.toml");
    fs::write(&outside, "keep").unwrap();
    let link = run.join("hh-link-link.toml");
    symlink(&outside, &link).unwrap();
    fs::write(run.join("other.toml"), "x").unwrap();
    fs::create_dir(run.join("hh-link-dir.toml")).unwrap();
    let _router = router();
    assert!(!stale.exists(), "the leftover of an earlier run is gone");
    assert!(fs::symlink_metadata(&link).is_ok(), "a link is left alone");
    assert!(outside.exists());
    assert!(run.join("other.toml").exists());
    assert!(run.join("hh-link-dir.toml").is_dir());
    fs::write(root.join("passed"), []).unwrap();
}
