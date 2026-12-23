//! F98: the owner moves a subscription's sign-in between computers of the fleet (`local` is the ship itself). The ship
//! only carries it: from the answer of one computer into the order to another, through memory, never into a record or a log.
use super::{
    DataResult, Error, Result, Service, Shared, ask_newer, ask_node, local, policy,
    same_version,
};
use app_core::access::{Access, Delegated, Principal};
use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const LOCAL: &str = "local";
/// The longest the new computer is waited for before anything of the sign-in is taken.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);

/// Whether the agent has an unfinished task with a repository; none when it cannot be told.
#[derive(Clone)]
pub(super) struct CodeTasks(Arc<AskCodeTasks>);
type AskCodeTasks = dyn Fn(&Principal, &str) -> Option<bool> + Send + Sync;
impl CodeTasks {
    pub(super) fn platform() -> Self {
        Self(Arc::new(|who, agent| {
            let asked = app_platform::operations::call(
                "shared/assignments",
                who,
                "has_code_task",
                json!({ "agentId": agent }),
                super::super::resources(),
            );
            asked.ok()?["open"].as_bool()
        }))
    }
    #[cfg(test)]
    pub(super) fn answering(open: bool) -> Self {
        Self(Arc::new(move |_, _| Some(open)))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Move {
    /// None: the captain connects the subscription to one more computer and moves nobody (F100).
    #[serde(default)]
    agent_id: String,
    from: String,
    to: String,
    profile_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Release {
    machine: String,
    profile_id: String,
}

fn owner_at_the_screen<'a>(
    access: &'a Access,
    delegated: &Option<Extension<Delegated>>,
) -> Result<&'a Principal> {
    if delegated.is_some() || access.external {
        return Err(Error::DENIED);
    }
    access.user.as_ref().filter(|u| u.owner).ok_or(Error::DENIED)
}

/// An order to the profiles of one computer. A refusal of another computer is its own answer, passed on as it is.
async fn on(dir: &Shared, machine: &str, body: Value) -> DataResult {
    if machine == LOCAL {
        let port = dir.port().ok_or(Error::RUNTIME_NOT_READY)?;
        let done = policy::invoke(&port, "profiles", Some(body)).await?;
        return Ok((StatusCode::OK, Json(done)));
    }
    if !super::protocol::valid_id(machine) {
        return Err(Error::INVALID);
    }
    let told = ask_newer(dir, machine, "profiles", body).await?;
    // A version without this order refuses it as a wrong one.
    if told.0 == StatusCode::BAD_REQUEST && !same_version(dir, machine)? {
        return Err(Error::MACHINE_OUTDATED);
    }
    Ok(told)
}

/// A computer that has just gone still counts as online, and an order to it would stand for the whole term of a call:
/// it is asked for its list of subscriptions first, and one that says nothing is offline.
async fn answers_now(dir: &Shared, machine: &str) -> Result<()> {
    let within = dir.call_wait().min(ANSWERS_WITHIN);
    let asked = ask_node(dir, machine, "profiles", Value::Null);
    match tokio::time::timeout(within, asked).await {
        Ok(Err(refused)) if refused != Error::TIMEOUT => Err(refused),
        Ok(Ok(_)) => Ok(()),
        _ => Err(Error::MACHINE_OFFLINE),
    }
}

/// The id of the copy: that of the source, so that a repeat overwrites it. Every installation has a `main`, so the
/// copy of one gets a name of its own, in the shape a profile id has (`p` and up to 39 hex digits).
fn copy_id(from: &str, profile: &str) -> String {
    match (profile, from) {
        ("main", LOCAL) => "pa0".to_owned(),
        ("main", _) => format!("pa{}", &from[..from.len().min(30)]),
        _ => profile.to_owned(),
    }
}

/// `POST /sign-in` `{agentId, from, to, profileId}` → `{profileId}`: the sign-in of `profileId` of `from` stands on `to`
/// too. The record of the crew is the screen's to rewrite, and the copy left at `from` is taken off by `/sign-in/release`
/// after that. Refused before anything is taken: an agent with an open task in a repository (its copy does not move yet),
/// and a computer that does not answer.
pub(super) async fn copy(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Extension(tasks): Extension<CodeTasks>,
    Json(wanted): Json<Move>,
) -> DataResult {
    let who = owner_at_the_screen(&access, &delegated)?;
    if wanted.from == wanted.to || wanted.profile_id.is_empty() {
        return Err(Error::INVALID);
    }
    if !wanted.agent_id.is_empty()
        && (tasks.0)(who, &wanted.agent_id).ok_or(Error::RUNTIME_NOT_READY)?
    {
        return Err(Error::CODE_TASK_OPEN);
    }
    let dir = local(&access, dir)?;
    if wanted.to != LOCAL {
        answers_now(&dir, &wanted.to).await?;
    }
    let take = json!({"action": "take", "id": wanted.profile_id});
    let (status, Json(mut sign_in)) = on(&dir, &wanted.from, take).await?;
    if !status.is_success() {
        return Ok((status, Json(sign_in)));
    }
    let id = copy_id(&wanted.from, &wanted.profile_id);
    sign_in["action"] = json!("put");
    sign_in["id"] = json!(id);
    let (status, told) = on(&dir, &wanted.to, sign_in).await?;
    if !status.is_success() {
        return Ok((status, told));
    }
    eprintln!(
        "sign-in moved: subscription {} from {} to {} by {}",
        wanted.profile_id, wanted.from, wanted.to, who.id
    );
    Ok((StatusCode::OK, Json(json!({ "profileId": id }))))
}

/// `POST /sign-in/release` `{machine, profileId}`: the copy that nobody works on any more is taken off.
pub(super) async fn release(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(wanted): Json<Release>,
) -> DataResult {
    let who = owner_at_the_screen(&access, &delegated)?;
    let dir = local(&access, dir)?;
    let drop = json!({"action": "drop", "id": wanted.profile_id});
    // Tried once: a copy left there has no subscription in the record and gets no turns.
    let done = on(&dir, &wanted.machine, drop).await;
    if !matches!(&done, Ok((status, _)) if status.is_success()) {
        eprintln!(
            "sign-in stayed: subscription {} on {}, asked by {}",
            wanted.profile_id, wanted.machine, who.id
        );
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    // With no service at all, anything asked of a computer before the refusal would answer otherwise.
    #[tokio::test]
    async fn an_agent_with_an_open_code_task_is_refused_before_anything_is_taken() {
        let owner = Principal {
            id: "cap".into(),
            name: "Cap".into(),
            email: String::new(),
            owner: true,
        };
        let access = Access {
            user: Some(owner),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        };
        let open = CodeTasks(Arc::new(|_, _| Some(true)));
        let wanted = Move {
            agent_id: "mira".into(),
            from: LOCAL.into(),
            to: "f".repeat(64),
            profile_id: "p1".into(),
        };
        let refused = copy(
            State(None),
            Extension(access),
            None,
            Extension(open),
            Json(wanted),
        )
        .await;
        assert_eq!(refused.err(), Some(Error::CODE_TASK_OPEN));
    }

    // F100: the «+» moves nobody, so there is no task to ask about. With no service it stops at the next step.
    #[tokio::test]
    async fn a_copy_for_nobody_asks_about_no_task() {
        let owner = Principal {
            id: "cap".into(),
            name: "Cap".into(),
            email: String::new(),
            owner: true,
        };
        let access = Access {
            user: Some(owner),
            external: false,
            begin: Arc::new(|_| None),
            end: Arc::new(String::new),
        };
        let wanted: Move = serde_json::from_value(
            serde_json::json!({"from": LOCAL, "to": "f".repeat(64), "profileId": "p1"}),
        )
        .unwrap();
        let refused = copy(
            State(None),
            Extension(access),
            None,
            Extension(CodeTasks::answering(true)),
            Json(wanted),
        )
        .await;
        assert_ne!(refused.err(), Some(Error::CODE_TASK_OPEN));
    }

    // Carrying a sign-in and taking a copy off are the captain's: a member who is not changes only their own record.
    #[tokio::test]
    async fn a_member_who_is_not_the_captain_carries_no_sign_in_and_takes_none_off() {
        let access = || {
            Extension(Access {
                user: Some(Principal {
                    id: "guest".into(),
                    name: "Guest".into(),
                    email: String::new(),
                    owner: false,
                }),
                external: false,
                begin: Arc::new(|_| None),
                end: Arc::new(String::new),
            })
        };
        let wanted = Move {
            agent_id: "mira".into(),
            from: LOCAL.into(),
            to: "f".repeat(64),
            profile_id: "p1".into(),
        };
        let tasks = Extension(CodeTasks(Arc::new(|_, _| Some(false))));
        let carried = copy(State(None), access(), None, tasks, Json(wanted)).await;
        assert_eq!(carried.err(), Some(Error::DENIED));
        let taken = Release {
            machine: LOCAL.into(),
            profile_id: "p1".into(),
        };
        let released = release(State(None), access(), None, Json(taken)).await;
        assert_eq!(released.err(), Some(Error::DENIED));
    }

    #[test]
    fn a_copy_is_named_as_a_profile_may_be() {
        let machine = "f".repeat(64);
        for from in [LOCAL, machine.as_str()] {
            let id = copy_id(from, "main");
            let hex = id.strip_prefix('p').unwrap();
            assert!((1..=39).contains(&hex.len()), "{id}");
            assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        }
        assert_eq!(copy_id(LOCAL, "p1f"), "p1f");
    }
}
