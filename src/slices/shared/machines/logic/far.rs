//! The agents of a computer that joined this ship, on the ship's side: every request about such an agent goes to the
//! core of its computer, and what that computer tells of them is heard. The computer's side is `lent`.
use super::{directory::Shared, protocol::nonce};
use app_core::pause;
use app_platform::{
    aicore::{self, Refused, Said},
    documents::{self, CrewSnapshot},
    storage::Store,
    work::{MachineOfMember, machine_of_member},
};
use serde_json::{Value, json};
use std::{sync::OnceLock, time::Duration};

/// The events a computer tells its ship.
const TOLD: [&str; 3] = ["terminal.update", "delivery.written", "agent.said"];
/// The most bytes of a line in one packet. A longer one goes in pieces: a file is up to 20 MiB, a packet is not.
pub(super) const PIECE: usize = 1 << 20;
pub(super) fn refused(code: &str) -> Refused {
    Refused {
        code: code.into(),
        // The page and the agent are told by the code.
        why: code.into(),
        retryable: true,
    }
}

/// The next piece of a line, at most `PIECE` bytes of whole characters, and what is left.
pub(super) fn cut(line: &str) -> (&str, &str) {
    let mut at = line.len().min(PIECE);
    while !line.is_char_boundary(at) {
        at -= 1;
    }
    line.split_at(at)
}

/// The computer the crew puts this agent on; `None`: this one, or no agent of the crew.
pub(super) fn computer_of(crew: &CrewSnapshot, agent: &str) -> Option<String> {
    match machine_of_member(crew, agent) {
        MachineOfMember::Machine(machine) => Some(machine),
        _ => None,
    }
}

/// The road of `app_platform::aicore`.
pub(super) fn road(named: Option<&str>, op: &str, body: &Value) -> Option<Said> {
    let machine = match named {
        Some(machine) => machine.to_owned(),
        None => {
            let agent = body["agent_id"].as_str()?;
            let crew = documents::crew_snapshot(&Store::current()).ok()??;
            computer_of(&crew, agent)?
        }
    };
    Some(toward(
        super::operating(),
        machine,
        op,
        body,
        pause::is_paused(),
    ))
}

/// One request on its way to the computer. A stopped company gives no letter to anybody's core.
pub(super) fn toward(
    dir: Option<Shared>,
    machine: String,
    op: &str,
    body: &Value,
    paused: bool,
) -> Said {
    if paused && op == "delivery.submit" {
        return Box::pin(async { Err(refused("paused")) });
    }
    let line = json!({ "op": op, "body": body }).to_string();
    Box::pin(async move {
        let dir = dir.ok_or_else(|| refused("away"))?;
        asked(&dir, &machine, &line).await
    })
}

/// Asks a computer and waits for its answer, both in as many pieces as they are long.
async fn asked(dir: &Shared, machine: &str, line: &str) -> Result<Value, Refused> {
    let id = nonce().map_err(|_| refused("away"))?;
    let order = |body: Value| async move {
        tokio::select! {
            told = super::ask_node(dir, machine, "program", body) => match told {
                Ok((status, axum::Json(told))) if status.is_success() => Ok(told),
                _ => Err(refused("away")),
            },
            // One that is no longer heard is not waited for: the page says it now.
            () = silent(dir, machine) => Err(refused("away")),
        }
    };
    let mut rest = line;
    let mut reply = loop {
        let (piece, after) = cut(rest);
        rest = after;
        let told = order(json!({ "id": id, "text": piece, "more": !rest.is_empty() })).await?;
        if rest.is_empty() {
            break told;
        }
    };
    let mut said = String::new();
    loop {
        said.push_str(reply["text"].as_str().unwrap_or_default());
        if reply["more"] != true {
            break;
        }
        reply = order(json!({ "id": id })).await?;
    }
    let mut said: Value = serde_json::from_str(&said).map_err(|_| refused("away"))?;
    let error = &said["error"];
    match error["code"].as_str() {
        None => Ok(said["result"].take()),
        Some(code) => Err(Refused {
            code: code.to_owned(),
            why: error["why"].as_str().unwrap_or_default().to_owned(),
            retryable: error["retryable"] == true,
        }),
    }
}

/// Ends when the computer is no longer heard.
async fn silent(dir: &Shared, machine: &str) {
    while dir.read(|book| book.fleet.at_hand(machine).is_ok()) == Ok(true) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// How every agent a computer has lent stands, watched again: the ship or the computer was away.
pub(super) async fn follow_there(dir: &Shared, machine: &str, crew: &CrewSnapshot) -> Vec<String> {
    let line = json!({ "op": "agent.list", "body": {} }).to_string();
    let list = asked(dir, machine, &line).await.unwrap_or_default();
    let agents = list["agents"].as_array().into_iter().flatten();
    let own = |agent: &&str| computer_of(crew, agent).as_deref() == Some(machine);
    agents
        .filter_map(Value::as_str)
        .filter(own)
        .map(str::to_owned)
        .collect()
}

/// Set by the application's router: its ship hears its computers again.
static MEETING: OnceLock<()> = OnceLock::new();

/// A computer is heard again: what stood on its core is watched anew, and whoever subscribed there does it again.
pub(super) fn met(machine: &str) {
    let (Some(()), Some(dir)) = (MEETING.get(), super::operating()) else {
        return;
    };
    let machine = machine.to_owned();
    dir.forget(|book| book.fleet.restarted(&machine));
    tokio::spawn(async move {
        watch_again(&dir, &machine).await;
        let _ = tokio::task::spawn_blocking(aicore::again).await;
    });
}

async fn watch_again(dir: &Shared, machine: &str) {
    let Ok(Some(crew)) = documents::crew_snapshot(&Store::current()) else {
        return;
    };
    for agent in follow_there(dir, machine, &crew).await {
        if let Err(refused) = aicore::follow(&agent).await {
            eprintln!("machines: an agent is not watched: {}", refused.code);
        }
    }
}

/// The computers of this ship that are heard now.
fn computers() -> Vec<String> {
    let Some(dir) = super::operating() else {
        return Vec::new();
    };
    let listed = dir.read(|book| book.fleet.listed()).unwrap_or_default();
    let ids = listed.into_iter().map(|machine| machine.id);
    ids.filter(|id| dir.read(|book| book.fleet.at_hand(id).is_ok()) == Ok(true))
        .collect()
}

/// The ship's part, for the application: the road of its requests, and its computers watched again when its own core
/// came up, which forgets how everybody stood.
pub(super) fn open_road() {
    let _ = MEETING.set(());
    aicore::reached_by(road, computers);
    aicore::on_up(|| {
        let (Some(dir), Ok(runtime)) = (super::operating(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        for machine in computers() {
            let dir = dir.clone();
            runtime.spawn(async move { watch_again(&dir, &machine).await });
        }
    });
}

/// What of a computer's news the ship takes: of the agents the crew puts there, and of one it left only that a
/// letter the ship's record still has there was typed (`at_turn`).
pub(super) fn news_of<'a>(
    from: &str,
    crew: &CrewSnapshot,
    news: &'a [(String, Value)],
    at_turn: impl Fn(&str) -> bool,
) -> Vec<&'a (String, Value)> {
    let of_its_own = |(name, body): &&(String, Value)| {
        let agent = body["agent_id"].as_str().unwrap_or_default();
        TOLD.contains(&name.as_str())
            && (computer_of(crew, agent).as_deref() == Some(from)
                || name == "delivery.written" && at_turn(agent))
    };
    news.iter().filter(of_its_own).collect()
}
