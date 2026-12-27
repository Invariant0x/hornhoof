//! V1 phone sessions adapted to a single local operator. Each selection fences the previous one; work is cancelled when it is revoked.
use super::{
    Error, Result,
    actions::{Operation, dimensions},
    adb::{Adb, Binding, Device, Video},
    fleet::{Fleet, Silent},
    keys::{Keys, ProjectKey},
    lending::Lending,
    presence,
    registry::Registry,
};
use app_core::pause;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use std::sync::{Arc, Mutex};
use tokio::{
    io::AsyncReadExt,
    sync::{Mutex as AsyncMutex, mpsc, watch},
    time::{Duration, Instant, interval, sleep, timeout_at},
};

const TTL: Duration = Duration::from_secs(30);
/// While the video goes: how often the pause and a revocation are looked at, and the size of the screen.
const TICK: Duration = Duration::from_millis(200);
const ROTATION: Duration = Duration::from_secs(2);
/// The encoder writes a picture at once; silence this long means the last one is whole. Longer than a gap of Wi-Fi.
const QUIET: Duration = Duration::from_millis(150);
/// On a screen that stands still, the same word now and then finds out a reader that went away.
const IDLE: Duration = Duration::from_secs(2);
const WAKE: &str = "dumpsys power 2>/dev/null | grep -q mWakefulness=Awake || { input keyevent KEYCODE_WAKEUP; sleep 1; }";
/// An access unit delimiter: ends the picture before it, so the browser need not wait for the next one.
const WHOLE: &[u8] = &[0, 0, 0, 1, 9, 0x10];

/// Production delegates to `app_core::pause`; unit tests inject an isolated counter so parallel tests never interfere.
#[derive(Clone, Default)]
pub(super) struct PauseGate {
    #[cfg(test)]
    local: Option<Arc<std::sync::atomic::AtomicU64>>,
}

impl PauseGate {
    #[cfg(test)]
    pub(super) fn isolated() -> Self {
        Self {
            local: Some(Arc::new(std::sync::atomic::AtomicU64::new(0))),
        }
    }

    #[cfg(test)]
    pub(super) fn set(&self, paused: bool) {
        if let Some(counter) = &self.local {
            let mut current = counter.load(std::sync::atomic::Ordering::Acquire);
            loop {
                if ((current & 1) != 0) == paused {
                    return;
                }
                let next = current.wrapping_add(1);
                if counter
                    .compare_exchange_weak(
                        current,
                        next,
                        std::sync::atomic::Ordering::AcqRel,
                        std::sync::atomic::Ordering::Acquire,
                    )
                    .is_ok()
                {
                    return;
                }
                current = counter.load(std::sync::atomic::Ordering::Acquire);
            }
        }
    }

    pub(super) fn is_paused(&self) -> bool {
        #[cfg(test)]
        if let Some(counter) = &self.local {
            return (counter.load(std::sync::atomic::Ordering::Acquire) & 1) != 0;
        }
        pause::is_paused()
    }

    pub(super) fn epoch(&self) -> u64 {
        #[cfg(test)]
        if let Some(counter) = &self.local {
            return counter.load(std::sync::atomic::Ordering::Acquire);
        }
        pause::epoch()
    }

    pub(super) fn paused_since(&self, generation: u64) -> bool {
        #[cfg(test)]
        if let Some(counter) = &self.local {
            let current = counter.load(std::sync::atomic::Ordering::Acquire);
            return (current & 1) != 0 || current != generation;
        }
        pause::paused_since(generation)
    }
}

/// Revokes and clears an unfinished open lease if `Bridge::open` returns early or is dropped.
struct Pending<'a>(&'a Bridge, Option<Arc<Lease>>);
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some(lease) = self.1.take() {
            lease.revoke();
            self.0.clear_lease(&lease.id);
        }
    }
}

/// The one place for the screen a person has open.
pub(super) type Slot = Arc<Mutex<Option<Arc<Lease>>>>;

#[derive(Clone)]
pub(super) struct Bridge {
    pub adb: Adb,
    pub salt: [u8; 32],
    pub pause: PauseGate,
    pub registry: Registry,
    pub lending: Lending,
    pub(super) current: Slot,
    /// The last list of adb that was taken; a taking is answered from it, whether a phone is there.
    pub seen: presence::Seen,
    /// The machines of the project: the keys of phones, what they report, the orders they carry out (`join`).
    pub keys: Arc<dyn Keys>,
    pub fleet: Arc<dyn Fleet>,
    pub(super) linked: Option<super::machines::Linked>,
    /// The lines of agents that ask this computer for the phones.
    pub(super) lines: super::lines::Lines,
}
pub(super) struct Lease {
    owner: String,
    id: String,
    pause_epoch: u64,
    cancel: watch::Sender<bool>,
    state: AsyncMutex<State>,
}

struct State {
    expires: Instant,
    bound: Option<Binding>,
    draft: bool,
}

/// The bytes of the video to their reader, with the word that a picture is whole after each silence.
async fn pump(mut out: Video, tx: &mpsc::Sender<Vec<u8>>) {
    let mut buf = vec![0; 64 * 1024];
    let mut open = false;
    loop {
        let piece = tokio::select! {
            read = out.read(&mut buf) => {
                let Ok(n @ 1..) = read else { return };
                open = true;
                buf[..n].to_vec()
            }
            _ = sleep(if open { QUIET } else { IDLE }) => {
                open = false;
                WHOLE.to_vec()
            }
        };
        if tx.send(piece).await.is_err() {
            return;
        }
    }
}

pub(super) struct Opened {
    pub session: String,
    pub binding: Binding,
}

impl Lease {
    fn new(owner: &str, draft: bool, pause_epoch: u64) -> Self {
        let mut token = [0_u8; 32];
        OsRng.fill_bytes(&mut token);
        Self {
            owner: owner.to_owned(),
            id: URL_SAFE_NO_PAD.encode(token),
            pause_epoch,
            cancel: watch::channel(false).0,
            state: AsyncMutex::new(State {
                expires: Instant::now() + TTL,
                bound: None,
                draft,
            }),
        }
    }

    fn revoke(&self) {
        self.cancel.send_replace(true);
    }

    /// Not revoked, and either in use or not yet expired.
    pub(super) fn is_held(&self, pause: &PauseGate) -> bool {
        !self.is_revoked(pause)
            && self
                .state
                .try_lock()
                .map_or(true, |state| state.expires > Instant::now())
    }

    fn is_revoked(&self, pause: &PauseGate) -> bool {
        if *self.cancel.borrow() {
            return true;
        }
        if pause.paused_since(self.pause_epoch) {
            self.revoke();
            return true;
        }
        false
    }

    async fn run<T>(
        &self,
        expires: Instant,
        pause: &PauseGate,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let mut stop = self.cancel.subscribe();
        if *stop.borrow() || Instant::now() >= expires || pause.paused_since(self.pause_epoch) {
            self.revoke();
            return Err(Error::Gone);
        }
        let result = tokio::select! {
            biased;
            _=stop.changed()=>Err(Error::Gone),
            result=timeout_at(expires,work)=>result.unwrap_or(Err(Error::Gone)),
        };
        if *stop.borrow() || pause.paused_since(self.pause_epoch) {
            self.revoke();
            return Err(Error::Gone);
        }
        // A command that was not answered in time ends nothing: the person goes on.
        if matches!(
            result,
            Err(Error::Unavailable
                | Error::Unverified
                | Error::Gone
                | Error::Changed
                | Error::Screen)
        ) {
            self.revoke();
        }
        result
    }
}

impl Bridge {
    pub fn new(adb: Adb) -> Self {
        let mut salt = [0_u8; 32];
        OsRng.fill_bytes(&mut salt);
        let lending = Lending::local();
        let bridge = Self {
            adb,
            salt,
            pause: PauseGate::default(),
            registry: lending.registry.clone(),
            lending,
            current: Arc::default(),
            seen: Arc::default(),
            keys: Arc::new(ProjectKey::default()),
            fleet: Arc::new(Silent),
            linked: None,
            lines: Default::default(),
        };
        bridge.connect();
        bridge
    }
    /// The lending asks the bridge, through one question, whether a phone of this computer is there.
    pub fn connect(&self) {
        self.lending
            .watch_links(Arc::new(presence::Latest::of(self)));
    }

    #[cfg(test)]
    pub fn with_pause(adb: Adb, pause: PauseGate) -> Self {
        let mut bridge = Self::new(adb);
        bridge.pause = pause;
        bridge.connect();
        bridge
    }

    fn clear_lease(&self, id: &str) {
        if let Ok(mut current) = self.current.lock()
            && current.as_ref().is_some_and(|s| s.id == id)
        {
            current.take();
        }
    }

    pub async fn list(&self) -> Result<Vec<Device>> {
        self.adb.list(&self.salt).await
    }

    /// An id that is not of the allowed list, whatever its form, is not a phone here (Changed, never Invalid).
    pub async fn open(&self, owner: &str, device: &str, draft: bool) -> Result<Opened> {
        if device.len() != 64 || !device.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Changed);
        }
        if self.pause.is_paused() {
            if let Some(old) = self.current.lock().map_err(|_| Error::Gone)?.take() {
                old.revoke();
            }
            return Err(Error::Gone);
        }
        let lease = Arc::new(Lease::new(owner, draft, self.pause.epoch()));
        {
            // Another person's screen is not taken over; the same person choosing another phone ends their old one.
            let mut current = self.current.lock().map_err(|_| Error::Gone)?;
            match current.as_ref() {
                Some(old) if old.owner != owner && old.is_held(&self.pause) => {
                    return Err(Error::Busy);
                }
                Some(old) => old.revoke(),
                None => {}
            }
            *current = Some(lease.clone());
        }
        let mut pending = Pending(self, Some(lease.clone()));
        let mut state = lease.state.lock().await;
        let devices = lease
            .run(state.expires, &self.pause, self.adb.list(&self.salt))
            .await?;
        let Some(current) = devices
            .into_iter()
            .find(|d| d.id == device && d.status == "device")
        else {
            return Err(Error::Changed);
        };
        let binding = lease
            .run(state.expires, &self.pause, self.adb.bind_device(current))
            .await?;
        // A dozing phone gives no video, and its display takes a moment to come on.
        lease
            .run(state.expires, &self.pause, async {
                let _ = self.adb.shell(binding.device.transport, WAKE, &[]).await;
                Ok(())
            })
            .await?;
        state.bound = Some(binding.clone());
        state.expires = Instant::now() + TTL;
        pending.1 = None;
        Ok(Opened {
            session: lease.id.clone(),
            binding,
        })
    }
    fn lease(&self, owner: &str, id: &str) -> Result<Arc<Lease>> {
        self.current
            .lock()
            .map_err(|_| Error::Gone)?
            .as_ref()
            .filter(|s| s.id == id && s.owner == owner)
            .cloned()
            .ok_or(Error::Gone)
    }
    pub fn stop(&self, owner: &str, id: &str) -> Result<()> {
        let mut current = self.current.lock().map_err(|_| Error::Gone)?;
        if current
            .as_ref()
            .is_some_and(|s| s.id == id && s.owner == owner)
            && let Some(lease) = current.take()
        {
            lease.revoke();
        }
        Ok(())
    }
    /// The open screen: its lease, the phone it is bound to and whether it may draft. Never waits for a picture.
    async fn screen(&self, owner: &str, id: &str) -> Result<(Arc<Lease>, Binding, bool, Instant)> {
        let lease = self.lease(owner, id)?;
        let state = lease.state.lock().await;
        let binding = state.bound.clone().ok_or(Error::Gone)?;
        let (draft, expires) = (state.draft, state.expires);
        drop(state);
        if lease.is_revoked(&self.pause) {
            self.clear_lease(&lease.id);
            return Err(Error::Gone);
        }
        Ok((lease, binding, draft, expires))
    }

    fn failed(&self, lease: &Lease, err: Error) -> Error {
        if lease.is_revoked(&self.pause) {
            self.clear_lease(&lease.id);
        }
        err
    }

    /// One picture, for a browser or a phone that cannot do video.
    pub async fn frame(&self, owner: &str, id: &str) -> Result<Vec<u8>> {
        let (lease, binding, _, expires) = self.screen(owner, id).await?;
        let png = lease
            .run(expires, &self.pause, async {
                let png = self.adb.image(binding.device.transport).await?;
                dimensions(&png)?;
                Ok(png)
            })
            .await
            .map_err(|err| self.failed(&lease, err))?;
        lease.state.lock().await.expires = Instant::now() + TTL;
        Ok(png)
    }

    /// The transport of adb changed (Wi-Fi came back): the same phone is found again, and asked who it is.
    async fn rebind(&self, lease: &Lease, bound: Binding) -> Result<Binding> {
        let devices = self.adb.list(&self.salt).await?;
        let ready = |d: &Device| d.status == "device" && d.serial == bound.device.serial;
        let now = devices.into_iter().find(ready).ok_or(Error::Changed)?;
        if now.transport == bound.device.transport {
            return Ok(bound);
        }
        let identity = self.adb.identity(now.transport).await?;
        if identity != bound.identity {
            return Err(Error::Changed);
        }
        let mut state = lease.state.lock().await;
        // The id the person chose stays the one the screen has.
        let device = Device {
            id: bound.device.id,
            ..now
        };
        let binding = Binding { device, identity };
        state.bound = Some(binding.clone());
        Ok(binding)
    }

    /// The video of the phone (H.264, Annex B) as it comes, and the size of its screen as it is turned now. It ends
    /// when the screen is closed, the phone is turned, or the reader goes away.
    pub async fn video(
        &self,
        owner: &str,
        id: &str,
    ) -> Result<((u32, u32), mpsc::Receiver<Vec<u8>>)> {
        let (lease, binding, _, expires) = self.screen(owner, id).await?;
        let binding = lease
            .run(expires, &self.pause, self.rebind(&lease, binding))
            .await
            .map_err(|err| self.failed(&lease, err))?;
        let transport = binding.device.transport;
        // `Error::Screen` falls back to PNG frames and must not revoke the lease.
        let size = lease
            .run(expires, &self.pause, async {
                match self.adb.screen_size(transport).await {
                    Err(Error::Screen) => Ok(Err(Error::Screen)),
                    other => other.map(Ok),
                }
            })
            .await
            .map_err(|err| self.failed(&lease, err))??;
        let out = lease
            .run(expires, &self.pause, self.adb.video(transport, size))
            .await
            .map_err(|err| self.failed(&lease, err))?;
        if lease.is_revoked(&self.pause) {
            self.clear_lease(&lease.id);
            return Err(Error::Gone);
        }
        let (tx, rx) = mpsc::channel(8);
        let bridge = self.clone();
        tokio::spawn(async move {
            let mut stop = lease.cancel.subscribe();
            // Whichever ends first ends the video; a reader that takes nothing holds up none of the others.
            tokio::select! {
                _ = stop.changed() => {}
                _ = tx.closed() => {}
                _ = bridge.watched(&lease) => {}
                _ = bridge.turned(transport, size) => {}
                _ = pump(out, &tx) => {}
            }
        });
        Ok((size, rx))
    }

    /// Returns when the screen was closed or paused.
    async fn watched(&self, lease: &Lease) {
        let mut tick = interval(TICK);
        while !lease.is_revoked(&self.pause) {
            tick.tick().await;
            // Somebody is reading: the screen is in use.
            if let Ok(mut state) = lease.state.try_lock() {
                state.expires = Instant::now() + TTL;
            }
        }
    }

    /// Returns when the phone was turned: its video no longer has the shape of its screen.
    async fn turned(&self, transport: u64, size: (u32, u32)) {
        loop {
            sleep(ROTATION).await;
            let now = self.adb.screen_size(transport).await;
            if now.is_ok_and(|now| now != size) {
                return;
            }
        }
    }

    /// Sent at once, one after another in the order asked.
    pub async fn act(&self, owner: &str, id: &str, op: Operation) -> Result<()> {
        let lease = self.lease(owner, id)?;
        // Held while the command goes: the lock is fair, so presses reach the phone in order.
        let mut state = lease.state.lock().await;
        let binding = state.bound.clone().ok_or(Error::Gone)?;
        if lease.is_revoked(&self.pause) {
            self.clear_lease(&lease.id);
            return Err(Error::Gone);
        }
        if matches!(op, Operation::Draft { .. }) && !state.draft {
            return Err(Error::Denied);
        }
        let work = self.adb.act(&binding, op, &self.pause, lease.pause_epoch);
        lease
            .run(state.expires, &self.pause, work)
            .await
            .map_err(|err| self.failed(&lease, err))?;
        state.expires = Instant::now() + TTL;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn debug_holds_lease(&self) -> bool {
        self.current.lock().map(|g| g.is_some()).unwrap_or(false)
    }
}
