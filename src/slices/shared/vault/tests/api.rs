use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

/// A vault over folders of its own, and the text of everything it wrote in the data folder.
struct Ship {
    data: std::path::PathBuf,
    app: Router,
    /// The private folder lives as long as the ship.
    _secret: super::super::TempDir,
}

impl Ship {
    fn new(name: &str) -> Self {
        let data =
            std::env::temp_dir().join(format!("hornhoof-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        super::super::ensure_catalog();
        let store = Store::new(data.clone(), 2_000_000)
            .for_slice(SLICE_ID)
            .unwrap();
        let secret = super::super::resources().temp("vault").unwrap();
        let app = routes(Arc::new(Vault::new(store, secret.try_clone().ok())));
        Self {
            data,
            app,
            _secret: secret,
        }
    }

    fn written(&self) -> String {
        std::fs::read_to_string(self.data.join(BOOK)).unwrap_or_default()
    }

    async fn ask(&self, method: &str, uri: &str, body: Value) -> (u16, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(match body {
                Value::Null => Body::empty(),
                body => Body::from(body.to_string()),
            })
            .unwrap();
        let answer = self.app.clone().oneshot(request).await.unwrap();
        let status = answer.status().as_u16();
        let bytes = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }
}

fn entry(name: &str, secret: &str) -> Value {
    json!({ "name": name, "site": "github.com", "login": "ship", "secret": secret })
}

#[tokio::test]
async fn a_secret_is_sealed_and_never_shown_again() {
    let ship = Ship::new("sealed");
    let (status, added) = ship
        .ask("POST", "/", entry("GitHub", "ghp_first-secret"))
        .await;
    assert_eq!(status, 200);
    let (_, list) = ship.ask("GET", "/", Value::Null).await;
    assert_eq!(list["entries"], json!([added]));
    for said in [added.to_string(), list.to_string(), ship.written()] {
        assert!(!said.contains("ghp_first-secret"), "{said}");
    }
    assert!(added.get("secret").is_none());

    // A change with no secret keeps the sealed one; a new one replaces it.
    let id = added["id"].as_str().unwrap().to_owned();
    let kept = |ship: &Ship| {
        let book: Value = serde_json::from_str(&ship.written()).unwrap();
        book["entries"][0]["secret"].as_str().unwrap().to_owned()
    };
    let first = kept(&ship);
    let at = format!("/{id}");
    assert_eq!(ship.ask("PUT", &at, entry("Git", "")).await.0, 200);
    assert_eq!(kept(&ship), first);
    assert_eq!(ship.ask("PUT", &at, entry("Git", "second")).await.0, 200);
    assert_ne!(kept(&ship), first);
}

#[tokio::test]
async fn names_are_one_of_a_kind_and_the_log_outlives_the_entry() {
    let ship = Ship::new("log");
    let (_, one) = ship.ask("POST", "/", entry("Почта", "a")).await;
    assert_eq!(ship.ask("POST", "/", entry("почта", "b")).await.0, 422);
    assert_eq!(ship.ask("POST", "/", entry("Другая", "")).await.0, 422);
    let at = format!("/{}", one["id"].as_str().unwrap());
    assert_eq!(ship.ask("PUT", &at, entry("Почта", "")).await.0, 200);
    assert_eq!(ship.ask("DELETE", &at, Value::Null).await.0, 200);
    assert_eq!(ship.ask("DELETE", &at, Value::Null).await.0, 404);
    let (_, log) = ship.ask("GET", &format!("{at}/log"), Value::Null).await;
    let kinds: Vec<&str> = log["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["removed", "changed", "created"]);
    let (_, list) = ship.ask("GET", "/", Value::Null).await;
    assert_eq!(list["entries"], json!([]));
}

#[tokio::test]
async fn a_text_for_a_record_has_names_in_place_of_secrets() {
    let ship = Ship::new("named");
    let added = ship.ask("POST", "/", entry("GitHub", "ghp_first-secret"));
    assert_eq!(added.await.0, 200);
    let store = Store::new(ship.data.clone(), 2_000_000)
        .for_slice(SLICE_ID)
        .unwrap();
    let vault = Vault::new(store, ship._secret.try_clone().ok());
    let said = vault.named("echo ghp_first-secret | wc -c").unwrap();
    assert_eq!(said, "echo [GitHub] | wc -c");
}

#[test]
fn a_full_log_loses_its_oldest_takings_only() {
    let data = std::env::temp_dir().join(format!("hornhoof-vault-full-{}", std::process::id()));
    let store = Store::new(data, 8_000_000).for_slice(SLICE_ID).unwrap();
    let vault = Vault::new(store, None);
    let kept = vault.change(|book| {
        book.log = vec![line("a", "created"), line("a", "taken")];
        book.log.extend((0..MAX_LOG).map(|_| line("b", "taken")));
        Ok(())
    });
    assert!(kept.is_ok());
    let log = vault.book().ok().unwrap().log;
    assert_eq!(log.len(), MAX_LOG);
    assert_eq!(
        (log[0].kind.as_str(), log[1].entry.as_str()),
        ("created", "b")
    );
}
