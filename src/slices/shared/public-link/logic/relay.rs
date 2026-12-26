use super::{
    Failure, Result, certificate, tunnel,
    vault::{Binding, Vault},
};
use app_core::access::Publication;
use axum::http::StatusCode;
use reqwest::{Client, Response, redirect::Policy};
use serde_json::json;
use std::{future::Future, time::Duration};
use tokio::{sync::oneshot, task::JoinHandle};

pub struct Running {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
    /// What lives as long as this tunnel: the keeper of its certificate. Held only to be ended with it.
    _beside: Option<Aborted>,
}

struct Aborted(JoinHandle<()>);
impl Drop for Aborted {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// Clear access if the task finishes, errors or is cancelled on shutdown.
struct Published(Publication);
impl Drop for Published {
    fn drop(&mut self) {
        self.0.set(None);
    }
}

impl Running {
    pub fn monitor<F: Future<Output = ()> + Send + 'static>(
        publication: Publication,
        url: String,
        serve: impl FnOnce(oneshot::Receiver<()>) -> F,
    ) -> Self {
        let (stop, rx) = oneshot::channel();
        let job = serve(rx);
        publication.set(Some(url));
        let published = Published(publication);
        let task = tokio::spawn(async move {
            let _lease = published;
            job.await;
        });
        Self {
            stop,
            task,
            _beside: None,
        }
    }

    pub fn beside(mut self, job: impl Future<Output = ()> + Send + 'static) -> Self {
        self._beside = Some(Aborted(tokio::spawn(job)));
        self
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
    /// What the slice was granted: where the client program is, the private folder for its settings.
    granted: super::super::Access,
    client: Option<Client>,
    base: String,
    certificates: Vault,
}

impl Hornhoof {
    pub fn installed(granted: super::super::Access, certificates: Vault) -> Self {
        let endpoint = tunnel::endpoint();
        let client = Client::builder()
            .timeout(Duration::from_secs(8))
            .https_only(endpoint.secure)
            .redirect(Policy::none())
            .no_proxy()
            .build()
            .ok();
        Self {
            granted,
            client,
            base: endpoint.api,
            certificates,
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
            "The address is taken. Choose another name.",
        )),
        StatusCode::BAD_REQUEST => Err(Failure::NAME),
        StatusCode::TOO_MANY_REQUESTS => Err(Failure(
            StatusCode::TOO_MANY_REQUESTS,
            "The service has temporarily limited requests. Try again later.",
        )),
        _ => Err(Failure::REMOTE),
    }
}

impl Gateway for Hornhoof {
    fn available(&self) -> bool {
        self.client.is_some() && tunnel::client(self.granted).is_some()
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
        let running = tunnel::open(self.granted, binding, publication.clone()).await?;
        Ok(running.beside(certificate::keep(
            self.certificates.clone(),
            certificate::LetsEncrypt,
            binding.host(),
            publication,
        )))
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
