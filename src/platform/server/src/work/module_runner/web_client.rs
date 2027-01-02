use super::{
    limits::WEB_TIMEOUT_MESSAGE,
    net_policy::{TargetHost, ValidatedTarget, normalize_domain},
    web::{BodyChunks, ChunkFuture, DnsLookup, HttpHopResponse, HttpTransport},
};
use reqwest::{
    Client,
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT, CONTENT_TYPE, LOCATION, USER_AGENT},
    redirect::Policy,
};
use std::{future::Future, net::SocketAddr, pin::Pin, sync::Arc, time::Duration};

const RUNNER_USER_AGENT: &str = "hornhoof-module-runner/1.0";

struct PinnedResolver {
    expected_host: String,
    addrs: Vec<SocketAddr>,
}

impl Resolve for PinnedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        if normalize_domain(name.as_str()) == self.expected_host {
            let iter: Addrs = Box::new(self.addrs.clone().into_iter());
            Box::pin(std::future::ready(Ok(iter)))
        } else {
            Box::pin(std::future::ready(Err(
                "DNS lookup of an unpinned host blocked".into(),
            )))
        }
    }
}

struct RejectDnsResolver;

impl Resolve for RejectDnsResolver {
    fn resolve(&self, _name: Name) -> Resolving {
        Box::pin(std::future::ready(Err("System DNS lookup blocked".into())))
    }
}

pub(crate) struct SystemDns;

impl DnsLookup for SystemDns {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, String>> + Send + 'a>> {
        Box::pin(async move {
            let addrs = tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
                .await
                .map_err(|_| WEB_TIMEOUT_MESSAGE.to_owned())?
                .map_err(|_| "Could not resolve the host name".to_owned())?;
            Ok(addrs.collect())
        })
    }
}

struct ReqwestBody(reqwest::Response);

impl BodyChunks for ReqwestBody {
    fn next_chunk<'a>(&'a mut self) -> ChunkFuture<'a> {
        Box::pin(async move {
            self.0
                .chunk()
                .await
                .map(|opt| opt.map(|bytes| bytes.to_vec()))
                .map_err(|err| {
                    if err.is_timeout() {
                        WEB_TIMEOUT_MESSAGE.to_owned()
                    } else {
                        "Could not read the network response".to_owned()
                    }
                })
        })
    }
}

pub(crate) struct ReqwestTransport;

impl HttpTransport for ReqwestTransport {
    fn send<'a>(
        &'a self,
        target: &'a ValidatedTarget,
        pinned_addrs: &'a [SocketAddr],
        body: Option<&'a str>,
        accept: &'a str,
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<HttpHopResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            let base = Client::builder()
                .no_proxy()
                .pool_max_idle_per_host(0)
                .redirect(Policy::none())
                .connect_timeout(timeout)
                .timeout(timeout);
            let builder = match &target.host {
                TargetHost::Domain(domain) => base.dns_resolver(Arc::new(PinnedResolver {
                    expected_host: domain.clone(),
                    addrs: pinned_addrs.to_vec(),
                })),
                TargetHost::Ip(_) => base.dns_resolver(Arc::new(RejectDnsResolver)),
            };
            let client = builder
                .build()
                .map_err(|_| "Could not create the HTTP client".to_owned())?;
            let request = match body {
                Some(body) => client
                    .post(target.url.clone())
                    .header(CONTENT_TYPE, "application/json")
                    .body(body.to_owned()),
                None => client.get(target.url.clone()),
            };
            let response = request
                .header(USER_AGENT, RUNNER_USER_AGENT)
                .header(ACCEPT, accept)
                .send()
                .await
                .map_err(|err| {
                    if err.is_timeout() {
                        WEB_TIMEOUT_MESSAGE.to_owned()
                    } else {
                        "The network request failed".to_owned()
                    }
                })?;
            let status = response.status();
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let content_length = response.content_length();
            Ok(HttpHopResponse {
                status,
                location,
                content_length,
                body: Box::new(ReqwestBody(response)),
            })
        })
    }
}
