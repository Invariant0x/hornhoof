use app_core::access::{Access, Publication};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;
use tower_http::set_header::SetResponseHeaderLayer;

use app_platform::storage::Store;

const SLICE_ID: &str = "shared/public-link";
#[path = "relay.rs"]
mod relay;
#[path = "tunnel.rs"]
mod tunnel;
#[path = "vault.rs"]
mod vault;

use relay::{Gateway, Hornhoof, Running};
use vault::{Binding, Vault, valid_name};

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug, Clone, Copy)]
struct Failure(StatusCode, &'static str);
impl Failure {
    const NAME: Self = Self(
        StatusCode::BAD_REQUEST,
        "Укажите имя из 1–63 строчных латинских букв, цифр и одиночных дефисов внутри имени.",
    );
    const LOCKED: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Не удалось прочитать адрес. Проверьте исходный ключ защиты установки.",
    );
    const MISSING_KEY: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Не настроен ключ защиты внешнего адреса. Проверьте установку сервера.",
    );
    const LOCAL: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Не удалось подготовить защищённое подключение.",
    );
    const SAVE: Self = Self(
        StatusCode::INSUFFICIENT_STORAGE,
        "Не удалось сохранить состояние внешнего доступа.",
    );
    const CLIENT: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Недоступен компонент frpc или хранилище доверенных сертификатов.",
    );
    const REMOTE: Self = Self(
        StatusCode::BAD_GATEWAY,
        "Сервис адресов Hornhoof недоступен. Повторите попытку позже.",
    );
    const START: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Не удалось подключиться к адресу проекта. Повторяем подключение.",
    );
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

struct Controller<G> {
    gateway: G,
    vault: Arc<Vault>,
    clients: Mutex<Clients>,
}

#[derive(Default)]
struct Clients {
    transport: Option<Running>,
    alias: Option<Running>,
}

type Shared<G> = Arc<Controller<G>>;

#[derive(Default, Serialize)]
struct Status {
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
}

impl Status {
    fn message(state: &'static str, message: &'static str) -> Self {
        Self {
            state,
            message: Some(message),
            ..Self::default()
        }
    }
    fn active(url: String) -> Self {
        Self {
            state: "active",
            url: Some(url),
            ..Self::default()
        }
    }
}

enum Action {
    Show,
    Enable(String),
    Restore,
}

impl<G: Gateway> Controller<G> {
    fn new(gateway: G, vault: Vault) -> Shared<G> {
        Arc::new(Self {
            gateway,
            vault: Arc::new(vault),
            clients: Mutex::default(),
        })
    }

    async fn reserve(&self, name: Option<&str>) -> Result<Binding> {
        if let Some(name) = name {
            return self.gateway.reserve(name).await;
        }
        for _ in 0..3 {
            let name = u64::from_be_bytes(vault::random()?) & 0x00ff_ffff_ffff_ffff;
            match self.gateway.reserve(&format!("{name:014x}")).await {
                Err(Failure(StatusCode::CONFLICT, _)) => continue,
                other => return other,
            }
        }
        Err(Failure::REMOTE)
    }

    async fn store(&self, vault: &Vault, binding: &Binding) -> Result<()> {
        if let Err(e) = vault.save(Some(binding)) {
            let _ = self.gateway.release(binding).await;
            return Err(e);
        }
        Ok(())
    }

    async fn apply(&self, publication: Publication, action: Action) -> Result<Status> {
        if let Some(ref fixed) = publication.configured {
            if matches!(action, Action::Enable(_)) {
                return Err(Failure(
                    StatusCode::CONFLICT,
                    "Адрес назначен администратором.",
                ));
            }
            return Ok(Status {
                state: "configured",
                url: Some(fixed.clone()),
                ..Status::default()
            });
        }
        let requested = match &action {
            Action::Enable(name) if !valid_name(name) => return Err(Failure::NAME),
            Action::Enable(name) => Some(name.as_str()),
            _ => None,
        };
        let mut clients = self.clients.lock().await;
        let saved = match self.vault.load() {
            Ok(binding) => binding,
            Err(e) if matches!(action, Action::Show) => {
                return Ok(Status::message("unavailable", e.1));
            }
            Err(e) => return Err(e),
        };
        let alias_vault = self.vault.alias();
        let alias = alias_vault.load()?;
        let available = publication.port != 0 && self.gateway.available();
        if matches!(action, Action::Show) {
            if let Some(url) = publication.origin() {
                return Ok(Status::active(url));
            }
            let lost = clients.transport.as_ref().is_some_and(Running::lost)
                || clients.alias.as_ref().is_some_and(Running::lost);
            let name = alias.or(saved).map(|b| b.name);
            let state = if lost {
                "lost"
            } else if name.is_some() {
                "saved"
            } else if available {
                "off"
            } else {
                "unavailable"
            };
            return Ok(Status {
                state,
                name,
                message: (!available).then_some(Failure::CLIENT.1),
                url: None,
            });
        }
        if !available {
            return Err(Failure::CLIENT);
        }
        let primary = match saved {
            Some(binding) => binding,
            None => {
                let binding = self.reserve(requested).await?;
                self.store(&self.vault, &binding).await?;
                binding
            }
        };
        if !clients.transport.as_ref().is_some_and(Running::live) {
            clients.transport = Some(
                self.gateway
                    .start(&primary, publication.transport())
                    .await?,
            );
        }
        let current = alias.as_ref().unwrap_or(&primary);
        if let Some(name) = requested.filter(|name| *name != current.name) {
            if name == primary.name {
                alias_vault.save(None)?;
                publication.set_alias(None);
                if let Some(old) = clients.alias.take() {
                    old.shutdown().await;
                }
            } else {
                let replacement = self.reserve(Some(name)).await?;
                self.switch(&publication, &mut clients, &replacement, true)
                    .await?;
            }
            if let Some(old) = alias {
                let _ = self.gateway.release(&old).await;
            }
        } else if let Some(binding) = alias.as_ref()
            && !clients.alias.as_ref().is_some_and(Running::live)
        {
            self.switch(&publication, &mut clients, binding, false)
                .await?;
        }
        publication
            .origin()
            .map(Status::active)
            .ok_or(Failure::START)
    }

    // The permanent host keeps every already paired machine online. Replace only the web name.
    async fn switch(
        &self,
        publication: &Publication,
        clients: &mut Clients,
        binding: &Binding,
        fresh: bool,
    ) -> Result<()> {
        let site = Publication::new(publication.port, None);
        let next = match self.gateway.start(binding, site.clone()).await {
            Ok(next) => next,
            Err(e) => {
                if fresh {
                    let _ = self.gateway.release(binding).await;
                }
                return Err(e);
            }
        };
        if fresh && let Err(e) = self.store(&self.vault.alias(), binding).await {
            next.shutdown().await;
            return Err(e);
        }
        publication.set_alias(Some(&site));
        if let Some(old) = clients.alias.replace(next) {
            old.shutdown().await;
        }
        Ok(())
    }
}

async fn run<G: Gateway>(
    State(service): State<Shared<G>>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    action: Action,
) -> Result<Json<Status>> {
    if access.user.is_none() {
        return Err(Failure(StatusCode::UNAUTHORIZED, "Войдите в проект."));
    }
    if matches!(action, Action::Show) {
        return service.apply(publication, action).await.map(Json);
    }
    // Closing a tab during a reservation must not drop its key or leave
    // a partially completed release. Each transaction has bounded I/O.
    tokio::spawn(async move { service.apply(publication, action).await })
        .await
        .map_err(|_| Failure::LOCAL)?
        .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enable {
    name: String,
}

fn installed() -> &'static Shared<Hornhoof> {
    static INSTANCE: OnceLock<Shared<Hornhoof>> = OnceLock::new();
    INSTANCE.get_or_init(|| {
        let granted = super::resources();
        tunnel::sweep_leftovers(granted);
        Controller::new(
            Hornhoof::installed(granted),
            Vault::new(
                Store::configured()
                    .for_slice(SLICE_ID)
                    .unwrap_or_else(|e| panic!("{e}")),
                vault::installation_key(granted),
            ),
        )
    })
}

pub(super) fn router() -> Router {
    serve(installed().clone())
}

pub(super) async fn maintain(publication: Publication) {
    if publication.configured.is_some() || publication.port == 0 {
        return;
    }
    let service = installed();
    loop {
        let created = app_core::aboard::people().is_some_and(|users| !users.is_empty());
        let delay = if created {
            if publication.origin().is_none() || publication.transport().origin().is_none() {
                let _ = service.apply(publication.clone(), Action::Restore).await;
            }
            15
        } else {
            2
        };
        tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
    }
}

#[cfg(test)]
fn routes<G: Gateway>(gateway: G, vault: Vault) -> Router {
    serve(Controller::new(gateway, vault))
}

fn serve<G: Gateway>(state: Shared<G>) -> Router {
    Router::new()
        .route(
            "/",
            get(|s, a, p| run::<G>(s, a, p, Action::Show)).post(
                |s, a, p, form: std::result::Result<Json<Enable>, JsonRejection>| async move {
                    let Json(input) = form.map_err(|_| Failure::NAME)?;
                    run::<G>(s, a, p, Action::Enable(input.name)).await
                },
            ),
        )
        .route(
            "/restore",
            post(|s, a, p| run::<G>(s, a, p, Action::Restore)),
        )
        .layer(DefaultBodyLimit::max(1024))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .with_state(state)
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
