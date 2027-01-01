//! `GET /shown?with=<agent>`: the plan the page draws as a card under its letter in the captain's talk with the
//! first officer, until it is started.
use app_core::access::Access;
use app_platform::{access, documents};
use axum::{Extension, Json, Router, extract::Query, routing::get};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Talk {
    with: String,
}

pub(super) fn router() -> Router {
    Router::new().route("/shown", get(shown))
}

async fn shown(Query(talk): Query<Talk>, who: Option<Extension<Access>>) -> Json<Value> {
    let officer = documents::first_officer("shared/crew");
    let may = access::captain(who).is_ok() && officer.as_deref() == Some(talk.with.as_str());
    let kept = may.then(super::operations::kept).and_then(Result::ok);
    Json(plans(&kept.unwrap_or_default()))
}

fn plans(kept: &Value) -> Value {
    let card = kept["letter"].as_str().filter(|_| kept["started"] != true);
    let cards = card.map(|letter| json!({ "letter": letter, "block": kept["plan"].to_string() }));
    json!({ "plans": cards.into_iter().collect::<Vec<_>>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_plan_is_a_card_until_it_is_started() {
        let kept = json!({ "letter": "plan-1", "plan": { "title": "Shop" } });
        assert_eq!(plans(&kept)["plans"][0], json!({ "letter": "plan-1", "block": r#"{"title":"Shop"}"# }));
        let started = json!({ "letter": "plan-1", "plan": {}, "started": true });
        assert_eq!(plans(&started), json!({ "plans": [] }));
        assert_eq!(plans(&Value::Null), json!({ "plans": [] }));
    }
}
