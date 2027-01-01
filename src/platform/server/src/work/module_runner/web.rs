use super::{
    limits::{
        MAX_WEB_REDIRECTS, MAX_WEB_REQUESTS, MAX_WEB_RESPONSE_BYTES, MAX_WEB_TOTAL_BYTES,
        TIMEOUT_MESSAGE, WEB_REQUEST_TIMEOUT, WEB_TIMEOUT_MESSAGE,
    },
    net_policy::{TargetHost, ValidatedTarget, is_public_ip, validate_url},
    web_client::{ReqwestTransport, SystemDns},
};
use reqwest::{StatusCode, Url};
use std::{
    future::Future,
    net::SocketAddr,
    pin::Pin,
    time::{Duration, Instant},
};

pub(crate) trait WebFetcher {
    /// A `body` makes a POST of JSON; without one it is a GET.
    fn fetch_text(&mut self, url: &str, body: Option<&str>, accept: &str)
    -> Result<String, String>;
}

pub(crate) struct WebBudget {
    requests_used: usize,
    total_bytes: usize,
    deadline: Instant,
}

impl WebBudget {
    pub(crate) fn new(deadline: Instant) -> Self {
        Self {
            requests_used: 0,
            total_bytes: 0,
            deadline,
        }
    }

    pub(crate) fn new_call_deadline(&self) -> Instant {
        (Instant::now() + WEB_REQUEST_TIMEOUT).min(self.deadline)
    }

    pub(crate) fn remaining_until(&self, call_deadline: Instant) -> Result<Duration, String> {
        let now = Instant::now();
        if now >= self.deadline {
            return Err(TIMEOUT_MESSAGE.into());
        }
        if now >= call_deadline {
            return Err(WEB_TIMEOUT_MESSAGE.into());
        }
        Ok(call_deadline.min(self.deadline) - now)
    }

    pub(crate) fn claim_request(&mut self) -> Result<(), String> {
        if self.requests_used >= MAX_WEB_REQUESTS {
            return Err("Network request limit exceeded (8)".into());
        }
        self.requests_used += 1;
        Ok(())
    }

    pub(crate) fn remaining_total_bytes(&self) -> usize {
        MAX_WEB_TOTAL_BYTES.saturating_sub(self.total_bytes)
    }

    pub(crate) fn add_bytes(&mut self, count: usize) -> Result<(), String> {
        let next = self.total_bytes.saturating_add(count);
        if next > MAX_WEB_TOTAL_BYTES {
            return Err("Total response size limit exceeded (1 MiB)".into());
        }
        self.total_bytes = next;
        Ok(())
    }
}

pub(crate) type ChunkFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, String>> + Send + 'a>>;

pub(crate) trait BodyChunks {
    fn next_chunk<'a>(&'a mut self) -> ChunkFuture<'a>;
}

pub(crate) struct HttpHopResponse {
    pub status: StatusCode,
    pub location: Option<String>,
    pub content_length: Option<u64>,
    pub body: Box<dyn BodyChunks + Send>,
}

pub(crate) trait DnsLookup {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, String>> + Send + 'a>>;
}

pub(crate) trait HttpTransport {
    fn send<'a>(
        &'a self,
        target: &'a ValidatedTarget,
        pinned_addrs: &'a [SocketAddr],
        body: Option<&'a str>,
        accept: &'a str,
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<HttpHopResponse, String>> + Send + 'a>>;
}

pub(crate) struct WebSession {
    budget: WebBudget,
    runtime: Option<tokio::runtime::Runtime>,
}

impl WebSession {
    pub(crate) fn new(deadline: Instant) -> Self {
        Self {
            budget: WebBudget::new(deadline),
            runtime: None,
        }
    }

    fn ensure_runtime(
        slot: &mut Option<tokio::runtime::Runtime>,
    ) -> Result<&tokio::runtime::Runtime, String> {
        if slot.is_none() {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not start the network subsystem".to_owned())?;
            *slot = Some(rt);
        }
        Ok(slot.as_ref().expect("runtime initialized"))
    }
}

impl WebFetcher for WebSession {
    fn fetch_text(
        &mut self,
        url: &str,
        body: Option<&str>,
        accept: &str,
    ) -> Result<String, String> {
        let rt = Self::ensure_runtime(&mut self.runtime)?;
        rt.block_on(fetch_with(
            url,
            body,
            accept,
            &mut self.budget,
            &SystemDns,
            &ReqwestTransport,
        ))
    }
}

pub(crate) async fn fetch_with(
    initial_url: &str,
    body: Option<&str>,
    accept: &str,
    budget: &mut WebBudget,
    dns: &dyn DnsLookup,
    transport: &dyn HttpTransport,
) -> Result<String, String> {
    let call_deadline = budget.new_call_deadline();
    fetch_with_deadline(
        initial_url,
        body,
        accept,
        budget,
        dns,
        transport,
        call_deadline,
    )
    .await
}

pub(crate) async fn fetch_with_deadline(
    initial_url: &str,
    body: Option<&str>,
    accept: &str,
    budget: &mut WebBudget,
    dns: &dyn DnsLookup,
    transport: &dyn HttpTransport,
    call_deadline: Instant,
) -> Result<String, String> {
    budget.claim_request()?;
    let overall_deadline = budget.deadline;
    let mut current_url = initial_url.to_owned();

    for redirects_used in 0..=MAX_WEB_REDIRECTS {
        let target = validate_url(&current_url)?;
        let hop_timeout = budget.remaining_until(call_deadline)?;
        let pinned_addrs = resolve_and_validate(&target, dns, hop_timeout)
            .await
            .map_err(|e| normalize_timeout(e, overall_deadline))?;
        let hop_timeout = budget.remaining_until(call_deadline)?;

        let response = transport
            .send(&target, &pinned_addrs, body, accept, hop_timeout)
            .await
            .map_err(|e| normalize_timeout(e, overall_deadline))?;

        if is_redirect(response.status) {
            if body.is_some() {
                return Err("A redirect after a POST is refused".into());
            }
            if redirects_used >= MAX_WEB_REDIRECTS {
                return Err("Too many redirects (5)".into());
            }
            let location = response
                .location
                .as_deref()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Redirect response has no Location header".to_owned())?;
            current_url = resolve_redirect_url(&target.url, location)?;
            continue;
        }
        if !response.status.is_success() {
            return Err(format!("HTTP error {}", response.status.as_u16()));
        }
        check_content_length(response.content_length, budget)?;
        let bytes = read_body_bounded(response.body, budget, call_deadline)
            .await
            .map_err(|e| normalize_timeout(e, overall_deadline))?;
        return String::from_utf8(bytes)
            .map_err(|_| "The response is not valid UTF-8 text".to_owned());
    }
    Err("Too many redirects (5)".into())
}

fn normalize_timeout(err: String, overall_deadline: Instant) -> String {
    if err == WEB_TIMEOUT_MESSAGE && Instant::now() >= overall_deadline {
        TIMEOUT_MESSAGE.into()
    } else {
        err
    }
}

fn is_redirect(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    )
}

fn resolve_redirect_url(base: &Url, location: &str) -> Result<String, String> {
    if location.bytes().any(|b| b.is_ascii_control()) {
        return Err("The Location header contains invalid characters".into());
    }
    base.join(location)
        .map(|u| u.to_string())
        .map_err(|_| "Invalid redirect URL".to_owned())
}

async fn resolve_and_validate(
    target: &ValidatedTarget,
    dns: &dyn DnsLookup,
    timeout: Duration,
) -> Result<Vec<SocketAddr>, String> {
    match &target.host {
        TargetHost::Ip(ip) => {
            if !is_public_ip(*ip) {
                return Err("Access to a local or reserved IP address is forbidden".into());
            }
            Ok(vec![SocketAddr::new(*ip, target.port)])
        }
        TargetHost::Domain(domain) => {
            let resolved = tokio::time::timeout(timeout, dns.resolve(domain, target.port, timeout))
                .await
                .map_err(|_| WEB_TIMEOUT_MESSAGE.to_owned())??;
            if resolved.is_empty() {
                return Err("Could not resolve the host address".into());
            }
            let mut deduped = Vec::with_capacity(resolved.len());
            for addr in resolved {
                if !is_public_ip(addr.ip()) {
                    return Err("The host resolved to a local or reserved address".into());
                }
                let normalized = SocketAddr::new(addr.ip(), target.port);
                if !deduped.contains(&normalized) {
                    deduped.push(normalized);
                }
            }
            Ok(deduped)
        }
    }
}

fn check_content_length(content_length: Option<u64>, budget: &WebBudget) -> Result<(), String> {
    let Some(len) = content_length else {
        return Ok(());
    };
    if len > MAX_WEB_RESPONSE_BYTES as u64 {
        return Err("The response is larger than allowed (256 KiB)".into());
    }
    if len > budget.remaining_total_bytes() as u64 {
        return Err("Total response size limit exceeded (1 MiB)".into());
    }
    Ok(())
}

async fn read_body_bounded(
    mut body: Box<dyn BodyChunks + Send>,
    budget: &mut WebBudget,
    call_deadline: Instant,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let wait = budget.remaining_until(call_deadline)?;
        let chunk_res = tokio::time::timeout(wait, body.next_chunk())
            .await
            .map_err(|_| WEB_TIMEOUT_MESSAGE.to_owned())??;
        let Some(chunk) = chunk_res else {
            return Ok(out);
        };
        if out.len().saturating_add(chunk.len()) > MAX_WEB_RESPONSE_BYTES {
            return Err("The response is larger than allowed (256 KiB)".into());
        }
        budget.add_bytes(chunk.len())?;
        out.extend_from_slice(&chunk);
    }
}
