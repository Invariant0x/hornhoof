use super::{
    Error, Result,
    protocol::{
        self, Command, Envelope, Identity, Invitation, Packet, REPLY, REQUEST, Receipt, WINDOW,
        digest, nonce, now, valid_id, valid_name,
    },
    transport::{self, Transport},
};
use app_platform::storage::{SliceStore, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

const SLICE_ID: &str = "workspace/machines";
const PATH: &str = "links.json";
const MAX_LINKS: usize = 16;
pub type Shared = Arc<Directory>;

pub struct Directory {
    pub identity: Identity,
    store: SliceStore,
    book: Mutex<Book>,
    send: Transport,
    pub auth: tokio::sync::Mutex<Option<super::policy::Attempt>>,
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Book {
    pub remotes: BTreeMap<String, Remote>,
    pub peers: BTreeMap<String, Peer>,
    #[serde(skip)]
    pub offer: Option<Offer>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Remote {
    pub name: String,
    pub origin: String,
    pub grant: String,
    #[serde(skip)]
    pub seen: u64,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Peer {
    pub name: String,
    pub origin: String,
    pub grant: String,
    pub seen: u64,
    pub profiles: BTreeSet<String>,
    pub allow_new: bool,
    #[serde(default)]
    pub allow_local_models: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    // Persist before dispatch. Restarting cannot replay a charge or an authorization.
    replay: BTreeMap<String, u64>,
}
#[derive(Clone)]
pub struct Offer {
    pub name: String,
    pub audience: String,
    pub expires: u64,
    profiles: BTreeSet<String>,
    allow_new: bool,
    allow_local_models: bool,
    token_digest: String,
}

pub fn online(seen: u64) -> bool {
    let stamp = now();
    seen > 0 && seen <= stamp && stamp - seen <= WINDOW
}

impl Directory {
    pub fn open(private: &Path, send: Transport) -> Result<Shared> {
        if !private.is_absolute() {
            return Err(Error::STORAGE);
        }
        let store = Store::open_private_slice(SLICE_ID, private, 8 * 1024 * 1024)
            .map_err(|_| Error::STORAGE)?;
        let identity = Identity::load(store.data_dir())?;
        let book: Book = store.read_json(PATH)?.unwrap_or_default();
        if book
            .peers
            .keys()
            .chain(book.remotes.keys())
            .any(|id| !valid_id(id) || *id == identity.id)
        {
            return Err(Error::STORAGE);
        }
        Ok(Arc::new(Self {
            identity,
            store,
            book: Mutex::new(book),
            send,
            auth: tokio::sync::Mutex::new(None),
        }))
    }
    pub fn read<T>(&self, read: impl FnOnce(&Book) -> T) -> Result<T> {
        let book = self.book.lock().map_err(|_| Error::STORAGE)?;
        Ok(read(&book))
    }
    pub fn update<T>(&self, op: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        let mut current = self.book.lock().map_err(|_| Error::STORAGE)?;
        let mut next = current.clone();
        let result = op(&mut next)?;
        self.store
            .write_json(PATH, &next)
            .map_err(|_| Error::STORAGE)?;
        *current = next;
        Ok(result)
    }
    pub fn issue(
        &self,
        origin: String,
        audience: String,
        name: String,
        profiles: BTreeSet<String>,
        allow_new: bool,
        allow_local_models: bool,
    ) -> Result<Value> {
        transport::origin(&origin)?;
        if !valid_name(&name) || ((profiles.is_empty() || allow_local_models) && !allow_new) {
            return Err(Error::INVALID);
        }
        let invite = Invitation {
            origin,
            expires: now() + 600,
            token: nonce()?,
        };
        let link = invite.link(&self.identity)?;
        self.update(|book| {
            if book.peers.len() >= MAX_LINKS {
                return Err(Error::LIMIT);
            }
            book.offer = Some(Offer {
                name,
                audience,
                expires: invite.expires,
                token_digest: digest(invite.token.as_bytes()),
                profiles,
                allow_new,
                allow_local_models,
            });
            Ok(json!({"link":link,"expiresAt":invite.expires}))
        })
    }
    pub fn admit(&self, from: &str, packet: &Packet, audience: &str) -> Result<Value> {
        self.update(|book| {
            let stamp = now();
            if let Command::Pair { token, name } = &packet.command {
                let offer = book.offer.take().ok_or(Error::DENIED)?;
                if !packet.grant.is_empty()
                    || offer.expires <= stamp
                    || offer.audience != audience
                    || offer.token_digest != digest(token.as_bytes())
                    || !valid_name(name)
                {
                    return Err(Error::DENIED);
                }
                if book.peers.contains_key(from) || book.peers.len() >= MAX_LINKS {
                    return Err(Error::CONFLICT);
                }
                let grant = nonce()?;
                book.peers.insert(
                    from.to_string(),
                    Peer {
                        name: name.clone(),
                        profiles: offer.profiles,
                        allow_new: offer.allow_new,
                        allow_local_models: offer.allow_local_models,
                        selected: None,
                        origin: packet.origin.clone(),
                        seen: stamp,
                        grant: grant.clone(),
                        replay: BTreeMap::new(),
                    },
                );
                return Ok(json!({"name":offer.name,"grant":grant}));
            }
            let peer = book.peers.get_mut(from).ok_or(Error::DENIED)?;
            if peer.origin != packet.origin || peer.grant != packet.grant {
                return Err(Error::DENIED);
            }
            peer.replay.retain(|_, end| *end >= stamp);
            if peer.replay.len() >= 512 {
                return Err(Error::LIMIT);
            }
            if peer
                .replay
                .insert(packet.nonce.clone(), packet.issued + WINDOW)
                .is_some()
            {
                return Err(Error::DENIED);
            }
            peer.seen = stamp;
            if matches!(packet.command, Command::Detach) {
                book.peers.remove(from);
            }
            Ok(json!({"online":true}))
        })
    }
    pub fn approved(&self, id: &str, grant: &str) -> Result<Peer> {
        self.read(|b| b.peers.get(id).filter(|p| p.grant == grant).cloned())?
            .ok_or(Error::DENIED)
    }
    pub fn remote(&self, id: &str) -> Result<Remote> {
        if !valid_id(id) {
            return Err(Error::INVALID);
        }
        self.read(|b| b.remotes.get(id).cloned())?
            .ok_or(Error::DENIED)
    }
    pub async fn exchange(&self, id: &str, target: &Remote, cmd: Command) -> Result<Receipt> {
        let timeout = match &cmd {
            Command::Call { path, .. } if path == "chat" => app_core::deadlines::PEER_SECS,
            Command::Call {
                path,
                body: Some(b),
            } if path == "profiles" && b["action"] == "add" => 110,
            Command::Call { .. } => 45,
            _ => 8,
        };
        let nonce = nonce()?;
        let packet = Packet {
            to: id.to_owned(),
            origin: target.origin.clone(),
            grant: target.grant.clone(),
            nonce: nonce.clone(),
            issued: now(),
            command: cmd,
        };
        let message = self.identity.sign(REQUEST, &packet)?;
        let response = (self.send)(target.origin.clone(), message, timeout).await?;
        let (_, receipt) = response.verify::<Receipt>(REPLY, Some(id))?;
        if receipt.to != self.identity.id || receipt.nonce != nonce {
            return Err(Error::DENIED);
        }
        Ok(receipt)
    }
    pub async fn pair(&self, link: &str, name: String) -> Result<String> {
        let (id, invite) = Invitation::parse(link)?;
        transport::origin(&invite.origin)?;
        if !valid_name(&name) || id == self.identity.id {
            return Err(Error::INVALID);
        }
        if self.read(|b| b.remotes.contains_key(&id) || b.remotes.len() >= MAX_LINKS)? {
            return Err(Error::CONFLICT);
        }
        let mut remote = Remote {
            name: String::new(),
            origin: invite.origin,
            grant: String::new(),
            seen: 0,
        };
        let receipt = self
            .exchange(
                &id,
                &remote,
                Command::Pair {
                    token: invite.token,
                    name,
                },
            )
            .await?;
        if receipt.status != 200 {
            return Err(Error::DENIED);
        }
        remote.grant = receipt.data["grant"]
            .as_str()
            .filter(|s| s.len() == 43)
            .ok_or(Error::DENIED)?
            .to_owned();
        remote.name = receipt.data["name"]
            .as_str()
            .filter(|s| valid_name(s))
            .ok_or(Error::DENIED)?
            .to_owned();
        remote.seen = now();
        self.update(|b| {
            if b.remotes.len() >= MAX_LINKS || b.remotes.insert(id.clone(), remote).is_some() {
                return Err(Error::CONFLICT);
            }
            Ok(id)
        })
    }
    pub async fn call(&self, id: &str, cmd: Command) -> Result<Receipt> {
        let target = self.remote(id)?;
        // Require a fresh proof of the pinned key before forwarding sensitive
        // input, including after the service has restarted.
        if let Command::Call { body, .. } = &cmd
            && (!online(target.seen)
                || body
                    .as_ref()
                    .is_some_and(|v| v.get("key").is_some() || v.get("code").is_some()))
        {
            self.exchange(id, &target, Command::Ping).await?;
            if self.remote(id)?.grant != target.grant {
                return Err(Error::DENIED);
            }
        }
        let response = self.exchange(id, &target, cmd).await;
        let mut book = self.book.lock().map_err(|_| Error::STORAGE)?;
        let active = book
            .remotes
            .get_mut(id)
            .filter(|p| p.grant == target.grant)
            .ok_or(Error::DENIED)?;
        active.seen = if response.is_ok() { now() } else { 0 };
        response
    }
    pub fn verify(&self, wire: Envelope, origin: &str) -> Result<(String, Packet)> {
        let (id, packet) = wire.verify::<Packet>(REQUEST, None)?;
        if self.identity.id == id
            || packet.to != self.identity.id
            || packet.origin != origin
            || packet.nonce.len() != 43
            || packet.issued.abs_diff(protocol::now()) > WINDOW
        {
            return Err(Error::DENIED);
        }
        Ok((id, packet))
    }
}

pub fn monitor(service: &Shared) {
    let weak = Arc::downgrade(service);
    tokio::spawn(async move {
        loop {
            if let Some(dir) = weak.upgrade() {
                let ids = dir
                    .read(|book| book.remotes.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default();
                for id in ids {
                    let dir = dir.clone();
                    tokio::spawn(async move {
                        let _ = dir.call(&id, Command::Ping).await;
                    });
                }
            } else {
                return;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}
