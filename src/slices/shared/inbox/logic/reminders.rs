//! The `{"action":"schedule",…}` blocks of an answer: the server sets the timers, no page need be open.
use super::{InboxState, groups, hire_step, port, said_from};
use serde_json::{Value, json};

/// The answer as it is kept, and what the agent is to be told about timers that were not set; `None` when it
/// asks for none. An answer of blocks alone says in the crew's language what was set.
pub(super) async fn set(
    state: &InboxState,
    agent: &str,
    guest: Option<&str>,
    instruction: &str,
    requests: &[&str],
    answer: &str,
) -> Option<(String, Option<String>)> {
    let ours = |v: &Value| v["action"] == "schedule";
    let (words, blocks) = app_platform::blocks::cut(answer, ours, &["\"schedule\""])?;
    let crew = groups::crew(state).await;
    let id = super::off_tab_worker::batch_request_id(requests);
    let (mut set, mut refused) = (Vec::new(), Vec::new());
    for (n, block) in blocks.into_iter().enumerate() {
        let asked = match block {
            Ok(block) => {
                timer(&crew, agent, instruction, guest, &block).map(|input| (block, input))
            }
            Err(_) => Err("the schedule block is not valid JSON".to_owned()),
        };
        let done = match asked {
            Ok((block, mut input)) => {
                input["requestId"] = json!(match n {
                    0 => id.clone(),
                    n => format!("{id}.{n}"),
                });
                let said = hire_step(state, input).await;
                match said["refused"].as_str() {
                    Some(why) => Err(why.to_owned()),
                    None if said.is_object() => Ok(block),
                    None => Err("timers cannot be set now".to_owned()),
                }
            }
            Err(why) => Err(why),
        };
        match done {
            Ok(block) => set.push(line(&crew, &block)),
            Err(why) => refused.push(why),
        }
    }
    let mut text = match words.is_empty() {
        true => set.join("\n"),
        false => words,
    };
    if !refused.is_empty() {
        let not_set = say(&crew, "The reminder was not set.", &[]);
        text = [text.as_str(), &not_set].join("\n\n").trim().to_owned();
    }
    let why = (!refused.is_empty()).then(|| {
        format!(
            "A schedule block of your last answer was not taken: {}. Send only that one again.",
            refused.join("; ")
        )
    });
    Some((text, why))
}

/// What the schedules are asked for one block.
fn timer(
    crew: &Value,
    agent: &str,
    instruction: &str,
    guest: Option<&str>,
    block: &Value,
) -> Result<Value, String> {
    let order = block["order"].as_str().unwrap_or_default();
    let mut input = json!({
        "do": "schedule",
        "actorId": agent,
        "userInstruction": if instruction.trim().is_empty() { order } else { instruction },
        // A timer an invited person asked for says whom to tell: its letter is in no talk of theirs.
        "order": match guest {
            Some(name) => format!(
                "{order}\n(Asked by {name}: send them the result with {{\"action\":\"direct\",\"to\":{},\"text\":\"…\"}}.)",
                json!(name)
            ),
            None => order.to_owned(),
        },
        "once": block["once"] == true,
    });
    let whom = block["for"].as_str().unwrap_or_default().trim();
    let whom = whom.trim_start_matches('@').to_lowercase();
    if !whom.is_empty() {
        let found = crew["members"].as_array().into_iter().flatten().find(|m| {
            ["id", "name"]
                .iter()
                .any(|key| m[*key].as_str().is_some_and(|v| v.to_lowercase() == whom))
        });
        let found = found.ok_or("there is nobody of that name in the crew")?;
        input["targetAgentId"] = found["id"].clone();
    }
    if block["at"].is_string() {
        input["at"] = block["at"].clone();
        input["timeZone"] = json!(crew["timeZone"].as_str().unwrap_or("UTC"));
    } else {
        input["minutes"] = block["minutes"].clone();
    }
    Ok(input)
}

fn say(crew: &Value, english: &str, values: &[&str]) -> String {
    let locale = crew["locale"].as_str().unwrap_or_default();
    said_from(port::SAID, english, locale, values)
}

/// What a timer that was set says in the talk, when the agent said nothing.
fn line(crew: &Value, block: &Value) -> String {
    let once = block["once"] == true;
    let (words, when) = match block["at"].as_str() {
        Some(at) if once => ("At {}: {}", at.to_owned()),
        Some(at) => ("Daily at {}: {}", at.to_owned()),
        None if once => ("In {} min: {}", block["minutes"].to_string()),
        None => ("Every {} min: {}", block["minutes"].to_string()),
    };
    let order = block["order"].as_str().unwrap_or_default();
    say(crew, words, &[&when, order])
}
