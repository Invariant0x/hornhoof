use app_core::access::{Access, Principal};
use app_platform::operations::OperationError;
use app_platform::{operations::call, tools::allowed};
use axum::{
    Extension, Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Installation {
    instance: Option<String>,
    machine: Option<String>,
    cpu_percent: Option<u8>,
    ram_percent: Option<u8>,
    quota_bytes: Option<u64>,
}

// Match the launcher's instance grammar. This is the only string that
// may appear in a copyable shell command. A machine label is display-only.
fn safe_instance(name: &str) -> bool {
    name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn installation(get: impl Fn(&str) -> Option<String>) -> Installation {
    let number = |key| {
        get(key)
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
    };
    let percent = |key| {
        number(key)
            .filter(|n| (10..=100).contains(n))
            .map(|n| n as u8)
    };
    Installation {
        instance: get("HORNHOOF_INSTANCE").filter(|name| safe_instance(name)),
        machine: get("HORNHOOF_MACHINE_NAME").filter(|s| {
            !s.trim().is_empty()
                && s.chars().count() <= 160
                && !s.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        }),
        cpu_percent: percent("HORNHOOF_CPU_PERCENT"),
        ram_percent: percent("HORNHOOF_RAM_PERCENT"),
        // Use the exact byte quota, including older fractional-GiB quotas.
        // Do not turn an unavailable value into an apparent default.
        quota_bytes: number("APP_DATA_QUOTA_BYTES").filter(|n| (1..=(1_u64 << 53) - 1).contains(n)),
    }
}

fn captain(access: Access) -> Result<(), StatusCode> {
    app_platform::access::captain(Some(Extension(access)))
        .map(drop)
        .map_err(|(status, _)| status)
}

/// F96: the version that is offered and the owner's checkbox; `null` where the image takes no versions.
async fn update(Extension(access): Extension<Access>) -> Result<Response, StatusCode> {
    captain(access)?;
    Ok(Json(app_platform::ports::update::status()).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    auto: Option<bool>,
    #[serde(default)]
    install: bool,
    /// Ask the releases now; the answer comes when they have answered.
    #[serde(default)]
    check: bool,
}

async fn choose(
    Extension(access): Extension<Access>,
    Json(choice): Json<Choice>,
) -> Result<StatusCode, StatusCode> {
    captain(access)?;
    chosen(choice).await
}

async fn chosen(choice: Choice) -> Result<StatusCode, StatusCode> {
    if choice.check && !app_platform::ports::update::check().await {
        return Err(StatusCode::BAD_GATEWAY);
    }
    if let Some(auto) = choice.auto {
        app_platform::ports::update::set_auto(auto).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    }
    if choice.install {
        app_platform::ports::update::install_now();
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The tool `repository`: the ship's repository is its slice's, which cannot ask the crew for the right itself
/// without a ring of calls, so the right is asked here.
pub(super) fn repository(who: &Principal, input: Value) -> Result<Value, OperationError> {
    if !allowed(call(
        "shared/crew",
        who,
        "may",
        json!({}),
        super::resources(),
    )) {
        return Ok(json!({ "refused": app_platform::tools::NOT_A_MEMBERS }));
    }
    app_platform::operations::call(
        "shared/repository",
        who,
        "connect",
        input,
        super::resources(),
    )
}

/// The tool `settings`, for `operations.rs`: the update card of the settings page. Blocks.
pub(super) fn tool(who: &Principal, input: &Value) -> Value {
    let may = || {
        allowed(call(
            "shared/crew",
            who,
            "may",
            json!({}),
            super::resources(),
        ))
    };
    app_platform::tools::waited(asked(input, may, app_platform::ports::update::status))
}

async fn asked(
    input: &Value,
    may: impl Fn() -> bool,
    status: impl Fn() -> Option<app_platform::update::Status>,
) -> Value {
    // The page's update card is the captain's, and so is all of this.
    if !may() {
        return json!({ "refused": app_platform::tools::NOT_A_MEMBERS });
    }
    let act = input["do"].as_str().unwrap_or_default();
    if act == "version" {
        // As the page's «check»: the releases are asked now.
        let check = Choice {
            auto: None,
            install: false,
            check: true,
        };
        if chosen(check).await.is_err() {
            return json!({ "refused": "The list of versions cannot be had now." });
        }
        return match status() {
            Some(status) => json!({ "done": json!(status).to_string() }),
            None => json!({ "refused": "This installation takes no new versions." }),
        };
    }
    let on = input["on"].as_bool();
    let (choice, done) = match (act, on) {
        ("install", _) => {
            let Some(status) = status().filter(|status| status.available.is_some()) else {
                return json!({ "refused": "There is no newer version to install: see version." });
            };
            if status.full_install {
                return json!({ "refused": "This version needs a full install: run the install line again." });
            }
            let choice = Choice {
                auto: None,
                install: true,
                check: false,
            };
            (choice, "The new version is being installed.")
        }
        ("auto", Some(on)) => {
            let choice = Choice {
                auto: Some(on),
                install: false,
                check: false,
            };
            let done = match on {
                true => "New versions are now taken by themselves.",
                false => "New versions are no longer taken by themselves.",
            };
            (choice, done)
        }
        _ => return json!({ "refused": "Not accepted: auto takes on." }),
    };
    match chosen(choice).await {
        Ok(_) => json!({ "done": done }),
        Err(_) => json!({ "refused": "The ship could not save it." }),
    }
}

async fn limits(Extension(access): Extension<Access>) -> Result<Response, StatusCode> {
    captain(access)?;
    // Only what resources.json grants this slice; a value that is unset or not text reads as `None`.
    let data = installation(|key| super::resources().env(key).ok().flatten());
    Ok(Json(data).into_response())
}

// Members need the server version for support, but never the identity or
// resources of the host. Keep this response independent of the environment.
async fn version(Extension(access): Extension<Access>) -> Result<Response, StatusCode> {
    access.user.ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(json!({"version":VERSION})).into_response())
}

pub(super) fn router() -> Router {
    Router::new()
        .route("/", get(limits))
        .route("/version", get(version))
        .route("/update", get(update).post(choose))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header},
    };
    use std::sync::Arc;
    use tower::ServiceExt;

    fn access(owner: Option<bool>, external: bool) -> Access {
        Access {
            user: owner.map(|owner| Principal {
                id: "person".into(),
                name: String::new(),
                email: String::new(),
                owner,
            }),
            external,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        }
    }
    async fn get_as(path: &str, owner: Option<bool>, external: bool) -> Response {
        router()
            .layer(Extension(access(owner, external)))
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[test]
    fn allowlist_reads_only_installer_metadata_and_preserves_exact_quota() {
        let data = installation(|key| {
            Some(
                match key {
                    "HORNHOOF_INSTANCE" => "studio-3",
                    "HORNHOOF_MACHINE_NAME" => "MacBook Air",
                    "HORNHOOF_CPU_PERCENT" => "10",
                    "HORNHOOF_RAM_PERCENT" => "100",
                    "APP_DATA_QUOTA_BYTES" => "21474836481",
                    _ => panic!("unexpected variable"),
                }
                .into(),
            )
        });
        assert_eq!(
            serde_json::to_value(data).unwrap(),
            json!({
              "instance":"studio-3","machine":"MacBook Air","cpuPercent":10,"ramPercent":100,"quotaBytes":21474836481u64
            })
        );
    }

    #[test]
    fn invalid_values_are_not_exposed_or_clamped() {
        for bad in [
            "",
            "7bad",
            "-ship",
            "ship-",
            "a--b",
            "k-1\n",
            "A",
            "x y",
            "x;$PATH",
            "$(pwd)",
            "123456789012345678901234567890123",
        ] {
            assert!(!safe_instance(bad));
        }
        assert!(safe_instance("a"));
        assert!(safe_instance("a1234567890123456789012345678901"));
        let data = installation(|key| {
            Some(
                match key {
                    "HORNHOOF_CPU_PERCENT" => "9",
                    "HORNHOOF_RAM_PERCENT" => "101",
                    "APP_DATA_QUOTA_BYTES" => "18446744073709551616",
                    _ => "bad\n",
                }
                .into(),
            )
        });
        assert_eq!(data, Installation::default());
    }

    #[test]
    fn without_installer_data_the_owner_gets_nulls_not_defaults() {
        assert_eq!(
            serde_json::to_value(installation(|_| None)).unwrap(),
            json!({"instance":null,"machine":null,"cpuPercent":null,"ramPercent":null,"quotaBytes":null})
        );
    }

    /// Who may read what, for every kind of caller: nobody, a member here, a member through the link,
    /// an owner through the link, and the owner here.
    const CALLERS: [(Option<bool>, bool); 5] = [
        (None, false),
        (Some(false), false),
        (Some(false), true),
        (Some(true), true),
        (Some(true), false),
    ];

    #[tokio::test]
    async fn installation_and_updates_are_for_the_owner_only() {
        let forbidden = [
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::FORBIDDEN,
        ];
        for path in ["/", "/update"] {
            for ((owner, external), refused) in CALLERS.into_iter().zip(forbidden) {
                let status = get_as(path, owner, external).await.status();
                assert_eq!(status, refused, "{path} for {owner:?}, external {external}");
            }
        }
        // Choosing a version is refused to the same callers.
        for ((owner, external), refused) in CALLERS.into_iter().zip(forbidden) {
            let request = Request::post("/update")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap();
            let reply = router()
                .layer(Extension(access(owner, external)))
                .oneshot(request)
                .await
                .unwrap();
            assert_eq!(
                reply.status(),
                refused,
                "POST /update for {owner:?}, external {external}"
            );
        }
        // A list of releases that cannot be had is refused, never answered as checked.
        let request = Request::post("/update")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"check":true}"#))
            .unwrap();
        let reply = router()
            .layer(Extension(access(Some(true), false)))
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(reply.status(), StatusCode::BAD_GATEWAY);
        // The installation is read without touching the data directory, so the owner is asked over HTTP.
        let response = get_as("/", Some(true), false).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    /// No folder of updates in a test: nothing can be had, and nothing is asked of any releases.
    #[tokio::test]
    async fn the_tool_keeps_the_pages_rules() {
        let ask = |input: Value, may: bool| async move {
            asked(&input, || may, app_platform::ports::update::status).await
        };
        let version = ask(json!({ "do": "version" }), true).await;
        assert_eq!(
            version["refused"],
            "The list of versions cannot be had now."
        );
        for input in [
            json!({ "do": "version" }),
            json!({ "do": "install" }),
            json!({ "do": "auto", "on": false }),
        ] {
            let refused = ask(input, false).await;
            assert_eq!(
                refused["refused"],
                "A member asked, and this is the captain's."
            );
        }
        let none = ask(json!({ "do": "install" }), true).await;
        assert!(none["refused"].is_string(), "{none}");
        let full = asked(
            &json!({ "do": "install" }),
            || true,
            || {
                Some(app_platform::update::Status {
                    available: Some("3.0.0".into()),
                    full_install: true,
                    ..Default::default()
                })
            },
        )
        .await;
        assert_eq!(
            full["refused"],
            "This version needs a full install: run the install line again."
        );
        let auto = ask(json!({ "do": "auto", "on": true }), true).await;
        assert_eq!(auto["refused"], "The ship could not save it.");
        assert!(ask(json!({ "do": "auto" }), true).await["refused"].is_string());
    }

    #[tokio::test]
    async fn the_version_is_for_anyone_signed_in_and_says_nothing_else() {
        for (owner, external) in CALLERS {
            let reply = get_as("/version", owner, external).await;
            if owner.is_none() {
                assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
                continue;
            }
            assert_eq!(
                reply.status(),
                StatusCode::OK,
                "{owner:?}, external {external}"
            );
            let body = to_bytes(reply.into_body(), 1024).await.unwrap();
            let value = serde_json::from_slice::<serde_json::Value>(&body).unwrap();
            assert_eq!(
                value,
                json!({"version":env!("CARGO_PKG_VERSION")}),
                "{owner:?}, external {external}"
            );
        }
    }

    #[tokio::test]
    async fn the_slice_only_reads_it_never_changes_limits_or_runs_anything() {
        for path in ["/", "/version"] {
            for method in ["POST", "PUT", "PATCH", "DELETE"] {
                let response = router()
                    .layer(Extension(access(Some(true), false)))
                    .oneshot(
                        Request::builder()
                            .method(method)
                            .uri(path)
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(
                    response.status(),
                    StatusCode::METHOD_NOT_ALLOWED,
                    "{method} {path}"
                );
            }
        }
    }
}
