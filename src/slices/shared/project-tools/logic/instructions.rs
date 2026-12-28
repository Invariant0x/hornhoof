//! F88: how the first officer asks for a JS module. It stands in the officer's instructions, not in each letter.
use serde_json::Value;

pub(super) const MODULES: &str = r#"In the captain's chat on the page, a JS module:
{"action":"project_tool","name":"Digest","kind":"dashboard","purpose":"Data","inputs":["web"],"permissions":["web:read"],"verificationHint":"Check","source":"const data = await web.json('https://example.invalid/data.json'); return { summary: String(data.title), rows: [{ label: 'Value', value: data.value }] };","answer":"Draft ready."}
"go":true: the captain's word to turn it on.
web.text too. The same name updates it.
kind: tool,extension,dashboard. inputs: goals,subgoals,tasks,results,web([]). perms: read:goals,read:subgoals,read:tasks,read:results,render:summary,web:read,export:local-report."#;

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
