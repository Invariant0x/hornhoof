//! Internal in-process dispatch of agents' turns.
//! Never exposes external HTTP routes or credential payloads.

pub mod module_runner;
pub mod stopping;

use crate::{documents, facts::Seat, storage::Store};
use app_core::{access::Publication, pause};
use axum::{Router, http::StatusCode};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Mutex, time::Duration};

const INSTALLATION_PATH: &str = "state/installation.json";
const BINDING_DOMAIN: &[u8] = b"hornhoof/work/binding/v1";
const MAX_ID_LEN: usize = 128;
const MAX_PROFILE_LEN: usize = 64;
const PAUSE_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Pure per-slice instruction compiler registered via the optional
/// `instructions.rs` feature build convention.
pub type InstructionCompiler = fn(&Value) -> Result<String, &'static str>;

static INSTALL_LOCK: Mutex<()> = Mutex::new(());

/// Resolves when company work is paused or was paused since `generation`. It looks once every
/// `PAUSE_POLL_INTERVAL`.
pub async fn wait_paused_since(generation: u64) {
    while !pause::paused_since(generation) {
        tokio::time::sleep(PAUSE_POLL_INTERVAL).await;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worker {
    pub id: String,
    pub name: String,
    pub role: String,
    pub binding: String,
}

#[derive(Deserialize, Serialize)]
struct InstallationRecord {
    id: String,
}

#[derive(Clone)]
pub struct Dispatch {
    router: Router,
    store: Store,
    publication: Publication,
}

impl Dispatch {
    /// The primary compiler first, then the others.
    fn instruction_compilers() -> Vec<InstructionCompiler> {
        let catalog = crate::catalog::get();
        let primary = catalog.primary_compiler().into_iter();
        primary.chain(catalog.secondary_compilers()).collect()
    }

    pub fn new(router: Router, publication: Publication) -> Self {
        Self {
            router,
            publication,
            store: Store::configured(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(router: Router, store: Store) -> Self {
        Self {
            router,
            store,
            publication: Publication::default(),
        }
    }

    pub fn publication(&self) -> Publication {
        self.publication.clone()
    }

    /// The checked port of this application for background work, which has no incoming request to take a `Port`
    /// from: the same `Port` an HTTP handler gets, over the router this dispatch was built with. A call the owner
    /// slice did not declare in its `Facts::ports`, or made as someone the declaration does not allow, is refused.
    pub fn port(&self) -> crate::ports::Port {
        crate::ports::Port::new(self.router.clone())
    }

    /// Lists current AGENTS ONLY bound to real enabled profiles, including
    /// those on remote machines (profile binding preserved while offline).
    /// Returns an empty list on a fresh installation.
    pub fn staff(&self) -> Result<Vec<Worker>, StatusCode> {
        let Some(crew) = documents::crew_snapshot(&self.store)? else {
            return Ok(Vec::new());
        };

        let mut install_id: Option<String> = None;
        let mut seen = HashSet::new();
        let mut staff = Vec::new();
        for member in &crew.members {
            let Some(id) = agent_id(member) else {
                continue;
            };
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let Some(Seat {
                name,
                role,
                machine_id,
                subscription,
                bound: other,
            }) = crate::catalog::get().seat(&crew, member)
            else {
                continue;
            };
            let install = match install_id.as_deref() {
                Some(id) => id,
                None => install_id.insert(installation_id(&self.store)?).as_str(),
            };
            // The owner of the crew may bind an agent's permissions to another subscription of it than the
            // one it runs on, with a model and effort of their own (`boundModel`, `boundEffort`).
            let (as_model, as_effort) = match &other {
                Some(_) => (
                    model_of(member.get("boundModel")),
                    effort_of(member.get("boundEffort")),
                ),
                None => (
                    model_of(member.get("model")),
                    effort_of(member.get("effort")),
                ),
            };
            let bound_to = other.as_ref().unwrap_or(&subscription);
            let binding = compute_binding(
                install,
                machine_id.as_deref().unwrap_or("local"),
                &bound_to.id,
                &bound_to.profile_id,
                as_model.as_deref().unwrap_or(""),
                as_effort.as_deref().unwrap_or(""),
                id,
                &name,
                &role,
                &bound_to.provider,
                &bound_to.owner_id,
            );

            staff.push(Worker {
                id: id.to_owned(),
                name,
                role,
                binding,
            });
        }
        Ok(staff)
    }
}

/// The origin composes the ship's system text once for the agent declaration. A joined computer receives the
/// finished text.
pub fn standing_instructions(member: &Value) -> Result<String, StatusCode> {
    let field = |key: &str| member[key].as_str().unwrap_or_default();
    let personal = compiled(member, &Dispatch::instruction_compilers())?;
    Ok(app_core::crew_words::instructions(
        field("name"),
        field("role"),
        &personal,
    ))
}

fn compiled(member: &Value, compilers: &[InstructionCompiler]) -> Result<String, StatusCode> {
    let mut parts = Vec::new();
    for compile in compilers {
        let piece = compile(member).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
        let piece = piece.trim();
        if !piece.is_empty() {
            parts.push(piece.to_owned());
        }
    }
    Ok(parts.join("\n\n"))
}

#[allow(clippy::too_many_arguments)]
fn compute_binding(
    installation_id: &str,
    machine: &str,
    subscription: &str,
    profile: &str,
    model: &str,
    effort: &str,
    agent_id: &str,
    agent_name: &str,
    agent_role: &str,
    provider: &str,
    owner_id: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(BINDING_DOMAIN);
    hasher.update(b"\0");
    for (tag, value) in [
        ("inst", installation_id),
        ("mach", machine),
        ("sub", subscription),
        ("prof", profile),
        ("mod", model),
        ("eff", effort),
        ("id", agent_id),
        ("name", agent_name),
        ("role", agent_role),
        ("prov", provider),
        ("own", owner_id),
    ] {
        hasher.update(tag.as_bytes());
        hasher.update(b":");
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
        hasher.update(b"\0");
    }
    crate::ports::linking::hex(&hasher.finalize())
}

fn installation_id(store: &Store) -> Result<String, StatusCode> {
    let _guard = INSTALL_LOCK.lock().unwrap_or_else(|poisoned| {
        INSTALL_LOCK.clear_poison();
        poisoned.into_inner()
    });
    if let Some(existing) = store
        .read_json::<InstallationRecord>(INSTALLATION_PATH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        && is_hex64(&existing.id)
    {
        return Ok(existing.id);
    }
    let mut raw = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut raw)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let id = crate::ports::linking::hex(&raw);
    store
        .write_json(INSTALLATION_PATH, &InstallationRecord { id: id.clone() })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(id)
}

pub fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn valid_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_ID_LEN
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed)
}

pub fn valid_profile_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_PROFILE_LEN
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(trimmed)
}

/// Where an agent of the crew runs, by the one rule that binds agents ([`crate::facts::Facts::seat`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineOfMember {
    /// The agent is bound and no machine is named (or `local`): it runs on this installation.
    Local,
    /// The agent is bound to a machine: the 64-hex id of the paired installation.
    Machine(String),
    /// No such member, a member that is not an agent, or an agent that is not bound: no enabled subscription of a valid
    /// profile, a name or a role missing, a `machineId` that is not empty, `local` or 64-hex, or the agent and its
    /// subscription naming different machines.
    /// When a person and an agent share an id, the agent is the one that is found.
    Unbound,
}

/// The machine of the agent `member_id` in this crew document.
pub fn machine_of_member(crew: &documents::CrewSnapshot, member_id: &str) -> MachineOfMember {
    let Some(member) = crew
        .members
        .iter()
        .find(|member| agent_id(member) == Some(member_id))
    else {
        return MachineOfMember::Unbound;
    };
    match crate::catalog::get().seat(crew, member) {
        None => MachineOfMember::Unbound,
        Some(Seat {
            machine_id: None, ..
        }) => MachineOfMember::Local,
        Some(Seat {
            machine_id: Some(id),
            ..
        }) => MachineOfMember::Machine(id),
    }
}

/// `machineId` as a letter keeps it: the subscription's, else the agent's; `local` stays `local`. It is the record only:
/// whether the agent may run is [`machine_of_member`]'s to say.
pub fn written_machine(subscription: &Value, member: &Value) -> Option<String> {
    [subscription, member]
        .into_iter()
        .filter_map(|row| row["machineId"].as_str().map(str::trim))
        .find(|machine| !machine.is_empty())
        .map(str::to_owned)
}

fn model_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(clean_line)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_ID_LEN)
}

fn effort_of(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| *s == "auto" || app_core::EFFORTS.contains(s))
        .map(str::to_owned)
}

/// The id of a member that is an agent.
fn agent_id(member: &Value) -> Option<&str> {
    if member.get("kind").and_then(Value::as_str) != Some("agent") {
        return None;
    }
    member.get("id").and_then(Value::as_str).and_then(valid_id)
}

pub fn clean_line(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The company Stop is one switch for the whole process, and tests of one binary run in parallel.
/// A test that turns Stop on holds the gate alone ([`pause_test_guard`]); a test whose work must not
/// see a Stop it did not set holds it shared ([`pause_test_reader`]). Shared holders run together
/// and never wait for each other, so one test may hold it several times (several fixtures);
/// a test must not hold it shared and then ask for it alone.
#[cfg(any(test, feature = "test-support"))]
mod pause_test_gate {
    use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};

    #[derive(Default)]
    struct Holders {
        readers: usize,
        writer: bool,
    }

    struct Gate {
        holders: Mutex<Holders>,
        turn: Condvar,
    }

    fn gate() -> &'static Gate {
        static GATE: OnceLock<Gate> = OnceLock::new();
        GATE.get_or_init(|| Gate {
            holders: Mutex::new(Holders::default()),
            turn: Condvar::new(),
        })
    }

    // A test that panicked while holding the gate must not fail the tests after it: the counts stay right.
    fn holders() -> MutexGuard<'static, Holders> {
        gate().holders.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_while(
        held: MutexGuard<'static, Holders>,
        busy: impl FnMut(&mut Holders) -> bool,
    ) -> MutexGuard<'static, Holders> {
        gate()
            .turn
            .wait_while(held, busy)
            .unwrap_or_else(|e| e.into_inner())
    }

    pub struct Alone(());
    pub struct Shared(());

    pub fn alone() -> Alone {
        let mut held = wait_while(holders(), |h| h.writer || h.readers > 0);
        held.writer = true;
        Alone(())
    }

    pub fn shared() -> Shared {
        let mut held = wait_while(holders(), |h| h.writer);
        held.readers += 1;
        Shared(())
    }

    impl Drop for Alone {
        fn drop(&mut self) {
            holders().writer = false;
            gate().turn.notify_all();
        }
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            holders().readers -= 1;
            gate().turn.notify_all();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{sync::mpsc, thread, time::Duration};

        #[test]
        fn a_stop_test_waits_for_every_shared_holder_and_shared_holders_do_not_wait_for_each_other()
        {
            let first = shared();
            let second = shared(); // A second fixture of the same test never waits.
            let (started, stop_began) = mpsc::channel();
            let stop = thread::spawn(move || {
                let _alone = alone();
                started.send(()).unwrap();
            });
            let quiet = Duration::from_millis(200);
            assert!(
                stop_began.recv_timeout(quiet).is_err(),
                "a Stop test ran beside two shared holders"
            );
            drop(second);
            assert!(
                stop_began.recv_timeout(quiet).is_err(),
                "a Stop test ran beside a shared holder"
            );
            drop(first);
            stop_began.recv_timeout(Duration::from_secs(10)).unwrap();
            stop.join().unwrap();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub struct PauseTestGuard {
    _alone: pause_test_gate::Alone,
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for PauseTestGuard {
    // Runs before the gate is let go: the next holder starts with Stop off.
    fn drop(&mut self) {
        pause::set(false);
    }
}

/// For a test that turns the company Stop on: no other such test and no [`pause_test_reader`] runs meanwhile.
#[cfg(any(test, feature = "test-support"))]
pub async fn pause_test_guard() -> PauseTestGuard {
    let alone = pause_test_gate::alone();
    pause::set(false);
    PauseTestGuard { _alone: alone }
}

/// For a test whose work must not see a Stop set by another test (an answer cut short as «paused»).
/// Hold it for the whole test, e.g. in a fixture; it never turns Stop on or off itself.
#[cfg(any(test, feature = "test-support"))]
pub struct PauseTestReader {
    _shared: pause_test_gate::Shared,
}

#[cfg(any(test, feature = "test-support"))]
pub fn pause_test_reader() -> PauseTestReader {
    PauseTestReader {
        _shared: pause_test_gate::shared(),
    }
}

/// Fixtures shared by the platform's tests and by tests of the application, whose slices supply the real compilers.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    pub static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    pub struct TempStore {
        pub dir: PathBuf,
        pub store: Store,
    }

    impl Default for TempStore {
        fn default() -> Self {
            Self::new()
        }
    }

    impl TempStore {
        pub fn new() -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("hornhoof-work-test-{}-{seq}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let store = Store::new(dir.clone(), 4 * 1024 * 1024);
            Self { dir, store }
        }

        pub fn write_crew(&self, crew: Value) {
            self.store
                .write_json(
                    "state/project.json",
                    &json!({
                        "revision": 1,
                        "records": {
                            "shared/crew": {
                                "revision": 1,
                                "value": crew,
                                "grants": {},
                                "spent": 0
                            }
                        }
                    }),
                )
                .unwrap();
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    pub fn remote_hex() -> String {
        "a".repeat(64)
    }

    pub fn sample_crew(remote_online: bool) -> Value {
        let remote_id = remote_hex();
        json!({
            "members": [
                {
                    "id": "human-1",
                    "name": "Captain",
                    "role": "Owner",
                    "kind": "human",
                    "subscriptionId": "sub-local"
                },
                {
                    "id": "agent-local",
                    "name": "Mira",
                    "role": "First Officer",
                    "kind": "agent",
                    "subscriptionId": "sub-local",
                    "model": "gpt-5",
                    "effort": "high",
                    "prompt": "Отвечай кратко и по делу.",
                    "skills": ["ops-task-watch", "summary"]
                },
                {
                    "id": "agent-remote",
                    "name": "Navigator",
                    "role": "Scout",
                    "kind": "agent",
                    "subscriptionId": "sub-remote",
                    "model": "claude-sonnet",
                    "effort": "medium",
                    "skills": ["research"]
                },
                {
                    "id": "agent-disabled",
                    "name": "Disabled",
                    "role": "Idle",
                    "kind": "agent",
                    "subscriptionId": "sub-disabled"
                },
                {
                    "id": "agent-no-profile",
                    "name": "Unbound",
                    "role": "Idle",
                    "kind": "agent",
                    "subscriptionId": "sub-no-profile"
                }
            ],
            "subscriptions": [
                {
                    "id": "sub-local",
                    "profileId": "prof-local-1",
                    "provider": "Codex",
                    "ownerId": "owner-1",
                    "enabled": true
                },
                {
                    "id": "sub-remote",
                    "profileId": "prof-remote-1",
                    "provider": "Claude",
                    "ownerId": "owner-1",
                    "machineId": remote_id,
                    "enabled": true
                },
                {
                    "id": "sub-disabled",
                    "profileId": "prof-disabled",
                    "provider": "Codex",
                    "ownerId": "owner-1",
                    "enabled": false
                },
                {
                    "id": "sub-no-profile",
                    "provider": "Codex",
                    "ownerId": "owner-1",
                    "enabled": true
                }
            ],
            "machines": [
                { "id": remote_id, "name": "Deck-2", "platform": "linux", "online": remote_online }
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use app_core::access::{Access, Principal};
    use axum::{Json, http::Method, routing::post};
    use serde_json::json;
    use std::{
        fs,
        sync::{Arc, atomic::Ordering},
    };

    #[test]
    fn the_agent_declaration_does_not_depend_on_a_letter() {
        let mut member = json!({"kind": "agent", "name": "Mira", "role": "Pilot"});
        let initial = standing_instructions(&member).unwrap();
        assert!(initial.starts_with("You are Mira, Pilot,"));
        member["message"] = json!("A letter is not a system instruction.");
        assert_eq!(standing_instructions(&member).unwrap(), initial);
    }

    /// P1: background work reaches another slice only through the calls that slice declared, as the caller declared.
    #[tokio::test]
    async fn the_port_of_the_dispatch_passes_declared_calls_and_refuses_the_rest() {
        use crate::ports::Caller;
        let ok = || async { Json(serde_json::json!({ "ok": true })) };
        let router = Router::new()
            .route("/api/shared/port-probe/ping", post(ok))
            .route("/api/shared/port-probe/machine", post(ok))
            .route("/api/shared/port-probe/hidden", post(ok));
        let tmp = TempStore::new();
        let port = Dispatch::for_test(router, tmp.store.clone()).port();
        let person = || {
            Caller::Access(Access {
                user: Some(Principal {
                    id: "captain".into(),
                    name: "Captain".into(),
                    email: String::new(),
                    owner: true,
                }),
                external: false,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            })
        };
        let body = || Some(serde_json::json!({}));
        let probe = "shared/port-probe";

        let declared = port
            .call(probe, Method::POST, "ping", person(), body())
            .await;
        assert_eq!(
            declared,
            Ok((StatusCode::OK, serde_json::json!({ "ok": true })))
        );
        // Served, but not declared: the port refuses it before the router sees it.
        let undeclared = port
            .call(probe, Method::POST, "hidden", person(), body())
            .await;
        assert_eq!(undeclared, Err(StatusCode::FORBIDDEN));
        // Declared for the installation acting for a machine, called with a person's access.
        let wrong_caller = port
            .call(probe, Method::POST, "machine", person(), body())
            .await;
        assert_eq!(wrong_caller, Err(StatusCode::FORBIDDEN));
        // The same declaration answers its own caller.
        let delegated = port
            .call(probe, Method::POST, "machine", Caller::Delegated, body())
            .await;
        assert_eq!(delegated.map(|(status, _)| status), Ok(StatusCode::OK));
    }
    #[test]
    fn slice_compilers_run_in_discovery_order_so_world_character_follows_workspace_skills() {
        fn base(_: &Value) -> Result<String, &'static str> {
            Ok("Base prompt".into())
        }
        fn skills(_: &Value) -> Result<String, &'static str> {
            Ok("Skill block".into())
        }
        fn character(_: &Value) -> Result<String, &'static str> {
            Ok("Character aboard (manners only)\nPatience 2/5".into())
        }
        let member = serde_json::json!({"id":"a","kind":"agent"});
        let message = compiled(&member, &[base, skills, character]).unwrap();
        let at = |needle: &str| message.find(needle).unwrap();
        assert!(at("Base prompt") < at("Skill block"));
        assert!(at("Skill block") < at("Character aboard"));
    }

    #[tokio::test]
    async fn staff_empty_when_fresh_no_ghost_dir_and_filters_bound_agents_including_offline_remote()
    {
        let _guard = pause_test_guard().await;
        // Fresh store pointing at a non-existent directory must never create it on read/dispatch.
        let ghost_seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let ghost_dir = std::env::temp_dir().join(format!(
            "hornhoof-work-ghost-{}-{ghost_seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&ghost_dir);
        let ghost_dispatch = Dispatch::for_test(
            Router::new(),
            Store::new(ghost_dir.clone(), 4 * 1024 * 1024),
        );
        assert!(ghost_dispatch.staff().unwrap().is_empty());
        assert!(
            !ghost_dir.exists(),
            "reading fresh store must not create ghost work directory"
        );

        let tmp = TempStore::new();
        let dispatch = Dispatch::for_test(Router::new(), tmp.store.clone());
        assert!(dispatch.staff().unwrap().is_empty());

        // Crew without bound agents must not create installation.json.
        tmp.write_crew(json!({
            "members": [{"id": "human-1", "name": "Captain", "role": "Owner", "kind": "human"}],
            "subscriptions": [],
            "machines": []
        }));
        assert!(dispatch.staff().unwrap().is_empty());
        assert!(!tmp.dir.join(INSTALLATION_PATH).exists());

        tmp.write_crew(sample_crew(true));
        let online_staff = dispatch.staff().unwrap();
        assert_eq!(online_staff.len(), 2);
        assert_eq!(online_staff[0].id, "agent-local");
        assert!(is_hex64(&online_staff[0].binding));
        assert_eq!(online_staff[1].id, "agent-remote");

        // Offline remote machine preserves its worker entry and exact binding.
        tmp.write_crew(sample_crew(false));
        let offline_staff = dispatch.staff().unwrap();
        assert_eq!(offline_staff, online_staff);
    }

    /// An agent on `spare`; with `bound` the crew binds its permissions to `main` and its own model there.
    fn two_seats(bound: bool) -> Value {
        let mut member = json!({"id":"agent-1","kind":"agent","name":"Ada","role":"Engineer",
            "subscriptionId":"spare","model":"gpt"});
        if bound {
            member["boundSubscriptionId"] = json!("main");
            member["boundModel"] = json!("opus");
            member["boundEffort"] = json!("high");
        }
        json!({"members": [member], "subscriptions": [
            {"id":"main","profileId":"p-main","provider":"Claude","ownerId":"captain","enabled":true},
            {"id":"spare","profileId":"p-spare","provider":"Codex","ownerId":"captain","enabled":true}
        ]})
    }

    #[test]
    fn permissions_follow_the_bound_seat_and_not_the_current_one() {
        let tmp = TempStore::new();
        let d = Dispatch::for_test(Router::new(), tmp.store.clone());
        let binding = || d.staff().unwrap()[0].binding.clone();
        // The same agent sitting on `main` itself, as before the crew moved it.
        let mut at_main = two_seats(false);
        at_main["members"][0] = json!({"id":"agent-1","kind":"agent","name":"Ada","role":"Engineer",
            "subscriptionId":"main","model":"opus","effort":"high"});
        tmp.write_crew(at_main);
        let at_main = binding();

        tmp.write_crew(two_seats(true));
        assert_eq!(binding(), at_main);

        tmp.write_crew(two_seats(false));
        assert_ne!(binding(), at_main);
    }
}
