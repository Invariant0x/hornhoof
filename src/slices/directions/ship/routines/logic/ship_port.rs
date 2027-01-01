//! The browser receives graphics and a session-scoped channel. It never receives the host's
//! loopback address or key. Interactive tools go through the product's own permissions.
use super::{Link, current};
use app_core::access::Access;
use app_platform::access::{SessionEnd, person};
use axum::{
    Extension,
    body::Body,
    extract::{
        Path, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt, stream};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message as Frame, client::IntoClientRequest},
};

static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(60))
        .build()
        .expect("local ship client")
});

const DOWN: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
type Reply = Result<Response, StatusCode>;
pub(super) fn permitted(file: &str) -> bool {
    matches!(
        file,
        "version.json" | "link.js" | "view.js" | "galaxy.js" | "yard.js" | "fetch.js"
    ) || (file.starts_with("assets/")
        && file.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        }))
}

pub(super) async fn get(
    link: &Link,
    file: &str,
    query: &str,
) -> Result<reqwest::Response, StatusCode> {
    HTTP.get(format!("http://127.0.0.1:{}/{file}{query}", link.port))
        .header("x-ship-key", &link.key)
        .send()
        .await
        .map_err(|_| DOWN)
}

pub(super) async fn asset(
    access: Option<Extension<Access>>,
    Path(file): Path<String>,
    uri: Uri,
) -> Reply {
    person(access).map_err(|e| e.into_response().status())?;
    if !permitted(&file) {
        return Err(StatusCode::NOT_FOUND);
    }
    let link = current()?;
    let query = uri.query().map(|s| format!("?{s}")).unwrap_or_default();
    let upstream = get(&link, &file, &query).await?;
    if !upstream.status().is_success() {
        return Err(StatusCode::NOT_FOUND);
    }
    let mime = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or(HeaderValue::from_static("application/octet-stream"));
    let chunks = stream::try_unfold(upstream, |mut res| async move {
        Ok::<_, reqwest::Error>(res.chunk().await?.map(|bytes| (bytes, res)))
    });
    let mut response = Response::new(Body::from_stream(chunks));
    response.headers_mut().insert(header::CONTENT_TYPE, mime);
    Ok(response)
}

pub(super) async fn live(
    access: Option<Extension<Access>>,
    session: Extension<SessionEnd>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Reply {
    let owner = person(access)
        .map_err(|e| e.into_response().status())?
        .owner;
    // The session gate already matched Origin against the installation, including its port.
    if !headers.contains_key(header::ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    let link = current()?;
    let upstream = open(&link, owner).await?;
    Ok(upgrade
        .max_message_size(16 * 1024)
        .on_upgrade(move |client| async move {
            tokio::select! {
                _ = session.wait()=>{},
                _ = forward(client,upstream,owner)=>{},
            }
        }))
}

pub(super) type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(super) async fn open(link: &Link, helm: bool) -> Result<Socket, StatusCode> {
    let mut req = format!("ws://127.0.0.1:{}/live", link.port)
        .into_client_request()
        .map_err(|_| DOWN)?;
    req.headers_mut().insert(
        "x-ship-key",
        HeaderValue::try_from(&link.key).map_err(|_| DOWN)?,
    );
    if helm {
        req.headers_mut()
            .insert("x-ship-by", HeaderValue::from_static("helm"));
    }
    let (socket, _) = timeout(Duration::from_secs(4), connect_async(req))
        .await
        .map_err(|_| DOWN)?
        .map_err(|_| DOWN)?;
    Ok(socket)
}

/// Rebuild the request from an allow-list. Authority, actor and all other fields stop here.
/// In particular neither a viewer nor a captain may install unpaid rooms on this channel.
pub(super) fn approved(text: &str, owner: bool, paused: bool) -> Option<Frame> {
    use serde_json::json;
    let value: Value = serde_json::from_str(text).ok()?;
    let id = value["id"].as_u64()?;
    let clean = match value["kind"].as_str()? {
        "tell" if matches!(value["what"].as_str(), Some("doing" | "seats")) => {
            json!({"kind":"tell","id":id,"what":value["what"]})
        }
        "command" if owner && !paused && value["command"]["do"] == "part" => {
            let part = &value["command"];
            let to = part["to"].as_u64().filter(|t| *t <= 1)?;
            let name = part["name"]
                .as_str()
                .filter(|n| !n.is_empty() && n.len() <= 80)?;
            json!({"kind":"command","id":id,"command":{"do":"part","to":to,"name":name}})
        }
        _ => return None,
    };
    Some(Frame::Text(clean.to_string().into()))
}

async fn forward(mut client: WebSocket, mut upstream: Socket, owner: bool) {
    loop {
        tokio::select! {
            frame = upstream.next()=> {
                let message=match frame {
                    Some(Ok(Frame::Text(s)))=>Message::Text(s.to_string().into()),
                    Some(Ok(Frame::Binary(b)))=>Message::Binary(b),
                    Some(Ok(Frame::Ping(_)))=>{if upstream.flush().await.is_err(){break}continue},
                    Some(Ok(Frame::Pong(_)))=>continue,
                    _=>break,
                };
                if client.send(message).await.is_err(){break}
            }
            frame=client.recv()=>match frame {
                Some(Ok(Message::Text(s)))=>{
                    let Some(request)=approved(&s,owner,app_core::pause::is_paused()) else {break};
                    if upstream.send(request).await.is_err(){break}
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_)))=>continue,
                _=>break,
            }
        }
    }
}
