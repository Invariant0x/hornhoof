use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub(super) fn router() -> Router {
    Router::new().route("/", get(briefing))
}

async fn briefing() -> Json<Value> {
    Json(json!({
        "entry": "chat",
        "inputs":["message","history"],
        "responses":["text","proposal","subgoalEdit"],
        "history":{"scope":"discussion","maxPairs":6,"persistent":false},
        "proposal":["title","result","branches"],
        "newRoles":{"subscription":"active","default":"officer","selectable":true},
        "requiresAcceptance": true,
        "requiresModel": true,
        "localPlanning": false,
        "firstTask": {"default": true, "requiresConsent": false, "agentsOnly": true, "coveredBy": "proposalAcceptance"},
        "subgoalEdit": ["title", "reason"]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn chat_proposals_need_confirmation_and_that_approval_starts_the_first_task() {
        let Json(meta) = briefing().await;
        assert_eq!(meta["entry"], "chat");
        assert_eq!(meta["requiresModel"], true);
        assert_eq!(meta["localPlanning"], false);
        assert_eq!(meta["requiresAcceptance"], true);
        assert_eq!(
            meta["firstTask"],
            json!({"default":true,"requiresConsent":false,"agentsOnly":true,"coveredBy":"proposalAcceptance"})
        );
    }
    #[tokio::test]
    async fn conversational_messages_are_separate_from_proposals_and_edit_ids_are_local() {
        let Json(meta) = briefing().await;
        assert_eq!(meta["inputs"], json!(["message", "history"]));
        assert_eq!(meta["responses"][0], "text");
        assert_eq!(meta["subgoalEdit"], json!(["title", "reason"]));
        assert_eq!(meta["history"]["persistent"], false);
        assert_eq!(meta["newRoles"]["selectable"], true);
        assert_eq!(meta["newRoles"]["subscription"], "active");
    }
}
