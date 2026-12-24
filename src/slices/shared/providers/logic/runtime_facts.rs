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
    /// `opencode export` of the lane's session (F07/F66): the last completed answer's provider/model.
    #[serde(rename = "export")]
    Export,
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
    /// Facts the CLI reported now, by `via`.
    pub(crate) fn reported(model: Option<String>, effort: Option<String>, via: Via) -> Self {
        let any = model.is_some() || effort.is_some();
        Self {
            model_source: model.as_ref().map(|_| Source::Cli),
            effort_source: effort.as_ref().map(|_| Source::Cli),
            model,
            effort,
            via: any.then_some(via),
            confirmed_at: None,
        }
    }

    /// Whether the CLI reported anything here (now or before).
    pub(crate) fn confirmed(&self) -> bool {
        [self.model_source, self.effort_source]
            .iter()
            .any(|s| matches!(s, Some(Source::Cli | Source::CliCached)))
    }

    /// Stamps the time the CLI reported these, when it reported any.
    pub(crate) fn at(mut self, ms: u64) -> Self {
        if self.confirmed() {
            self.confirmed_at = Some(ms);
        }
        self
    }

    /// Only the values the CLI reported (what may be kept); `None` when there are none.
    pub(crate) fn reported_only(&self) -> Option<Self> {
        let keep = |v: &Option<String>, s: Option<Source>| match s {
            Some(Source::Cli | Source::CliCached) => (v.clone(), s),
            _ => (None, None),
        };
        let (model, model_source) = keep(&self.model, self.model_source);
        let (effort, effort_source) = keep(&self.effort, self.effort_source);
        let out = Self {
            model,
            effort,
            model_source,
            effort_source,
            via: self.via,
            confirmed_at: self.confirmed_at,
        };
        out.confirmed().then_some(out)
    }

    /// Values missing here taken from what the CLI reported before (`cli-cached`).
    pub(crate) fn or_cached(self, kept: Option<&Self>) -> Self {
        let Some(kept) = kept else { return self };
        let old = |v: &Option<String>| v.clone().map(|v| (v, Source::CliCached));
        let mut used = false;
        let mut fill =
            |now: (Option<String>, Option<Source>), before: Option<(String, Source)>| match (
                now, before,
            ) {
                ((Some(v), s), _) => (Some(v), s),
                ((None, _), Some((v, s))) => {
                    used = true;
                    (Some(v), Some(s))
                }
                ((None, _), None) => (None, None),
            };
        let (model, model_source) = fill((self.model, self.model_source), old(&kept.model));
        let (effort, effort_source) = fill((self.effort, self.effort_source), old(&kept.effort));
        let live = self.via.is_some();
        Self {
            model,
            effort,
            model_source,
            effort_source,
            via: if live {
                self.via
            } else if used {
                kept.via
            } else {
                None
            },
            confirmed_at: if live {
                self.confirmed_at
            } else if used {
                kept.confirmed_at
            } else {
                None
            },
        }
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

/// A model or effort as a CLI names it: short, printable, letters, digits, spaces and `.-_:/@()`.
fn plain(s: &str) -> bool {
    (1..=64).contains(&s.chars().count())
        && s == s.trim()
        && s.chars().any(char::is_alphanumeric)
        && s.chars().all(|c| {
            c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_' | ':' | '/' | '@' | '(' | ')')
        })
}

fn plain_name(v: &Value) -> Option<String> {
    v.as_str().filter(|s| plain(s)).map(str::to_owned)
}

/// Codex: what the answer of `thread/start` says it took (`model`, `reasoningEffort`), each only
/// when present. Whether a real Codex sends them is not confirmed by a run here.
pub(crate) fn codex_started(result: &Value) -> RuntimeFacts {
    RuntimeFacts::reported(
        plain_name(&result["model"]),
        plain_name(&result["reasoningEffort"]),
        Via::Protocol,
    )
}

/// Claude: the model an assistant line of the journal says answered (`message.model`). Claude
/// writes `<synthetic>` for its own error lines; side chains are not the line's own model.
pub(crate) fn claude_model(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["type"] != "assistant" || v["isSidechain"] == true {
        return None;
    }
    plain_name(&v["message"]["model"])
}

/// Antigravity: the status line `mode · model · effort` at the bottom of the visible screen, e.g.
/// `plan · Gemini Neon · high`, alone or at the right of a hint (`? for shortcuts    auto · …`, the
/// mode is what stands after the last run of spaces). Only the last non-empty line is read, so the conversation, the
/// person's input and the agent's answers above it never count; no such line, no facts.
pub(crate) fn antigravity_status(screen: &str) -> RuntimeFacts {
    let Some(last) = screen.lines().map(str::trim).rfind(|l| !l.is_empty()) else {
        return RuntimeFacts::default();
    };
    let mut parts: Vec<&str> = last.split(" · ").collect();
    parts[0] = parts[0].rsplit("  ").next().unwrap_or_default();
    match parts.as_slice() {
        [mode, model, effort] if [mode, model, effort].iter().all(|p| plain(p)) => {
            RuntimeFacts::reported(
                Some((*model).to_owned()),
                Some((*effort).to_owned()),
                Via::StatusLine,
            )
        }
        _ => RuntimeFacts::default(),
    }
}

#[cfg(test)]
#[path = "../tests/runtime_facts_tests.rs"]
mod tests;
