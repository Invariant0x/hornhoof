//! The keeper of a certificate, with an authority of the test's own: nothing here asks a real one.
use super::*;
use app_platform::storage::Store;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Certificate tests share the process-global `ONE` lock and paused-clock retries cannot race against another test holding it.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Data(PathBuf);
impl Data {
    fn new(name: &str) -> Self {
        let folder = format!("hh-cert-{name}-{}", std::process::id());
        Self(std::env::temp_dir().join(folder))
    }
    /// Opened anew each time, as after a restart of the server.
    fn vault(&self) -> Vault {
        let store = Store::new(self.0.clone(), 1 << 20)
            .for_slice("shared/public-link")
            .unwrap();
        Vault::new(store, Some(STANDARD.encode([9; 32]))).certificates()
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Example {
    refuses: AtomicBool,
    garbles: AtomicBool,
    registered: AtomicUsize,
    ordered: AtomicUsize,
}

impl Authority for Arc<Example> {
    async fn register(&self) -> std::result::Result<String, Refused> {
        self.registered.fetch_add(1, Ordering::Relaxed);
        Ok("account".into())
    }
    async fn order(&self, _: &str, host: &str) -> std::result::Result<(String, String), Refused> {
        self.ordered.fetch_add(1, Ordering::Relaxed);
        if self.refuses.load(Ordering::Relaxed) {
            return Err(Refused {
                wait: Duration::from_secs(7200),
                why: "too many".into(),
            });
        }
        if self.garbles.load(Ordering::Relaxed) {
            return Ok(("no chain".into(), "no key".into()));
        }
        let made = rcgen::generate_simple_self_signed(vec![host.to_owned()]).unwrap();
        Ok((made.cert.pem(), made.signing_key.serialize_pem()))
    }
}

#[tokio::test]
async fn a_certificate_is_ordered_once_and_kept_sealed_across_restarts() {
    let _serial = SERIAL.lock().await;
    let data = Data::new("once");
    let authority = Arc::new(Example::default());
    let host = "once.test.hornhoof.org";
    pass(&data.vault(), &authority, host).await.unwrap();
    assert!(public_tls::serves(host));
    let wait = pass(&data.vault(), &authority, host).await.unwrap();
    assert!(wait > RENEW - STARTED, "nothing to do until it is renewed");
    assert_eq!(authority.ordered.load(Ordering::Relaxed), 1);

    pass(&data.vault(), &authority, "second.test.hornhoof.org")
        .await
        .unwrap();
    assert_eq!(authority.ordered.load(Ordering::Relaxed), 2);
    assert_eq!(authority.registered.load(Ordering::Relaxed), 1);
    let saved = fs::read_to_string(data.0.join("state/public-link.certificates.json")).unwrap();
    assert!(!saved.contains("PRIVATE KEY") && !saved.contains("account"));
}

#[tokio::test]
async fn a_refusal_is_waited_out_as_long_as_the_authority_says() {
    let _serial = SERIAL.lock().await;
    let data = Data::new("refused");
    let authority = Arc::new(Example::default());
    authority.refuses.store(true, Ordering::Relaxed);
    let host = "refused.test.hornhoof.org";
    let wait = pass(&data.vault(), &authority, host).await.unwrap();
    assert_eq!(wait, Duration::from_secs(7200));
    let after_restart = pass(&data.vault(), &authority, host).await.unwrap();
    assert!(after_restart > Duration::from_secs(7100));
    assert_eq!(authority.ordered.load(Ordering::Relaxed), 1);
    assert!(!public_tls::serves(host));
}

#[tokio::test]
async fn a_certificate_that_cannot_be_shown_is_not_ordered_again_at_once() {
    let _serial = SERIAL.lock().await;
    let data = Data::new("garbled");
    let authority = Arc::new(Example::default());
    authority.garbles.store(true, Ordering::Relaxed);
    let host = "garbled.test.hornhoof.org";
    let wait = pass(&data.vault(), &authority, host).await.unwrap();
    assert_eq!(wait, UNUSABLE);
    pass(&data.vault(), &authority, host).await.unwrap();
    assert_eq!(authority.ordered.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn an_order_in_progress_does_not_block_another_host_from_installing_its_certificate() {
    let _serial = SERIAL.lock().await;
    struct Blocking {
        target: String,
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }
    impl Authority for Arc<Blocking> {
        async fn register(&self) -> std::result::Result<String, Refused> {
            Ok("account".into())
        }
        async fn order(
            &self,
            _: &str,
            host: &str,
        ) -> std::result::Result<(String, String), Refused> {
            if host == self.target {
                self.entered.notify_one();
                self.release.notified().await;
            }
            let made = rcgen::generate_simple_self_signed(vec![host.to_owned()]).unwrap();
            Ok((made.cert.pem(), made.signing_key.serialize_pem()))
        }
    }

    let data = Data::new("concurrent");
    let fast = Arc::new(Example::default());
    let id = std::process::id();
    let host_a = format!("slow-a-{id}.test.hornhoof.org");
    let host_b = format!("cached-b-{id}.test.hornhoof.org");
    let host_c = format!("fast-c-{id}.test.hornhoof.org");

    pass(&data.vault(), &fast, &host_b).await.unwrap();
    let slow = Arc::new(Blocking {
        target: host_a.clone(),
        entered: tokio::sync::Notify::new(),
        release: tokio::sync::Notify::new(),
    });
    let vault_a = data.vault();
    let slow_a = slow.clone();
    let a = host_a.clone();
    let task_a = tokio::spawn(async move { pass(&vault_a, &slow_a, &a).await });
    slow.entered.notified().await;

    let cached_b =
        tokio::time::timeout(Duration::from_secs(1), pass(&data.vault(), &fast, &host_b)).await;
    let ordered_c =
        tokio::time::timeout(Duration::from_secs(1), pass(&data.vault(), &fast, &host_c)).await;
    // Release the blocked order before asserting so static ONE is never left locked on failure.
    slow.release.notify_one();
    let ordered_a = task_a.await.unwrap();

    assert!(matches!(cached_b, Ok(Ok(_))));
    assert!(matches!(ordered_c, Ok(Ok(_))));
    assert!(ordered_a.is_ok());
    assert!(public_tls::serves(&host_a));
    assert!(public_tls::serves(&host_b));
    assert!(public_tls::serves(&host_c));
    assert_eq!(fast.ordered.load(Ordering::Relaxed), 2);
    let saved: Record = data.vault().open().unwrap().unwrap();
    for host in [&host_a, &host_b, &host_c] {
        assert!(
            saved
                .names
                .get(host)
                .and_then(|n| n.issued.as_ref())
                .is_some(),
            "certificate for {host} must be kept in the record"
        );
    }
}
