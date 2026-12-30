//! HTTP routes of the world (mounted at `/api/directions/ship/routines`):
//! - `GET /?since=<revision>` snapshot (`contract/world.ts`), or 204 when nothing changed
//! - `GET /character/{id}`, `POST /initiative {enabled}`, `/hold {id, hold}`, `/order {id, steps}`, `/revert {id}`,
//!   `/muster`, `/muster/clear` (the captain's commands: `captain.rs`)

use std::time::Instant;

use app_core::access::{Access, Principal};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Query, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use app_platform::origin;

#[path = "aboard.rs"]
pub(super) mod aboard;
#[path = "captain.rs"]
mod captain;
#[path = "model.rs"]
pub(super) mod model;
#[path = "service.rs"]
pub(super) mod service;
#[path = "ship.rs"]
pub(super) mod ship;
#[path = "visibility.rs"]
pub(super) mod visibility;

use model::character;
use service::{Shared, shared};

const MAX_BODY: usize = 4 * 1024;
pub(super) const DECOR: &str = "directions/ship/decor";

type Failure = (StatusCode, String);

pub(super) fn router() -> Router {
    let app = if aboard::enabled() {
        Router::new()
            .route("/character/{id}", get(get_character))
            .with_state(shared())
            .merge(aboard::routes())
    } else {
        routes(shared())
    };
    app.route("/runtime", get(aboard::status).post(aboard::again))
}

fn routes(shared: Shared) -> Router {
    Router::new()
        .route("/", get(snapshot))
        .route("/initiative", post(post_initiative))
        .route("/hold", post(captain::hold))
        .route("/order", post(captain::order))
        .route("/revert", post(captain::revert))
        .route("/character/{id}", get(get_character))
        .route("/muster", post(captain::muster))
        .route("/muster/clear", post(captain::muster_clear))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(axum::middleware::map_response(no_store))
        .with_state(shared)
}

async fn no_store(mut res: Response) -> Response {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res
}

fn fail((status, message): Failure) -> Response {
    let code = message
        .starts_with("The game is paused")
        .then_some("paused");
    (status, Json(json!({ "error": message, "code": code }))).into_response()
}
fn failure(status: StatusCode, message: &str) -> Failure {
    (status, message.to_owned())
}

fn authorize(
    headers: &HeaderMap,
    access: Option<Extension<Access>>,
    mutate: bool,
) -> Result<Principal, Failure> {
    let user = access.and_then(|Extension(a)| a.user);
    let Some(user) = user else {
        return Err(failure(StatusCode::UNAUTHORIZED, "Sign in to the project"));
    };
    if origin::cross_site(headers) {
        return Err(failure(StatusCode::FORBIDDEN, "Access denied"));
    }
    if mutate && !user.owner {
        return Err(failure(
            StatusCode::FORBIDDEN,
            "Only the owner may run the crew's daily life",
        ));
    }
    Ok(user)
}

fn lock(shared: &Shared) -> Result<std::sync::MutexGuard<'_, service::Service>, Failure> {
    shared.lock().map_err(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The crew life state is unavailable",
        )
    })
}

#[derive(Deserialize)]
struct Since {
    since: Option<u64>,
}

async fn snapshot(
    State(shared): State<Shared>,
    method: Method,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    Query(q): Query<Since>,
) -> Response {
    if let Err(e) = authorize(&headers, access, false) {
        return fail(e);
    }
    let mut guard = match lock(&shared) {
        Ok(g) => g,
        Err(e) => return fail(e),
    };
    // A 204 confirms a live viewer too. HEAD and failed requests do not.
    if method == Method::GET {
        let epoch = app_core::pause::epoch();
        guard.observe(Instant::now(), epoch, app_core::pause::paused_since(epoch));
    }
    if q.since == Some(guard.state.revision) {
        return StatusCode::NO_CONTENT.into_response();
    }
    Json(guard.snapshot()).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitiativeBody {
    enabled: bool,
}
#[derive(Deserialize)]
struct CharacterQuery {
    lang: Option<String>,
}

/// The character as the card shows it, under the header of the block in the work instructions.
/// Readable by the owner and by the member themself.
async fn get_character(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(q): Query<CharacterQuery>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        let user = authorize(&headers, access, false)?;
        if !user.owner && user.id != id {
            return Err(failure(
                StatusCode::FORBIDDEN,
                "The character is visible to the owner and the member themselves",
            ));
        }
        let guard = lock(&shared)?;
        let lang = q.lang.unwrap_or_else(|| "en".into());
        let language = match lang.get(..2) {
            Some("ru") => 1,
            Some("pt") => 2,
            _ => 0,
        };
        let person = guard.state.person(&id);
        let text = person.map_or_else(String::new, |p| character::card_line(p, language));
        let mut answer = json!({ "id": id, "lang": lang, "text": text });
        if aboard::enabled()
            && let Some(profile) = person.filter(|p| p.absent_since.is_none())
        {
            answer["profile"] = json!({"id":id,"traits":profile.traits,"progress":profile.progress,
                "biography":profile.biography});
        }
        Ok(answer)
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

fn body<T>(raw: Result<Json<T>, JsonRejection>, shape: &str) -> Result<T, Failure> {
    raw.map(|Json(v)| v)
        .map_err(|_| failure(StatusCode::UNPROCESSABLE_ENTITY, shape))
}

async fn post_initiative(
    State(shared): State<Shared>,
    headers: HeaderMap,
    access: Option<Extension<Access>>,
    raw: Result<Json<InitiativeBody>, JsonRejection>,
) -> Response {
    let run = || -> Result<Value, Failure> {
        authorize(&headers, access, true)?;
        let req = body(raw, "Expected JSON like {enabled}")?;
        let mut guard = lock(&shared)?;
        if guard.state.alive != req.enabled {
            guard.state.alive = req.enabled;
            guard.state.revision += 1;
        }
        guard.save();
        Ok(guard.snapshot())
    };
    run().map(|v| Json(v).into_response()).unwrap_or_else(fail)
}

#[cfg(test)]
#[path = "../tests/api_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/progression_api_tests.rs"]
mod progression_api_tests;
