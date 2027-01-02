//! F70: how an agent works with phones: by its tool `phone`. A phone is held by the agent (`lending.rs`).
use super::{
    actions::TEXT_MOST,
    driver::{self, Reached, Verb},
    listing, people,
    session::Bridge,
};
use app_platform::ports::agent_files::{Laid, Taken};
use axum::body::Bytes;
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const COMMAND_MAX: usize = 32 * 1024;

/// What an agent asks.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
enum Ask {
    List,
    Take { phone: String },
    Release { phone: String },
    Rename { phone: String, name: String },
    Remove { phone: String },
    Stop { phone: String },
    Resume { phone: String },
    Screen { phone: String },
    Shell { phone: String, command: String },
    Type { phone: String, text: String },
}

impl Ask {
    /// The phone as the agent named it and what to do to it; `None` for what is not done to a phone.
    fn verb(self) -> Option<(String, Verb)> {
        match self {
            Self::Screen { phone } => Some((phone, Verb::Capture)),
            Self::Shell { phone, command } => {
                let fits = (1..=COMMAND_MAX).contains(&command.len()) && !command.contains('\0');
                fits.then_some((phone, Verb::Shell(command)))
            }
            Self::Type { phone, text } => {
                let fits = (1..=TEXT_MOST).contains(&text.len());
                fits.then_some((phone, Verb::Type(text)))
            }
            Self::List
            | Self::Take { .. }
            | Self::Release { .. }
            | Self::Rename { .. }
            | Self::Remove { .. }
            | Self::Stop { .. }
            | Self::Resume { .. } => None,
        }
    }
}

/// What an agent is answered; the error is in words for the agent.
pub(super) enum Said {
    Json(Value),
    Png(Vec<u8>),
}
/// Why not: the word of the refusal, and what the agent reads.
pub(super) struct No {
    /// The tool tells the words alone; the tests ask which refusal it was.
    #[cfg_attr(not(test), allow(dead_code))]
    pub code: &'static str,
    pub words: String,
}
type Answer = std::result::Result<Said, No>;
fn no(code: &'static str) -> No {
    No {
        code,
        words: driver::message(code).to_owned(),
    }
}

/// The id of the phone an agent named by its id or name.
fn found(bridge: &Bridge, named: &str) -> std::result::Result<String, No> {
    let phones = bridge.lending.registry.list().unwrap_or_default();
    let phone = phones
        .into_iter()
        .find(|p| p.id == named || p.name == named);
    phone.map(|p| p.id).ok_or_else(|| no("phone_not_allowed"))
}

/// The member's name as the crew has it now.
pub(super) fn name_of(agent: &str) -> String {
    app_platform::documents::stored_member_name("shared/crew", agent)
}

/// The phone is another's: whose.
fn busy(bridge: &Bridge, phone: &str) -> No {
    let words = match bridge.lending.holder(phone) {
        Some(agent) => format!("busy, {} has it", name_of(&agent)),
        None => "busy".to_owned(),
    };
    No {
        code: "phone_busy",
        words,
    }
}
fn refused(bridge: &Bridge, phone: &str, code: &'static str) -> No {
    match code {
        "phone_busy" => busy(bridge, phone),
        code => no(code),
    }
}

/// One thing an agent asked, done.
pub(super) async fn say(bridge: &Bridge, agent: &str, body: Value) -> Answer {
    let ask = serde_json::from_value::<Ask>(body).map_err(|_| no("invalid_action"))?;
    let done = || Ok(Said::Json(json!({ "done": true })));
    // Giving a phone back goes through a pause: nothing goes to the phone.
    if let Ask::Release { phone } = &ask {
        bridge.lending.release(&found(bridge, phone)?, agent);
        return done();
    }
    if bridge.pause.is_paused() {
        return Err(no("paused"));
    }
    match ask {
        Ask::List => {
            let phones = listing::of(bridge, agent).await;
            let phones = phones.map_err(|_| no("unavailable"))?;
            Ok(Said::Json(json!({ "phones": phones })))
        }
        Ask::Take { phone } => {
            let id = found(bridge, &phone)?;
            let taken = driver::take(bridge, agent, &id).await;
            taken.map_err(|err| {
                if err == super::Error::Gone && bridge.pause.is_paused() {
                    return no("paused");
                }
                refused(bridge, &id, driver::code(err))
            })?;
            done()
        }
        Ask::Rename { phone, name } => {
            let renamed = bridge.registry.rename(&found(bridge, &phone)?, &name);
            let name = renamed.map_err(|err| no(driver::code(err)))?.name;
            let words = format!("Its name is {name} now.");
            Ok(Said::Json(json!({ "output": words })))
        }
        Ask::Remove { phone } => {
            let id = found(bridge, &phone)?;
            if bridge.lending.holder(&id).is_some_and(|it| it != agent) {
                return Err(busy(bridge, &id));
            }
            let removed = bridge.registry.remove(&id);
            removed.map_err(|err| no(driver::code(err)))?;
            bridge.lending.stop(&id);
            done()
        }
        Ask::Stop { phone } => {
            let stopped = people::set_lending(bridge, &found(bridge, &phone)?, false);
            stopped.map_err(|err| no(driver::code(err)))?;
            done()
        }
        Ask::Resume { phone } => {
            let resumed = people::set_lending(bridge, &found(bridge, &phone)?, true);
            resumed.map_err(|err| no(driver::code(err)))?;
            done()
        }
        ask => {
            let (phone, verb) = ask.verb().ok_or_else(|| no("invalid_action"))?;
            act(bridge, agent, &found(bridge, &phone)?, verb).await
        }
    }
}

/// An action: the phone is taken for the agent when it is free, and the one command goes to it.
async fn act(bridge: &Bridge, agent: &str, phone: &str, verb: Verb) -> Answer {
    let reached = driver::serve(bridge, agent, phone, verb).await;
    match reached.map_err(|code| refused(bridge, phone, code))? {
        Reached::Png(png) => Ok(Said::Png(png)),
        Reached::Output(output) => Ok(Said::Json(json!({ "output": output }))),
    }
}

/// The verb and its arguments of an order of the server, read as a line's own; a phone is not named in it.
pub(super) fn order(verb: &str, mut args: Value) -> Option<Verb> {
    let said = args.as_object_mut()?;
    let verb = if verb == "capture" { "screen" } else { verb };
    said.insert("do".into(), verb.into());
    said.insert("phone".into(), "-".into());
    let ask = serde_json::from_value::<Ask>(args).ok()?;
    ask.verb().map(|(_, verb)| verb)
}

/// The tool: what the agent asks, in words. A picture is laid at its computer and an apk is taken from there
/// (`ports::agent_files`).
pub(super) async fn tool(
    bridge: &Bridge,
    mut ask: Value,
    lay: impl Fn(&str, &str, &[u8]) -> Laid,
    fetch: impl Fn(&str, &str) -> Taken,
    captains: impl Fn(&str) -> bool,
) -> Value {
    let agent = ask["agent"].as_str().unwrap_or_default().to_owned();
    if let Some(said) = ask.as_object_mut() {
        said.retain(|key, _| key != "agent");
    }
    let answer = match ask["do"].as_str() {
        Some("found" | "add" | "pair") => return people::tool(bridge, &agent, &ask).await,
        Some("rename" | "remove") if !captains(&agent) => {
            return json!({ "refused": app_platform::tools::NOT_A_MEMBERS });
        }
        Some("install") => install(bridge, &agent, &ask, fetch).await,
        _ => say(bridge, &agent, ask).await,
    };
    match answer {
        Ok(Said::Png(png)) => match lay(&agent, "screen.png", &png) {
            Ok(path) => json!({ "done": path }),
            Err(words) => json!({ "refused": words }),
        },
        Ok(Said::Json(said)) => match (said["output"].as_str(), &said["phones"]) {
            (Some(output), _) => json!({ "done": output }),
            (None, Value::Null) => json!({ "done": "Done." }),
            (None, phones) => json!({ "done": phones.to_string() }),
        },
        Err(no) => json!({ "refused": no.words }),
    }
}

/// An apk file of the agent, put on a phone of this computer.
async fn install(
    bridge: &Bridge,
    agent: &str,
    ask: &Value,
    fetch: impl Fn(&str, &str) -> Taken,
) -> Answer {
    if bridge.pause.is_paused() {
        return Err(no("paused"));
    }
    let (Some(phone), Some(file)) = (ask["phone"].as_str(), ask["file"].as_str()) else {
        return Err(no("invalid_action"));
    };
    let id = found(bridge, phone)?;
    let phone = bridge.lending.registry.get(&id);
    if phone.is_ok_and(|p| p.machine.is_some()) {
        let words = "An apk installs only on a phone of the ship's own computer. On this phone open the app's Play Store page: am start -a android.intent.action.VIEW -d <url>.";
        return Err(No {
            code: "unavailable",
            words: words.to_owned(),
        });
    }
    let (_, apk) = fetch(agent, file).map_err(|words| No {
        code: "invalid_action",
        words: words.to_owned(),
    })?;
    act(bridge, agent, &id, Verb::Install(Bytes::from(apk))).await
}
