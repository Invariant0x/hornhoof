//! One run of the program: the requests waiting for their answers and the lines going to it.

use super::{Refused, lock};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot, watch};

pub(super) struct Waiter {
    pub(super) answer: oneshot::Sender<Result<Value, Refused>>,
    /// The agent of a `terminal.watch`: its answer is read before any event that follows it.
    pub(super) watched: Option<String>,
}

pub(super) struct Conn {
    lines: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// `None` once the program is gone.
    waiting: Mutex<Option<HashMap<String, Waiter>>>,
    next: AtomicU64,
    closed: watch::Sender<bool>,
}

impl Conn {
    pub(super) fn new() -> (Self, mpsc::UnboundedReceiver<String>) {
        let (lines, written) = mpsc::unbounded_channel();
        let conn = Self {
            lines: Mutex::new(Some(lines)),
            waiting: Mutex::new(Some(HashMap::new())),
            next: AtomicU64::new(1),
            closed: watch::Sender::new(false),
        };
        (conn, written)
    }

    /// Whole lines only: a caller who gives up never leaves half of one.
    pub(super) fn send(&self, frame: &Value) -> bool {
        lock(&self.lines)
            .as_ref()
            .is_some_and(|lines| lines.send(format!("{frame}\n")).is_ok())
    }

    pub(super) async fn request(
        &self,
        op: &str,
        body: Value,
        watched: Option<String>,
    ) -> Result<Value, Refused> {
        let id = format!("ship-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (answer, answered) = oneshot::channel();
        lock(&self.waiting)
            .as_mut()
            .ok_or_else(Refused::away)?
            .insert(id.clone(), Waiter { answer, watched });
        if !self.send(&json!({ "v": 1, "id": id, "op": op, "body": body })) {
            return Err(Refused::away());
        }
        answered.await.unwrap_or_else(|_| Err(Refused::away()))
    }

    pub(super) fn waiter(&self, id: &str) -> Option<Waiter> {
        lock(&self.waiting).as_mut()?.remove(id)
    }

    /// Closes the program's stdin, which ends it; what it still says is read.
    pub(super) fn hang_up(&self) {
        lock(&self.lines).take();
    }

    /// The program is gone: all who wait get `away`.
    pub(super) fn close(&self) {
        self.hang_up();
        lock(&self.waiting).take();
        self.closed.send_replace(true);
    }

    pub(super) async fn closed(&self) {
        let _ = self.closed.subscribe().wait_for(|closed| *closed).await;
    }
}
