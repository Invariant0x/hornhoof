//! F88: how the first officer asks for a JS module. It stands in the officer's instructions, not in each letter.
use serde_json::Value;

pub(super) const MODULES: &str =
    "A goal that needs a tool of its own gets a JS module: propose_module saves it for the captain to turn on.";

pub(super) fn compile(member: &Value) -> Result<String, &'static str> {
    let officer = app_platform::documents::first_officer("shared/crew");
    Ok(of(officer.as_deref(), member))
}

pub(super) fn of(officer: Option<&str>, member: &Value) -> String {
    match officer {
        Some(id) if member["id"] == id => MODULES.to_owned(),
        _ => String::new(),
    }
}
