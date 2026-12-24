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
                return StatusCode::UNAUTHORIZED.into_response();
            }
            (
                [(header::CONTENT_TYPE, "application/x-git-upload-pack-advertisement")],
                "001e# service=git-upload-pack\n0000003f1111111111111111111111111111111111111111 refs/heads/main\n0000",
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
        (record(&good, "", "a"), "Give the branch"),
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

/// Real git, told only by the variables of a line: it asks the vault for the key of that host, and of no
/// other.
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
    let env = env_of(&Record {
        url: "https://git.example/o/r.git".into(),
        branch: "main".into(),
        entry: "ab12".into(),
        aside: None,
        refused: None,
    });
    let fill = |host: &str| {
        let mut git = std::process::Command::new("git");
        git.args(["credential", "fill"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("HORNHOOF_VAULT", &vault)
            .env("HORNHOOF_VAULT_LINE", "of-this-line")
            .envs(
                env.as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| (k, v.as_str().unwrap())),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = git.spawn().unwrap();
        write!(
            child.stdin.take().unwrap(),
            "protocol=https\nhost={host}\n\n"
        )
        .unwrap();
        child.wait_with_output().unwrap()
    };
    let got = fill("git.example");
    let said = String::from_utf8_lossy(&got.stdout);
    assert!(said.contains("username=ship\npassword=good\n"), "{got:?}");
    assert!(!fill("other.example").status.success());
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, "Bearer of-this-line");
    assert_eq!(
        asked[0].1,
        json!({ "name": "ab12", "reason": "git: git.example", "git": true })
    );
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
