//! F76: delivers the handoffs of excluded crew members to the orchestrator's mailbox.
//!
//! `app_core::exclusion` carries the handoffs the assignments slice publishes. Each one becomes one
//! letter with a stable request id, so a repeat or a restart is a no-op and an offline recipient finds
//! the letter later. Once the mailbox has the letter the handoff is acknowledged.

use std::time::Duration;

use app_core::exclusion::{self, Handoff};
use axum::http::StatusCode;
use serde_json::{Value, json};

use super::api::{SystemLetter, deliver_system};

const TICK: Duration = Duration::from_secs(2);
/// The mailbox limits a request id to 80 characters.
const MAX_REQUEST: usize = 80;
/// The letter comes from the system, not from the excluded member.
const SENDER: &str = "handoff";

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let pending = exclusion::pending_handoffs();
            if pending.is_empty() {
                continue;
            }
            let crew = tokio::task::spawn_blocking(|| {
                app_platform::documents::read_records(&["workspace/crew"])
                    .and_then(|r| r.values.get("workspace/crew").cloned())
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
            drain(pending, &crew, deliver_system).await;
        }
    });
}

/// Delivers each handoff once and acknowledges every one whose answer will not change by repeating:
/// delivered, refused as malformed (400) or as another text for the same id (409), or addressed to a
/// member who has left the crew (403). The last stays on the board as handed to the orchestrator; a new
/// orchestrator does not take it over here.
async fn drain<F, Fut>(pending: Vec<Handoff>, crew: &Value, mut send: F)
where
    F: FnMut(SystemLetter) -> Fut,
    Fut: std::future::Future<Output = Result<bool, StatusCode>>,
{
    for handoff in pending {
        let p = prepare(&handoff, crew);
        let sent = send(SystemLetter {
            recipient: handoff.to.clone(),
            request: p.request,
            text: p.text,
            sender_id: SENDER.to_owned(),
            sender_name: p.sender_name,
            subscription: p.subscription,
            profile: p.profile,
            machine: p.machine,
            task: Some(json!({ "id": handoff.task, "title": clean(&handoff.title) })),
        })
        .await;
        if matches!(
            sent,
            Ok(_) | Err(StatusCode::BAD_REQUEST | StatusCode::CONFLICT | StatusCode::FORBIDDEN)
        ) {
            exclusion::acknowledge(&handoff.id);
        }
    }
}

struct Prepared {
    request: String,
    text: String,
    sender_name: String,
    subscription: String,
    profile: Option<String>,
    machine: Option<String>,
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

fn request_id(id: &str) -> String {
    if id.chars().count() <= MAX_REQUEST {
        return id.to_owned();
    }
    // Deterministic shortening: the same handoff always gets the same request id.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in id.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    format!("handoff:{hash:016x}")
}

fn language(crew: &Value) -> &'static str {
    let locale = crew["locale"]
        .as_str()
        .or_else(|| crew["language"].as_str())
        .unwrap_or("en")
        .to_lowercase();
    if locale.starts_with("ru") {
        "ru"
    } else if locale.starts_with("pt") {
        "pt"
    } else {
        "en"
    }
}

fn text(handoff: &Handoff, from_name: &str, who: &str, crew: &Value) -> String {
    let (title, progress) = (clean(&handoff.title), clean(&handoff.progress));
    match language(crew) {
        "ru" => format!(
            "Задача передана вам: «{title}» ({}). Исполнитель {from_name} исключён из экипажа. Остались исполнители: {who}. Ход работы: {progress}\nПереназначьте задачу; уже выполненные шаги заново не запускайте.",
            handoff.task
        ),
        "pt" => format!(
            "Tarefa entregue a você: «{title}» ({}). O responsável {from_name} foi excluído da tripulação. Responsáveis restantes: {who}. Andamento: {progress}\nReatribua a tarefa; não repita as etapas já concluídas.",
            handoff.task
        ),
        _ => format!(
            "Task handed to you: \"{title}\" ({}). Assignee {from_name} was excluded from the crew. Remaining assignees: {who}. Progress: {progress}\nReassign the task; do not rerun steps that are already done.",
            handoff.task
        ),
    }
}

fn prepare(handoff: &Handoff, crew: &Value) -> Prepared {
    let members = crew["members"].as_array().cloned().unwrap_or_default();
    let member = |id: &str| {
        members
            .iter()
            .find(|m| m["id"].as_str() == Some(id))
            .cloned()
    };
    let from_name = member(&handoff.from)
        .and_then(|m| m["name"].as_str().map(clean))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| handoff.from.clone());
    // The binding is the recipient's current one, as the client resolves it for a direct letter.
    let name_of = |id: &str| {
        member(id)
            .and_then(|m| m["name"].as_str().map(clean))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| id.to_owned())
    };
    let who = if handoff.remaining.is_empty() {
        "-".to_owned()
    } else {
        handoff
            .remaining
            .iter()
            .map(|id| name_of(id))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let sender_name = match language(crew) {
        "ru" => "Передача задач",
        "pt" => "Entrega de tarefas",
        _ => "Task handoff",
    };
    let target = member(&handoff.to).unwrap_or_default();
    let subscription = target["subscriptionId"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let link = crew["subscriptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| !subscription.is_empty() && s["id"].as_str() == Some(subscription.as_str()))
        .cloned()
        .unwrap_or_default();
    let nonempty = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    Prepared {
        request: request_id(&handoff.id),
        text: text(handoff, &from_name, &who, crew),
        sender_name: sender_name.to_owned(),
        subscription,
        profile: nonempty(&link["profileId"]),
        machine: nonempty(&target["machineId"]).or_else(|| nonempty(&link["machineId"])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn handoff(task: &str) -> Handoff {
        Handoff {
            id: exclusion::handoff_id("qa-x", task),
            task: task.into(),
            title: "Report".into(),
            from: "qa-x".into(),
            to: "mira".into(),
            remaining: vec!["qa-z".into()],
            progress: "Result so far: draft".into(),
        }
    }

    #[test]
    fn letter_names_task_progress_and_binding() {
        let crew = json!({"locale":"ru","members":[
            {"id":"qa-x","name":"Икс"},
            {"id":"qa-z","name":"Зед"},
            {"id":"mira","subscriptionId":"s1","machineId":"m1"},
        ],"subscriptions":[{"id":"s1","profileId":"p1"}]});
        let p = prepare(&handoff("t1"), &crew);
        assert!(
            p.text.contains("«Report» (t1)") && p.text.contains("Икс") && p.text.contains("draft")
        );
        assert!(
            p.text.contains("Остались исполнители: Зед.") && !p.text.contains("qa-z"),
            "names, not ids: {}",
            p.text
        );
        assert!(
            p.text.contains("draft\nПереназначьте"),
            "progress and the instruction are separated"
        );
        assert_eq!(p.sender_name, "Передача задач");
        assert_eq!(
            (
                p.subscription.as_str(),
                p.profile.as_deref(),
                p.machine.as_deref()
            ),
            ("s1", Some("p1"), Some("m1"))
        );
        assert!(
            prepare(&handoff("t1"), &json!({}))
                .text
                .starts_with("Task handed to you")
        );
    }

    #[tokio::test]
    async fn a_handoff_to_an_excluded_orchestrator_is_tried_once_and_not_repeated() {
        let h = handoff("t-excluded-orchestrator");
        exclusion::publish_handoffs(vec![h.clone()]);
        let tries = std::sync::atomic::AtomicUsize::new(0);
        for _tick in 0..3 {
            let pending: Vec<Handoff> = exclusion::pending_handoffs()
                .into_iter()
                .filter(|p| p.id == h.id)
                .collect();
            drain(pending, &json!({}), |_| {
                tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                async { Err(StatusCode::FORBIDDEN) }
            })
            .await;
        }
        assert_eq!(
            tries.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "one attempt, no loop"
        );
        assert!(exclusion::pending_handoffs().iter().all(|p| p.id != h.id));
    }

    #[test]
    fn long_ids_get_one_stable_short_request_id() {
        let long = exclusion::handoff_id("qa-x", &"t".repeat(100));
        let a = request_id(&long);
        assert!(a.chars().count() <= MAX_REQUEST && a == request_id(&long));
        assert_ne!(
            a,
            request_id(&exclusion::handoff_id("qa-x", &"u".repeat(100)))
        );
        assert_eq!(request_id("handoff:qa-x:t1"), "handoff:qa-x:t1");
    }
}
