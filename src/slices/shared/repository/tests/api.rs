use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, header},
    response::IntoResponse,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{io::Write, process::Stdio};
use tower::ServiceExt;

/// A repository that advertises `main` to the key "good" of the login "ship".
async fn remote() -> String {
    let app = Router::new().route(
        "/repo.git/info/refs",
        get(|headers: HeaderMap| async move {
            let right = format!("Basic {}", STANDARD.encode("ship:good"));
            if headers.get(header::AUTHORIZATION).map(|h| h.as_bytes()) != Some(right.as_bytes()) {
                // git sends a key only to a server that says how.
                let how = [(header::WWW_AUTHENTICATE, "Basic")];
                return (StatusCode::UNAUTHORIZED, how).into_response();
            }
            (
                [(header::CONTENT_TYPE, "application/x-git-upload-pack-advertisement")],
                "001e# service=git-upload-pack\n0000003d1111111111111111111111111111111111111111 refs/heads/main\n0000",
            )
                .into_response()
        }),
    );
    serve(app).await
}

async fn serve(app: Router) -> String {
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    url
}

fn folder(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("hornhoof-repo-{name}-{}", std::process::id()))
}

fn shelf(name: &str) -> SliceStore {
    let data = folder(name);
    Store::new(data, 1_000_000).for_slice(SLICE_ID).unwrap()
}

fn ship(name: &str) -> Router {
    ship_asking(name, |_| None)
}

fn ship_asking(name: &str, accounts: fn(&reqwest::Url) -> Option<String>) -> Router {
    super::super::ensure_catalog();
    let _ = std::fs::remove_dir_all(folder(name));
    let store = shelf(name);
    routes(Ship {
        store: Arc::new(store),
        accounts,
        keys: |entry, reason| {
            assert_eq!(reason, "checking repository 127.0.0.1");
            (entry != "none").then(|| {
                let key = if entry == "wrong" { "bad" } else { "good" };
                ("ship".to_owned(), key.to_owned())
            })
        },
    })
}

async fn ask(app: &Router, method: &str, body: Value) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri("/")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let answer = app.clone().oneshot(request).await.unwrap();
    let status = answer.status().as_u16();
    let bytes = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn saving_asks_the_repository_and_says_what_is_wrong() {
    let url = remote().await;
    let app = ship("save");
    let record = |url: &str, branch: &str, entry: &str| json!({ "url": url, "branch": branch, "entry": entry });
    let good = format!("{url}/repo.git");
    for (sent, why) in [
        (
            record("ssh://x/y", "main", "a"),
            "A link like https://… is needed",
        ),
        (
            record("https://u:p@host/y", "main", "a"),
            "A link like https://… is needed",
        ),
        (
            record("https://git.example/o/a'b", "main", "a"),
            "A link like https://… is needed",
        ),
        (
            record("https://git.example/o/a=b", "main", "a"),
            "A link like https://… is needed",
        ),
        (record(&good, "", "a"), "Give the branch"),
        (record(&good, "--upload-pack=sh", "a"), "Give the branch"),
        (
            record(&good, "main", "none"),
            "Choose a vault entry with the key",
        ),
        (
            record(&good, "main", "wrong"),
            "The key does not fit the repository",
        ),
        (
            record(&good, "dev", "a"),
            "The repository has no such branch",
        ),
        (
            record(&format!("{url}/other"), "main", "a"),
            "Repository not found: check the link and the key's permissions",
        ),
    ] {
        let (status, said) = ask(&app, "PUT", sent).await;
        assert_eq!((status, said["error"].as_str()), (422, Some(why)));
    }
    assert_eq!(ask(&app, "GET", json!(null)).await, (200, json!({})));
    let saved = record(&format!("{good}/"), "main", "a");
    assert_eq!(ask(&app, "PUT", saved).await.0, 200);
    assert_eq!(
        ask(&app, "GET", json!(null)).await.1,
        record(&good, "main", "a")
    );
}

#[tokio::test]
async fn an_unreadable_record_is_an_error_and_not_no_repository() {
    let app = ship("broken");
    shelf("broken").write_json(RECORD, &"not a record").unwrap();
    let (status, said) = ask(&app, "GET", json!(null)).await;
    assert_eq!(
        (status, said["error"].as_str()),
        (500, Some("Could not read the repository"))
    );
}

/// Real git, told only by the variables of a line and the settings they name: it asks the vault for the key of
/// that host, and of no other.
#[tokio::test(flavor = "multi_thread")]
async fn git_of_a_line_takes_the_key_from_the_vault_when_it_asks() {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    let vault = serve(Router::new().route(
        "/take",
        axum::routing::post(move |headers: HeaderMap, body: String| async move {
            let line = headers[header::AUTHORIZATION].to_str().unwrap().to_owned();
            seen.lock()
                .unwrap()
                .push((line, serde_json::from_str::<Value>(&body).unwrap()));
            "username=ship\npassword=good\n"
        }),
    ))
    .await;
    let record = |url: &str, entry: &str| Record {
        url: url.into(),
        branch: "main".into(),
        entry: entry.into(),
        aside: None,
        refused: None,
    };
    let records = [
        record("https://git.example/o/r.git", "ab12"),
        record("https://git.example/o/design.git", "cd34"),
    ];
    let here = record(&format!("{}/repo.git", remote().await), "ef56");
    let (mut env, settings) = env_of(&json!(records[0]), records.iter().chain([&here]));
    let _ = std::fs::remove_dir_all(folder("git"));
    std::fs::create_dir_all(folder("git")).unwrap();
    let (config, token) = (folder("git").join("config"), folder("git").join("token"));
    std::fs::write(&config, settings).unwrap();
    std::fs::write(&token, "of-this-line").unwrap();
    include(&mut env, config.to_str().unwrap());
    // A helper of the agent's own that keeps in a plain file every key git was let in with.
    let (global, stored) = (folder("git").join("global"), folder("git").join("stored"));
    let store = format!(
        "[credential]\n\thelper = store --file=\"{}\"\n",
        stored.display()
    );
    std::fs::write(&global, store).unwrap();
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        git.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_GLOBAL", &global)
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("HORNHOOF_VAULT", &vault)
            .env("HORNHOOF_VAULT_LINE_FILE", &token)
            .envs(
                env.as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k, v.as_str().unwrap())),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        git
    };
    let fill = |host: &str, path: &str| {
        let mut child = git(&["credential", "fill"]).spawn().unwrap();
        write!(
            child.stdin.take().unwrap(),
            "protocol=https\nhost={host}\npath={path}\n\n"
        )
        .unwrap();
        child.wait_with_output().unwrap()
    };
    let got = fill("git.example", "o/r.git");
    let said = String::from_utf8_lossy(&got.stdout);
    assert!(said.contains("username=ship\npassword=good\n"), "{got:?}");
    assert!(!fill("other.example", "o/r.git").status.success());
    // Anything else of the host is asked with the first record's key; an address with or without `.git`.
    for path in ["o/other.git", "o/design", "o/design.git/info/lfs"] {
        assert!(fill("git.example", path).status.success(), "{path}");
    }
    let listed = git(&["ls-remote", &here.url]).output().unwrap();
    assert!(
        String::from_utf8_lossy(&listed.stdout).ends_with("refs/heads/main\n"),
        "{listed:?}"
    );
    // git offers a key that let it in to every helper it still has.
    assert!(!stored.exists(), "the agent's own helper was given the key");
    let asked = asked.lock().unwrap();
    let names: Vec<_> = asked
        .iter()
        .map(|a| a.1["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ab12", "ab12", "cd34", "cd34", "ef56"]);
    assert_eq!(asked[0].0, "Bearer of-this-line");
    assert_eq!(
        asked[0].1,
        json!({ "name": "ab12", "reason": "git: git.example", "git": true })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn git_helper_sends_exact_vault_entry_names_without_shell_expansion() {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    let vault = serve(Router::new().route(
        "/take",
        axum::routing::post(move |body: String| async move {
            seen.lock()
                .unwrap()
                .push(serde_json::from_str::<Value>(&body).unwrap());
            "username=ship\npassword=good\n"
        }),
    ))
    .await;
    let record = |url: &str, entry: &str| Record {
        url: url.into(),
        branch: "main".into(),
        entry: entry.into(),
        aside: None,
        refused: None,
    };
    let records = [
        record("https://git.example/o/a.git", "company-repo"),
        record("https://git.example/o/b.git", "Ключ GitHub"),
        record("https://git.example/o/c.git", "O'Reilly $HOME"),
    ];
    let (mut env, settings) = env_of(&json!(records[0]), records.iter());
    let dir = folder("git-names");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (config, token) = (dir.join("config"), dir.join("token"));
    std::fs::write(&config, settings).unwrap();
    std::fs::write(&token, "of-this-line").unwrap();
    include(&mut env, config.to_str().unwrap());
    for path in ["o/a.git", "o/b.git", "o/c.git"] {
        let mut child = std::process::Command::new("git")
            .args(["credential", "fill"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/should-not-expand")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("HORNHOOF_VAULT", &vault)
            .env("HORNHOOF_VAULT_LINE_FILE", &token)
            .envs(
                env.as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k, v.as_str().unwrap())),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        write!(
            child.stdin.take().unwrap(),
            "protocol=https\nhost=git.example\npath={path}\n\n"
        )
        .unwrap();
        let got = child.wait_with_output().unwrap();
        assert!(got.status.success(), "{path}: {got:?}");
    }
    let asked = asked.lock().unwrap();
    let names: Vec<_> = asked
        .iter()
        .map(|body| body["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["company-repo", "Ключ GitHub", "O'Reilly $HOME"]);
}

#[tokio::test]
async fn commits_are_made_by_the_account_of_the_key() {
    let hub = Router::new().route(
        "/user",
        get(|headers: HeaderMap| async move {
            assert_eq!(headers[header::AUTHORIZATION], "Bearer good");
            Json(json!({ "login": "mira", "id": 7 }))
        }),
    );
    // The stub stands where the repository does.
    let hub = serve(hub).await;
    let url = remote().await;
    static HUB: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HUB.set(format!("{hub}/user")).unwrap();
    let app = ship_asking("author", |_| HUB.get().cloned());
    let record = json!({ "url": format!("{url}/repo.git"), "branch": "main", "entry": "a" });
    assert_eq!(ask(&app, "PUT", record).await.0, 200);
    let env = with_author(json!({}), account_of(&shelf("author")));
    for (name, value) in [
        ("GIT_AUTHOR_NAME", "mira"),
        ("GIT_AUTHOR_EMAIL", "7+mira@users.noreply.github.com"),
        ("GIT_COMMITTER_NAME", "mira"),
        ("GIT_COMMITTER_EMAIL", "7+mira@users.noreply.github.com"),
    ] {
        assert_eq!(env[name], value, "{env}");
    }
}

#[test]
fn what_the_ship_told_signs_and_else_hornhoof_does() {
    let env = with_author(json!({}), None);
    assert_eq!(env["GIT_AUTHOR_EMAIL"], "hornhoof@localhost");
    let _ = ship("told");
    let store = shelf("told");
    let told = json!({ "url": null, "name": "mira", "email": "7+mira@users.noreply.github.com" });
    store.write_json(AUTHOR, &told).unwrap();
    let signs = account_of(&store).unwrap();
    assert_eq!(signs.0, "mira");
}

#[tokio::test]
async fn a_department_keeps_a_repository_of_its_own_on_the_ship_or_at_an_address() {
    let url = remote().await;
    let _ = ship("departments");
    let ship = Ship {
        store: Arc::new(shelf("departments")),
        accounts: |_| None,
        keys: |_, _| Some(("ship".to_owned(), "good".to_owned())),
    };
    let record = |url: &str| Record {
        url: url.to_owned(),
        branch: "main".to_owned(),
        entry: "a".to_owned(),
        aside: None,
        refused: None,
    };
    // On the ship it starts on main, whatever branch was named.
    let on_ship = Record {
        branch: "dev".to_owned(),
        ..record("")
    };
    assert!(name(&ship, "d-1", on_ship).await.is_ok());
    // No entry, none put in; the same address keeps the one it had.
    let keyless = |url: &str| Record {
        entry: String::new(),
        ..record(url)
    };
    let private = "https://git.example/o/private.git";
    let master = Record {
        branch: "master".to_owned(),
        ..keyless(private)
    };
    assert!(name(&ship, "d-4", master).await.is_ok_and(|k| k));
    let good = format!("{url}/repo.git");
    assert!(name(&ship, "d-2", record(&good)).await.is_ok());
    assert!(name(&ship, "d-2", keyless(&good)).await.is_ok_and(|k| !k));
    // A new address with no key leaves the one that works.
    assert!(name(&ship, "d-2", keyless(private)).await.is_ok_and(|k| k));
    let nothing = format!("{url}/other");
    assert!(name(&ship, "d-3", record(&nothing)).await.is_err());
    let asked = |input: Value| {
        source_in(&ship.store, &input, || {
            Some(json!([
                { "id": "d-1", "name": "Sales", "agentIds": [] },
                { "id": "d-2", "name": "Marketing", "agentIds": ["mira"] },
            ]))
        })
        .unwrap()
    };
    let kept = json!({ "url": "", "branch": "main", "entry": "", "department": "d-1" });
    assert_eq!(asked(json!({ "department": "d-1" })), kept);
    assert_eq!(asked(json!({ "agent": "mira" }))["url"], good.as_str());
    // A department with none of its own, and an agent of no department, work in the ship's.
    assert_eq!(asked(json!({ "department": "d-3" })), json!({}));
    assert_eq!(asked(json!({ "agent": "zed" })), json!({}));
    let started = asked(json!({ "department": "d-4" }));
    assert_eq!(
        (&started["url"], &started["branch"]),
        (&json!(""), &json!("main"))
    );
    let all = asked(json!({ "all": true }));
    assert_eq!(all["departments"]["d-2"]["name"], "Marketing");
}

#[tokio::test]
async fn the_tool_saves_what_the_page_saves_and_names_a_missing_record() {
    super::super::ensure_catalog();
    let url = format!("{}/repo.git", remote().await);
    let _ = std::fs::remove_dir_all(folder("tool"));
    let ship = Ship {
        store: Arc::new(shelf("tool")),
        accounts: |_| None,
        keys: |entry, _| (entry == "id1").then(|| ("ship".to_owned(), "good".to_owned())),
    };
    let ids = |name: &str| (name == "GitHub").then(|| "id1".to_owned());
    let ask = json!({ "url": url, "key": "GitHub" });
    let lost = json!({ "url": url, "key": "Nothing" });
    let lost = connected(&ship, &lost, "", ids).await;
    assert_eq!(
        lost["refused"],
        "There is no record named \"Nothing\" in the vault."
    );
    let done = connected(&ship, &ask, "", ids).await;
    assert_eq!(
        done["done"],
        format!("The ship's repository is {url}, branch main.")
    );
    let record = json!({ "url": url, "branch": "main", "entry": "id1" });
    assert_eq!(kept(&ship.store), Some(record.clone()));
    // It is told, and no key is in it.
    let seen = connected(&ship, &json!({}), "", ids).await;
    assert_eq!(seen["done"], record.to_string());
    assert!(!seen.to_string().contains("good"));
}
