use app_core::access::{Access, Publication};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::sync::Mutex;

use app_platform::storage::Store;
use app_platform::{operations::call, tools::allowed};

const SLICE_ID: &str = "shared/public-link";
#[path = "certificate.rs"]
mod certificate;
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
        "Enter a name of 1–63 lowercase Latin letters, digits and single hyphens inside the name.",
    );
    const LOCKED: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't read the address. Check the installation's original protection key.",
    );
    const MISSING_KEY: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "The external address protection key is not set. Check the server installation.",
    );
    const LOCAL: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't prepare the protected connection.",
    );
    const SAVE: Self = Self(
        StatusCode::INSUFFICIENT_STORAGE,
        "Couldn't save the external access state.",
    );
    const CLIENT: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "The frpc component or the trusted certificate store is unavailable.",
    );
    const REMOTE: Self = Self(
        StatusCode::BAD_GATEWAY,
        "The Hornhoof address service is unavailable. Try again later.",
    );
    const START: Self = Self(
        StatusCode::SERVICE_UNAVAILABLE,
        "Could not connect to the project address. Reconnecting.",
    );
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

struct Controller<G> {
    gateway: Arc<G>,
    vault: Arc<Vault>,
    clients: Mutex<Clients>,
}

#[derive(Default)]
struct Clients {
    transport: Option<Running>,
    alias: Option<Running>,
}

type Shared<G> = Arc<Controller<G>>;

#[derive(Serialize)]
struct Status {
    state: &'static str,
    url: String,
    /// The address opens: its certificate is in. An address of the administrator is theirs to open.
    open: bool,
}

impl Status {
    fn active(url: String) -> Self {
        let host = url.strip_prefix("https://").unwrap_or_default();
        let open = app_platform::public_tls::serves(host);
        Self {
            state: "active",
            url,
            open,
        }
    }
}

/// How long the old name's tunnel stays after a rename.
const LEAVE: Duration = Duration::from_secs(3);

enum Action {
    Enable(String),
    Restore,
}

impl<G: Gateway> Controller<G> {
    fn new(gateway: G, vault: Vault) -> Shared<G> {
        Arc::new(Self {
            gateway: Arc::new(gateway),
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

    async fn apply(
        &self,
        publication: Publication,
        action: Action,
        captain: bool,
    ) -> Result<Status> {
        if let Some(ref fixed) = publication.configured {
            if matches!(action, Action::Enable(_)) {
                return Err(Failure(
                    StatusCode::CONFLICT,
                    "The address was assigned by the administrator.",
                ));
            }
            return Ok(Status {
                state: "configured",
                url: fixed.clone(),
                open: true,
            });
        }
        let requested = match &action {
            Action::Enable(name) if !valid_name(name) => return Err(Failure::NAME),
            Action::Enable(name) => Some(name.as_str()),
            Action::Restore => None,
        };
        let mut clients = self.clients.lock().await;
        let saved = self.vault.load()?;
        let alias_vault = self.vault.alias();
        let alias = alias_vault.load()?;
        // The address opens the ship to the internet and is in everybody's links: only the captain takes one
        // or changes it. Anybody may use the one there is.
        let named = alias.as_ref().or(saved.as_ref()).map(|b| b.name.as_str());
        if !captain && named.is_none_or(|named| requested.is_some_and(|name| name != named)) {
            return Err(Failure(StatusCode::FORBIDDEN, "Only for the owner"));
        }
        if publication.port == 0 || !self.gateway.available() {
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
            let left;
            if name == primary.name {
                alias_vault.save(None)?;
                publication.set_alias(None);
                left = clients.alias.take();
            } else {
                let replacement = self.reserve(Some(name)).await?;
                left = self
                    .switch(&publication, &mut clients, &replacement, true)
                    .await?;
            }
            if let Some(old) = alias {
                self.leave(left, old);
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

    async fn maintain_once(&self, publication: &Publication) {
        let Ok(Some(primary)) = self.vault.load() else {
            return;
        };
        let primary_url = primary.url();
        let expected = match self.vault.alias().load() {
            Ok(Some(alias)) => alias.url(),
            Ok(None) => primary_url.clone(),
            Err(_) => return,
        };
        let down = publication.origin().as_deref() != Some(expected.as_str())
            || publication.transport().origin().as_deref() != Some(primary_url.as_str());
        if down {
            let _ = self.apply(publication.clone(), Action::Restore, true).await;
        }
    }

    // The permanent host keeps every already paired machine online. Replace only the web name; the tunnel it had
    // comes back.
    async fn switch(
        &self,
        publication: &Publication,
        clients: &mut Clients,
        binding: &Binding,
        fresh: bool,
    ) -> Result<Option<Running>> {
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
        Ok(clients.alias.replace(next))
    }

    /// The answer to a rename may be on its way through the old name's own tunnel: it closes a little later.
    fn leave(&self, tunnel: Option<Running>, name: Binding) {
        let gateway = self.gateway.clone();
        tokio::spawn(async move {
            tokio::time::sleep(LEAVE).await;
            if let Some(tunnel) = tunnel {
                tunnel.shutdown().await;
            }
            let _ = gateway.release(&name).await;
        });
    }
}

async fn run<G: Gateway>(
    State(service): State<Shared<G>>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    action: Action,
) -> Result<Json<Status>> {
    let Some(captain) = access.user.map(|user| user.owner) else {
        return Err(Failure(StatusCode::UNAUTHORIZED, "Sign in to the project"));
    };
    // Closing a tab during a reservation must not drop its key or leave
    // a partially completed release. Each transaction has bounded I/O.
    tokio::spawn(async move { service.apply(publication, action, captain).await })
        .await
        .map_err(|_| Failure::LOCAL)?
        .map(Json)
}

/// Whether the ship has an address; asking takes none.
async fn taken<G: Gateway>(
    State(service): State<Shared<G>>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
) -> Result<Json<serde_json::Value>> {
    if access.user.is_none() {
        return Err(Failure(StatusCode::UNAUTHORIZED, "Sign in to the project"));
    }
    let taken = publication.configured.is_some() || service.vault.load()?.is_some();
    Ok(Json(json!({ "taken": taken })))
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
        let vault = Vault::new(
            Store::configured()
                .for_slice(SLICE_ID)
                .unwrap_or_else(|e| panic!("{e}")),
            vault::installation_key(granted),
        );
        Controller::new(Hornhoof::installed(granted, vault.certificates()), vault)
    })
}

pub(super) fn router() -> Router {
    serve(installed().clone())
}

/// The server's publication, for the tool: a tool has no request to take it from.
static PUBLICATION: OnceLock<Publication> = OnceLock::new();

/// The tool `public_link`, for `operations.rs`: `show` tells the address, `take` takes one or chooses another
/// name, as the address card does. Blocks.
pub(super) fn tool(
    who: &app_core::access::Principal,
    input: &serde_json::Value,
) -> serde_json::Value {
    let captain = || {
        allowed(call(
            "shared/crew",
            who,
            "may",
            json!({}),
            super::resources(),
        ))
    };
    let Some(publication) = PUBLICATION.get() else {
        return app_platform::tools::not_now();
    };
    let work = asked(installed(), publication.clone(), input, captain);
    app_platform::tools::waited(work)
}

async fn asked<G: Gateway>(
    service: &Shared<G>,
    publication: Publication,
    input: &serde_json::Value,
    captain: impl Fn() -> bool,
) -> serde_json::Value {
    let told = |address: &Status| {
        let coming = match address.open {
            true => "",
            false => " It does not open yet: its certificate is still on the way.",
        };
        json!({ "done": format!("The ship's address is {}.{coming}", address.url) })
    };
    if input["do"] != "take" {
        let name = match publication.configured {
            Some(ref fixed) => return json!({ "done": format!("The ship's address is {fixed}.") }),
            None => service
                .vault
                .load()
                .and_then(|first| Ok(service.vault.alias().load()?.or(first))),
        };
        return match name {
            Ok(Some(binding)) => told(&Status::active(binding.url())),
            Ok(None) => json!({ "done": "The ship has no public address yet." }),
            Err(Failure(_, why)) => json!({ "refused": why }),
        };
    }
    if !captain() {
        return json!({ "refused": app_platform::tools::NOT_A_MEMBERS });
    }
    let action = match input["name"].as_str().map(str::trim) {
        Some(name) if !name.is_empty() => Action::Enable(name.to_owned()),
        _ => Action::Restore,
    };
    let service = service.clone();
    // As the route does: a dropped call must not leave a reservation half done.
    let done = tokio::spawn(async move { service.apply(publication, action, true).await });
    match done.await {
        Ok(Ok(address)) => told(&address),
        Ok(Err(Failure(_, why))) => json!({ "refused": why }),
        Err(_) => json!({ "refused": Failure::LOCAL.1 }),
    }
}

pub(super) async fn maintain(publication: Publication) {
    let _ = PUBLICATION.set(publication.clone());
    if publication.configured.is_some() || publication.port == 0 {
        return;
    }
    let service = installed();
    // An address is taken when somebody first needs one; here only a taken one is kept up.
    loop {
        service.maintain_once(&publication).await;
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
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
            post(
                |s, a, p, form: std::result::Result<Json<Enable>, JsonRejection>| async move {
                    let Json(input) = form.map_err(|_| Failure::NAME)?;
                    run::<G>(s, a, p, Action::Enable(input.name)).await
                },
            )
            .get(taken::<G>),
        )
        .route(
            "/restore",
            post(|s, a, p| run::<G>(s, a, p, Action::Restore)),
        )
        .layer(DefaultBodyLimit::max(1024))
        .with_state(state)
}

#[cfg(test)]
#[path = "../tests/tests.rs"]
mod tests;
