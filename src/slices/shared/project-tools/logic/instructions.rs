//! F88: what the first officer has for JS modules. It stands in the officer's instructions, not in each letter.
use serde_json::Value;

pub(super) const MODULES: &str = "set_module writes a JS module of the ship, runs it and turns it on; the bridge display shows a dashboard one.";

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
