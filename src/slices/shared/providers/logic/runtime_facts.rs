//! What a line really runs with (F46): the model and effort its CLI reported, read only from the
//! CLI's own protocol answer, journal or status line; what it reported before and was kept; and,
//! where it reported nothing, the assignment. Pure functions, no I/O.
use serde_json::{Value, json};

/// The model an assistant message of OpenCode names, by its own `modelID`; the `providerID` beside it is our
/// alias in the configuration, not a name of anything.
pub(crate) fn opencode_model(info: &Value) -> Option<String> {
    let model = info["modelID"].as_str()?.trim();
    (!model.is_empty()).then(|| model.to_owned())
}

/// Where a value comes from (the contract's `FactSource`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Source {
    /// The live line's CLI reported it.
    #[serde(rename = "cli")]
    Cli,
    /// The CLI reported it earlier and it was kept (no live line now, or it has not said yet).
    #[serde(rename = "cli-cached")]
    CliCached,
    /// Nothing was reported: the assignment (the member's choice, fitted by `effortFor`).
    #[serde(rename = "setting")]
    Setting,
}

/// How the CLI reported it (the contract's `via`, the names of contract 3c).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Via {
    /// The answer of Codex's app-server to `thread/start`.
    #[serde(rename = "protocol")]
    Protocol,
    /// Claude Code's session journal.
    #[serde(rename = "journal")]
    Journal,
    /// The status line at the bottom of Antigravity's TUI.
    #[serde(rename = "status-line")]
    StatusLine,
}

fn name<T: serde::Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// The model and effort of a line, as the contract's `RuntimeFacts` carries them. Each value has its
/// own source: Claude's model comes from the journal while its effort is the setting. `via` and
/// `confirmed_at` (ms since the epoch) belong to the values the CLI reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RuntimeFacts {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub model_source: Option<Source>,
    pub effort_source: Option<Source>,
    pub via: Option<Via>,
    pub confirmed_at: Option<u64>,
}

impl RuntimeFacts {
    /// Whether the CLI reported anything here (now or before).
    pub(crate) fn confirmed(&self) -> bool {
        [self.model_source, self.effort_source]
            .iter()
            .any(|s| matches!(s, Some(Source::Cli | Source::CliCached)))
    }

    /// Values the CLI did not report taken from the assignment (`setting`); neither when the choice
    /// was left to the CLI and it has not said what it took.
    pub(crate) fn or_setting(self, model: Option<&str>, effort: Option<&str>) -> Self {
        let (model, model_source) = pick(self.model, self.model_source, model);
        let (effort, effort_source) = pick(self.effort, self.effort_source, effort);
        Self {
            model,
            effort,
            model_source,
            effort_source,
            ..self
        }
    }

    /// `{model?, effort?, modelSource?, effortSource?, via?, confirmedAt?}`; an unknown value is
    /// left out, never filled in.
    pub(crate) fn to_json(&self) -> Value {
        let mut out = json!({});
        for (key, value) in [("model", &self.model), ("effort", &self.effort)] {
            if let Some(v) = value {
                out[key] = json!(v);
            }
        }
        for (key, source) in [
            ("modelSource", self.model_source),
            ("effortSource", self.effort_source),
        ] {
            if let Some(s) = source {
                out[key] = name(s);
            }
        }
        if self.confirmed() {
            if let Some(v) = self.via {
                out["via"] = name(v);
            }
            if let Some(at) = self.confirmed_at {
                out["confirmedAt"] = json!(at);
            }
        }
        out
    }
}

/// A value with its source, else the assignment as the setting.
fn pick(
    fact: Option<String>,
    source: Option<Source>,
    setting: Option<&str>,
) -> (Option<String>, Option<Source>) {
    match fact {
        Some(v) => (Some(v), source),
        None => match setting {
            Some(s) => (Some(s.to_owned()), Some(Source::Setting)),
            None => (None, None),
        },
    }
}

#[cfg(test)]
#[path = "../tests/runtime_facts_tests.rs"]
mod tests;
