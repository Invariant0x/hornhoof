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
mod owner_commands;
mod system_owner;
use app_core::access::Publication;
use app_platform::{
    documents, owner_link, ports,
    sessions::{self, Gate, Sessions},
    storage, update, work,
};

#[derive(Clone, Serialize)]
struct Entry {
    id: &'static str,
    title: &'static str,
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
        "routes.rs was generated for another tree: ",
        generated_for!(),
        "; rebuild build.rs (set HORNHOOF_TREE=<tree root> or touch src/app/server/build.rs)"
    )
);

/// Records of slices that have been removed. Old installations still hold them, and they stay private:
/// no slice is left to declare that, so the application does.
#[allow(dead_code)]
fn legacy_facts() -> Vec<(&'static str, app_platform::facts::Facts)> {
    #[cfg_attr(not(test), allow(unused_mut))]
    let mut facts = vec![(
        "shared/testnet",
        app_platform::facts::Facts {
            private: true,
            ..app_platform::facts::Facts::NONE
        },
    )];
    // After the slices' own: with crew built, its rule answers first.
    #[cfg(test)]
    facts.push((
        "shared/crew-stand-in",
        app_platform::facts::Facts {
            seat: Some(ready_seat),
            ..app_platform::facts::Facts::NONE
        },
    ));
    facts
}

/// A slice checked alone has no crew beside it to say whom a member is bound to: ready answers for the crews
/// its tests write. The rule is crew's and is tested there.
#[cfg(test)]
fn ready_seat(
    crew: &app_platform::documents::CrewSnapshot,
    member: &serde_json::Value,
) -> Option<app_platform::facts::Seat> {
    let text =
        |row: &serde_json::Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let sub = crew
        .subscriptions
        .iter()
        .find(|s| s["id"] == member["subscriptionId"] && s["enabled"] == true)?;
    // The machine either of them names.
    let machine_id = [text(sub, "machineId"), text(member, "machineId")]
        .into_iter()
        .find(|id| !id.is_empty() && id != "local");
    Some(app_platform::facts::Seat {
        name: member["name"].as_str()?.to_owned(),
        role: member["role"].as_str()?.to_owned(),
        machine_id,
        subscription: app_platform::facts::SeatSubscription {
            id: text(sub, "id"),
            profile_id: text(sub, "profileId"),
            provider: text(sub, "provider"),
            owner_id: text(sub, "ownerId"),
        },
        bound: None,
    })
}

/// Fallbacks for installations from before canonical state names. Only used on a missing file.
fn legacy_storage() -> Vec<(&'static str, &'static str)> {
    vec![
        ("shared/welcome", "state/ship.json"),
        ("directions/ship/hulls", "state/ship-hull.json"),
        ("directions/ship/routines", "state/routines.json"),
    ]
}

const DEFAULT_PORT: u16 = 3000;
/// How long a stop waits for programs to end; `docker stop` kills after ten seconds.
const STOP_PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);
/// How long a stop waits for the open requests: longer than for the programs, whose turns answer as they end.
const DRAIN_PATIENCE: std::time::Duration = std::time::Duration::from_secs(8);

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

/// `dist = Some(..)` is container mode (APP_DIST), `None` is dev.
fn build(dist: Option<PathBuf>) -> Router {
    let mut routes = Router::new();
    let mut entries = Vec::new();
    for (id, title, router) in registry() {
        let endpoint = FeatureId::parse(id)
            .unwrap_or_else(|| panic!("Invalid module id: {id}"))
            .endpoint();
        routes = routes.nest(&endpoint, router);
        entries.push(Entry { id, title });
    }

    // The build leaves `.br` and `.gz` next to every text file of the web client.
    let static_files = ServeDir::new(dist.clone().unwrap_or_else(|| PathBuf::from("dist")))
        .precompressed_br()
        .precompressed_gzip();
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
            "camera=(), microphone=(self), geolocation=()",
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
            .map_err(|_: OsString| invalid(format!("{name}: the value must be UTF-8"))),
    }
}

fn listen_addr() -> io::Result<SocketAddr> {
    let ip = match env_value("APP_BIND")? {
        None => IpAddr::V4(Ipv4Addr::LOCALHOST),
        Some(v) => v
            .parse()
            .map_err(|_| invalid(format!("APP_BIND: invalid IP address '{v}'")))?,
    };
    let port = match env_value("APP_PORT")? {
        None => DEFAULT_PORT,
        Some(v) => v
            .parse()
            .map_err(|_| invalid(format!("APP_PORT: invalid port '{v}' (1–65535)")))?,
    };
    Ok(SocketAddr::new(ip, port))
}

async fn shutdown_signal() {
    let interrupt = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            eprintln!("Could not listen for SIGINT: {e}");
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
                eprintln!("Could not listen for SIGTERM: {e}");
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
    println!("Stop signal received, shutting down…");
}

fn main() -> io::Result<()> {
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(
            app_platform::work::module_runner::WORKER_ARG,
        ))
    {
        return app_platform::work::module_runner::run_worker();
    }
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(app_platform::speech::WORKER_ARG))
    {
        return app_platform::speech::run_worker();
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(update::SELF_CHECK)) {
        return Ok(());
    }
    newer_version()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let done = runtime.block_on(run_server());
    // A walk of a large disk in a blocking thread cannot be broken off: it is not waited for.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    done
}

/// F96: the program of the image leaves for the newer version that was downloaded, if there is one; a version
/// that cannot be run leaves the image's own, except on its trial: then the start ends, as it does on a record
/// that cannot be read, and the next one goes back. Only the server's start tries a version that was not tried
/// yet.
fn newer_version() -> io::Result<()> {
    let (Some(folder), Ok(own)) = (update::folder(), env::current_exe()) else {
        return Ok(());
    };
    if folder.holds(&own) {
        return Ok(());
    }
    let version = match env::args_os().len() {
        1 => folder.start(update::CURRENT),
        _ => folder.settled(update::CURRENT),
    }?;
    if let Some(version) = version {
        use std::os::unix::process::CommandExt;
        let mut program = std::process::Command::new(version.join("app-server"));
        if let Some(image_dist) = env::var_os("APP_DIST") {
            let dist = version.join("dist");
            update::lend_installers(image_dist.as_ref(), &dist);
            program.env("APP_DIST", dist);
        }
        let refused = program.args(env::args_os().skip(1)).exec();
        eprintln!("app-server: the new version did not start: {refused}");
        // Going on would pass the trial with the image's program.
        if folder.on_trial() {
            return Err(refused);
        }
    }
    Ok(())
}

/// The canon of new projects lies packed beside the web client, so a downloaded version brings its own; agents
/// read it from one folder.
fn lay_out_canon() {
    let to = std::path::Path::new(app_core::crew_words::CANON_DIR);
    let dist = env::var_os("APP_DIST").map_or_else(|| PathBuf::from("dist"), PathBuf::from);
    let packed = dist.join("canon.tgz");
    if !packed.is_file() {
        return;
    }
    let _ = std::fs::remove_dir_all(to);
    let laid = std::fs::create_dir_all(to).is_ok()
        && std::process::Command::new("tar")
            .arg("-xzf")
            .arg(packed)
            .arg("-C")
            .arg(to)
            .status()
            .is_ok_and(|s| s.success());
    if !laid {
        eprintln!(
            "app-server: the project canon was not laid out in {}",
            to.display()
        );
    }
}

async fn run_server() -> io::Result<()> {
    install_catalog();
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("owner-link")) {
        print!("{}", owner_link::issue(&storage::Store::try_configured()?)?);
        return Ok(());
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("system-owner")) {
        let args: Vec<String> = env::args().skip(2).collect();
        let accounts = app_platform::catalog::get()
            .session_users(&storage::Store::try_configured()?)
            .map_err(io::Error::other)?;
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let stdin = io::stdin();
        return system_owner::run(
            &args,
            &accounts,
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
    // Any other first argument is an owner command of the installation, whatever slice declares it: the
    // platform answers 69 for a name nobody declares and 64 for a subcommand not listed, and the server never
    // starts for it. An argument that is not text is a mistake of the caller, not a panic.
    let first = env::args_os().nth(1);
    match owner_commands::start_of(first.as_deref()) {
        owner_commands::Start::Server | owner_commands::Start::Host => {}
        owner_commands::Start::NotText => {
            eprintln!("app-server: the command is text");
            std::process::exit(app_platform::owner_command::USAGE);
        }
        owner_commands::Start::Owner(name) => {
            let Some(args) = env::args_os()
                .skip(2)
                .map(|arg| arg.into_string().ok())
                .collect::<Option<Vec<String>>>()
            else {
                eprintln!("app-server {name}: the arguments are text");
                std::process::exit(app_platform::owner_command::USAGE);
            };
            // Not locked: a command may read its input in a thread of its own, which a lock held here would
            // stop for ever.
            std::process::exit(app_platform::owner_command::run(
                name,
                &args,
                &mut io::stdin(),
                &mut io::stdout(),
            ));
        }
    }
    update::watch_trial();
    let _exclusive_project = storage::Store::try_configured()?.claim_server()?;
    lay_out_canon();
    let addr = listen_addr()?;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| io::Error::new(e.kind(), format!("Could not bind {addr}: {e}")))?;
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
                    "APP_PUBLIC_URL must hold only the HTTPS address of the server".into(),
                ));
            }
            Ok(url.origin().ascii_serialization())
        })
        .transpose()?;
    let external = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, pub_port)).await?;
    // Behind an administrator's own proxy the listener stays plain; otherwise TLS ends here.
    let proxied = configured.is_some();
    let publication = Publication::new(external.local_addr()?.port(), configured);
    let base = app();
    let sessions = Sessions::persistent(storage::Store::try_configured()?);
    let dispatch = work::Dispatch::new(base.clone(), publication.clone());
    let public = secured(
        base.clone(),
        Gate {
            external: true,
            publication: publication.clone(),
            sessions: sessions.clone(),
        },
    )
    // The address's name is in the public certificate logs: no search engine is to list it.
    .layer(security_header(
        HeaderName::from_static("x-robots-tag"),
        "noindex, nofollow",
    ));
    let local = secured(
        base,
        Gate {
            external: false,
            publication,
            sessions,
        },
    );
    // F96: ready. Until here no request was taken and nothing with an effect ran; a version on trial stays now.
    if update::on_trial() {
        let files = env::var_os("APP_DIST").map(ServeDir::new);
        if !frontend::readiness(files).await.status().is_success() {
            return Err(io::Error::other("the new version is not ready"));
        }
    }
    update::open()?;
    let maintenance = storage::start_pressure_monitor();
    boot_features(dispatch);
    update::run();
    // Stop accepting requests on both listeners together and finish active writes.
    let (drain, begin) = tokio::sync::watch::channel(false);
    let stop = |mut gate: tokio::sync::watch::Receiver<bool>| async move {
        let _ = gate.changed().await;
    };
    let run = async {
        let outside = async {
            if proxied {
                axum::serve(external, public)
                    .with_graceful_shutdown(stop(begin.clone()))
                    .await
            } else {
                axum::serve(app_platform::public_tls::listen(external)?, public)
                    .with_graceful_shutdown(stop(begin.clone()))
                    .await
            }
        };
        let (local, remote) = tokio::join!(
            axum::serve(
                listener,
                local.into_make_service_with_connect_info::<SocketAddr>()
            )
            .with_graceful_shutdown(stop(begin.clone())),
            outside,
        );
        local.and(remote)
    };
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => result?,
        _ = shutdown_signal() => {
            // Before the lines are ended: what fails from here on was broken off by this stop.
            app_platform::activity::stop_turns();
            let _ = drain.send(true);
            // Beside the drain, not after it: a turn in flight holds the drain until its line ends.
            let ended = tokio::time::timeout(STOP_PATIENCE, app_platform::work::stopping::stop());
            // F96: a track that is paused keeps its connection for ever, so the drain has its limit too. A write
            // already on its way is still finished: the runtime waits for it as it goes.
            let served = tokio::time::timeout(DRAIN_PATIENCE, &mut run);
            let (served, _) = tokio::join!(served, ended);
            if let Ok(done) = served {
                done?;
            }
        }
        () = update::restart_asked() => {
            let _ = drain.send(true);
            // F96: a track that is paused keeps its connection for ever, and nobody kills a server that leaves by
            // itself. A computer's poll is held 20 s.
            match tokio::time::timeout(std::time::Duration::from_secs(30), run).await {
                Ok(done) => drop(done?),
                Err(_) => std::process::exit(0),
            }
        }
    }
    maintenance.abort();
    println!("Server stopped.");
    Ok(())
}

/// Fails when this test binary was built from another tree than the one under check (`app_core::tree`).
#[cfg(test)]
#[test]
fn built_from_the_tree_under_check() {
    app_core::tree::assert_built_in_checked_tree(env!("CARGO_MANIFEST_DIR"));
}

#[cfg(test)]
mod approval_tests;

#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod groups_tests;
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
            expected.sort_by_key(|id| (!id.starts_with(FeatureId::COMMON), *id));
            expected.dedup();
            let actual = entries
                .iter()
                .map(|entry| entry["id"].as_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
        }
        // A server scenario without a screen need not answer at its root; one with a screen must be mounted there.
        let slices = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../slices");
        for entry in entries {
            let id = entry["id"].as_str().unwrap();
            if !slices.join(id).join("ui/web/view.tsx").is_file() {
                continue;
            }
            let path = format!("/api/{id}");
            let request = Request::get(&path).body(Body::empty()).unwrap();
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
            ("GET", "/api/shared/testnet"),
            ("POST", "/api/shared/testnet/init"),
            ("POST", "/api/shared/testnet/execute"),
            ("GET", "/api/shared/trading-score"),
            ("POST", "/api/shared/trading-score/positions"),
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
    async fn hashed_assets_are_cached_for_good_and_sent_compressed() {
        let dir = env::temp_dir().join(format!("hornhoof-assets-{}", std::process::id()));
        fs::create_dir_all(dir.join("assets")).unwrap();
        for (name, body) in [("", "plain"), (".gz", "gzip"), (".br", "brotli")] {
            fs::write(dir.join(format!("assets/app-build_12.js{name}")), body).unwrap();
        }
        fs::write(dir.join("index.html"), "<!doctype html>").unwrap();
        let app = build(Some(dir.clone()));
        let get = async |path: &str, name: header::HeaderName, value: &str| {
            let request = Request::get(path).header(name, value);
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            let (head, body) = response.into_parts();
            let body = axum::body::to_bytes(body, 1024).await.unwrap();
            (head.status, head.headers, body)
        };
        let forever = "public, max-age=31536000, immutable";
        let asset = "/assets/app-build_12.js";
        for (accepted, sent, expected) in [
            ("gzip, deflate, br", Some("br"), "brotli"),
            ("gzip", Some("gzip"), "gzip"),
            ("identity", None, "plain"),
        ] {
            let (status, headers, body) = get(asset, header::ACCEPT_ENCODING, accepted).await;
            assert_eq!(status, StatusCode::OK, "{accepted}");
            assert_eq!(body, expected, "{accepted}");
            let encoding = headers.get(header::CONTENT_ENCODING);
            assert_eq!(encoding.map(|v| v.to_str().unwrap()), sent);
            assert_eq!(headers[header::VARY], "accept-encoding");
            assert_eq!(headers[header::CACHE_CONTROL], forever);
            assert_eq!(headers[header::CONTENT_TYPE], "text/javascript");
        }
        let later = "Fri, 01 Jan 2100 00:00:00 GMT";
        let (status, headers, _) = get(asset, header::IF_MODIFIED_SINCE, later).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(headers[header::CACHE_CONTROL], forever);
        let (_, headers, _) = get("/assets/gone.js", header::ACCEPT_ENCODING, "br").await;
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let (_, headers, _) = get("/index.html", header::IF_MODIFIED_SINCE, later).await;
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        fs::remove_dir_all(&dir).unwrap();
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
        for path in [
            "/crew",
            "/crew/subscriptions",
            "/crew/devices",
            "/crew/devices/local",
            "/crew/subscriptions/sub-1",
            "/settings/docker",
            "/crew/mira/terminal",
            "/chat/group/ops",
            "/chat/connect/slack",
            "/tasks/t-42",
            "/bridge/mira",
            "/settings",
            "/vault",
            "/invite",
            "/about",
            "/dashboard",
        ] {
            let (status, headers, page) = get_text(&app, path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(headers[header::CACHE_CONTROL], "no-store");
            assert_eq!(page, body, "{path}");
        }
        for path in [
            "/missing.js",
            "/crew/mira/unknown",
            "/assets/missing.css",
            "/kits/missing.sh",
        ] {
            assert_eq!(
                get_text(&app, path).await.0,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
        assert!(
            !get_text(&app, "/api/missing")
                .await
                .2
                .contains("<!doctype html>")
        );
        let (status, headers, script) = get_text(&app, "/assets/index-DnO4mqk_.js").await;
        assert_eq!(status, StatusCode::OK);
        assert!(script.contains("location.reload()"));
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
