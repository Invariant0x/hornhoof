//! The line to the phones for what other slices ask of them (`contract/operations.json`). The handler of the platform's
//! operations is synchronous and has no state, so it hands a job to a worker of this slice and waits for the answer a
//! limited time; a job that is not done by then is not done at all: nothing is sent to a phone after the caller has
//! stopped waiting. A line is a value (its sender and its worker), and the one the handler uses is set once, where the
//! routes build the bridge; every test has a line of its own.
use super::{
    driver::{self, DEADLINE},
    joint, lines, local,
    session::Bridge,
};
use app_platform::operations::OperationError;
use serde_json::{Value, json};
use std::{
    future::Future,
    sync::{Arc, OnceLock, mpsc},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

/// How long the caller of an operation waits for it.
pub(super) const WAIT: Duration = Duration::from_secs(15);
/// How many jobs wait for the worker or are being done by it; more are refused at once.
const WAITING: usize = 64;
/// How much longer than the deadline of a job its caller waits: the answer is the worker's, which is the truth about
/// whether the command went; the caller's own timeout is for a worker that is gone.
pub(super) const SLACK: Duration = Duration::from_secs(1);

/// The line the handler of the operations uses; nothing until the routes were built inside a runtime.
static LINE: OnceLock<Line> = OnceLock::new();
/// The bridge of this process, for what is answered past the line.
static NOW: OnceLock<Bridge> = OnceLock::new();

struct Job {
    op: String,
    input: Value,
    deadline: Instant,
    reply: mpsc::Sender<Result<Value, OperationError>>,
}
pub(super) struct Line {
    jobs: tokio::sync::mpsc::Sender<Job>,
}
impl Line {
    /// A line whose worker, a task of the runtime this is called in, does every job with `run`; `None` outside one.
    pub fn start<F, Fut>(run: F) -> Option<Self>
    where
        F: Fn(String, Value) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Value, OperationError>> + Send + 'static,
    {
        tokio::runtime::Handle::try_current().ok()?;
        let (jobs, mut waiting) = tokio::sync::mpsc::channel::<Job>(WAITING);
        // Every job is a task of its own, so a slow phone holds nobody else; at most `WAITING` are at hand at once, and
        // who may have which phone is the lending's to say.
        let places = Arc::new(Semaphore::new(WAITING));
        tokio::spawn(async move {
            while let Some(Job {
                op,
                input,
                deadline,
                reply,
            }) = waiting.recv().await
            {
                let Ok(place) = places.clone().acquire_owned().await else {
                    break;
                };
                let job = DEADLINE.scope(deadline, run(op, input));
                tokio::spawn(async move {
                    let _ = reply.send(job.await);
                    drop(place);
                });
            }
        });
        Some(Self { jobs })
    }
}

/// The answer of `agent` when there is none of the worker, as `{status, body}`.
fn refused(code: &str) -> Value {
    json!({ "status": 503, "body": { "error": driver::message(code) } })
}
/// The same in the answer of `phone_act`, whose refusal is in `status`.
fn not_done(code: &str) -> Value {
    json!({ "status": { "refused": { "code": code } } })
}
/// No job was taken (no line, or a full one): nothing went to a phone.
fn not_taken(op: &str) -> Value {
    match op {
        "phone_act" => not_done("timeout"),
        _ => refused("unavailable"),
    }
}
/// A job was taken and its answer is lost (a panic, a worker that is gone): its command may have gone to the phone.
fn lost(op: &str) -> Value {
    match op {
        "phone_act" => not_done("timeout_delivered"),
        _ => refused("outcome_unknown"),
    }
}

/// The whole wait: a job to the line, which the worker does within `limit`, and its answer for `SLACK` longer. No line or
/// a full one takes no job (`not_taken`); a job whose answer does not come even then, or died, is `lost`; a worker that
/// finds its deadline passed answers `timeout` itself and sends no command.
pub(super) fn ask(
    line: Option<&Line>,
    op: &str,
    input: Value,
    limit: Duration,
) -> Result<Value, OperationError> {
    let Some(line) = line else {
        return Ok(not_taken(op));
    };
    let (reply, answer) = mpsc::channel();
    let job = Job {
        op: op.to_owned(),
        input,
        deadline: Instant::now() + limit,
        reply,
    };
    if line.jobs.try_send(job).is_err() {
        return Ok(not_taken(op));
    }
    answer
        .recv_timeout(limit + SLACK)
        .unwrap_or_else(|_| Ok(lost(op)))
}

/// A job the caller does not wait for: `{}` at once, and the line does it when it can; with no line, `{}` and nothing.
pub(super) fn post(line: Option<&Line>, op: &str, input: Value) -> Result<Value, OperationError> {
    if let Some(line) = line {
        // Nobody reads the answer. A full line loses the job; the machines tell their state again in 5 s.
        let (reply, _) = mpsc::channel();
        let deadline = Instant::now() + WAIT;
        let job = Job {
            op: op.to_owned(),
            input,
            deadline,
            reply,
        };
        let _ = line.jobs.try_send(job);
    }
    Ok(json!({}))
}

/// What the handler of the platform does: one job to the line of this process.
pub(super) fn call(op: &str, input: Value) -> Result<Value, OperationError> {
    // At once, on the caller's thread: a line is opened and ended where nobody can wait, the key before any phone is asked, a
    // revoked machine is gone before the person who revoked it is answered, and a machine takes orders without waiting.
    let at_once = [
        "project_key",
        "fleet_state",
        "take_order",
        "finish_order",
        "line",
        "line_end",
    ];
    if at_once.contains(&op) {
        let bridge = NOW.get().ok_or(OperationError::Internal)?;
        let said = joint::at_once(bridge, op, input)?;
        if op == "fleet_state" {
            // What moved is followed by the worker. A job lost to a full line is made up by the next snapshot.
            let _ = post(LINE.get(), "fleet_moved", json!({}));
        }
        return Ok(said);
    }
    ask(LINE.get(), op, input, WAIT)
}

/// The operations the worker does (`contract/operations.json`).
pub(super) async fn operate(
    bridge: &Bridge,
    op: &str,
    input: Value,
) -> Result<Value, OperationError> {
    let invalid = || OperationError::Invalid("the input of the operation");
    match op {
        "agent" => lines::of_machine(bridge, input).await.ok_or_else(invalid),
        "fleet_moved" => Ok(joint::moved(bridge)),
        "local_phones" => local::phones(bridge, input).await,
        "phone_act" => Ok(local::act(bridge, input).await),
        _ => Err(OperationError::UnknownOperation),
    }
}

/// Sets the line of this process, once, over the bridge the routes use. Nothing is set (and the handler refuses) when
/// there is no runtime here or the store is not configured.
pub(super) fn install(bridge: &Bridge) {
    let _ = NOW.set(bridge.clone());
    let bridge = bridge.clone();
    let run = move |op: String, input: Value| {
        let bridge = bridge.clone();
        async move { operate(&bridge, &op, input).await }
    };
    if let Some(line) = Line::start(run) {
        let _ = LINE.set(line);
    }
}
