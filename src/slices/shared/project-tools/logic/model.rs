//! The store of shared/project-tools (F88): the modules of one project and their versions. What an earlier version
//! of the ship wrote and nothing reads any more travels on in `rest`, so writing the file loses none of it.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ToolKind {
    Tool,
    Extension,
    /// Shown on the bridge display.
    #[default]
    Dashboard,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Row {
    pub label: String,
    pub value: String,
    /// Percent, up or down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<f64>,
}

/// What one run of a module gave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    pub summary: String,
    pub rows: Vec<Row>,
    pub checked_at: u64,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Version {
    pub version: u32,
    pub created_at: u64,
    pub created_by: String,
    pub source_file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activated_at: Option<u64>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Tool {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: ToolKind,
    /// The version that is on; none: the module is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_version: Option<u32>,
    pub versions: Vec<Version>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_good_result: Option<Report>,
    /// Why the latest run failed; `last_good_result` is older than it then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_error: Option<String>,
    /// When the version that is on ran last, well or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran_at: Option<u64>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct ToolsStore {
    pub tools: Vec<Tool>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl ToolsStore {
    pub fn tool(&mut self, id: &str) -> Option<&mut Tool> {
        self.tools.iter_mut().find(|t| t.id == id)
    }

    pub fn named(&self, name: &str) -> Option<&Tool> {
        let name = name.to_lowercase();
        self.tools
            .iter()
            .find(|t| t.name.trim().to_lowercase() == name)
    }

    /// The module the bridge display shows: of the dashboards that are on, the one turned on last.
    pub fn shown(&self) -> Option<&Tool> {
        let on = |t: &&Tool| t.kind == ToolKind::Dashboard && t.active_version.is_some();
        self.tools.iter().filter(on).max_by_key(|t| {
            let version = t
                .versions
                .iter()
                .find(|v| Some(v.version) == t.active_version);
            version.and_then(|v| v.activated_at)
        })
    }
}
