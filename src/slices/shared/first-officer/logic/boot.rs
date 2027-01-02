//! The captain comes aboard: one letter to the first officer. It waits in their box until they can take it.

use app_platform::documents::{crew_principal, officer_of};
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::time::Duration;

const CREW: &str = "shared/crew";

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    app_platform::ports::crew::on_saved(CREW, saved);
}

/// The first officer of a record that holds them.
fn seated(crew: &Value) -> Option<&str> {
    let officer = officer_of(crew)?;
    let mut members = crew["members"].as_array()?.iter();
    members.any(|m| m["id"] == officer).then_some(officer)
}

/// The letter a save brings: the one with which the project first has a first officer.
fn letter(was: &Value, is: &Value, captain: &(String, String)) -> Option<Value> {
    if seated(was).is_some() {
        return None;
    }
    let (id, name) = captain;
    Some(json!({
        "to": seated(is)?,
        "id": format!("aboard-{id}"),
        "text": format!("The captain {name} has come aboard and has written nothing yet."),
    }))
}

fn saved(was: &Value, is: &Value) {
    let captain = app_core::aboard::people()
        .and_then(|people| people.into_iter().find(|p| p.owner))
        .map(|p| (p.id, p.name));
    let Some(letter) = captain.and_then(|captain| letter(was, is, &captain)) else {
        return;
    };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    // A thread of its own: it may wait long, and the runtime does not wait for it to stop.
    std::thread::spawn(move || {
        let _inside = runtime.enter();
        until_taken(Duration::from_secs(60), || {
            let ship = crew_principal("ship", "Ship");
            let (letter, from) = (letter.clone(), super::resources());
            app_platform::operations::call("shared/inbox", &ship, "send", letter, from)
        });
    });
}

/// The letter is sent again while the mailbox cannot take it just now; its id makes it arrive once.
fn until_taken(every: Duration, send: impl Fn() -> Result<Value, OperationError>) {
    while let Err(error) = send() {
        eprintln!("first-officer: the captain's coming aboard was not told: {error:?}");
        if error != OperationError::Internal {
            return;
        }
        std::thread::sleep(every);
    }
}

#[cfg(test)]
#[path = "../tests/aboard_tests.rs"]
mod tests;
