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
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Mutex;
use tower_http::set_header::SetResponseHeaderLayer;

use app_platform::storage::Store;

const SLICE_ID: &str = "workspace/public-link";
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
        "Адрес сохранён, но подключение не подтверждено. Нажмите «Восстановить» позже.",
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
    process: Mutex<Option<Running>>,
    /// The last client ended by itself; cleared by any action of the owner.
    lost: AtomicBool,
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
    Disable,
}

impl<G: Gateway> Controller<G> {
    async fn save(&self, binding: Option<Arc<Binding>>) -> Result<()> {
        let vault = self.vault.clone();
        tokio::task::spawn_blocking(move || vault.save(binding.as_deref()))
            .await
            .map_err(|_| Failure::SAVE)?
    }

    async fn apply(&self, publication: Publication, action: Action) -> Result<Status> {
        if let Some(ref fixed) = publication.configured {
            return match action {
                Action::Show => Ok(Status {
                    state: "configured",
                    url: Some(fixed.clone()),
                    ..Status::default()
                }),
                _ => Err(Failure(
                    StatusCode::CONFLICT,
                    "Адрес назначен администратором.",
                )),
            };
        }
        if let Action::Enable(name) = &action
            && !valid_name(name)
        {
            return Err(Failure::NAME);
        }
        let mut process = self.process.lock().await;
        if process.as_ref().is_some_and(|p| !p.live()) {
            if process.as_ref().is_some_and(Running::lost) {
                self.lost.store(true, Ordering::SeqCst);
            }
            *process = None;
            publication.set(None);
        }

        if matches!(action, Action::Disable) {
            // Fail closed even if the relay or disk is no longer reachable.
            publication.set(None);
            if let Some(running) = process.take() {
                running.shutdown().await
            }
        } else if process.is_some()
            && let Some(url) = publication.origin()
        {
            if let Action::Enable(name) = &action
                && url != format!("https://{name}.hornhoof.org")
            {
                return Err(Failure(
                    StatusCode::CONFLICT,
                    "Сначала отключите действующий адрес.",
                ));
            }
            return Ok(Status::active(url));
        }
        let vault = self.vault.clone();
        let saved = tokio::task::spawn_blocking(move || vault.load())
            .await
            .map_err(|_| Failure::LOCAL)?;
        let saved = match saved {
            Ok(value) => value,
            Err(e) if matches!(action, Action::Show) => {
                return Ok(Status::message("unavailable", e.1));
            }
            Err(e) => return Err(e),
        };
        let available = publication.port != 0 && self.gateway.available();
        let binding = match action {
            Action::Show => {
                let state = if saved.is_some() && self.lost.load(Ordering::SeqCst) {
                    "lost"
                } else if saved.is_some() {
                    "saved"
                } else if available {
                    "off"
                } else {
                    "unavailable"
                };
                return Ok(Status {
                    state,
                    name: saved.map(|b| b.name),
                    message: (!available).then_some(Failure::CLIENT.1),
                    url: None,
                });
            }
            Action::Disable => {
                self.lost.store(false, Ordering::SeqCst);
                if let Some(binding) = saved {
                    self.gateway.release(&binding).await.map_err(|_| {
                        Failure(StatusCode::BAD_GATEWAY, "Внешний вход закрыт. Сервис не подтвердил освобождение адреса. Повторите отключение.")
                    })?;
                    self.save(None).await?;
                }
                return Ok(Status {
                    state: "off",
                    ..Status::default()
                });
            }
            _ if !available => return Err(Failure::CLIENT),
            Action::Restore => {
                Arc::new(saved.ok_or(Failure(StatusCode::CONFLICT, "Нет сохранённого адреса."))?)
            }
            Action::Enable(name) => {
                if saved.is_some() {
                    return Err(Failure(
                        StatusCode::CONFLICT,
                        "Сначала восстановите или освободите сохранённый адрес.",
                    ));
                }
                let binding = Arc::new(self.gateway.reserve(&name).await?);
                if let Err(e) = self.save(Some(binding.clone())).await {
                    self.gateway.release(&binding).await.map_err(|_| {
                        Failure(StatusCode::BAD_GATEWAY,"Не удалось сохранить адрес и подтвердить его освобождение. Обратитесь к администратору.")
                    })?;
                    return Err(e);
                }
                binding
            }
        };
        *process = Some(self.gateway.start(&binding, publication).await?);
        self.lost.store(false, Ordering::SeqCst);
        Ok(Status::active(binding.url()))
    }
}

async fn run<G: Gateway>(
    State(service): State<Shared<G>>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    action: Action,
) -> Result<Json<Status>> {
    if access.external
        || !access
            .user
            .is_some_and(|user| user.owner && user.id == "captain")
    {
        return Err(Failure(
            StatusCode::FORBIDDEN,
            "Адресом управляет владелец на компьютере установки.",
        ));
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

pub(super) fn router() -> Router {
    tunnel::sweep_leftovers();
    routes(
        Hornhoof::installed(),
        Vault::new(
            Store::configured()
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}")),
            vault::installation_key(),
        ),
    )
}

fn routes<G: Gateway>(gateway: G, vault: Vault) -> Router {
    let state = Arc::new(Controller {
        gateway,
        vault: Arc::new(vault),
        process: Mutex::new(None),
        lost: AtomicBool::new(false),
    });
    Router::new()
        .route(
            "/",
            get(|s, a, p| run::<G>(s, a, p, Action::Show))
                .post(
                    |s, a, p, form: std::result::Result<Json<Enable>, JsonRejection>| async move {
                        let Json(input) = form.map_err(|_| Failure::NAME)?;
                        run::<G>(s, a, p, Action::Enable(input.name)).await
                    },
                )
                .delete(|s, a, p| run::<G>(s, a, p, Action::Disable)),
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
