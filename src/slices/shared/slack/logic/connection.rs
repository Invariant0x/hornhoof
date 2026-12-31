//! The workspace's connection at the core, which asks Slack for what comes and sends what goes. The token stays in
//! the private place of the ship: the core is given it again with every change of what it listens to.

use super::engine::Engine;
use super::manage::SlackError;
use super::model::{App, State};
use app_platform::ports::channel::{disconnect, revision, standing};
use serde_json::{Value, json};

/// The adapter of the core that speaks to Slack.
const ADAPTER: &str = "channel-slack";
/// The connection a token is tried on, before it is known whose it is.
const PROBE: &str = "slack-setup";

/// The connection of an app's bot at the core, which pins a connection to them: another is another connection.
pub(super) fn connection_of(app: &App) -> String {
    format!("slack-{}-{}", app.team_id, app.bot_user_id)
}

/// What the connection listens to: the group channels, the direct channels, the threads of agents and what linked
/// people react to.
fn wanted(state: &State, app: &App, token: &str) -> Value {
    let channels = state.channels.iter();
    let channels: Vec<&String> = channels
        .filter(|(_, c)| c.blocked.is_none() && c.conversation.is_some())
        .map(|(id, _)| id)
        .collect();
    let threads: Vec<Value> = state
        .links
        .values()
        .flat_map(|l| l.threads.values().map(|ts| json!({ "channel": l.dm, "ts": ts })))
        .collect();
    let people = state.links.values().filter(|_| !app.no_reactions);
    let people: Vec<&String> = people.map(|l| &l.slack_id).collect();
    json!({
        "bot_token": token,
        "team_id": app.team_id,
        "bot_user_id": app.bot_user_id,
        "channels": channels,
        "direct_messages": true,
        "threads": threads,
        "reaction_users": people,
    })
}

impl Engine {
    /// The connection of the connected workspace.
    pub(super) fn connection(&self) -> Option<String> {
        let app = self.app()?;
        self.keep().token().map(|_| connection_of(&app))
    }

    async fn connect_core(&self, connection: &str, config: &Value) -> Result<u64, SlackError> {
        let next = revision(self.doors(), connection).await;
        let revision = next.map_err(|_| SlackError::unreachable())?;
        let asked = json!({
            "connection_id": connection,
            "adapter": ADAPTER,
            "config_ref": connection,
            "revision": revision,
            "config": config,
        });
        let connected = self.core("channel.connect", asked).await;
        connected.map_err(|_| SlackError::unreachable())?;
        Ok(revision)
    }

    /// Takes a connection off the core.
    pub(super) async fn drop_connection(&self, connection: &str) -> Result<(), SlackError> {
        let dropped = disconnect(self.doors(), connection).await;
        dropped.map_err(|_| SlackError::unreachable())
    }

    /// Gives the core what there is to listen to, when that changed since it was last given.
    pub(super) async fn configure(&self) -> Result<(), SlackError> {
        let mut given = self.given.lock().await;
        let (Some(app), Some(token)) = (self.app(), self.keep().token()) else {
            return Ok(());
        };
        let config = self.read(|s| wanted(s, &app, &token));
        let config = config.map_err(|_| SlackError::unreachable())?;
        if given.as_ref() != Some(&config) {
            self.connect_core(&connection_of(&app), &config).await?;
            *given = Some(config);
        }
        Ok(())
    }

    /// Whose a token is and what it may do, as Slack says it through the core.
    pub(super) async fn identify(&self, token: &str) -> Result<App, SlackError> {
        let config = json!({ "bot_token": token });
        let revision = self.connect_core(PROBE, &config).await?;
        let me = self.manage(PROBE, revision, "auth_test", json!({})).await;
        // A probe left behind listens to nothing.
        let _ = self.drop_connection(PROBE).await;
        let me = me?;
        let field = |k: &str| me[k].as_str().map(str::to_owned);
        let may = |right: &str| {
            let scopes = me["scopes"].as_array();
            scopes.is_none_or(|all| all.iter().any(|scope| scope == right))
        };
        match (field("team_id"), field("user_id")) {
            (Some(team_id), Some(bot_user_id)) => Ok(App {
                team: field("team").unwrap_or_else(|| team_id.clone()),
                url: field("url").unwrap_or_default(),
                team_id,
                bot_name: field("user").unwrap_or_else(|| bot_user_id.clone()),
                bot_user_id,
                connected_at: 0,
                connections: 0,
                no_files: !may("files:write"),
                no_reactions: !may("reactions:read"),
            }),
            _ => Err(SlackError {
                error: Some("invalid_auth".into()),
                retry_after: None,
            }),
        }
    }

    /// The word of the page for how the app stands, by what the core last heard of Slack.
    pub(super) async fn heard(&self) -> &'static str {
        let Some(connection) = self.connection() else {
            return "idle";
        };
        let Some(state) = standing(self.doors(), &connection).await else {
            return "slack_unreachable";
        };
        match state["status"].as_str() {
            Some("auth_required") => "token_revoked",
            Some("retry" | "unsupported") => "slack_unreachable",
            _ => "running",
        }
    }
}
