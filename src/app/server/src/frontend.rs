//! A cached shell can outlive a hashed bundle during an in-place upgrade.
use axum::{
    body::{Body, to_bytes},
    http::{HeaderValue, Method, Request, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use percent_encoding::percent_decode_str;
use std::path::{Component, Path};
use tower::ServiceExt;
use tower_http::services::ServeDir;

fn entry(path: &str) -> bool {
    path.strip_prefix("/assets/index-")
        .and_then(|rest| rest.strip_suffix(".js"))
        .is_some_and(|hash| {
            (6..=48).contains(&hash.len())
                && hash
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        })
}

async fn file(files: ServeDir, req: Request<Body>) -> Response {
    match files.oneshot(req).await {
        Ok(res) => res.into_response(),
        Err(never) => match never {},
    }
}

/// Direct navigation and refresh for the screens in the web host's address.ts.
/// A missing static file or API route must never receive the app shell.
fn screen(path: &str) -> bool {
    let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        ["tasks" | "chat" | "crew" | "dashboard" | "settings" | "about" | "vault" | "invite"] => {
            true
        }
        ["tasks" | "chat" | "crew" | "bridge", id]
        | ["chat" | "crew" | "bridge", id, "terminal"]
        | ["chat", "group" | "connect", id]
        | ["crew", "subscriptions" | "devices", id] => !id.is_empty(),
        ["settings", "docker"] => true,
        _ => false,
    }
}

/// The core's programs lie among the web files so that a release carries them, and its code is closed.
/// The path is read as `ServeDir` reads it: decoded, without empty and `.` parts.
fn core(path: &str) -> bool {
    Path::new(&*percent_decode_str(path).decode_utf8_lossy())
        .components()
        .find_map(|part| match part {
            Component::Normal(name) => Some(name.eq_ignore_ascii_case("aicore")),
            _ => None,
        })
        == Some(true)
}

pub async fn serve(files: ServeDir, mut request: Request<Body>) -> Response {
    if core(request.uri().path()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if matches!(*request.method(), Method::GET | Method::HEAD) && screen(request.uri().path()) {
        *request.uri_mut() = Uri::from_static("/index.html");
    }
    let path = request.uri().path();
    let shell = matches!(path, "/" | "/index.html");
    let recover = entry(path) && request.method() == "GET";
    // Every file there carries the hash of its content in its name.
    let hashed = path.starts_with("/assets/");
    if shell {
        request.headers_mut().remove(header::IF_MODIFIED_SINCE);
        request.headers_mut().remove(header::IF_NONE_MATCH);
    }
    let mut response = file(files, request).await;
    if recover && response.status() == StatusCode::NOT_FOUND {
        // A previous installer shipped cacheable HTML. Preserve invitation and
        // login fragments locally, and allow just one recovery navigation.
        response = (
            [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
            r#"if (location.origin === new URL(import.meta.url).origin) {
                if (!history.state?.hhRecovering) {
                    history.replaceState({ ...history.state, hhRecovering: true }, "");
                    location.reload();
                } else {
                    const node = document.querySelector(".hh-center");
                    if (node) node.textContent = "Hornhoof could not load. Check the installation and reload.";
                }
            }"#,
        ).into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    } else if shell
        || !(response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED)
    {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    } else if hashed {
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    response
}

pub async fn readiness(files: Option<ServeDir>) -> Response {
    let Some(files) = files else {
        return "ok".into_response();
    };
    let unavailable = (
        StatusCode::SERVICE_UNAVAILABLE,
        "index.html or application bundle unavailable",
    );
    let html = file(
        files.clone(),
        Request::get("/index.html").body(Body::empty()).unwrap(),
    )
    .await;
    if !html.status().is_success() {
        return unavailable.into_response();
    }
    let Ok(bytes) = to_bytes(html.into_body(), 1024 * 1024).await else {
        return unavailable.into_response();
    };
    let source = String::from_utf8_lossy(&bytes);
    let Some(asset) = source
        .split("<script")
        .skip(1)
        .filter_map(|tag| {
            let (_, attr) = tag.split_once("src=\"")?;
            attr.split_once('"').map(|(url, _)| url)
        })
        .find(|src| entry(src))
    else {
        return unavailable.into_response();
    };
    let asset = file(files, Request::head(asset).body(Body::empty()).unwrap()).await;
    if asset.status().is_success()
        && asset
            .headers()
            .get(header::CONTENT_LENGTH)
            .is_some_and(|n| n != "0")
    {
        "ok".into_response()
    } else {
        unavailable.into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn nothing_of_the_core_is_handed_out() {
        let dist = std::env::temp_dir().join(format!("hh-dist-{}", std::process::id()));
        std::fs::create_dir_all(dist.join("aicore/adapters")).unwrap();
        std::fs::write(dist.join("aicore/app-server"), "closed").unwrap();
        std::fs::write(dist.join("aicore/adapters/channel-slack"), "closed").unwrap();
        std::fs::write(dist.join("open.txt"), "open").unwrap();
        let get = async |path: &str| {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let answer = serve(ServeDir::new(&dist), request).await;
            let status = answer.status();
            (status, to_bytes(answer.into_body(), 1024).await.unwrap())
        };
        for path in [
            "/aicore",
            "/aicore/app-server",
            "/aicore/adapters/channel-slack",
            "//aicore/app-server",
            "/./aicore/app-server",
            "/%61icore/app-server",
            "/aicore%2Fapp-server",
            "/%2E/AICore/app-server",
        ] {
            let (status, body) = get(path).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert!(body.is_empty(), "{path}");
        }
        assert_eq!(get("/open.txt").await.1, "open");
        std::fs::remove_dir_all(dist).unwrap();
    }
}
