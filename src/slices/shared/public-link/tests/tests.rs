use super::*;
use app_core::access::Principal;
use app_platform::storage::disk_takes;
use axum::{
    body::{Body, to_bytes},
    http::{Request, header},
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
    let parent = super::super::resources().temp("link-run").unwrap();
    let run = tunnel::run_in(&parent).unwrap();
    let file = tunnel::Config::create_in(
        run.try_clone().unwrap(),
        &tunnel::endpoint(),
        &binding,
        9911,
    )
    .unwrap();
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
            run,
            &tunnel::endpoint(),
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

#[derive(Default)]
struct Example {
    registered: AtomicUsize,
    released: AtomicUsize,
    started: AtomicUsize,
    closed: AtomicUsize,
    no_client: AtomicBool,
    /// The client program is not there (no frpc, or no CA bundle): `available` says so.
    unavailable: AtomicBool,
    /// The client starts and then ends by itself, as when the connection drops.
    drops: AtomicBool,
}

impl Gateway for Arc<Example> {
    fn available(&self) -> bool {
        !self.unavailable.load(Ordering::Relaxed)
    }
    async fn reserve(&self, name: &str) -> Result<Binding> {
        self.registered.fetch_add(1, Ordering::Relaxed);
        if name == "taken" {
            return Err(Failure(StatusCode::CONFLICT, "Адрес занят."));
        }
        Ok(Binding {
            name: name.to_owned(),
            ..fixture()
        })
    }
    async fn start(&self, binding: &Binding, publication: Publication) -> Result<Running> {
        if self.no_client.load(Ordering::Relaxed) {
            return Err(Failure::START);
        }
        self.started.fetch_add(1, Ordering::Relaxed);
        let drops = self.drops.load(Ordering::Relaxed);
        let fake = self.clone();
        Ok(Running::monitor(
            publication,
            binding.url(),
            move |rx| async move {
                if !drops {
                    let _ = rx.await;
                }
                fake.closed.fetch_add(1, Ordering::Relaxed);
            },
        ))
    }
    async fn release(&self, _: &Binding) -> Result<()> {
        self.released.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn access(external: bool, owner: bool) -> Access {
    person("captain", external, owner)
}
fn person(id: &str, external: bool, owner: bool) -> Access {
    Access {
        external,
        user: Some(Principal {
            id: id.into(),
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
    (
        code,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

/// A fresh installation: its data, the entrance, the fake client and the router over them.
fn stand() -> (Data, Publication, Arc<Example>, Router) {
    let data = Data::new();
    let publication = Publication::new(9817, None);
    let fake = Arc::new(Example::default());
    let app = routes(fake.clone(), data.vault(Some(15))).layer(Extension(publication.clone()));
    (data, publication, fake, app)
}

#[tokio::test]
async fn a_team_gets_one_permanent_address_and_can_rename_the_site_without_cutting_off_machines() {
    let (data, publication, fake, app) = stand();
    let ensure = || call(&app, "POST", "/restore", Value::Null, access(false, true));
    // A member opens nothing: a ship with no address stays off the internet.
    let guest = || {
        call(
            &app,
            "POST",
            "/restore",
            Value::Null,
            person("liza", false, false),
        )
    };
    assert_eq!(guest().await.0, 403);
    assert_eq!(fake.registered.load(Ordering::Relaxed), 0);
    let (first, other) = tokio::join!(ensure(), ensure());
    assert_eq!(first.0, 200);
    assert_eq!(first.1["url"], other.1["url"]);
    let fixed = publication.origin().unwrap();
    assert_eq!(
        fixed
            .strip_prefix("https://")
            .unwrap()
            .strip_suffix(".hornhoof.org")
            .unwrap()
            .len(),
        14
    );
    assert_eq!(fake.registered.load(Ordering::Relaxed), 1);
    let change = |name: &str| call(&app, "POST", "/", json!({"name":name}), access(false, true));
    assert_eq!(change("bad--name").await.0, 400);
    assert_eq!(change("taken").await.0, 409);
    assert_eq!(publication.origin(), Some(fixed.clone()));
    assert_eq!(change("team-8").await.1["url"], fixture().url());
    assert_eq!(publication.transport().origin(), Some(fixed.clone()));
    assert_eq!(publication.origin(), Some(fixture().url()));
    assert_eq!(guest().await.0, 200);
    // A member uses the address there is and may not give it another.
    let member = |name: &str| {
        let body = json!({ "name": name });
        call(&app, "POST", "/", body, person("liza", false, false))
    };
    assert_eq!(member("team-8").await.0, 200);
    let refused = member("mine").await;
    assert_eq!(
        (refused.0, &refused.1["error"]),
        (403, &json!("Only for the owner"))
    );
    assert_eq!(publication.origin(), Some(fixture().url()));
    fake.no_client.store(true, Ordering::Relaxed);
    assert_eq!(change("other").await.0, 503);
    assert_eq!(publication.origin(), Some(fixture().url()));
    assert_eq!(
        call(&app, "DELETE", "/", Value::Null, access(false, true))
            .await
            .0,
        405
    );
    assert_eq!(publication.transport().origin(), Some(fixed.clone()));
    fake.no_client.store(false, Ordering::Relaxed);
    let after = Publication::new(9817, None);
    let again = routes(fake.clone(), data.vault(Some(15))).layer(Extension(after.clone()));
    assert_eq!(
        call(&again, "POST", "/restore", Value::Null, access(false, true))
            .await
            .0,
        200
    );
    assert_eq!(after.origin(), Some(fixture().url()));
    assert_eq!(after.transport().origin(), Some(fixed));
}

#[tokio::test]
async fn a_rename_answers_before_the_old_name_closes() {
    let (_data, publication, fake, app) = stand();
    let change = |name: &str| {
        let body = json!({ "name": name });
        call(&app, "POST", "/", body, access(true, true))
    };
    assert_eq!(change("first").await.0, 200);
    assert_eq!(change("team-8").await.0, 200);
    tokio::time::pause();
    // To another name, and back to the permanent one.
    for (n, name) in ["other", "first"].into_iter().enumerate() {
        let gone = || {
            let count = |n: &AtomicUsize| n.load(Ordering::Relaxed);
            (count(&fake.closed), count(&fake.released))
        };
        assert_eq!(change(name).await.0, 200);
        assert_eq!(
            publication.origin(),
            Some(format!("https://{name}.hornhoof.org"))
        );
        assert_eq!(gone(), (n, n), "the answer may go through the old name");
        tokio::time::sleep(LEAVE * 2).await;
        assert_eq!(gone(), (n + 1, n + 1));
    }
}

#[tokio::test]
async fn no_key_and_fixed_origin_never_reserve_or_start_a_client() {
    let data = Data::new();
    let fake = Arc::new(Example::default());
    for fixed in [None, Some("https://team.example.test".to_owned())] {
        let app = routes(fake.clone(), data.vault(None))
            .layer(Extension(Publication::new(9488, fixed.clone())));
        let restored = call(&app, "POST", "/restore", Value::Null, access(false, true)).await;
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
            assert_eq!((restored.0, &restored.1["url"]), (200, &json!(url)));
            assert_eq!(code, 409);
        } else {
            assert_eq!(
                (restored.0, &restored.1["error"]),
                (503, &json!(Failure::MISSING_KEY.1))
            );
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
        Store::new(data.0.clone(), 1 << 20)
            .for_slice(SLICE_ID)
            .unwrap(),
        Some(STANDARD.encode([7; 32])),
    );
    // The disk takes nothing: the address cannot be saved.
    disk_takes(&data.0, false);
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
    let running = Running::monitor(publication.clone(), fixture().url(), |_| async {});
    tokio::task::yield_now().await;
    running.shutdown().await;
    assert!(publication.origin().is_none());
    disk_takes(&data.0, true);
}

#[test]
fn the_client_settings_live_in_a_private_directory_and_leftovers_are_swept() {
    use std::os::unix::fs::PermissionsExt;
    let parent = super::super::resources().temp("link-run").unwrap();
    let run_dir = tunnel::run_in(&parent).unwrap();
    let run = run_dir.path().to_path_buf();
    let binding = fixture();
    let file = tunnel::Config::create_in(
        run_dir.try_clone().unwrap(),
        &tunnel::endpoint(),
        &binding,
        9911,
    )
    .unwrap();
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
    tunnel::sweep(&run_dir);
    assert!(!stale.exists());
    assert!(
        !file.path().exists(),
        "the settings of an earlier run are gone too"
    );
    assert!(run.join("keep.toml").exists());
    assert!(run.join("hh-link-dir.toml").is_dir());
}

#[cfg(debug_assertions)]
#[test]
fn an_empty_frpc_path_turns_the_client_off_and_the_default_is_not_taken() {
    use std::ffi::OsStr;
    let default = PathBuf::from("/usr/local/bin/frpc");
    let mut looked = false;
    let off = tunnel::chosen(Some(OsStr::new("")), || {
        looked = true;
        Some(default.clone())
    });
    assert!(off.is_none(), "empty: no client");
    assert!(!looked, "empty: /usr/local/bin/frpc is not looked for");
    assert_eq!(
        tunnel::chosen(None, || Some(default.clone())),
        Some(default.clone())
    );
    let own = PathBuf::from("/opt/frpc");
    assert_eq!(
        tunnel::chosen(Some(OsStr::new("/opt/frpc")), || Some(own.clone())),
        Some(own)
    );
}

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
    // Nothing in the environment chooses another endpoint.
    let endpoint = tunnel::endpoint();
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

#[cfg(unix)]
#[path = "process.rs"]
mod process;
#[path = "scenarios.rs"]
mod scenarios;

#[test]
fn a_binding_sealed_by_the_old_code_still_opens() {
    // state/public-link.sealed.json as the code of be7b9bda wrote it under the key [81; 32].
    let old = r#"{"nonce":[91,243,140,3,254,144,37,155,156,52,67,184],"ciphertext":"8xOw6sfxkvYqlAwJ74BYmWeaO7G5LT+ZGPlLizHSFuzzl5aZoRzVeXKt3dNCxAbSFBpXtI7B5q2E9XcGPzyOg+WnFdGGWw=="}"#;
    let data = Data::new();
    let vault = data.vault(Some(81));
    vault.save(Some(&fixture())).unwrap();
    fs::write(data.0.join("state/public-link.sealed.json"), old).unwrap();
    let binding = vault.load().unwrap().unwrap();
    assert_eq!(
        (binding.name.as_str(), binding.key.as_str()),
        ("team-8", SECRET)
    );
}

#[test]
fn empty_wrap_key_env_falls_back_to_private_key_file() {
    const MARKER: &str = "HORNHOOF_PUBLIC_LINK_KEY_FALLBACK";
    let Some(root) = std::env::var_os(MARKER).map(PathBuf::from) else {
        let data = Data::new();
        let root = data.0.join("key-fallback");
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
            .env("HORNHOOF_LINK_WRAP_KEY", "")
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
    let private = root.join("private");
    fs::create_dir_all(&private).unwrap();
    let expected = STANDARD.encode([42; 32]);
    fs::write(private.join("public-link.key"), &expected).unwrap();
    let key = vault::installation_key(super::super::resources());
    assert_eq!(key.as_deref(), Some(expected.as_str()));
    let vault = Vault::new(
        Store::new(root.join("data"), 1_048_576)
            .for_slice(SLICE_ID)
            .unwrap(),
        key,
    );
    assert!(vault.load().is_ok());
    fs::write(root.join("passed"), []).unwrap();
}

#[tokio::test]
async fn the_tool_shows_and_takes_the_address_the_card_takes() {
    let data = Data::new();
    let publication = Publication::new(9817, None);
    let fake = Arc::new(Example::default());
    let service = Controller::new(fake.clone(), data.vault(Some(15)));
    let ask = |input: Value, captain: bool| {
        let (service, publication) = (service.clone(), publication.clone());
        async move { asked(&service, publication, &input, || captain).await }
    };
    let none = ask(json!({"do": "show"}), false).await;
    assert_eq!(none["done"], "The ship has no public address yet.");
    let refused = ask(json!({"do": "take"}), false).await;
    assert_eq!(
        refused["refused"],
        "A member asked, and this is the captain's."
    );
    assert_eq!(fake.registered.load(Ordering::Relaxed), 0);
    let taken = ask(json!({"do": "take", "name": "team-8"}), true).await;
    let url = fixture().url();
    assert!(taken["done"].as_str().unwrap().contains(&url), "{taken}");
    assert_eq!(publication.origin(), Some(url.clone()));
    let shown = ask(json!({"do": "show"}), false).await;
    assert!(shown["done"].as_str().unwrap().contains(&url), "{shown}");
    assert!(!format!("{taken}{shown}").contains(SECRET));
    let bad = ask(json!({"do": "take", "name": "bad--name"}), true).await;
    assert!(bad["refused"].is_string(), "{bad}");
}
