use super::{Failure, Result, tunnel, vault::Binding};
use app_core::access::Publication;
use axum::http::StatusCode;
use reqwest::{Client, Response, redirect::Policy};
use serde_json::json;
use std::{
    env,
    future::Future,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{sync::oneshot, task::JoinHandle};

pub struct Running {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    lost: Arc<AtomicBool>,
}

// Clear access if the task finishes, errors or is cancelled on shutdown.
struct Published(Publication);
impl Drop for Published {
    fn drop(&mut self) {
        self.0.set(None);
    }
}

impl Running {
    /// `serve` answers `true` when the client ended by itself (it exited or lost the connection),
    /// `false` when it was asked to stop.
    pub fn monitor<F: Future<Output = bool> + Send + 'static>(
        publication: Publication,
        url: String,
        serve: impl FnOnce(oneshot::Receiver<()>) -> F,
    ) -> Self {
        let (stop, rx) = oneshot::channel();
        let job = serve(rx);
        publication.set(Some(url));
        let published = Published(publication);
        let lost = Arc::new(AtomicBool::new(false));
        let ended = lost.clone();
        let task = tokio::spawn(async move {
            let _lease = published;
            if job.await {
                ended.store(true, Ordering::SeqCst);
            }
        });
        Self { stop, task, lost }
    }

    /// The client ended without being asked to: the connection was lost.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    pub fn live(&self) -> bool {
        !self.task.is_finished()
    }

    pub async fn shutdown(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

pub trait Gateway: Send + Sync + 'static {
    fn available(&self) -> bool;
    fn reserve(&self, name: &str) -> impl Future<Output = Result<Binding>> + Send;
    fn start(
        &self,
        binding: &Binding,
        publication: Publication,
    ) -> impl Future<Output = Result<Running>> + Send;
    fn release(&self, binding: &Binding) -> impl Future<Output = Result<()>> + Send;
}

pub struct Hornhoof {
    binary: PathBuf,
    client: Option<Client>,
    base: String,
}

impl Hornhoof {
    pub fn installed() -> Self {
        let binary = env::var_os("HORNHOOF_FRPC_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/local/bin/frpc"));
        let endpoint = tunnel::endpoint();
        let client = endpoint.as_ref().and_then(|endpoint| {
            Client::builder()
                .timeout(Duration::from_secs(8))
                .https_only(endpoint.secure)
                .redirect(Policy::none())
                .no_proxy()
                .build()
                .ok()
        });
        let base = endpoint.map(|e| e.api).unwrap_or_default();
        Self {
            binary,
            client,
            base,
        }
    }

    fn http(&self) -> Result<&Client> {
        self.client.as_ref().ok_or(Failure::REMOTE)
    }
}

fn successful(response: Response) -> Result<Response> {
    match response.status() {
        s if s.is_success() => Ok(response),
        StatusCode::CONFLICT => Err(Failure(
            StatusCode::CONFLICT,
            "Адрес занят. Выберите другое имя.",
        )),
        StatusCode::BAD_REQUEST => Err(Failure::NAME),
        StatusCode::TOO_MANY_REQUESTS => Err(Failure(
            StatusCode::TOO_MANY_REQUESTS,
            "Сервис временно ограничил запросы. Повторите позже.",
        )),
        _ => Err(Failure::REMOTE),
    }
}

impl Gateway for Hornhoof {
    fn available(&self) -> bool {
        self.client.is_some() && tunnel::available(&self.binary)
    }

    async fn reserve(&self, name: &str) -> Result<Binding> {
        let response = self
            .http()?
            .post(&self.base)
            .json(&json!({"name":name}))
            .send()
            .await
            .map_err(|_| Failure::REMOTE)?;
        let mut response = successful(response)?;
        let mut body = Vec::new();
        while let Some(part) = response.chunk().await.map_err(|_| Failure::REMOTE)? {
            if body.len() + part.len() > 32768 {
                return Err(Failure::REMOTE);
            }
            body.extend_from_slice(&part);
        }
        let binding: Binding = serde_json::from_slice(&body).map_err(|_| Failure::REMOTE)?;
        if !binding.valid() || binding.name != name {
            return Err(Failure::REMOTE);
        }
        Ok(binding)
    }

    async fn start(&self, binding: &Binding, publication: Publication) -> Result<Running> {
        tunnel::open(&self.binary, binding, publication).await
    }

    async fn release(&self, binding: &Binding) -> Result<()> {
        let response = self
            .http()?
            .delete(format!("{}/{}", self.base, binding.name))
            .bearer_auth(&binding.key)
            .send()
            .await
            .map_err(|_| Failure::REMOTE)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        successful(response).map(|_| ())
    }
}
