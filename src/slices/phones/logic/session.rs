//! V1 phone sessions adapted to a single local operator. Each selection fences
//! the previous one. Outstanding work is cancelled when a selection is revoked.
use super::{
    Error, Result,
    actions::{Operation, Size, dimensions},
    adb::{Adb, Binding, Device},
};
use app_core::{
    activity::{self, Source, State as ActivityState},
    pause,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand_core::{OsRng, RngCore};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{
    sync::{Mutex as AsyncMutex, watch},
    time::{Duration, Instant, timeout_at},
};

const TTL: Duration = Duration::from_secs(30);
const FRAME_AGE: Duration = Duration::from_secs(10);
const ADB_SUBJECT: &str = "adb";
const MAX_FAULTED: usize = 64;

/// Production delegates directly to `app_core::pause`. Unit tests can inject an
/// isolated atomic counter so parallel server tests toggling global pause never interfere.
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

#[derive(Clone)]
pub(super) struct Bridge {
    pub adb: Adb,
    pub salt: [u8; 32],
    pub pause: PauseGate,
    current: Arc<Mutex<Option<Arc<Lease>>>>,
    faulted: Arc<Mutex<HashMap<String, (u64, ActivityState)>>>,
    faulted_seq: Arc<AtomicU64>,
}

struct Lease {
    owner: String,
    id: String,
    pause_epoch: u64,
    cancel: watch::Sender<bool>,
    state: AsyncMutex<State>,
}

struct State {
    expires: Instant,
    bound: Option<Binding>,
    current: Option<(u64, Instant, Size)>,
    counter: u64,
    draft: bool,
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
                current: None,
                counter: 0,
                draft,
            }),
        }
    }

    fn revoke(&self) {
        self.cancel.send_replace(true);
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
        if matches!(
            result,
            Err(Error::Unavailable
                | Error::Timeout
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
        Self {
            adb,
            salt,
            pause: PauseGate::default(),
            current: Arc::default(),
            faulted: Arc::default(),
            faulted_seq: Arc::default(),
        }
    }

    #[cfg(test)]
    pub fn with_pause(adb: Adb, pause: PauseGate) -> Self {
        let mut bridge = Self::new(adb);
        bridge.pause = pause;
        bridge
    }

    fn clear_lease(&self, id: &str) {
        if let Ok(mut current) = self.current.lock()
            && current.as_ref().is_some_and(|s| s.id == id)
        {
            current.take();
        }
    }

    fn report_fault(&self, subject: &str, state: ActivityState) {
        activity::report(Source::Phone, subject, state);
        if let Ok(mut faulted) = self.faulted.lock() {
            if !faulted.contains_key(subject)
                && faulted.len() >= MAX_FAULTED
                && let Some(evict) = faulted
                    .iter()
                    .filter(|(k, _)| k.as_str() != ADB_SUBJECT)
                    .min_by_key(|(_, (seq, _))| *seq)
                    .map(|(k, _)| k.clone())
            {
                faulted.remove(&evict);
            }
            let seq = self.faulted_seq.fetch_add(1, Ordering::Relaxed);
            faulted.insert(subject.to_owned(), (seq, state));
        }
    }

    fn recover_subject(&self, subject: &str) {
        let existed = self
            .faulted
            .lock()
            .ok()
            .and_then(|mut faulted| faulted.remove(subject))
            .is_some();
        if existed {
            activity::report(Source::Phone, subject, ActivityState::Recovered);
        }
    }

    fn recover_discovery(&self, devices: &[Device]) {
        let paused = self.pause.is_paused();
        let recovered: Vec<String> = {
            let Ok(mut faulted) = self.faulted.lock() else {
                return;
            };
            let to_recover: Vec<String> = faulted
                .iter()
                .filter(|(subject, (_, state))| {
                    subject.as_str() == ADB_SUBJECT
                        || (!paused && *state == ActivityState::Cancelled)
                        || !devices.iter().any(|d| d.id == subject.as_str())
                })
                .map(|(subject, _)| subject.clone())
                .collect();
            for subject in &to_recover {
                faulted.remove(subject);
            }
            to_recover
        };
        for subject in recovered {
            activity::report(Source::Phone, &subject, ActivityState::Recovered);
        }
    }

    fn report_discovery_error(&self, err: Error) {
        let state = match err {
            Error::Timeout => ActivityState::Timeout,
            Error::Unavailable => ActivityState::Offline,
            _ => ActivityState::Failure,
        };
        self.report_fault(ADB_SUBJECT, state);
    }

    fn report_device_error(&self, device_id: &str, lease: &Lease, err: Error) {
        if self.pause.paused_since(lease.pause_epoch) {
            self.report_fault(device_id, ActivityState::Cancelled);
            return;
        }
        let state = match err {
            Error::Timeout => ActivityState::Timeout,
            Error::Unavailable | Error::Changed => ActivityState::Offline,
            Error::Unverified | Error::Screen | Error::Photo | Error::Share => {
                ActivityState::Failure
            }
            Error::Denied | Error::Invalid | Error::Gone | Error::Busy | Error::Stale => return,
            Error::Text => return,
        };
        self.report_fault(device_id, state);
    }

    pub async fn list(&self) -> Result<Vec<Device>> {
        match self.adb.list(&self.salt).await {
            Ok(devices) => {
                self.recover_discovery(&devices);
                Ok(devices)
            }
            Err(err) => {
                self.report_discovery_error(err);
                Err(err)
            }
        }
    }

    pub async fn open(&self, owner: &str, device: &str, draft: bool) -> Result<Opened> {
        if device.len() != 64 || !device.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Invalid);
        }
        if self.pause.is_paused() {
            if let Some(old) = self.current.lock().map_err(|_| Error::Gone)?.take() {
                old.revoke();
            }
            self.report_fault(device, ActivityState::Cancelled);
            return Err(Error::Gone);
        }
        let lease = Arc::new(Lease::new(owner, draft, self.pause.epoch()));
        if let Some(old) = self
            .current
            .lock()
            .map_err(|_| Error::Gone)?
            .replace(lease.clone())
        {
            old.revoke();
        }
        let mut state = lease.state.lock().await;
        let devices = match lease
            .run(state.expires, &self.pause, self.adb.list(&self.salt))
            .await
        {
            Ok(devices) => {
                self.recover_discovery(&devices);
                devices
            }
            Err(err) => {
                self.clear_lease(&lease.id);
                if self.pause.paused_since(lease.pause_epoch) {
                    self.report_fault(device, ActivityState::Cancelled);
                } else if err != Error::Gone {
                    self.report_discovery_error(err);
                }
                return Err(err);
            }
        };
        let Some(current) = devices
            .into_iter()
            .find(|d| d.id == device && d.status == "device")
        else {
            lease.revoke();
            self.clear_lease(&lease.id);
            return Err(Error::Changed);
        };
        let binding = match lease
            .run(state.expires, &self.pause, self.adb.bind_device(current))
            .await
        {
            Ok(binding) => {
                self.recover_subject(device);
                binding
            }
            Err(err) => {
                self.clear_lease(&lease.id);
                self.report_device_error(device, &lease, err);
                return Err(err);
            }
        };
        state.bound = Some(binding.clone());
        state.expires = Instant::now() + TTL;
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
    pub async fn frame(&self, owner: &str, id: &str) -> Result<(u64, Vec<u8>)> {
        let lease = self.lease(owner, id)?;
        let mut state = lease.state.try_lock().map_err(|_| Error::Busy)?;
        let binding = state.bound.as_ref().ok_or(Error::Gone)?;
        let device_id = binding.device.id.clone();
        if lease.is_revoked(&self.pause) {
            self.clear_lease(&lease.id);
            if self.pause.paused_since(lease.pause_epoch) {
                self.report_fault(&device_id, ActivityState::Cancelled);
            }
            return Err(Error::Gone);
        }
        let (size, png) = match lease
            .run(state.expires, &self.pause, async {
                self.adb.verify(binding).await?;
                let png = self.adb.image(binding.device.transport).await?;
                self.adb.verify(binding).await?;
                Ok((dimensions(&png)?, png))
            })
            .await
        {
            Ok(result) => {
                self.recover_subject(&device_id);
                result
            }
            Err(err) => {
                if lease.is_revoked(&self.pause) {
                    self.clear_lease(&lease.id);
                }
                self.report_device_error(&device_id, &lease, err);
                return Err(err);
            }
        };
        state.counter += 1;
        state.current = Some((state.counter, Instant::now(), size));
        state.expires = Instant::now() + TTL;
        Ok((state.counter, png))
    }
    pub async fn act(&self, owner: &str, id: &str, sequence: u64, op: Operation) -> Result<()> {
        let lease = self.lease(owner, id)?;
        let mut state = lease.state.try_lock().map_err(|_| Error::Busy)?;
        let binding = state.bound.as_ref().ok_or(Error::Gone)?;
        let device_id = binding.device.id.clone();
        if lease.is_revoked(&self.pause) {
            self.clear_lease(&lease.id);
            if self.pause.paused_since(lease.pause_epoch) {
                self.report_fault(&device_id, ActivityState::Cancelled);
            }
            return Err(Error::Gone);
        }
        if matches!(op, Operation::Draft { .. }) && !state.draft {
            return Err(Error::Denied);
        }
        let (n, at, size) = state.current.ok_or(Error::Stale)?;
        if n != sequence || at.elapsed() > FRAME_AGE {
            return Err(Error::Stale);
        }
        // A submitted action consumes its frame even if the app rejects it.
        state.current = None;
        let binding = state.bound.as_ref().ok_or(Error::Gone)?;
        if let Err(err) = lease
            .run(
                state.expires,
                &self.pause,
                self.adb
                    .act(binding, size, op, &self.pause, lease.pause_epoch),
            )
            .await
        {
            if lease.is_revoked(&self.pause) {
                self.clear_lease(&lease.id);
            }
            self.report_device_error(&device_id, &lease, err);
            return Err(err);
        }
        self.recover_subject(&device_id);
        state.expires = Instant::now() + TTL;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn debug_state_counts(&self) -> (bool, usize) {
        let has_lease = self.current.lock().map(|g| g.is_some()).unwrap_or(false);
        let faulted = self.faulted.lock().map(|g| g.len()).unwrap_or(0);
        (has_lease, faulted)
    }

    #[cfg(test)]
    pub(super) fn debug_faulted_contains(&self, subject: &str) -> bool {
        self.faulted
            .lock()
            .map(|g| g.contains_key(subject))
            .unwrap_or(false)
    }
}
