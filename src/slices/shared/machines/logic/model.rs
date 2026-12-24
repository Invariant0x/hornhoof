//! The model of the server for a machine of the fleet. Neither way fits one packet: a request comes up in parts and the answer of the work slice's
//! gateway goes down in pieces. Both are held in memory only, by the session of a call or the id of a box and by the id the machine gave the
//! request, and are let go with that call or box. The gateway is asked once, with the whole request; a piece asked again asks nothing.
use super::{
    Error, Result,
    copies::CHUNK,
    directory::Directory,
    fleet::{Fleet, MODEL_MOST},
    protocol::UP_CHUNK,
};
use app_core::access::Principal;
use app_platform::documents::CrewSnapshot;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Arc;

/// The most that all the requests and answers being held take together (bytes).
const MODEL_ALL: usize = 16 * MODEL_MOST;
/// The most requests and answers held at once for one call or box.
const MODEL_ASKS: usize = 16;

/// Which request of the model a machine speaks of, and from which byte of it (or of its answer).
pub struct Asked<'a> {
    pub session: &'a str,
    pub token: &'a str,
    pub ask: &'a str,
    pub offset: u64,
}

/// The room held for the answer to a request while it is waited for: let go when this goes, unless the machine was told to ask again.
struct Room<'a> {
    directory: &'a Directory,
    key: (String, String),
    keep: bool,
}
impl Drop for Room<'_> {
    fn drop(&mut self) {
        if !self.keep {
            self.directory.forget(|book| {
                book.fleet.asking.remove(&self.key);
                book.fleet.pending.remove(&self.key);
            });
        }
    }
}

/// What the gateway said, once it has: the answer whole, or that it could not be asked.
pub type Gateway = tokio::sync::watch::Receiver<Option<std::result::Result<Value, ()>>>;

impl Directory {
    /// A part of a request. The server's own crew says who it is for, and the token of the call or the box is checked before anything is kept;
    /// the profile is the work slice's to find. A part that is not the last is only kept; with the last the gateway is asked and the first piece
    /// of its answer is told, with the number and the content type of the answer.
    pub(super) async fn model_request(
        &self,
        from: &str,
        crew: &CrewSnapshot,
        asked: Asked<'_>,
        data: &str,
        done: bool,
    ) -> Result<Value> {
        let (agent, owner) = self.read(|book| {
            let agent = book
                .fleet
                .model_ask(crew, from, asked.session, asked.token)?;
            let machine = book.fleet.machines.get(from).ok_or(Error::DENIED)?;
            Ok::<_, Error>((agent, machine.owner_id.clone()))
        })??;
        let bytes = STANDARD.decode(data).map_err(|_| Error::INVALID)?;
        let whole = self
            .forget(|book| {
                book.fleet
                    .model_part(asked.session, asked.ask, asked.offset, &bytes, done)
            })
            .ok_or(Error::STORAGE)??;
        let Some(whole) = whole else {
            return Ok(json!({"ok": true}));
        };
        let key = (asked.session.to_owned(), asked.ask.to_owned());
        let request: Value = match serde_json::from_slice(&whole) {
            Ok(request) => request,
            Err(_) => {
                self.forget(|book| book.fleet.pending.remove(&key));
                return Err(Error::INVALID);
            }
        };
        let mut input = json!({"agent": agent, "request": request});
        // The files put into the letter of the call go with every request of its model, until the work slice says they were received.
        if let Some(files) = self.read(|book| book.fleet.call_files.get(asked.session).cloned())? {
            input["files"] = json!(files);
        }
        let who = Principal {
            id: owner,
            name: String::new(),
            email: String::new(),
            owner: false,
        };
        // The gateway may take as long as a model does: it is asked by a task of its own, on no lock, and the request waits for it only
        // so long. The room for the answer stays taken until the answer is told.
        let relay = self.relay();
        let (told, gateway) = tokio::sync::watch::channel(None);
        tokio::task::spawn_blocking(move || {
            let _ = told.send(Some((relay.0)(&who, input).map_err(|_| ())));
        });
        self.forget(|book| book.fleet.asking.insert(key, gateway))
            .ok_or(Error::STORAGE)?;
        self.model_answered(from, crew, &asked).await
    }
    /// The first piece of the answer of a gateway that was asked, waited for as long as one request is held; `pending` past that.
    async fn model_answered(
        &self,
        from: &str,
        crew: &CrewSnapshot,
        asked: &Asked<'_>,
    ) -> Result<Value> {
        let key = (asked.session.to_owned(), asked.ask.to_owned());
        let mut gateway = self
            .read(|book| book.fleet.asking.get(&key).cloned())?
            .ok_or(Error::OUT_OF_ORDER)?;
        let mut room = Room {
            directory: self,
            key,
            keep: false,
        };
        let answer = match tokio::time::timeout(
            self.model_hold(),
            gateway.wait_for(Option::is_some),
        )
        .await
        {
            Err(_) => {
                room.keep = true;
                return Ok(json!({"pending": true}));
            }
            Ok(answered) => answered
                .ok()
                .and_then(|answer| answer.clone())
                .unwrap_or(Err(())),
        };
        drop(room);
        let answer = answer.map_err(|()| Error::RUNTIME_NOT_READY)?;
        // The word is for this server alone: the machine is told the answer as before.
        if answer["received"] == true {
            self.forget(|book| book.fleet.call_files.remove(asked.session));
        }
        let (status, kind, body) = model_answer(&answer)?;
        let mut told = piece(body.as_bytes(), 0);
        told["status"] = json!(status);
        told["contentType"] = json!(kind);
        if body.len() > CHUNK {
            // The rest is kept only while the call or the box still lives.
            self.forget(|book| -> Result<()> {
                book.fleet
                    .model_ask(crew, from, asked.session, asked.token)?;
                book.fleet
                    .hold_answer(asked.session, asked.ask, body.as_bytes().to_vec());
                Ok(())
            })
            .ok_or(Error::STORAGE)??;
        }
        Ok(told)
    }
    /// The next piece of an answer that is held, by the same gate as the request; or the answer a gateway was still to give.
    pub(super) async fn model_piece(
        &self,
        from: &str,
        crew: &CrewSnapshot,
        asked: Asked<'_>,
    ) -> Result<Value> {
        self.read(|book| book.fleet.model_ask(crew, from, asked.session, asked.token))??;
        let key = (asked.session.to_owned(), asked.ask.to_owned());
        if asked.offset == 0 && self.read(|book| book.fleet.asking.contains_key(&key))? {
            return self.model_answered(from, crew, &asked).await;
        }
        self.forget(|book| {
            book.fleet
                .answer_piece(asked.session, asked.ask, asked.offset)
        })
        .ok_or(Error::STORAGE)?
    }
}

impl Fleet {
    /// The next part of a request of the model: the whole of it with the last one. A part is not empty and not over `UP_CHUNK`, comes in order
    /// from offset 0, and a request is at most `MODEL_MOST`; past that it is too large and what was held of it goes. With the last part the room
    /// for the answer is taken (`MODEL_MOST`, in the place of the request): with no room the part is not taken and may be sent again. A request
    /// that the gateway is being asked, or whose answer is held, is not taken again.
    pub fn model_part(
        &mut self,
        session: &str,
        ask: &str,
        offset: u64,
        bytes: &[u8],
        done: bool,
    ) -> Result<Option<Vec<u8>>> {
        if ask.is_empty() || ask.len() > 100 || bytes.is_empty() || bytes.len() > UP_CHUNK {
            return Err(Error::INVALID);
        }
        let key = (session.to_owned(), ask.to_owned());
        if self.pending.contains(&key) || self.answers.contains_key(&key) {
            return Err(Error::CONFLICT);
        }
        let held = self.asks.get(&key).map(|held| held.len());
        let at = held.unwrap_or(0);
        if offset != at as u64 {
            return Err(Error::OUT_OF_ORDER);
        }
        if at + bytes.len() > MODEL_MOST {
            self.asks.remove(&key);
            return Err(Error::TOO_LARGE);
        }
        let more = if done { MODEL_MOST - at } else { bytes.len() };
        self.model_room(session, held.is_none(), more)?;
        Arc::make_mut(self.asks.entry(key.clone()).or_default()).extend_from_slice(bytes);
        if !done {
            return Ok(None);
        }
        self.pending.insert(key.clone());
        Ok(self.asks.remove(&key).map(Arc::unwrap_or_clone))
    }
    /// The body of an answer that is more than one piece, held until the machine has taken it, in the place of the room taken for it.
    pub fn hold_answer(&mut self, session: &str, ask: &str, body: Vec<u8>) {
        let key = (session.to_owned(), ask.to_owned());
        self.pending.remove(&key);
        self.answers.insert(key, Arc::new(body));
    }
    /// The piece of a held answer from `offset`; with the last piece the answer is gone.
    pub fn answer_piece(&mut self, session: &str, ask: &str, offset: u64) -> Result<Value> {
        let key = (session.to_owned(), ask.to_owned());
        let body = self.answers.get(&key).ok_or(Error::OUT_OF_ORDER)?.clone();
        let at = usize::try_from(offset)
            .ok()
            .filter(|at| *at < body.len())
            .ok_or(Error::OUT_OF_ORDER)?;
        if body.len() - at <= CHUNK {
            self.answers.remove(&key);
        }
        Ok(piece(&body, at))
    }
    /// What a call or a box held of the model goes with it.
    pub fn drop_model(&mut self, session: &str) {
        self.asks.retain(|(of, _), _| of != session);
        self.answers.retain(|(of, _), _| of != session);
        self.pending.retain(|(of, _)| of != session);
        self.asking.retain(|(of, _), _| of != session);
    }
    /// Is there room for `more` bytes, and for one request more when `new`?
    fn model_room(&self, session: &str, new: bool, more: usize) -> Result<()> {
        let mut bytes = self.pending.len() * MODEL_MOST;
        let mut mine = self.pending.iter().filter(|(of, _)| of == session).count();
        for ((of, _), held) in self.asks.iter().chain(&self.answers) {
            bytes += held.len();
            mine += usize::from(of == session);
        }
        if bytes + more > MODEL_ALL || (new && mine >= MODEL_ASKS) {
            return Err(Error::LIMIT);
        }
        Ok(())
    }
}

/// A piece of an answer of the model from `at`, as it goes to a machine: base64, so that what JSON would escape does not make it longer.
fn piece(body: &[u8], at: usize) -> Value {
    let end = body.len().min(at + CHUNK);
    json!({"size": body.len(), "offset": at, "data": STANDARD.encode(&body[at..end]), "done": end == body.len()})
}

/// What the work slice's gateway answered: `{status, contentType, body}`, the body text of at most `MODEL_MOST`; anything that is not that is
/// 502 `bad-reply`, a longer body 413 `too-large`.
fn model_answer(answer: &Value) -> Result<(u64, &str, &str)> {
    // The captain's limit is the model's answer, not the server's refusal: the machine asks again after the
    // server's own 429 `limit` (no room), and the request is gone by then.
    if answer["refused"]["code"] == "limit" {
        return Ok((429, "application/json", r#"{"error":"limit"}"#));
    }
    // The other form of the contract of `relay_model`: a refusal by its word.
    if let Some(code) = answer["refused"]["code"].as_str() {
        return Err(match code {
            "sign-in-profile" => Error::SIGN_IN_PROFILE,
            "invalid" => Error::INVALID,
            "too-large" => Error::TOO_LARGE,
            "unavailable" => Error::UNAVAILABLE,
            _ => Error::BAD_REPLY,
        });
    }
    let status = answer["status"]
        .as_u64()
        .filter(|code| (100..=599).contains(code));
    let kind = answer["contentType"]
        .as_str()
        .filter(|kind| !kind.is_empty() && kind.len() <= 200);
    let (Some(status), Some(kind), Some(body)) = (status, kind, answer["body"].as_str()) else {
        return Err(Error::BAD_REPLY);
    };
    if body.len() > MODEL_MOST {
        return Err(Error::TOO_LARGE);
    }
    Ok((status, kind, body))
}
