use app_core::FeatureId;
use axum::{
    Json, Router,
    http::{HeaderName, HeaderValue, header},
    routing::get,
};
use serde::Serialize;
use std::{
    env,
    ffi::OsString,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
};
#[cfg(test)]
use tower::ServiceExt;
use tower_http::{services::ServeDir, set_header::SetResponseHeaderLayer};

#[allow(dead_code)] // A single-feature build may omit every writable document.
mod frontend;
mod system_owner;
use app_core::access::Publication;
use app_platform::{
    documents, owner_link, ports,
    sessions::{self, Gate, Sessions},
    storage, work,
};

#[derive(Clone, Serialize)]
struct Entry {
    id: &'static str,
    title: &'static str,
    endpoint: String,
}

include!(concat!(env!("OUT_DIR"), "/routes.rs"));

/// `routes.rs` names the slices by absolute paths of the tree whose build script made it. Cargo may keep that file when
/// another tree builds over the same output (it reruns the script by modification time), and the build would compile
/// the slices of the other tree without a word: it stops here instead.
const fn same_folder(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut at = 0;
    while at < left.len() {
        if left[at] != right[at] {
            return false;
        }
        at += 1;
    }
    true
}

const _: () = assert!(
    same_folder(generated_for!(), env!("CARGO_MANIFEST_DIR")),
    concat!(
        "routes.rs сгенерирован для другого дерева: ",
        generated_for!(),
        "; пересоберите build.rs (задайте HORNHOOF_TREE=<корень дерева> или touch src/app/server/build.rs)"
    )
);

/// Records of slices that have been removed. Old installations still hold them, and they stay private:
/// no slice is left to declare that, so the application does.
#[allow(dead_code)]
fn legacy_facts() -> Vec<(&'static str, app_platform::facts::Facts)> {
    vec![(
        "workspace/testnet",
        app_platform::facts::Facts {
            private: true,
            ..app_platform::facts::Facts::NONE
        },
    )]
}

/// Legacy on-disk state paths kept for compatibility with existing installations.
/// New slices cannot add entries here; they must use canonical paths derived from `FeatureId`.
#[allow(dead_code)]
fn legacy_storage() -> Vec<(&'static str, &'static [app_platform::storage::LegacyPath])> {
    use app_platform::storage::LegacyPath;
    vec![
        ("workspace/welcome", &[LegacyPath::Exact("state/ship.json")]),
        (
            "worlds/ship/hulls",
            &[LegacyPath::Exact("state/ship-hull.json")],
        ),
        (
            "worlds/ship/routines",
            &[
                LegacyPath::Exact("state/routines.json"),
                LegacyPath::Numbered {
                    prefix: "state/routines.broken-",
                    suffix: ".json",
                },
            ],
        ),
    ]
}

const DEFAULT_PORT: u16 = 3000;

fn secured(app: Router, gate: Gate) -> Router {
    app.layer(axum::middleware::from_fn_with_state(gate, sessions::guard))
}

fn app() -> Router {
    build(
        env::var_os("APP_DIST")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
    )
}

/// `dist = Some(..)` — режим контейнера (APP_DIST), `None` — dev.
fn build(dist: Option<PathBuf>) -> Router {
    let mut routes = Router::new();
    let mut entries = Vec::new();
    for (id, title, router) in registry() {
        let endpoint = FeatureId::parse(id)
            .unwrap_or_else(|| panic!("Некорректный идентификатор модуля: {id}"))
            .endpoint();
        routes = routes.nest(&endpoint, router);
        entries.push(Entry {
            id,
            title,
            endpoint,
        });
    }

    let static_files = ServeDir::new(dist.clone().unwrap_or_else(|| PathBuf::from("dist")));
    let readiness_files = dist.map(|_| static_files.clone());

    let port = ports::Port::new(routes.clone());
    routes
        .layer(axum::Extension(port))
        .route(
            "/api/health",
            get(move || frontend::readiness(readiness_files.clone())),
        )
        .route(
            "/api/project",
            get(documents::snapshot).post(documents::transaction),
        )
        .route("/api/features", get(move || async move { Json(entries) }))
        .fallback(move |req| frontend::serve(static_files.clone(), req))
        .layer(security_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(security_header(header::X_FRAME_OPTIONS, "DENY"))
        .layer(security_header(header::REFERRER_POLICY, "same-origin"))
        .layer(security_header(
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ))
        .layer(security_header(
            HeaderName::from_static("permissions-policy"),
            "camera=(), microphone=(), geolocation=()",
        ))
}

fn security_header(name: HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value))
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn env_value(name: &str) -> io::Result<Option<String>> {
    match env::var_os(name) {
        None => Ok(None),
        Some(raw) => raw
            .into_string()
            .map(|v| Some(v.trim().to_owned()).filter(|v| !v.is_empty()))
            .map_err(|_: OsString| invalid(format!("{name}: значение должно быть в UTF-8"))),
    }
}

fn listen_addr() -> io::Result<SocketAddr> {
    let ip = match env_value("APP_BIND")? {
        None => IpAddr::V4(Ipv4Addr::LOCALHOST),
        Some(v) => v
            .parse()
            .map_err(|_| invalid(format!("APP_BIND: некорректный IP-адрес «{v}»")))?,
    };
    let port = match env_value("APP_PORT")? {
        None => DEFAULT_PORT,
        Some(v) => v
            .parse()
            .map_err(|_| invalid(format!("APP_PORT: некорректный порт «{v}» (1–65535)")))?,
    };
    Ok(SocketAddr::new(ip, port))
}

async fn shutdown_signal() {
    let interrupt = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            eprintln!("Не удалось подписаться на SIGINT: {e}");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(e) => {
                eprintln!("Не удалось подписаться на SIGTERM: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = interrupt => {},
        _ = terminate => {},
    }
    println!("Получен сигнал остановки, завершаем работу…");
}

#[tokio::main]
async fn main() -> io::Result<()> {
    install_catalog();
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("owner-link")) {
        print!("{}", owner_link::issue(&storage::Store::try_configured()?)?);
        return Ok(());
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("system-owner")) {
        let args: Vec<String> = env::args().skip(2).collect();
        let membership = storage::Store::try_configured()?
            .read_json::<serde_json::Value>("state/membership.json")?;
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let stdin = io::stdin();
        return system_owner::run(
            &args,
            membership.as_ref(),
            app_platform::system::System::configured()?,
            clock,
            &mut stdin.lock(),
            &mut io::stdout(),
        );
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("canon-source")) {
        let args: Vec<String> = env::args().skip(2).collect();
        let stdin = io::stdin();
        return system_owner::run_source(
            &args,
            app_platform::system::System::configured()?,
            &mut stdin.lock(),
            &mut io::stdout(),
        );
    }
    let _exclusive_project = storage::Store::try_configured()?.claim_server()?;
    let addr = listen_addr()?;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| io::Error::new(e.kind(), format!("Не удалось занять адрес {addr}: {e}")))?;
    println!("Hornhoof · http://{}", listener.local_addr()?);
    // The optional relay never reaches the local administrative listener.
    let pub_port = env_value("APP_PUBLIC_PORT")?
        .map(|p| {
            p.parse::<u16>()
                .map_err(|_| invalid("APP_PUBLIC_PORT".into()))
        })
        .transpose()?
        .unwrap_or(0);
    let configured = env_value("APP_PUBLIC_URL")?
        .map(|raw| {
            let url = reqwest::Url::parse(&raw).map_err(|_| invalid("APP_PUBLIC_URL".into()))?;
            if url.scheme() != "https"
                || url.host().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || url.path() != "/"
            {
                return Err(invalid(
                    "APP_PUBLIC_URL должен содержать только HTTPS-адрес сервера".into(),
                ));
            }
            Ok(url.origin().ascii_serialization())
        })
        .transpose()?;
    let external = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, pub_port)).await?;
    let publication = Publication::new(external.local_addr()?.port(), configured);
    let sessions = Sessions::default();
    let base = app();
    let dispatch = work::Dispatch::new(base.clone(), publication.clone());
    let public = secured(
        base.clone(),
        Gate {
            external: true,
            publication: publication.clone(),
            sessions: sessions.clone(),
        },
    );
    let local = secured(
        base,
        Gate {
            external: false,
            publication,
            sessions,
        },
    );
    let maintenance = storage::start_pressure_monitor();
    boot_features(dispatch);
    // Stop accepting requests on both listeners together and finish active writes.
    let (drain, begin) = tokio::sync::watch::channel(false);
    let stop = |mut gate: tokio::sync::watch::Receiver<bool>| async move {
        let _ = gate.changed().await;
    };
    let run = async {
        let (local, remote) = tokio::join!(
            axum::serve(listener, local).with_graceful_shutdown(stop(begin.clone())),
            axum::serve(external, public).with_graceful_shutdown(stop(begin)),
        );
        local.and(remote)
    };
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => result?,
        _ = shutdown_signal() => {
            let _ = drain.send(true);
            run.await?;
        }
    }
    maintenance.abort();
    println!("Сервер остановлен.");
    Ok(())
}

#[cfg(test)]
mod approval_tests;

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod owners_tests;
#[cfg(test)]
mod policy_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    async fn get_text(app: &Router, path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
        let response = app
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    #[tokio::test]
    async fn catalog_matches_registered_routes() {
        install_catalog();
        let app = app();
        let response = app
            .clone()
            .oneshot(Request::get("/api/features").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        let entries: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        if let Some(selection) = option_env!("APP_SLICE") {
            let mut expected = selection.split(',').collect::<Vec<_>>();
            expected.sort();
            expected.dedup();
            let actual = entries
                .iter()
                .map(|entry| entry["id"].as_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
        }
        for entry in entries {
            let path = entry["endpoint"].as_str().unwrap();
            assert_eq!(path, format!("/api/{}", entry["id"].as_str().unwrap()));
            let request = Request::get(path).body(Body::empty()).unwrap();
            assert_ne!(
                app.clone().oneshot(request).await.unwrap().status(),
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn removed_trading_routes_are_gone_and_not_listed() {
        let app = build(None);
        for (method, path) in [
            ("GET", "/api/workspace/testnet"),
            ("POST", "/api/workspace/testnet/init"),
            ("POST", "/api/workspace/testnet/execute"),
            ("GET", "/api/workspace/trading-score"),
            ("POST", "/api/workspace/trading-score/positions"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            // The static fallback answers only GET: other methods on an unknown path are 405.
            let expected = if method == "GET" {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::METHOD_NOT_ALLOWED
            };
            assert_eq!(response.status(), expected, "{method} {path}");
        }
        let (_, _, listed) = get_text(&app, "/api/features").await;
        assert!(!listed.contains("testnet") && !listed.contains("trading-score"));
    }

    #[tokio::test]
    async fn health_is_ok_in_dev_mode() {
        let (status, headers, body) = get_text(&build(None), "/api/health").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "ok");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
    }

    #[tokio::test]
    async fn health_requires_index_html_in_dist_mode() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!("hornhoof-dist-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let app = build(Some(dir.clone()));
        let (status, _, body) = get_text(&app, "/api/health").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("index.html"), "{body}");

        fs::write(
            dir.join("index.html"),
            r#"<!doctype html><title>Hornhoof</title><script type="module" crossorigin src="/assets/index-build_12.js"></script>"#,
        )
        .unwrap();
        assert_eq!(
            get_text(&app, "/api/health").await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        fs::create_dir(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/index-build_12.js"), "export {};").unwrap();
        let (status, _, body) = get_text(&app, "/api/health").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "ok");

        let (status, headers, body) = get_text(&app, "/").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("Hornhoof"));
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let (status, headers, script) = get_text(&app, "/assets/index-DnO4mqk_.js").await;
        assert_eq!(status, StatusCode::OK);
        assert!(script.contains("location.replace(url)"));
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            get_text(&app, "/assets/missing.js").await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get_text(&app, "/index.html?v=3").await.1[header::CACHE_CONTROL],
            "no-store"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
