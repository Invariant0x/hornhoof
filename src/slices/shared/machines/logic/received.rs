//! F91: a task with code of the ship on an agent of this computer's own subscription. Before the turn the
//! ship's package comes down into the task's `mail` here, after it the work goes up, both by the session of
//! the order; the copy and Git are providers' and task-copies'. What the ship has not taken, or what is not
//! committed, stays here; no record of the task is kept.
use super::{
    super::Lent, Error, client::Client, copies::service_account, directory::Directory,
    protocol::Command,
};
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::sync::Arc;

const COPIES: &str = "shared/task-copies";

/// How this slice asks task-copies about tasks: the application's asks the operations, the tests theirs.
#[derive(Clone, Copy)]
pub(super) struct Tasks {
    /// The ship's copy for a turn of `agent` on `task` is ready (`path_of`); `Err`: the turn must not run.
    pub(super) ready: fn(&str, &str) -> Result<(), String>,
    /// A folder of a received task (`open_received`): `copy` or `mail`.
    pub(super) folder: fn(&str, &str) -> Result<Lent, OperationError>,
    /// `drop_received`.
    pub(super) drop: fn(&str),
    /// The tasks with a copy here (`received_tasks`); `Err`: it cannot be said.
    pub(super) held: fn() -> Result<Vec<String>, ()>,
    /// Stops the ship's turns of the core's program here and, on a computer with no captain of its own (`false`),
    /// ends every line of a CLI (`end_lines`), so none writes on or keeps a sign-in.
    pub(super) stop: fn(bool),
    /// Puts what the copy of the task has and the ship has not, uncommitted changes too, into its `mail`
    /// (`leave_task`); `false`: it could not.
    pub(super) leave: fn(&str) -> bool,
    /// F101: whether this installation has a captain of its own; what cannot be asked is taken as yes.
    pub(super) captain: fn() -> bool,
    /// F101: what the ship put here goes (`forget_ship` of the slices that hold it), its sign-ins always, the
    /// copies when all their work has got through (`true`); `false`: not all went.
    pub(super) clear: fn(bool) -> bool,
}

impl Default for Tasks {
    fn default() -> Self {
        Self {
            ready: |agent, task| {
                let who = app_platform::documents::crew_principal(agent, agent);
                let answer = app_platform::operations::call(
                    COPIES,
                    &who,
                    "path_of",
                    json!({ "taskId": task }),
                    super::super::resources(),
                )
                .map_err(|_| "copies_unavailable".to_owned())?;
                match answer["outcome"].as_str() {
                    Some("ready") => Ok(()),
                    _ => Err(answer["reason"]
                        .as_str()
                        .unwrap_or("copies_unavailable")
                        .to_owned()),
                }
            },
            folder: |task, part| {
                app_platform::operations::open(
                    COPIES,
                    &service_account(),
                    "open_received",
                    json!({ "taskId": task, "part": part }),
                    super::super::resources(),
                )
            },
            drop: |task| {
                // A folder that could not be removed stays and is used again by the next turn.
                let _ = app_platform::operations::call(
                    COPIES,
                    &service_account(),
                    "drop_received",
                    json!({ "taskId": task }),
                    super::super::resources(),
                );
            },
            held: || {
                let told = app_platform::operations::call(
                    COPIES,
                    &service_account(),
                    "received_tasks",
                    json!({}),
                    super::super::resources(),
                )
                .map_err(drop)?;
                serde_json::from_value(told["tasks"].clone()).map_err(drop)
            },
            stop: |captain| drop(providers("end_lines", json!({ "captain": captain }))),
            leave: |task| providers("leave_task", json!({ "taskId": task })).is_ok(),
            captain: || belongs("captain"),
            clear: |copies| {
                let providers = providers("forget_ship", json!({}));
                let copies = !copies
                    || app_platform::operations::call(
                        COPIES,
                        &service_account(),
                        "forget_ship",
                        json!({}),
                        super::super::resources(),
                    )
                    .is_ok();
                providers.is_ok() && copies
            },
        }
    }
}

/// An operation of providers, asked as this slice.
fn providers(op: &str, input: Value) -> Result<Value, OperationError> {
    app_platform::operations::call(
        "shared/providers",
        &service_account(),
        op,
        input,
        super::super::resources(),
    )
}

/// The people membership told of last. Before it has told of anybody nothing is taken from anybody.
pub(super) fn belongs(person: &str) -> bool {
    app_core::aboard::people().is_none_or(|people| people.iter().any(|one| one.id == person))
}

/// The session and the token of an order that carries a task's package.
pub(super) struct Session<'a> {
    pub(super) name: &'a str,
    pub(super) token: &'a str,
}

fn failed(status: u16, word: &str) -> (u16, Value) {
    (status, json!({ "error": word }))
}

impl Directory {
    /// The ship put this computer out: what each copy still has goes to its task's branch, and a copy goes
    /// only when the ship has said it has it. `false`: one stays, and is tried again at the next contact.
    pub(super) async fn farewell(self: &Arc<Self>, client: &Client) -> bool {
        let tasks = self.tasks();
        let Ok(held) = (tasks.held)() else {
            return false;
        };
        let mut all = true;
        for task in held {
            match self.send_left(client, &task).await {
                Ok(()) => (tasks.drop)(&task),
                Err(word) => {
                    self.client_note(&format!("the work of task {task} stays here: {word}"));
                    all = false;
                }
            }
        }
        all
    }

    async fn send_left(self: &Arc<Self>, client: &Client, task: &str) -> Result<(), String> {
        let tasks = self.tasks();
        let (leave, id) = (tasks.leave, task.to_owned());
        let left = tokio::task::spawn_blocking(move || leave(&id)).await;
        if !left.unwrap_or(false) {
            return Err("workspace-failed".into());
        }
        let mail = (tasks.folder)(task, "mail").map_err(|_| "workspace-failed")?;
        if mail.exists("bundle") {
            let (Ok(bundle), Ok(head)) = (mail.read("bundle"), mail.read_to_string("head")) else {
                return Err("workspace-failed".into());
            };
            self.send_up(client, &bundle, head.trim(), |offset, data, done| {
                Command::Farewell {
                    task: task.to_owned(),
                    offset,
                    data,
                    done,
                }
            })
            .await
            .map_err(|(_, word)| word)?;
        }
        // Changes that are not the task's are not sent: the copy that holds them stays.
        mail.exists("clean")
            .then_some(())
            .ok_or_else(|| "uncommitted-off-the-task".into())
    }

    /// The ship's package of `task` goes into its `mail`, fetched as `command` puts it.
    async fn bring(
        self: &Arc<Self>,
        client: &Client,
        task: &str,
        command: impl Fn(u64, String) -> Command + Send + Sync,
    ) -> std::result::Result<(), (u16, String)> {
        let tasks = self.tasks();
        let no_folder = || (503, "workspace-failed".to_owned());
        let (Ok(copy), Ok(mail)) = ((tasks.folder)(task, "copy"), (tasks.folder)(task, "mail"))
        else {
            return Err(no_folder());
        };
        let have = copy
            .read_to_string(".git/ship-head")
            .map(|commit| commit.trim().to_owned())
            .ok()
            .filter(|have| have.len() == 40 && have.bytes().all(|b| b.is_ascii_hexdigit()))
            .unwrap_or_default();
        let package = self
            .fetch_package(client, |offset| command(offset, have.clone()))
            .await?;
        mail.write("package", &package, 0o600)
            .map_err(|_| no_folder())
    }

    /// What the agent committed in `task` goes up as `command` puts it, and a copy that holds nothing of its own
    /// goes. The word of why the ship did not take it.
    async fn take_up(
        self: &Arc<Self>,
        client: &Client,
        task: &str,
        command: impl Fn(u64, String, Option<String>) -> Command + Send + Sync,
    ) -> std::result::Result<(), String> {
        let tasks = self.tasks();
        let mail = (tasks.folder)(task, "mail").map_err(|_| "workspace-failed")?;
        let _ = mail.remove_file("package");
        if mail.exists("bundle") {
            let (Ok(bundle), Ok(head)) = (mail.read("bundle"), mail.read_to_string("head")) else {
                return Err("workspace-failed".into());
            };
            self.send_up(client, &bundle, head.trim(), command)
                .await
                .map_err(|(_, word)| word)?;
        }
        if mail.exists("clean") {
            (tasks.drop)(task);
        }
        Ok(())
    }

    /// The turn of an order with a task: the status and the body of its answer.
    pub(super) async fn provider_task(
        self: &Arc<Self>,
        client: &Client,
        session: Session<'_>,
        body: Value,
    ) -> (u16, Value) {
        let Some(task) = body["taskId"].as_str().map(str::to_owned) else {
            return failed(400, Error::INVALID.1);
        };
        let fetch = |offset, have| Command::Fetch {
            session: session.name.to_owned(),
            token: session.token.to_owned(),
            offset,
            have,
        };
        if let Err((status, word)) = self.bring(client, &task, fetch).await {
            return failed(status, &word);
        }
        let (status, mut reply) = self.ship_turn(&client.server, body).await;
        if status != 200 {
            self.client_note(&format!("a task turn was refused: {reply}"));
        }
        // Whatever the turn came to, what the agent committed goes up.
        let package = |offset, data, done| Command::Package {
            session: session.name.to_owned(),
            token: session.token.to_owned(),
            offset,
            data,
            done,
        };
        if let Err(word) = self.take_up(client, &task, package).await {
            refused_work(status, &mut reply, &word);
        }
        (status, reply)
    }

    /// An order about the core's program here: a turn of a task has its package before it is declared, and
    /// hands its work in when it has ended.
    pub(super) async fn program_order(
        self: &Arc<Self>,
        client: &Client,
        body: Value,
    ) -> (u16, Value) {
        let task = |of: &str| body[of]["task"].as_str().map(str::to_owned);
        let (declared, ended) = (task("declare"), task("turn_ended"));
        if let Some(task) = &declared {
            let fetch = |offset, have| Command::TaskFetch {
                task: task.clone(),
                offset,
                have,
            };
            if let Err((status, word)) = self.bring(client, task, fetch).await {
                return failed(status, &word);
            }
        }
        let told = self.fleet_provider(&client.server, "program", body).await;
        let (status, mut reply) = match told {
            Ok(reply) => (200, reply),
            Err(error) => (error.0.as_u16(), error.message()),
        };
        if let Some(task) = &ended {
            let package = |offset, data, done| Command::TaskPackage {
                task: task.clone(),
                offset,
                data,
                done,
            };
            if let Err(word) = self.take_up(client, task, package).await {
                refused_work(status, &mut reply, &word);
            }
        }
        (status, reply)
    }
}

/// The turn is done and paid for: its answer says why the work was not taken, as that of a turn of the ship
/// itself. The folder stays for the next one.
fn refused_work(status: u16, reply: &mut Value, word: &str) {
    if status == 200 {
        // As the board writes a reason.
        reply["handIn"] = json!({ "outcome": "refused", "reason": word.replace('-', "_") });
    }
}
