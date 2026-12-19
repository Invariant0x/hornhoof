use app_core::access::Access;
use axum::{
    Extension, Json, Router,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use serde_json::json;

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

fn local_owner(access: Access) -> Result<(), StatusCode> {
    let actor = access.user.ok_or(StatusCode::UNAUTHORIZED)?;
    if access.external || !actor.owner {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

async fn storage(Extension(access): Extension<Access>) -> Result<Response, StatusCode> {
    local_owner(access)?;
    let data =
        tokio::task::spawn_blocking(|| app_platform::storage::Store::configured().pressure())
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(data)).into_response())
}

async fn limits(Extension(access): Extension<Access>) -> Result<Response, StatusCode> {
    local_owner(access)?;
    let data = installation(|key| std::env::var(key).ok());
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(data)).into_response())
}

// Members need the server version for support, but never the identity or
// resources of the host. Keep this response independent of the environment.
async fn version(Extension(access): Extension<Access>) -> Result<Response, StatusCode> {
    access.user.ok_or(StatusCode::UNAUTHORIZED)?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(json!({"version":VERSION})),
    )
        .into_response())
}

pub(super) fn router() -> Router {
    Router::new()
        .route("/", get(limits))
        .route("/version", get(version))
        .route("/storage", get(storage))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::access::Principal;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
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

    #[tokio::test]
    async fn only_local_owner_can_read_installation() {
        assert_eq!(
            get_as("/", None, false).await.status(),
            StatusCode::UNAUTHORIZED
        );
        for (owner, external) in [(true, true), (false, true), (false, false)] {
            assert_eq!(
                get_as("/", Some(owner), external).await.status(),
                StatusCode::FORBIDDEN
            );
        }
        let response = get_as("/", Some(true), false).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
    }

    #[tokio::test]
    async fn version_for_members_contains_no_host_details() {
        assert_eq!(
            get_as("/version", None, false).await.status(),
            StatusCode::UNAUTHORIZED
        );
        let reply = get_as("/version", Some(false), true).await;
        assert_eq!(reply.status(), StatusCode::OK);
        let body = to_bytes(reply.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            json!({"version":env!("CARGO_PKG_VERSION")})
        );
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
        assert_eq!(installation(|_| None), Installation::default());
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

    #[tokio::test]
    async fn the_slice_only_reads_it_never_changes_limits_or_runs_anything() {
        for path in ["/", "/version", "/storage"] {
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
