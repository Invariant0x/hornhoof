//! A cached shell can outlive a hashed bundle during an in-place upgrade.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::{IntoResponse, Response},
};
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

pub async fn serve(files: ServeDir, mut request: Request<Body>) -> Response {
    let path = request.uri().path();
    let shell = matches!(path, "/" | "/index.html");
    let recover = entry(path) && request.method() == "GET";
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
                const url = new URL(location.href);
                if (!url.searchParams.has("reloadBuild")) {
                    url.searchParams.set("reloadBuild", Date.now());
                    location.replace(url);
                } else {
                    const node = document.querySelector(".hh-center");
                    if (node) node.textContent = "Hornhoof could not load. Check the installation and reload.";
                }
            }"#,
        ).into_response();
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    } else if shell || !response.status().is_success() {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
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
