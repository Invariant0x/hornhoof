//! Server startup hook: the stored crew record is the truth about who was excluded; other slices
//! mirror it through `app_core::exclusion`, so it is published again after every restart.

use app_platform::{
    documents::crew_principal, operations, operations::OperationError, ports,
};
use serde_json::Value;
use std::time::Duration;

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    ports::crew::give(super::operations::join);
    ports::crew::on_saved("shared/crew", saved);
    until_read(Duration::from_secs(5), super::api::publish_stored);
    super::document::reserve::start();
    super::api::hire::lay_files();
}

/// Nobody else tells the first officer of a hire that waits for its model.
fn saved(was: &Value, is: &Value) {
    app_core::character::set_game(is["gameMode"] != false);
    let letters = super::api::hire::page_hires(was, is);
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    for letter in letters {
        // A thread of its own: it may wait long, and the runtime does not wait for it to stop.
        let runtime = runtime.clone();
        std::thread::spawn(move || {
            let _inside = runtime.enter();
            post(Duration::from_secs(60), letter, |letter| {
                let (ship, from) = (crew_principal("ship", "Ship"), super::resources());
                operations::call("shared/inbox", &ship, "send", letter, from)
            });
        });
    }
}

/// A letter the mailbox could not take just now is sent again; it has its id, so it arrives once.
fn post(
    every: Duration,
    letter: Value,
    send: impl Fn(Value) -> Result<Value, OperationError>,
) {
    while let Err(error) = send(letter.clone()) {
        eprintln!("crew: a hire of the page was not told: {error:?}");
        if error != OperationError::Internal {
            return;
        }
        std::thread::sleep(every);
    }
}

/// A record that was not read does not say that nobody is excluded: it is read until it once was.
fn until_read(every: Duration, mut read: impl FnMut() -> bool + Send + 'static) {
    if read() {
        return;
    }
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(every).await;
            if read() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    };

    #[test]
    fn a_letter_the_mailbox_could_not_take_is_sent_again() {
        let sends = AtomicUsize::new(0);
        post(Duration::from_millis(1), Value::Null, |_| {
            match sends.fetch_add(1, SeqCst) {
                0 => Err(OperationError::Internal),
                _ => Ok(Value::Null),
            }
        });
        assert_eq!(sends.load(SeqCst), 2);
    }

    #[tokio::test]
    async fn the_record_is_read_until_it_once_was() {
        let reads = Arc::new(AtomicUsize::new(0));
        let count = reads.clone();
        until_read(Duration::from_millis(5), move || {
            count.fetch_add(1, SeqCst) == 2
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(reads.load(SeqCst), 3);
    }
}
