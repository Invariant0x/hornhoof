use app_core::access::{Access, Principal, Publication};
use app_platform::storage::{SliceStore, Store, StoreError};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;
use tower_http::set_header::SetResponseHeaderLayer;
#[path = "mail.rs"]
mod mail;
#[path = "model.rs"]
mod model;
use model::{BAD_LINK, BUSY, Links, Membership, NO_ACCESS, Scope, Window, timestamp};

const SLICE_ID: &str = "workspace/membership";
const DOCUMENT: &str = "state/membership.json";
type Result<T> = std::result::Result<T, Failure>;
type Form<T> = std::result::Result<Json<T>, JsonRejection>;
type Shared = Arc<Service>;
type Public = Option<Extension<Publication>>;

#[derive(Debug, Clone, Copy)]
struct Failure(StatusCode, &'static str);
impl Failure {
    const INTERNAL: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Не удалось получить доступ к данным команды.",
    );
    const FORM: Self = Self(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Проверьте заполнение формы.",
    );
    const OPEN: Self = Self(StatusCode::CONFLICT, "Сначала выйдите из текущего профиля.");
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
fn fields<T>(form: Form<T>) -> Result<T> {
    form.map(|Json(data)| data).map_err(|_| Failure::FORM)
}

struct Records {
    store: SliceStore,
    links: Links,
}
impl Records {
    fn load(&self) -> Result<Membership> {
        let doc = match self
            .store
            .read_json::<Membership>(DOCUMENT)
            .map_err(|_| Failure::INTERNAL)?
        {
            None => Membership::default(),
            Some(doc) if doc.members().any(|user| user.owner) => doc,
            Some(_) => return Err(Failure::INTERNAL),
        };
        publish_aboard(&doc);
        Ok(doc)
    }
    fn save(&self, doc: &Membership) -> Result<()> {
        self.store.write_json(DOCUMENT, doc).map_err(|e| match e {
            StoreError::Quota => Failure(
                StatusCode::INSUFFICIENT_STORAGE,
                "Недостаточно места для сохранения.",
            ),
            _ => Failure::INTERNAL,
        })?;
        publish_aboard(doc);
        Ok(())
    }
}

struct Service {
    records: Mutex<Records>,
    attempts: Mutex<[Window; 2]>,
    workers: Arc<Semaphore>,
    send: Option<mail::Sender>,
    instance: String,
}
impl Service {
    fn admit(&self, external: bool, key: &str) -> Result<()> {
        self.attempts.lock().map_err(|_| Failure::INTERNAL)?[external as usize].admit(key)
    }
    fn current(&self, doc: &Membership, user: Option<Principal>, external: bool) -> Session {
        let machine_name = user
            .as_ref()
            .and_then(|_| std::env::var("HORNHOOF_MACHINE_NAME").ok());
        let members = if user.is_some() {
            doc.members().map(Identity::from).collect()
        } else {
            vec![]
        };
        Session {
            user: user.map(Identity::from),
            members,
            setup: doc.new_installation(),
            external,
            mail_ready: self.send.is_some(),
            instance: (!external).then(|| self.instance.clone()),
            machine_name,
        }
    }
    fn reply(&self, access: &Access, user: Principal, doc: &Membership) -> Result<Response> {
        let cookie = (access.begin)(user.clone()).ok_or(Failure::INTERNAL)?;
        let header = HeaderValue::from_str(&cookie).map_err(|_| Failure::INTERNAL)?;
        Ok((
            [(header::SET_COOKIE, header)],
            Json(self.current(doc, Some(user), access.external)),
        )
            .into_response())
    }
}

// One lock covers the membership document and consumption of all local or
// external capabilities. Network delivery always happens after this lock.
async fn run<T: Send + 'static>(
    service: Shared,
    job: impl FnOnce(&Service, &mut Records, Membership) -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = service
        .workers
        .clone()
        .try_acquire_owned()
        .map_err(|_| BUSY)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut state = service.records.lock().map_err(|_| Failure::INTERNAL)?;
        let doc = state.load()?;
        job(&service, &mut state, doc)
    })
    .await
    .map_err(|_| Failure::INTERNAL)?
}

fn instance(raw: Option<String>) -> String {
    raw.filter(|name| {
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
    .unwrap_or_else(|| "keel".into())
}

pub(super) fn router() -> Router {
    let store = Store::configured()
        .for_slice(SLICE_ID)
        .unwrap_or_else(|e| panic!("{e}"));
    routes(store, mail::configured())
}
/// Public ids and names for world workers; emails and links stay private.
fn publish_aboard(doc: &Membership) {
    app_core::aboard::publish(
        doc.members()
            .map(|user| app_core::aboard::Person {
                id: user.id,
                name: user.name,
                owner: user.owner,
            })
            .collect(),
    );
}

fn routes(store: SliceStore, send: Option<mail::Sender>) -> Router {
    let records = Records {
        store,
        links: Links::default(),
    };
    // Publish who is aboard at startup, before the first browser request.
    let _ = records.load();
    let shared = Arc::new(Service {
        records: Mutex::new(records),
        attempts: Mutex::new([Window::default(), Window::default()]),
        workers: Arc::new(Semaphore::new(12)),
        send,
        instance: instance(std::env::var("HORNHOOF_INSTANCE").ok()),
    });
    Router::new()
        .route("/", get(session))
        .route("/setup", post(setup))
        .route("/accept", post(accept))
        .route("/login", post(login))
        .route("/redeem", post(redeem))
        .route("/profile", post(edit_profile))
        .route("/logout", post(logout))
        .route("/invitations", get(invitations).post(invite))
        .route("/revoke", post(revoke))
        .layer(DefaultBodyLimit::max(4096))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .with_state(shared)
}

#[derive(Serialize)]
struct Identity {
    id: String,
    name: String,
    email: String,
    owner: bool,
}
impl From<Principal> for Identity {
    fn from(p: Principal) -> Self {
        Self {
            id: p.id,
            name: p.name,
            email: p.email,
            owner: p.owner,
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    user: Option<Identity>,
    members: Vec<Identity>,
    setup: bool,
    external: bool,
    mail_ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    machine_name: Option<String>,
}

async fn session(
    State(service): State<Shared>,
    Extension(access): Extension<Access>,
) -> Result<Json<Session>> {
    run(service, move |s, _, doc| {
        let user = doc.principal(access.user.as_ref());
        Ok(Json(s.current(&doc, user, access.external)))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    email: String,
    name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Acceptance {
    email: String,
    name: String,
    token: String,
}

async fn setup(
    State(service): State<Shared>,
    Extension(access): Extension<Access>,
    form: Form<Profile>,
) -> Result<Response> {
    if access.external {
        return Err(NO_ACCESS);
    }
    enroll(service, access, fields(form)?, None, None).await
}
async fn accept(
    State(service): State<Shared>,
    publication: Public,
    Extension(access): Extension<Access>,
    form: Form<Acceptance>,
) -> Result<Response> {
    let Acceptance { email, name, token } = fields(form)?;
    let audience = if access.external {
        Some(publication.and_then(|p| p.audience()).ok_or(BAD_LINK)?)
    } else {
        None
    };
    enroll(
        service,
        access,
        Profile { name, email },
        Some(token),
        audience,
    )
    .await
}
async fn enroll(
    service: Shared,
    access: Access,
    data: Profile,
    token: Option<String>,
    audience: Option<String>,
) -> Result<Response> {
    if access.user.is_some() {
        return Err(Failure::OPEN);
    }
    let email = model::email(&data.email)?;
    let name = model::profile(&data.name)?;
    service.admit(access.external, &email)?;
    run(service, move |s, state, mut doc| {
        doc.select_audience(audience.as_deref());
        let user = doc.register(email, name, token.as_deref(), timestamp()?)?;
        state.save(&doc)?;
        s.reply(&access, user, &doc)
    })
    .await
}
async fn edit_profile(
    State(service): State<Shared>,
    Extension(access): Extension<Access>,
    form: Form<Profile>,
) -> Result<Response> {
    if access.external {
        return Err(NO_ACCESS);
    }
    let data = fields(form)?;
    let email = model::email(&data.email)?;
    let name = model::profile(&data.name)?;
    run(service, move |s, state, mut doc| {
        let owner = doc.edit(access.user.as_ref(), name, email, timestamp()?)?;
        if access
            .user
            .as_ref()
            .is_some_and(|user| user.email != owner.email)
        {
            app_platform::owner_link::invalidate(state.store.as_store())
                .map_err(|_| Failure::INTERNAL)?;
            state.links.invalidate(&owner.id);
        }
        state.save(&doc)?;
        s.reply(&access, owner, &doc)
    })
    .await
}

// The session guard already matched Host and Origin. A local sign-in is
// pinned to that exact loopback origin. External access also requires the
// same publication lease, even if a later lease reuses a hostname.
fn target(headers: &HeaderMap, external: bool, publication: &Public) -> Result<(String, Scope)> {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .ok_or(BAD_LINK)?;
    let audience = if external {
        let active = publication.as_ref().ok_or(BAD_LINK)?;
        if active.origin().as_deref() != Some(origin) {
            return Err(BAD_LINK);
        }
        active.audience().ok_or(BAD_LINK)?
    } else {
        let host = origin
            .strip_prefix("http://")
            .and_then(|v| v.parse::<axum::http::uri::Authority>().ok())
            .ok_or(BAD_LINK)?;
        if host.as_str().contains('@')
            || !matches!(host.host(), "localhost" | "127.0.0.1" | "[::1]")
        {
            return Err(BAD_LINK);
        }
        origin.to_owned()
    };
    Ok((origin.to_owned(), Scope { external, audience }))
}
fn destination(headers: &HeaderMap, access: &Access, publication: &Public) -> Result<Scope> {
    if let Some(audience) = publication.as_ref().and_then(|p| p.audience()) {
        return Ok(Scope {
            external: true,
            audience,
        });
    }
    // Same-origin browser GETs omit Origin. Host was validated by the guard.
    if !access.external {
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .ok_or(BAD_LINK)?;
        return Ok(Scope {
            external: false,
            audience: format!("http://{host}"),
        });
    }
    Err(BAD_LINK)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    email: String,
    #[serde(default)]
    language: String,
}
async fn login(
    State(service): State<Shared>,
    publication: Public,
    Extension(access): Extension<Access>,
    headers: HeaderMap,
    form: Form<Login>,
) -> Result<(StatusCode, Json<Value>)> {
    let data = fields(form)?;
    let email = model::email(&data.email)?;
    let (origin, scope) = target(&headers, access.external, &publication)?;
    service.admit(access.external, &email)?;
    if let Some(send) = service.send.clone() {
        let message = run(service, move |_, state, doc| {
            let Some(user) = doc.by_email(&email) else {
                return Ok(None);
            };
            let now = timestamp()?;
            let Ok(grant) = state.links.issue(user, scope, false, now) else {
                return Ok(None);
            };
            Ok(Some(mail::message(
                email,
                &origin,
                &grant.token,
                &data.language,
            )))
        })
        .await?;
        if let Some(message) = message {
            send(message)
        }
    }
    Ok((StatusCode::ACCEPTED, Json(json!({"accepted":true}))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redemption {
    token: String,
}
async fn redeem(
    State(service): State<Shared>,
    publication: Public,
    Extension(access): Extension<Access>,
    headers: HeaderMap,
    form: Form<Redemption>,
) -> Result<Response> {
    if access.user.is_some() {
        return Err(Failure::OPEN);
    }
    let token = fields(form)?.token;
    if token.len() != 43 {
        return Err(BAD_LINK);
    }
    let (_, scope) = target(&headers, access.external, &publication)?;
    service.admit(access.external, "redeem")?;
    run(service, move |s, state, doc| {
        let user = if let Some(user) = state.links.redeem(&doc, &token, &scope, timestamp()?) {
            user
        } else {
            if access.external {
                return Err(BAD_LINK);
            }
            let owner = doc.members().find(|user| user.owner).ok_or(BAD_LINK)?;
            if !app_platform::owner_link::consume(state.store.as_store(), &token)
                .map_err(|_| Failure::INTERNAL)?
            {
                return Err(BAD_LINK);
            }
            owner
        };
        s.reply(&access, user, &doc)
    })
    .await
}

async fn logout(Extension(access): Extension<Access>) -> Result<Response> {
    let cookie = HeaderValue::from_str(&(access.end)()).map_err(|_| Failure::INTERNAL)?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

async fn invitations(
    State(service): State<Shared>,
    publication: Public,
    Extension(access): Extension<Access>,
    headers: HeaderMap,
) -> Result<Json<Vec<model::Pending>>> {
    run(service, move |_, state, mut doc| {
        doc.owner(access.user.as_ref())?;
        let scope = destination(&headers, &access, &publication)?;
        let now = timestamp()?;
        doc.select_audience(scope.external.then_some(scope.audience.as_str()));
        let mut list = doc.pending(now);
        list.extend(state.links.pending(&scope, now));
        Ok(Json(list))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipient {
    email: String,
}
async fn invite(
    State(service): State<Shared>,
    publication: Public,
    Extension(access): Extension<Access>,
    headers: HeaderMap,
    form: Form<Recipient>,
) -> Result<Json<model::Issued>> {
    let email = model::email(&fields(form)?.email)?;
    run(service, move |s, state, mut doc| {
        doc.owner(access.user.as_ref())?;
        s.admit(access.external, &email)?;
        let scope = destination(&headers, &access, &publication)?;
        let now = timestamp()?;
        if let Some(user) = doc.by_email(&email) {
            return state.links.issue(user, scope, true, now).map(Json);
        }
        let issued = doc.invite(email, now, scope.external.then_some(scope.audience))?;
        state.save(&doc)?;
        Ok(Json(issued))
    })
    .await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revoke {
    id: String,
}
async fn revoke(
    State(service): State<Shared>,
    Extension(access): Extension<Access>,
    form: Form<Revoke>,
) -> Result<StatusCode> {
    let id = fields(form)?.id;
    if id.len() != 22 {
        return Err(Failure::FORM);
    }
    run(service, move |s, state, mut doc| {
        doc.owner(access.user.as_ref())?;
        s.admit(access.external, &id)?;
        if !state.links.revoke(&id) {
            doc.revoke(&id);
            state.save(&doc)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
