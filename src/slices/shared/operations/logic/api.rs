//! F73: the duty engineer. Every ten minutes what stands (a turn that ended badly, a letter nobody takes,
//! a subscription that refuses, a machine that is gone) goes in one letter to the hired agent with the skill
//! `ops-task-watch`; the engineer's answer may take a letter off or write to somebody. Nothing else is done
//! by itself, and no model is asked while nothing has changed.

#[cfg(test)]
#[path = "../tests/round_tests.rs"]
mod tests;

use app_core::{
    access::Principal,
    activity::{Signal, Source, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SKILL: &str = "ops-task-watch";
const PATH: &str = "state/operations.duty.json";
/// A letter nobody has answered this long is news, unless its reader is working on it: a turn has no limit.
const LATE_MS: u64 = 30 * 60_000;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Duty {
    /// The letter to the engineer that waits for its answer.
    open: Option<Open>,
    /// What the last letter told: the same trouble is not told twice.
    told: Vec<String>,
    /// Who of the two the owner has been told is silent.
    noted: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Open {
    id: String,
    /// The letters the engineer was shown, by their number in it: (agent, letter id).
    letters: Vec<(String, String)>,
}

/// An operation of a neighbour slice: (operation, input). `None` when it refused.
type Ask<'a> = dyn Fn(&str, Value) -> Option<Value> + 'a;

struct Seen<'a> {
    crew: &'a Value,
    signals: &'a [Signal],
    now: u64,
}

pub(super) fn router() -> axum::Router {
    axum::Router::new()
}

/// One round over the running server.
pub(super) fn round() {
    if app_core::pause::is_paused() {
        return;
    }
    let Some(crew) = app_platform::documents::read_records(&["shared/crew"])
        .and_then(|mut records| records.values.remove("shared/crew"))
    else {
        return;
    };
    let Ok(store) = app_platform::storage::Store::configured().for_slice("shared/operations")
    else {
        return;
    };
    let Ok(saved) = store.read_json::<Duty>(PATH) else {
        return;
    };
    let mut duty = saved.unwrap_or_default();
    let who = Principal {
        id: "duty".into(),
        name: "Дежурный инженер".into(),
        email: String::new(),
        owner: true,
    };
    let ask = |op: &str, input: Value| {
        let from = super::resources();
        match op {
            "usage" => app_platform::operations::call("shared/providers", &who, op, input, from),
            "fleet_machines" => {
                app_platform::operations::call("shared/machines", &who, op, input, from)
            }
            _ => app_platform::operations::call("shared/inbox", &who, op, input, from),
        }
        .ok()
    };
    let signals = app_core::activity::snapshot();
    let seen = Seen {
        crew: &crew,
        signals: &signals,
        now: app_core::clock::now_ms(),
    };
    patrol(&seen, &ask, &mut duty);
    if let Err(error) = store.write_json(PATH, &duty) {
        eprintln!("duty engineer: the record is not written: {error}");
    }
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn agents(crew: &Value) -> impl Iterator<Item = &Value> {
    list(crew, "members").filter(|m| m["kind"] == "agent" && m["excluded"].is_null())
}

fn name(crew: &Value, id: &str) -> String {
    list(crew, "members")
        .find(|m| m["id"] == id)
        .and_then(|m| m["name"].as_str())
        .unwrap_or(id)
        .to_owned()
}

/// Letters that have waited too long while their reader is not at work: (agent, letter id, sender).
/// `None` when the mailbox could not be read: not knowing is not "none".
fn stuck(seen: &Seen, ask: &Ask) -> Option<Vec<(String, String, String)>> {
    let waiting = ask("waiting", json!({}))?;
    let late = list(&waiting, "letters")
        .filter(|l| {
            seen.now
                .saturating_sub(l["sinceMs"].as_u64().unwrap_or(seen.now))
                > LATE_MS
        })
        .filter(|l| l["busy"] != true)
        .map(|l| {
            let part = |key| str_of(l, key).to_owned();
            (part("agent"), part("id"), part("sender"))
        })
        .collect();
    Some(late)
}

/// Turns that ended badly, subscriptions that refuse and machines that are gone: (stable key, line).
/// `None` when the subscriptions or the machines could not be read.
fn troubles(seen: &Seen, ask: &Ask) -> Option<Vec<(String, String)>> {
    let mut found = Vec::new();
    for signal in seen.signals.iter().filter(|s| s.source == Source::Agent) {
        let how = match signal.state {
            State::Failure => "ход кончился ошибкой",
            State::Timeout => "ход оборвался без ответа",
            State::SignIn => "подписка просит войти",
            State::Limit => "подписка отказала по лимиту",
            _ => continue,
        };
        if agents(seen.crew).any(|a| a["id"] == signal.subject.as_str()) {
            found.push((
                format!("turn:{}:{}", signal.subject, signal.since_ms),
                format!("{}: {how}", name(seen.crew, &signal.subject)),
            ));
        }
    }
    let profiles: Vec<(&str, &str)> = list(seen.crew, "subscriptions")
        .filter(|s| agents(seen.crew).any(|a| a["subscriptionId"] == s["id"]))
        .filter_map(|s| Some((s["profileId"].as_str()?, str_of(s, "name"))))
        .collect();
    let ids: Vec<&str> = profiles.iter().map(|p| p.0).collect();
    if !ids.is_empty() {
        let answer = ask("usage", json!({ "profiles": ids }))?;
        for (id, title) in profiles {
            let usage = &answer["usage"][id];
            let how = if usage["confirmed"] == false {
                "вход не подтверждён"
            } else if usage["percent"].as_f64().is_some_and(|p| p >= 100.0) {
                "лимит исчерпан"
            } else {
                continue;
            };
            found.push((
                format!("subscription:{id}:{how}"),
                format!("подписка «{title}»: {how}"),
            ));
        }
    }
    let machines = ask("fleet_machines", json!({}))?;
    for machine in machines.as_array().into_iter().flatten() {
        let on: Vec<String> = agents(seen.crew)
            .filter(|a| a["machineId"] == machine["id"])
            .map(|a| name(seen.crew, str_of(a, "id")))
            .collect();
        if machine["revoked"] == true && !on.is_empty() {
            found.push((
                format!("machine:{}", str_of(machine, "id")),
                format!(
                    "машина «{}» отключена, на ней: {}",
                    str_of(machine, "name"),
                    on.join(", ")
                ),
            ));
        }
    }
    Some(found)
}

fn patrol(seen: &Seen, ask: &Ask, duty: &mut Duty) {
    let Some(engineer) = agents(seen.crew)
        .find(|a| list(a, "skills").any(|s| s == SKILL))
        .map(|a| str_of(a, "id").to_owned())
    else {
        return;
    };
    // Everything is read before anything is written: a round that could not read ends here.
    let (Some(stuck), Some(troubles)) = (stuck(seen, ask), troubles(seen, ask)) else {
        return;
    };

    // The engineer cannot be relied on to tell that the first officer, or the engineer, is silent:
    // the owner is told once.
    let silent: Vec<&str> = [
        app_platform::documents::officer_of(seen.crew),
        Some(engineer.as_str()),
    ]
    .into_iter()
    .flatten()
    .filter(|id| stuck.iter().any(|l| l.0 == *id))
    .collect();
    duty.noted.retain(|id| silent.contains(&id.as_str()));
    for id in silent {
        if duty.noted.iter().any(|told| told == id) {
            continue;
        }
        let who = name(seen.crew, id);
        let text = match str_of(seen.crew, "locale") {
            l if l.starts_with("ru") => format!("{who}: письмо ждёт ответа больше 30 минут."),
            l if l.starts_with("pt") => {
                format!("{who}: uma carta espera resposta há mais de 30 minutos.")
            }
            _ => format!("{who}: a letter has been waiting for more than 30 minutes."),
        };
        let note = json!({ "id": format!("duty-silent-{}-{id}", seen.now), "text": text });
        if ask("note", note).is_some() {
            duty.noted.push(id.to_owned());
        }
    }

    if let Some(open) = &duty.open {
        let asked = json!({ "agent": engineer, "requestIds": [open.id] });
        let Some(asked) = ask("answer", asked) else {
            return;
        };
        let answer = &asked["answers"][0];
        if answer["state"] == "waiting" {
            return;
        }
        if answer["state"] == "completed" {
            obey(seen, ask, open, str_of(answer, "text"));
        } else {
            // Taken off unanswered: nobody heard it, so what still stands is told again.
            duty.told.clear();
        }
        duty.open = None;
    }

    // What waits for the engineer is not for the engineer to lift.
    let letters: Vec<_> = stuck.into_iter().filter(|l| l.0 != engineer).collect();
    let mut keys: Vec<String> = letters
        .iter()
        .map(|l| format!("letter:{}:{}", l.0, l.1))
        .collect();
    let mut lines: Vec<String> = letters
        .iter()
        .enumerate()
        .map(|(n, (agent, _, sender))| {
            format!(
                "письмо {}: для {} от {sender} ждёт больше 30 минут",
                n + 1,
                name(seen.crew, agent)
            )
        })
        .collect();
    for (key, line) in troubles {
        keys.push(key);
        lines.push(line);
    }
    if keys.iter().all(|k| duty.told.contains(k)) {
        duty.told = keys;
        return;
    }
    let id = format!("duty-{}", seen.now);
    let text = format!(
        "Что стоит на корабле:\n{}\n\nЕсли нужно действие, ответь отдельной строкой: «снять письмо N» или «написать <кому>: текст». Иначе просто объясни, что видишь.",
        lines.join("\n")
    );
    let sent = json!({ "agent": engineer, "id": id, "text": text });
    if ask("send", sent).is_some() {
        duty.open = Some(Open {
            id,
            letters: letters.into_iter().map(|l| (l.0, l.1)).collect(),
        });
        duty.told = keys;
    }
}

/// The two things an answer may ask for, each on a line of its own.
fn obey(seen: &Seen, ask: &Ask, open: &Open, answer: &str) {
    for (n, line) in answer.lines().map(str::trim).enumerate() {
        if let Some(number) = line.strip_prefix("снять письмо ") {
            let letter = number
                .trim_end_matches('.')
                .parse::<usize>()
                .ok()
                .and_then(|n| open.letters.get(n.checked_sub(1)?));
            if let Some((agent, id)) = letter {
                ask("drop", json!({ "agent": agent, "id": id }));
            }
        } else if let Some((to, text)) = line
            .strip_prefix("написать ")
            .and_then(|rest| rest.split_once(':'))
        {
            let found = agents(seen.crew).find(|a| a["id"] == to.trim() || a["name"] == to.trim());
            if let Some(agent) = found {
                let id = format!("{}-{n}", open.id);
                let letter = json!({ "agent": str_of(agent, "id"), "id": id, "text": text.trim() });
                ask("send", letter);
            }
        }
    }
}
