//! F69 step 4A: this installation as a computer of someone's fleet. The host (the launcher and the installer) gives it one join line
//! in one command; the installation joins by itself, once, and keeps what it needs to speak to the server again: the address of the
//! server, its id and (for the door's own transport) the print of its key. The code of the line is a secret: it is sent once, in the
//! Join, and is in no book, no answer and no line of the journal.
use super::{
    Error, Result,
    directory::{Directory, Remote},
    fleet::{SHARE_MAX, SHARE_MIN},
    machine,
    owner_cli::{JOIN_FILE, JOIN_WHY, Offer},
    protocol::{Command, Held, Host, Receipt, Share, valid_id, valid_name},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fmt,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

/// The line the host gives: `<origin> <server> <code> [<print>] <cpu> <ram>` (the grammar of the command the page shows).
pub struct JoinLine {
    pub origin: String,
    /// The id of the server: the digest of its key, 64 lower-case hex. The machine signs for it and trusts only its signature.
    pub server: String,
    pub code: String,
    /// The print of the key of the server's door (64 lower-case hex) when the line is for the door.
    pub fingerprint: Option<String>,
    pub cpu_percent: u8,
    pub ram_percent: u8,
}
impl fmt::Debug for JoinLine {
    /// Never the code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinLine")
            .field("origin", &self.origin)
            .field("server", &self.server)
            .field("fingerprint", &self.fingerprint)
            .field("cpu_percent", &self.cpu_percent)
            .field("ram_percent", &self.ram_percent)
            .finish_non_exhaustive()
    }
}
/// Are these the parts of a join line, as the command spells them: an `http(s)` address of graphic characters (200 at most), the id of a server
/// and the print of a door (64 lower-case hex), and a code (43 of `A-Za-z0-9_-`). The one rule for a line and for what the owner command keeps.
pub fn spelled(origin: &str, server: &str, code: &str, fingerprint: Option<&str>) -> bool {
    (origin.starts_with("https://") || origin.starts_with("http://"))
        && origin.len() <= 200
        && origin.bytes().all(|byte| byte.is_ascii_graphic())
        && valid_id(server)
        && code.len() == 43
        && code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        && fingerprint.is_none_or(valid_id)
}
impl JoinLine {
    /// The line as the page's command spells it (single spaces); anything else is refused.
    pub fn parse(line: &str) -> Result<Self> {
        if line.len() > 1024 {
            return Err(Error::INVALID);
        }
        let parts: Vec<&str> = line.split(' ').collect();
        let (origin, server, code, fingerprint, cpu, ram) = match parts[..] {
            [origin, server, code, cpu, ram] => (origin, server, code, None, cpu, ram),
            [origin, server, code, print, cpu, ram] => {
                (origin, server, code, Some(print), cpu, ram)
            }
            _ => return Err(Error::INVALID),
        };
        let share = |text: &str| {
            let whole =
                !text.is_empty() && text.len() <= 3 && text.bytes().all(|b| b.is_ascii_digit());
            text.parse::<u8>()
                .ok()
                .filter(|value| whole && (SHARE_MIN..=SHARE_MAX).contains(value))
                .ok_or(Error::INVALID)
        };
        if !spelled(origin, server, code, fingerprint) {
            return Err(Error::INVALID);
        }
        Ok(Self {
            origin: origin.to_owned(),
            server: server.to_owned(),
            code: code.to_owned(),
            fingerprint: fingerprint.map(str::to_owned),
            cpu_percent: share(cpu)?,
            ram_percent: share(ram)?,
        })
    }
}

/// What this installation keeps of its joining: no code, no key of the server's door but its print.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub origin: String,
    pub server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// This installation's id in the fleet: the digest of its own key.
    pub machine_id: String,
    pub name: String,
    pub share: Share,
    /// What this computer said of itself in the Join; Hello says it when the host tells nothing newer.
    pub host: Host,
}

/// What the host says of this computer: its name in the fleet and what it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Described {
    pub name: String,
    pub host: Host,
}
/// Where the join line and the description of this computer come from: the host decides (an environment or a file), the slice only asks.
#[derive(Clone)]
pub struct JoinSource {
    pub line: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub machine: Arc<dyn Fn() -> Option<Described> + Send + Sync>,
    /// The line has been used (the server took it or refused it, or it was not a line): the host forgets it.
    pub used: Arc<dyn Fn() + Send + Sync>,
}
/// What the launcher sets for this computer: its name in the fleet, its cores and its memory (bytes), and the shares it gives.
pub const ENV_NAME: &str = "HORNHOOF_MACHINE_NAME";
fn number(env: &HostEnv, variable: &str) -> Option<u64> {
    let number = env(variable)?.parse().ok()?;
    (number > 0).then_some(number)
}
fn host_of(env: &HostEnv) -> Option<Host> {
    Some(Host {
        cpus: u32::try_from(number(env, ENV_CPUS)?).ok()?,
        mem_bytes: number(env, ENV_MEMORY)?,
    })
}
fn share_of(env: &HostEnv) -> Option<Share> {
    let percent = |variable| u8::try_from(number(env, variable)?).ok();
    Some(Share {
        cpu_percent: percent(ENV_CPU_PERCENT)?,
        ram_percent: percent(ENV_RAM_PERCENT)?,
    })
}
pub fn hardware(env: &HostEnv) -> Option<super::protocol::Hardware> {
    serde_json::from_str::<super::protocol::Hardware>(&env("HORNHOOF_HOST_HARDWARE")?)
        .ok()
        .filter(|h| h.valid())
}

pub const ENV_CPUS: &str = "HORNHOOF_HOST_CPUS";
pub const ENV_MEMORY: &str = "HORNHOOF_HOST_MEMORY";
pub const ENV_CPU_PERCENT: &str = "HORNHOOF_CPU_PERCENT";
pub const ENV_RAM_PERCENT: &str = "HORNHOOF_RAM_PERCENT";
/// A variable of the host's environment by its name, as the grant of this slice gives it: none when it is not set.
pub type HostEnv = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

impl JoinSource {
    /// The host gives nothing: the installation is not a computer of a fleet. Until the host's contract names the source, this is the one used.
    pub fn none() -> Self {
        Self {
            line: Arc::new(|| None),
            machine: Arc::new(|| None),
            used: Arc::new(|| {}),
        }
    }
    /// The source the host's own commands make: the line the owner command `join` kept in the private folder, with the shares the launcher
    /// sets in the environment, and the description of the computer from the environment too.
    pub fn host(own: super::super::Dir, env: HostEnv) -> Self {
        let own = Arc::new(own);
        let (file, shares, described, forgotten) = (own.clone(), env.clone(), env, own);
        Self {
            // The owner's file is not there: nothing to join. It is there but is not what the command keeps (or cannot be read): a line
            // that is not one, which `begin` refuses and uses up. The shares are the launcher's: one that is missing makes the line not one.
            line: Arc::new(move || {
                let bytes = match file.read(JOIN_FILE) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
                    Err(_) => return Some(String::new()),
                };
                let Ok(offer) = serde_json::from_slice::<Offer>(&bytes) else {
                    return Some(String::new());
                };
                let print = offer.fingerprint.map(|print| format!("{print} "));
                let (cpu, ram) = (shares(ENV_CPU_PERCENT), shares(ENV_RAM_PERCENT));
                Some(format!(
                    "{} {} {} {}{} {}",
                    offer.origin,
                    offer.server,
                    offer.code,
                    print.unwrap_or_default(),
                    cpu.unwrap_or_default(),
                    ram.unwrap_or_default(),
                ))
            }),
            machine: Arc::new(move || {
                let name = described(ENV_NAME).filter(|name| !name.is_empty())?;
                let host = host_of(&described)?;
                Some(Described { name, host })
            }),
            used: Arc::new(move || {
                let _ = forgotten.remove_file(JOIN_FILE);
            }),
        }
    }
}

/// What came of the start.
#[derive(Debug, PartialEq, Eq)]
pub enum Begun {
    /// Joined now, and kept.
    Joined,
    /// Joined before: nothing was read and nothing was sent.
    Already,
    /// The host gave no line (or no description): nothing to do.
    NoLine,
    /// The line is broken or the server did not take it: nothing is kept, and the journal says why, never the code.
    Refused,
}

/// The start of this installation as a computer of a fleet: not again when it has joined; otherwise the line of the host, once.
/// What the journal is told never has the code: the reason is one of a few fixed phrases and the answer's own short word.
pub async fn begin(dir: &Directory, source: &JoinSource) -> Begun {
    match dir.client() {
        // A line kept meanwhile goes with the next round the ship takes: the ship may have put this computer out.
        Ok(Some(_)) => return Begun::Already,
        Ok(None) => {}
        Err(_) => {
            dir.client_note("the book of this installation cannot be read");
            return Begun::Refused;
        }
    }
    let (line, described) = ((source.line)(), (source.machine)());
    let (Some(line), Some(described)) = (line.as_ref(), described) else {
        if line.is_some() {
            dir.join_failed("the host did not say what this computer is: the join waits");
        }
        return Begun::NoLine;
    };
    let Ok(parsed) = JoinLine::parse(line) else {
        dir.join_failed("the join line is not as the command spells it: nothing was done");
        (source.used)();
        return Begun::Refused;
    };
    match dir
        .join_fleet(&parsed, &described.name, described.host)
        .await
    {
        Ok(_) => {
            dir.client_note("joined the fleet");
            (source.used)();
            Begun::Joined
        }
        Err(refusal) => {
            // The person gave another line while this one was tried: its failure is not the new line's, which is tried next.
            if (source.line)().as_ref() != Some(line) {
                return Begun::NoLine;
            }
            // What did not reach the server is tried again with the same line; anything the server or this installation said no to is final.
            // A door that did not answer in time is one of the first: should it have taken the code, the next try is refused and ends it.
            let again = refusal == Error::UNREACHABLE
                || (refusal == Error::TIMEOUT && parsed.fingerprint.is_some());
            dir.join_failed(&if refusal == Error::DOOR_KEY {
                format!("the join key is wrong, get a new command ({})", refusal.1)
            } else if again {
                format!(
                    "the server cannot be reached, the line is kept and will be tried again ({})",
                    refusal.1
                )
            } else {
                format!("the server did not take the join ({})", refusal.1)
            });
            if !again {
                (source.used)();
            }
            Begun::Refused
        }
    }
}

/// Hands the repository what the ship said of who signs.
fn sign_as(author: Value) {
    let who = app_platform::documents::crew_principal("machines", "Service");
    let _ = app_platform::operations::call(
        "shared/repository",
        &who,
        "told",
        author,
        super::super::resources(),
    );
}

/// How long a joined machine waits after a round that failed, and while it has nothing to join: the server's hold of a poll is
/// 20 s, so a round that ended in an error is not repeated at once.
const PAUSE: Duration = Duration::from_secs(10);
/// The pause between the tries of a reply the server did not get.
const REPLY_PAUSE: Duration = Duration::from_secs(2);
/// The life of the client: it joins when the host gives a line, and then goes round for ever; while the directory is not there (or has
/// no client and no line) it waits and looks again. A failed round is told to the journal when it begins and when it ends, not at every
/// round; and the journal does not repeat a line: the same refusal of `begin`, every 30 s, is written once (see `client_note`).
pub async fn keep(
    operating: impl Fn() -> Option<Arc<Directory>>,
    source: JoinSource,
    port: app_platform::ports::Port,
) {
    let mut failing = false;
    loop {
        let Some(dir) = operating() else {
            tokio::time::sleep(PAUSE).await;
            continue;
        };
        dir.set_port(port.clone());
        let begun = begin(&dir, &source).await;
        if !matches!(dir.client(), Ok(Some(_))) {
            // With no line the owner's `join` may be about to give one, and waits for what comes of it.
            let pause = if begun == Begun::NoLine {
                REPLY_PAUSE
            } else {
                PAUSE * 3
            };
            tokio::time::sleep(pause).await;
            continue;
        }
        match dir.client_round().await {
            Ok(_) => {
                if failing {
                    dir.client_note("the server answers again");
                }
                failing = false;
            }
            Err(refusal) => {
                if !failing {
                    dir.client_note(&format!("a round failed ({})", refusal.1));
                }
                failing = true;
                tokio::time::sleep(PAUSE).await;
            }
        }
    }
}

pub(super) fn spoken_by(origin: &str) -> Remote {
    Remote {
        origin: origin.to_owned(),
        print: None,
    }
}
impl Client {
    /// The server as this machine speaks to it: through its door when the line it joined by had the print of the door's key.
    pub(super) fn server_remote(&self) -> Remote {
        Remote {
            print: self.fingerprint.clone(),
            ..spoken_by(&self.origin)
        }
    }
}
/// What the server's answer is worth: only a 200 is taken, anything else is a refusal.
pub(super) fn taken(status: u16) -> Result<()> {
    match status {
        200 => Ok(()),
        400..=499 => Err(Error::DENIED),
        _ => Err(Error::UNREACHABLE),
    }
}

impl Directory {
    /// What this installation kept of its joining, none when it has not joined.
    pub fn client(&self) -> Result<Option<Client>> {
        self.read(|book| book.client.clone())
    }
    /// Joins with the code of the line, signed by this installation's own key for the server named in the line; the answer must be the
    /// server's own, for this machine and this packet, and name this machine. Only then is it kept.
    pub async fn join_fleet(&self, line: &JoinLine, name: &str, host: Host) -> Result<Client> {
        if self.client()?.is_some() {
            return Err(Error::CONFLICT);
        }
        if !valid_name(name) || host.cpus == 0 || host.mem_bytes == 0 {
            return Err(Error::INVALID);
        }
        let share = Share {
            cpu_percent: line.cpu_percent,
            ram_percent: line.ram_percent,
        };
        let receipt = self
            .exchange(
                &line.server,
                &Remote {
                    print: line.fingerprint.clone(),
                    ..spoken_by(&line.origin)
                },
                Command::Join {
                    code: line.code.clone(),
                    name: name.to_owned(),
                    share,
                    host,
                },
            )
            .await?;
        taken(receipt.status)?;
        if receipt.data["machineId"] != self.identity.id.as_str() {
            return Err(Error::DENIED);
        }
        // The key of the project the server gave, kept in the book as the server keeps it: this computer fingerprints its phones under it, and a
        // key that is not one is not kept (then it fingerprints nothing, and says so).
        let project_key = receipt.data["projectKey"]
            .as_str()
            .filter(|key| super::protocol::project_key_bytes(key).is_ok())
            .map(str::to_owned);
        let kept = Client {
            origin: line.origin.clone(),
            server: line.server.clone(),
            fingerprint: line.fingerprint.clone(),
            machine_id: self.identity.id.clone(),
            name: name.to_owned(),
            share,
            host,
        };
        self.update(|book| {
            if book.client.is_some() {
                return Err(Error::CONFLICT);
            }
            book.client = Some(kept.clone());
            book.left = false;
            // A server that gave none leaves this computer with none: one of its own would not be the project's.
            book.fleet.project_key = project_key.clone().unwrap_or_default();
            Ok(())
        })?;
        // The key changed with the joining: phones is told at once.
        self.push_key().await;
        Ok(kept)
    }
    /// One round of a joined machine: Hello, then Poll, then each order it was given: a call for this machine is done on its own (the rounds
    /// go on, so the machine is seen alive while a chat runs) and answers itself; a call that is not whole is answered 400 `bad-order`; any other
    /// order is answered `unknown_order` with the code 400 in the data (the status of a reply is a word). The number of orders taken.
    pub async fn client_round(self: &Arc<Self>) -> Result<usize> {
        let client = self.client()?.ok_or(Error::DENIED)?;
        let server = client.server_remote();
        // Taken before the exchange: a ship put back to an earlier version refuses the hello that names one,
        // and the next round must not name it.
        let named = self.ship_named.swap(false, Relaxed);
        // The launcher makes the container anew with other shares; the join is not repeated for that.
        let env = self.host_env();
        let hello = self
            .exchange(
                &client.server,
                &server,
                Command::Hello {
                    hardware: hardware(&env),
                    share: share_of(&env).unwrap_or(client.share),
                    host: host_of(&env).unwrap_or(client.host),
                    // Only to a ship that knows the word: an earlier one refuses a hello that has it.
                    version: named.then(|| env!("CARGO_PKG_VERSION").to_owned()),
                },
            )
            .await?;
        self.ended_by_server(&client, &hello).await;
        self.ship_named
            .store(hello.data["version"].is_string(), Relaxed);
        taken(hello.status)?;
        // In the fleet: a line kept since the join is of no use.
        let _ = self.own.remove_file(JOIN_FILE);
        // F96: the machine follows the version its ship runs.
        if let Some(version) = hello.data["version"].as_str() {
            app_platform::ports::update::follow(Some(version));
        }
        // Turns come only by the poll below: a machine that leaves takes none, and their letters wait on the
        // ship as for a machine that is offline.
        if self.holds().is_empty() && self.leaves() {
            return Ok(0);
        }
        // All the phones in every poll: the server keeps them in memory only, and one that was started again has none until it is told.
        let phones = self.phone_report().await;
        let holds = Some(self.holds());
        let polled = self
            .exchange(&client.server, &server, Command::Poll { phones, holds })
            .await?;
        self.ended_by_server(&client, &polled).await;
        taken(polled.status)?;
        self.carry_access(&client, polled.data["access"] == true);
        for order in polled.data["stop"].as_array().into_iter().flatten() {
            if let Some(order) = order.as_str() {
                self.break_off(order);
            }
        }
        // The ship says who signs the turns it sends; before any of them starts.
        if let Some(author) = polled.data.get("author") {
            sign_as(author.clone());
        }
        let orders = polled.data["orders"].as_array().ok_or(Error::INVALID)?;
        let mut answered = 0;
        for order in orders {
            let id = order["order"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 100)
                .ok_or(Error::INVALID)?;
            if order["op"] == "provider" && order["machineId"] == client.machine_id {
                let turn = (order["path"] == "chat").then(|| {
                    order["body"]["agentId"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                });
                let (dir, client, id, order) =
                    (self.clone(), client.clone(), id.to_owned(), order.clone());
                self.in_hand(&id.clone(), turn, async move {
                    if let Err(refusal) = dir.answer_provider(&client, &order).await {
                        dir.client_note(&format!(
                            "a provider request could not be answered ({})",
                            refusal.1
                        ));
                    }
                });
                answered += 1;
                continue;
            }
            if let Some(call) = machine::accepted(order, &client.machine_id) {
                let (dir, client) = (self.clone(), client.clone());
                let turn = Some(call.agent.clone());
                self.in_hand(id, turn, async move {
                    if let Err(refusal) = dir.run_call(&client, call).await {
                        dir.client_note(&format!("a call could not be answered ({})", refusal.1));
                    }
                });
                answered += 1;
                continue;
            }
            if let Some(act) = super::acts::accepted(order, &client.machine_id) {
                let (dir, client) = (self.clone(), client.clone());
                tokio::spawn(async move {
                    if let Err(refusal) = dir.run_act(&client, act).await {
                        dir.client_note(&format!(
                            "an order for a phone could not be answered ({})",
                            refusal.1
                        ));
                    }
                });
                answered += 1;
                continue;
            }
            let (status, data) = if order["op"] == "call" {
                (
                    "refused",
                    json!({"status": 400, "body": {"error": "bad-order"}}),
                )
            } else if order["op"] == "phone" {
                // An order for a phone that is not whole, or not for this machine: refused as a form, nothing is done.
                ("refused", json!({"code": "invalid"}))
            } else {
                ("unknown_order", json!({"code": 400}))
            };
            let reply = self
                .exchange(
                    &client.server,
                    &server,
                    Command::Reply {
                        order: id.to_owned(),
                        status: status.into(),
                        data,
                    },
                )
                .await?;
            taken(reply.status)?;
            answered += 1;
        }
        Ok(answered)
    }
    async fn answer_provider(
        self: &Arc<Self>,
        client: &Client,
        order: &serde_json::Value,
    ) -> Result<()> {
        let path = order["path"].as_str().ok_or(Error::INVALID)?;
        let body = order["body"].clone();
        let session = order["session"]
            .as_str()
            .zip(order["token"].as_str())
            .map(|(name, token)| super::received::Session { name, token });
        let (status, body) = match session.filter(|_| path == "chat") {
            Some(session) => self.provider_task(client, session, body).await,
            None => match self.fleet_provider(&client.server, path, body).await {
                Ok(body) => (200, body),
                Err(err) => (err.0.as_u16(), err.message()),
            },
        };
        let mut data = json!({"status":status, "body":body});
        if data.to_string().len() > super::fleet::MAX_BYTES {
            data = json!({"status":502, "body":{"error":"reply-too-large"}});
        }
        let word = if data["status"] == 200 {
            "ok"
        } else {
            "refused"
        };
        self.deliver(
            client,
            order["order"].as_str().unwrap_or_default(),
            word,
            data,
        )
        .await
    }
    /// Runs the work of an order as a task of its own. A turn of an agent (`Some`) is in hand until it is over: the poll names it,
    /// and the server may say to break it off.
    pub(super) fn in_hand(
        self: &Arc<Self>,
        order: &str,
        turn: Option<String>,
        work: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let Some(agent) = turn else {
            tokio::spawn(work);
            return;
        };
        let Ok(mut held) = self.held.lock() else {
            return;
        };
        // Put down under the lock that is held here: a task that is over at once still finds itself.
        let (dir, id) = (self.clone(), order.to_owned());
        let task = tokio::spawn(async move {
            work.await;
            if let Ok(mut held) = dir.held.lock() {
                held.remove(&id);
            }
        });
        held.insert(order.to_owned(), (agent, task.abort_handle()));
    }
    pub(super) fn holds(&self) -> Vec<Held> {
        let Ok(held) = self.held.lock() else {
            return Vec::new();
        };
        held.iter()
            .map(|(order, (agent, _))| Held {
                order: order.clone(),
                agent: agent.clone(),
            })
            .collect()
    }
    /// The task of an order is dropped, and with it the turn it runs.
    pub(super) fn break_off(&self, order: &str) {
        if let Some((_, task)) = self
            .held
            .lock()
            .ok()
            .and_then(|mut held| held.remove(order))
        {
            task.abort();
        }
    }
    /// A server that ended this machine wants none of its turns.
    pub(super) async fn ended_by_server(self: &Arc<Self>, client: &Client, receipt: &Receipt) {
        if receipt.data["error"] == "revoked" {
            for held in self.holds() {
                self.break_off(&held.order);
            }
            // F101: the ship gets back the unfinished work of its copies, from a computer with a captain of its
            // own too, which lets go after one try. What the ship put on a computer that was only its computer
            // goes: its sign-ins at once, a copy when its work has got through. F69: then it forgets that it
            // joined, so that a new line joins it again; while anything is left and no such line waits it does
            // not, and the ship's next answer asks once more.
            let tasks = self.tasks();
            let captain = (tasks.captain)();
            // The lines end first: the work is then whole, and no process keeps a sign-in.
            if !captain {
                let _ = tokio::task::spawn_blocking(tasks.stop).await;
            }
            let sent = self.farewell(client).await;
            let empty = !captain && (tasks.clear)(sent) && sent;
            if captain || empty || self.own.exists(JOIN_FILE) {
                let _ = self.update(|book| {
                    book.client = None;
                    // Only an empty installation may be cleared away whole.
                    book.left = empty;
                    Ok(())
                });
                app_platform::ports::update::follow(None);
            }
        }
    }
    /// Sends the reply of an order until the server has answered to it, with a pause between tries: a lost link does not lose the
    /// answer. The server takes it once; a repeat of one it took is refused.
    pub(super) async fn deliver(
        &self,
        client: &Client,
        order: &str,
        status: &str,
        data: Value,
    ) -> Result<()> {
        loop {
            let sent = self
                .exchange_waiting(
                    &client.server,
                    &client.server_remote(),
                    || true,
                    || Command::Reply {
                        order: order.to_owned(),
                        status: status.to_owned(),
                        data: data.clone(),
                    },
                )
                .await;
            match sent {
                Ok(receipt) if receipt.status < 500 => return taken(receipt.status),
                _ if self.client()?.is_none_or(|now| now.server != client.server) => {
                    return Err(Error::UNREACHABLE);
                }
                _ => tokio::time::sleep(REPLY_PAUSE).await,
            }
        }
    }
    /// A join that did not come through: told to the journal, and to the command that waits for it.
    fn join_failed(&self, why: &str) {
        self.client_note(why);
        let _ = self.own.write(JOIN_WHY, why.as_bytes(), 0o600);
    }
    /// A line of the journal of the client. Never a code, a key or a token. The line the client wrote last is not written again: a line
    /// that is refused every 30 s says so once, and a different line (the join went through, the server answers again) is written.
    pub(super) fn client_note(&self, line: &str) {
        let line = format!("client: {line}");
        let again = self.journal.lock().is_ok_and(|lines| {
            lines
                .iter()
                .rev()
                .find(|kept| kept.starts_with("client:"))
                .is_some_and(|kept| *kept == line)
        });
        if !again {
            self.door_note(line);
        }
    }
}
