//! The client's own way, with a real child process: `tunnel::open_with` and the controller over it. The client is
//! a stand-in `frpc`: a shell script this test writes into its own temporary folder. Nothing leaves this machine:
//! the endpoint is `127.0.0.1:1` and the script opens no socket. The script reads its settings path from `-c`, notes
//! its pid in `pids` and each launch in `starts`, and says what the real client says (or does not).
use super::super::super::{Dir, TempDir};
use super::*;
use std::{process::Command as Std, time::Duration};
use tokio::time::{sleep, timeout};

/// A script written a moment ago can be refused with "text file busy" while another test forks: one at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What every stand-in does first: note the launch and its pid, and see that its settings file is there.
const HEAD: &str = r##"#!/bin/sh
D="${0%/*}"
if [ -e "$D/starts" ]; then FIRST=no; else FIRST=yes; fi
echo x >> "$D/starts"
echo $$ >> "$D/pids"
if [ "$1" = "-c" ] && [ -f "$2" ]; then echo seen >> "$D/seen"; else exit 3; fi
"##;
/// The proxy runs and stays up.
const HEALTHY: &str =
    "echo 'login to server success'\necho 'start proxy success'\nexec /bin/sleep 30\n";
/// The proxy runs only once the test opens the gate.
const GATED: &str = "while [ ! -e \"$D/gate\" ]; do /bin/sleep 0.05; done\necho 'start proxy success'\nexec /bin/sleep 30\n";
const REFUSED: &str = "echo 'login to server failed'\nexec /bin/sleep 30\n";
const SILENT: &str = "exec /bin/sleep 30\n";
/// The proxy runs, then (on the test's word) the client leaves by itself.
const LEAVES: &str =
    "echo 'start proxy success'\nwhile [ ! -e \"$D/leave\" ]; do /bin/sleep 0.05; done\nexit 0\n";
/// The proxy runs; the first launch then loses the connection and does not exit: only the slice can end it.
const RECONNECTS: &str = "echo 'start proxy success'\nif [ \"$FIRST\" = yes ]; then echo 'try to reconnect'; fi\nexec /bin/sleep 30\n";

struct Rig {
    folder: TempDir,
    run: Dir,
    binary: PathBuf,
    stand: tunnel::Endpoint,
}

fn rig(body: &str) -> Rig {
    let folder = super::super::super::resources().temp("link-proc").unwrap();
    let run = tunnel::run_in(&folder).unwrap();
    folder
        .write_new("frpc", format!("{HEAD}{body}").as_bytes(), 0o700)
        .unwrap();
    let binary = folder.join("frpc").unwrap();
    let stand = tunnel::stand("http://127.0.0.1:1", "127.0.0.1:1").unwrap();
    Rig {
        folder,
        run,
        binary,
        stand,
    }
}

impl Rig {
    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }
    fn touch(&self, name: &str) {
        self.folder.write_new(name, b"", 0o600).unwrap();
    }
    /// The client's settings (with the key) that exist now.
    fn settings(&self) -> Vec<String> {
        let names = self.run.list("").unwrap().into_iter();
        let names = names.map(|e| e.name.to_string_lossy().into_owned());
        names
            .filter(|n| n.starts_with("hh-link-") && n.ends_with(".toml"))
            .collect()
    }
    fn pids(&self) -> Vec<u32> {
        let noted = fs::read_to_string(self.at("pids")).unwrap_or_default();
        noted
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    }
    fn starts(&self) -> usize {
        fs::read_to_string(self.at("starts")).map_or(0, |s| s.lines().count())
    }
    async fn open(&self, publication: Publication, wait: Duration) -> Result<Running> {
        let run = self.run.try_clone().unwrap();
        let binding = fixture();
        let opened = tunnel::open_with(&self.binary, run, &self.stand, &binding, publication, wait);
        timeout(Duration::from_secs(20), opened)
            .await
            .expect("the open call hung")
    }
}

fn alive(pid: u32) -> bool {
    let probe = Std::new("/bin/sh")
        .args(["-c", &format!("kill -0 {pid}")])
        .output();
    probe.is_ok_and(|o| o.status.success())
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..500 {
        if ok() {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

fn refused<T>(result: &Result<T>) -> bool {
    matches!(result, Err(f) if f.1 == Failure::START.1)
}

#[tokio::test]
async fn the_address_is_published_only_after_the_client_says_the_proxy_runs() {
    let _one = SERIAL.lock().await;
    let rig = rig(GATED);
    let publication = Publication::new(9817, None);
    let opening = rig.open(publication.clone(), Duration::from_secs(10));
    let before = async {
        until("the client's settings", || !rig.settings().is_empty()).await;
        until("the client to read them", || rig.at("seen").exists()).await;
        assert!(
            publication.origin().is_none(),
            "no address before 'start proxy success'"
        );
        assert!(publication.audience().is_none());
        rig.touch("gate");
    };
    let (running, ()) = tokio::join!(opening, before);
    let running = running.expect("the client said the proxy runs");
    assert_eq!(publication.origin(), Some(fixture().url()));
    assert!(publication.audience().is_some());
    assert!(
        rig.settings().is_empty(),
        "the settings with the key are removed once the client runs"
    );
    assert!(alive(rig.pids()[0]));
    running.shutdown().await;
}

#[tokio::test]
async fn a_client_that_refuses_the_login_is_killed_and_nothing_is_published() {
    let _one = SERIAL.lock().await;
    let rig = rig(REFUSED);
    let publication = Publication::new(9817, None);
    let result = rig.open(publication.clone(), Duration::from_secs(10)).await;
    assert!(refused(&result));
    assert!(
        rig.at("seen").exists(),
        "the client was started with its settings"
    );
    assert!(publication.origin().is_none());
    assert!(rig.settings().is_empty());
    let pid = rig.pids()[0];
    until("the refused client to die", || !alive(pid)).await;
}

#[tokio::test]
async fn a_client_that_stays_silent_is_killed_when_the_time_is_up() {
    let _one = SERIAL.lock().await;
    let rig = rig(SILENT);
    let publication = Publication::new(9817, None);
    let result = rig
        .open(publication.clone(), Duration::from_millis(300))
        .await;
    assert!(refused(&result));
    assert!(rig.at("seen").exists());
    assert!(publication.origin().is_none());
    assert!(rig.settings().is_empty());
    let pid = rig.pids()[0];
    until("the silent client to die", || !alive(pid)).await;
}

#[tokio::test]
async fn a_client_that_leaves_by_itself_closes_the_entrance_and_is_a_loss() {
    let _one = SERIAL.lock().await;
    let rig = rig(LEAVES);
    let publication = Publication::new(9817, None);
    let running = rig
        .open(publication.clone(), Duration::from_secs(10))
        .await
        .expect("started");
    assert_eq!(publication.origin(), Some(fixture().url()));
    let pid = rig.pids()[0];
    rig.touch("leave");
    until("the client to be seen gone", || !running.live()).await;
    assert!(running.lost(), "an exit nobody asked for is a loss");
    assert!(publication.origin().is_none());
    assert!(publication.audience().is_none());
    until("the client to be gone", || !alive(pid)).await;
    running.shutdown().await;
}

#[tokio::test]
async fn shutdown_ends_the_client_and_is_not_a_loss() {
    let _one = SERIAL.lock().await;
    let rig = rig(HEALTHY);
    let publication = Publication::new(9817, None);
    let running = rig
        .open(publication.clone(), Duration::from_secs(10))
        .await
        .expect("started");
    let pid = rig.pids()[0];
    assert!(alive(pid) && !running.lost());
    running.shutdown().await;
    assert!(publication.origin().is_none());
    until("the stopped client to die", || !alive(pid)).await;
}

/// The controller over the real process: the gateway reserves the made-up binding and starts the stand-in client.
struct Live {
    rig: Rig,
    released: AtomicUsize,
}

impl Gateway for Arc<Live> {
    fn available(&self) -> bool {
        true
    }
    async fn reserve(&self, _: &str) -> Result<Binding> {
        Ok(fixture())
    }
    async fn start(&self, binding: &Binding, publication: Publication) -> Result<Running> {
        let run = self.rig.run.try_clone().map_err(|_| Failure::LOCAL)?;
        let wait = Duration::from_secs(10);
        tunnel::open_with(
            &self.rig.binary,
            run,
            &self.rig.stand,
            binding,
            publication,
            wait,
        )
        .await
    }
    async fn release(&self, _: &Binding) -> Result<()> {
        self.released.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn live(body: &str) -> Arc<Live> {
    Arc::new(Live {
        rig: rig(body),
        released: Default::default(),
    })
}

fn control(live: &Arc<Live>, data: &Data, publication: &Publication) -> Router {
    routes(live.clone(), data.vault(Some(15))).layer(Extension(publication.clone()))
}

/// The owner at this computer; only `POST /` takes a name.
async fn owner(app: &Router, method: &str, path: &str) -> (u16, Value) {
    let body = if (method, path) == ("POST", "/") {
        json!({"name":"team-8"})
    } else {
        Value::Null
    };
    call(app, method, path, body, access(false, true)).await
}

async fn state_becomes(app: &Router, want: &str) -> Value {
    for _ in 0..500 {
        let shown = owner(app, "GET", "/").await.1;
        if shown["state"] == want {
            return shown;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("the panel never showed {want}");
}

#[tokio::test]
async fn an_address_stays_live_until_the_server_exits() {
    let _one = SERIAL.lock().await;
    let (data, publication) = (Data::new(), Publication::new(9817, None));
    let gw = live(HEALTHY);
    let app = control(&gw, &data, &publication);
    let on = owner(&app, "POST", "/").await;
    assert_eq!(
        (on.0, &on.1["url"]),
        (200, &json!(fixture().url())),
        "{}",
        on.1
    );
    assert_eq!(publication.origin(), Some(fixture().url()));
    let first = publication.audience().expect("a lease while it runs");
    let pid = gw.rig.pids()[0];
    assert!(alive(pid));
    let outside = call(&app, "GET", "/", Value::Null, person("mate", true, false)).await;
    assert_eq!(outside.1["url"], fixture().url());
    assert!(alive(pid) && publication.origin().is_some());
    assert_eq!(owner(&app, "DELETE", "/").await.0, 405);
    assert_eq!(publication.audience(), Some(first));
    drop(app);
    until("the client to die", || !alive(pid)).await;
    assert!(publication.origin().is_none());
}

#[tokio::test]
async fn a_client_that_loses_its_connection_and_stays_up_is_killed_and_restoring_starts_a_new_one()
{
    let _one = SERIAL.lock().await;
    let (data, publication) = (Data::new(), Publication::new(9817, None));
    let gw = live(RECONNECTS);
    let app = control(&gw, &data, &publication);
    assert_eq!(owner(&app, "POST", "/").await.0, 200);
    let (pid, first) = (gw.rig.pids()[0], publication.audience());
    until("the client that lost its connection to be killed", || {
        !alive(pid)
    })
    .await;
    until("the entrance to close", || publication.origin().is_none()).await;
    let lost = state_becomes(&app, "lost").await;
    assert_eq!(lost["name"], "team-8");
    assert!(lost.get("url").is_none());
    let restored = owner(&app, "POST", "/restore").await;
    assert_eq!(
        (restored.0, &restored.1["url"]),
        (200, &json!(fixture().url())),
        "{}",
        restored.1
    );
    assert_eq!(gw.rig.starts(), 2);
    let again = publication.audience().expect("a lease again");
    assert_ne!(first, Some(again));
    assert!(
        alive(gw.rig.pids()[1]),
        "the second client keeps its connection"
    );
    drop(app);
    until("the second client to die", || !alive(gw.rig.pids()[1])).await;
}

#[tokio::test]
async fn a_client_that_exits_closes_the_entrance_and_the_panel_says_lost() {
    let _one = SERIAL.lock().await;
    let (data, publication) = (Data::new(), Publication::new(9817, None));
    let gw = live(LEAVES);
    let app = control(&gw, &data, &publication);
    assert_eq!(owner(&app, "POST", "/").await.0, 200);
    let pid = gw.rig.pids()[0];
    gw.rig.touch("leave");
    until("the client to be gone", || !alive(pid)).await;
    until("the entrance to close", || publication.origin().is_none()).await;
    let lost = state_becomes(&app, "lost").await;
    assert_eq!(lost["name"], "team-8");
    assert!(lost.get("url").is_none());
    assert!(publication.audience().is_none());
}

#[tokio::test]
async fn after_a_restart_the_project_recovers_its_lease_without_registering_again() {
    let _one = SERIAL.lock().await;
    let data = Data::new();
    let before = Publication::new(9817, None);
    let gw = live(HEALTHY);
    let app = control(&gw, &data, &before);
    assert_eq!(owner(&app, "POST", "/").await.0, 200);
    let (pid, first) = (gw.rig.pids()[0], before.audience().expect("a lease"));
    // The server stops: the controller goes with its client.
    drop(app);
    until("the client to go with the server", || !alive(pid)).await;
    // The server starts again over the same data, with an entrance of its own.
    let after = Publication::new(9817, None);
    let app = control(&gw, &data, &after);
    let saved = owner(&app, "GET", "/").await.1;
    assert_eq!(saved["state"], "saved", "{saved}");
    assert_eq!(saved["name"], "team-8");
    assert!(saved.get("url").is_none());
    sleep(Duration::from_millis(200)).await;
    assert_eq!(
        gw.rig.starts(),
        1,
        "nothing started the client again by itself"
    );
    assert!(after.origin().is_none() && after.audience().is_none());
    let restored = owner(&app, "POST", "/restore").await;
    assert_eq!(restored.0, 200, "{}", restored.1);
    assert_eq!(gw.rig.starts(), 2);
    assert_eq!(after.origin(), Some(fixture().url()));
    assert_ne!(after.audience(), Some(first));
    drop(app);
}
