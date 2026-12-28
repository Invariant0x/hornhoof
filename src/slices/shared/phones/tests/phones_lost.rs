//! Work that is lost (a panic, a worker that does not answer) may have sent its command: nobody is told that nothing
//! went. No work at all is another thing: then nothing went. Every name here is made up.
use super::super::OperationError;
use super::super::line::{self, Line};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// What the caller is told of `op` by this line.
async fn told(line: Option<Arc<Line>>, op: &'static str) -> Value {
    let wait = Duration::from_secs(5);
    let asked = move || line::ask(line.as_deref(), op, json!({}), wait).unwrap();
    tokio::task::spawn_blocking(asked).await.unwrap()
}

async fn dies(_: String, _: Value) -> std::result::Result<Value, OperationError> {
    panic!("the work is lost")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn lost_work_may_have_sent_its_command_and_no_work_at_all_sent_nothing() {
    let line = Arc::new(Line::start(dies).unwrap());
    let ordered = told(Some(line.clone()), "phone_act").await;
    let delivered = json!({"status": {"refused": {"code": "timeout_delivered"}}});
    assert_eq!(ordered, delivered);
    let asked = told(Some(line.clone()), "agent").await;
    assert_eq!(asked["status"], 503);
    // These send nothing: as before.
    let said = told(Some(line.clone()), "local_phones").await;
    assert_eq!(said["status"], 503);
    let ordered = told(None, "phone_act").await;
    assert_eq!(ordered, json!({"status": {"refused": {"code": "timeout"}}}));
    let asked = told(None, "agent").await;
    assert_eq!(asked["status"], 503);
}
