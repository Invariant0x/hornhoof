//! Which engine draws the bridge, chosen once at the start of the server: with
//! HORNHOOF_UNREAL_PREVIEW set it is Unreal, otherwise the three.js view. Regular
//! installs, the public listener and the internal dispatcher never receive the
//! Unreal files or isolation settings.
use super::{Gate, Publication, Sessions, env_value, secured, security_header};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Request},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{Next, from_fn},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use std::path::{Component, Path as FilePath, PathBuf};
use tower::ServiceExt;
use tower_http::services::ServeFile;

const BASE: &str = "/api/rendercore/";
const BRIDGE: &str = r#"<head><script src="../unreal/page.mjs" data-ready="hh-ivan-ready" data-missing="hh-ivan-missing"></script>"#;

pub fn local(
    app: Router,
    ip: std::net::IpAddr,
    publication: Publication,
    sessions: Sessions,
) -> std::io::Result<Router> {
    let gate = Gate {
        external: false,
        publication,
        sessions,
    };
    let root = if ip.is_loopback() {
        env_value("HORNHOOF_UNREAL_PREVIEW")?.map(PathBuf::from)
    } else {
        None
    };
    let root = root.filter(|p| p.is_absolute());
    let engine = if root.is_some() { "unreal" } else { "three" };
    let app = app.route("/api/rendercore/engine", get(move || async move { Json(engine) }));
    let Some(root) = root else {
        return Ok(secured(app, gate));
    };
    let app = app.route(
        "/api/rendercore/{*name}",
        get(move |Path(name): Path<String>, req: Request| serve(root, name, req)),
    );
    Ok(secured(app, gate)
        .layer(from_fn(read_only))
        .layer(security_header(
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ))
        .layer(security_header(
            HeaderName::from_static("cross-origin-embedder-policy"),
            "require-corp",
        ))
        .layer(security_header(
            HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        )))
}

// Epic probes some files with HEAD. Authorise exactly the same read as GET.
// A request to any other API passes through the ordinary guard unchanged.
async fn read_only(mut req: Request, next: Next) -> Response {
    if !req.uri().path().starts_with(BASE) {
        return next.run(req).await;
    }
    let head = req.method() == Method::HEAD;
    if head {
        *req.method_mut() = Method::GET;
    }
    let mut result = next.run(req).await;
    if head {
        *result.body_mut() = Body::empty();
    }
    if result.status().is_success() {
        result.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
    }
    result
}

fn kind(path: &FilePath) -> Option<&'static str> {
    if path == FilePath::new("index.html") {
        return Some("text/html");
    }
    if path == FilePath::new("Engine/Config/StagedBuild_HHWeb59.ini") {
        return Some("application/octet-stream");
    }
    if path == FilePath::new("UECommandLine.txt") || path == FilePath::new("NOTICES.txt") {
        return Some("text/plain");
    }
    let extension = path.extension()?.to_str()?;
    const TYPES: &[(&str, &str)] = &[
        ("js", "text/javascript"),
        ("mjs", "text/javascript"),
        ("wasm", "application/wasm"),
        ("json", "application/json"),
        ("webmanifest", "application/manifest+json"),
        ("css", "text/css"),
        ("png", "image/png"),
        ("ico", "image/x-icon"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("webp", "image/webp"),
        ("svg", "image/svg+xml"),
        ("woff2", "font/woff2"),
    ];
    match extension {
        "pak" | "ucas" | "utoc" | "bin" | "data" | "ushaderbytecode" | "stinfo" => {
            Some("application/octet-stream")
        }
        _ => TYPES
            .iter()
            .find_map(|&(ext, mime)| (ext == extension).then_some(mime)),
    }
}

async fn file(root: PathBuf, name: &str) -> Option<(PathBuf, &'static str)> {
    let (base, name) = match name {
        "unreal/view.mjs" | "unreal/page.mjs" | "clock/visibility.mjs" => {
            (root.join("RenderCore"), name)
        }
        _ => (root.join("Shipping/Wasm"), name.strip_prefix("site/")?),
    };
    let path = FilePath::new(name);
    if name.contains(['\\', '\0'])
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        || name
            .split('/')
            .any(|part| part.starts_with('.') || part.eq_ignore_ascii_case("Wasm-Debug"))
    {
        return None;
    }
    let mime = kind(path)?;
    let base = tokio::fs::canonicalize(base).await.ok()?;
    let file = tokio::fs::canonicalize(base.join(path)).await.ok()?;
    if !file.starts_with(base) || !tokio::fs::metadata(&file).await.ok()?.is_file() {
        return None;
    }
    Some((file, mime))
}

async fn entry(path: PathBuf) -> Response {
    // The source file and the staged assets stay untouched. Install the listener
    // ahead of the loader so even failures before the first frame are received.
    let Ok(html) = tokio::fs::read_to_string(path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some((begin, end)) = html.split_once("<head>") else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    let mut response = Html(format!("{begin}{BRIDGE}{end}")).into_response();
    response.headers_mut().insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("SAMEORIGIN"),
    );
    response
}

async fn serve(root: PathBuf, name: String, req: Request) -> Response {
    let Some((path, mime)) = file(root, &name).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if mime == "text/html" {
        return entry(path).await;
    }
    // ServeFile handles single byte ranges on the original, uncompressed bytes.
    let Ok(response) = ServeFile::new(path).oneshot(req).await;
    let mut response = response.into_response();
    if response.status().is_success() {
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    }
    response
}
