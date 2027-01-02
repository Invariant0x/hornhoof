use super::{
    calls::{Calls, Tool},
    conn::Conn,
    inbound::{self, on_inbound},
    tests::{Stand, folder, soon},
};
use crate::storage::Store;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Notify;

fn store() -> Store {
    Store::new(folder(), 1 << 20)
}

/// A tool that counts its runs and ends when `release` is notified.
#[derive(Clone, Default)]
struct Held {
    ran: Arc<AtomicUsize>,
    began: Arc<Notify>,
    release: Arc<Notify>,
}

impl Held {
    fn tool(&self) -> Tool {
        let held = self.clone();
        Arc::new(move |agent, name, _| {
            let held = held.clone();
            Box::pin(async move {
                held.ran.fetch_add(1, Ordering::SeqCst);
                held.began.notify_one();
                held.release.notified().await;
                Ok(format!("{agent} did {name}"))
            })
        })
    }

    fn ran(&self) -> usize {
        self.ran.load(Ordering::SeqCst)
    }
}

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({"agent_id": "mira", "revision": 1, "call_id": id, "name": name, "args": args})
}

fn connection() -> Arc<Conn> {
    Arc::new(Conn::new().0)
}

#[tokio::test]
async fn a_call_under_way_is_waited_for_and_a_finished_one_answers_the_same() {
    let (held, store, conn) = (Held::default(), store(), connection());
    let calls = Arc::new(Calls::new(store.clone(), held.tool()));
    let first = calls.call(&conn, call("c1", "hire", json!({})));
    let again = async {
        held.began.notified().await;
        let again = calls.call(&conn, call("c1", "hire", json!({})));
        let release = async {
            tokio::task::yield_now().await;
            held.release.notify_one();
        };
        tokio::join!(again, release).0
    };
    let (first, again) = soon(async { tokio::join!(first, again) }).await;
    assert_eq!(first, json!({"result": {"done": "mira did hire"}}));
    assert_eq!(again, first);
    let later = soon(calls.call(&conn, call("c1", "hire", json!({})))).await;
    assert_eq!(later, first);
    assert_eq!(held.ran(), 1);
}

#[tokio::test]
async fn an_answer_is_not_written_down_and_after_a_restart_the_call_was_done() {
    let (store, conn) = (store(), connection());
    let ran = Arc::new(AtomicUsize::new(0));
    let count = ran.clone();
    let tool: Tool = Arc::new(move |_, _, _| {
        count.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok("login ada, secret hunter2".into()) })
    });
    let calls = Arc::new(Calls::new(store.clone(), tool.clone()));
    let first = soon(calls.call(&conn, call("c1", "take_key", json!({})))).await;
    assert_eq!(first["result"]["done"], "login ada, secret hunter2");
    let kept: Value = store.read_json("state/core-calls.json").unwrap().unwrap();
    assert!(!kept.to_string().contains("hunter2"), "{kept}");
    let restarted = Arc::new(Calls::new(store, tool));
    let later = soon(restarted.call(&conn, call("c1", "take_key", json!({})))).await;
    assert_eq!(
        later,
        json!({"error": {"code": "answer_not_kept", "retryable": false,
            "message": "This was done before and its answer is not kept. Look before you do it again."}})
    );
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_call_broken_off_by_the_end_of_the_program_is_not_done_again() {
    let (held, store, conn) = (Held::default(), store(), connection());
    let calls = Arc::new(Calls::new(store.clone(), held.tool()));
    let ended = async {
        held.began.notified().await;
        conn.close();
    };
    let asked = calls.call(&conn, call("c1", "hire", json!({})));
    let (broken, ()) = soon(async { tokio::join!(asked, ended) }).await;
    // The core keeps no outcome for `unknown` and would hold the call as pending for ever.
    assert_eq!(broken["error"]["code"], "broken_off");
    let restarted = Arc::new(Calls::new(store, held.tool()));
    let later = soon(restarted.call(&connection(), call("c1", "hire", json!({})))).await;
    assert_eq!(
        later,
        json!({"error": {"code": "broken_off", "retryable": false,
            "message": "It is not known whether this was done. Look before you do it again."}})
    );
    assert_eq!(held.ran(), 1);
}

#[tokio::test]
async fn a_stop_of_the_ship_breaks_a_call_off_and_it_is_not_done_again_after_the_restart() {
    let (held, mut stand) = (Held::default(), Stand::new());
    let asked =
        json!({"v":1,"id":"core-1","op":"function.call","body":call("c1", "hire", json!({}))});
    std::fs::write(stand.folder.join("frames"), format!("{asked}\n")).unwrap();
    stand.run_with(held.tool());
    stand.came_up().await;
    stand.ask("emit", json!({"file": "frames"})).await.unwrap();
    soon(held.began.notified()).await;
    stand.stop().await;
    let restarted = Arc::new(Calls::new(stand.store(), held.tool()));
    let later = soon(restarted.call(&connection(), call("c1", "hire", json!({})))).await;
    assert_eq!(later["error"]["code"], "broken_off");
    assert_eq!(held.ran(), 1);
}

#[tokio::test]
async fn the_same_call_id_for_another_call_is_a_conflict() {
    let (held, conn) = (Held::default(), connection());
    let calls = Arc::new(Calls::new(store(), held.tool()));
    let first = calls.call(&conn, call("c1", "hire", json!({"name": "Ivy"})));
    let others = async {
        held.began.notified().await;
        let under_way = calls
            .call(&conn, call("c1", "fire", json!({"name": "Ivy"})))
            .await;
        held.release.notify_one();
        under_way
    };
    let (_, under_way): (Value, Value) = soon(async { tokio::join!(first, others) }).await;
    let finished = calls.call(&conn, call("c1", "hire", json!({"name": "Ada"})));
    for answer in [under_way, soon(finished).await] {
        assert_eq!(answer["error"]["code"], "conflict");
    }
    assert_eq!(held.ran(), 1);
}

#[tokio::test]
async fn a_record_is_kept_for_a_day_and_two_hundred_of_an_agent() {
    let (store, conn) = (store(), connection());
    let old = json!([{"agent": "mira", "call": "old", "what": "x", "at": 1}]);
    store.write_json("state/core-calls.json", &old).unwrap();
    let tool: Tool = Arc::new(|_, _, _| Box::pin(async { Ok("done".into()) }));
    let calls = Arc::new(Calls::new(store.clone(), tool));
    for n in 0..201 {
        soon(calls.call(&conn, call(&format!("c{n}"), "look", json!({})))).await;
    }
    let kept: Vec<Value> = store.read_json("state/core-calls.json").unwrap().unwrap();
    let ids: Vec<&str> = kept.iter().filter_map(|r| r["call"].as_str()).collect();
    assert_eq!(ids.len(), 200);
    assert_eq!((ids[0], ids[199]), ("c1", "c200"));
}

#[tokio::test]
async fn a_call_under_way_stays_known_however_many_come_after_it() {
    let (held, conn) = (Held::default(), connection());
    let tool = held.tool();
    let quick: Tool = Arc::new(move |agent, name, args| match name.as_str() {
        "slow" => tool(agent, name, args),
        _ => Box::pin(async { Ok(String::new()) }),
    });
    let calls = Arc::new(Calls::new(store(), quick));
    let slow = calls.call(&conn, call("slow", "slow", json!({})));
    let rest = async {
        held.began.notified().await;
        for n in 0..201 {
            calls
                .call(&conn, call(&format!("c{n}"), "quick", json!({})))
                .await;
        }
        let again = calls.call(&conn, call("slow", "slow", json!({})));
        let release = async {
            tokio::task::yield_now().await;
            held.release.notify_one();
        };
        tokio::join!(again, release).0
    };
    let (first, again) = soon(async { tokio::join!(slow, rest) }).await;
    assert_eq!(first, again);
    assert_eq!(held.ran(), 1);
}

#[tokio::test]
async fn the_agent_is_the_one_the_core_names_and_never_a_word_of_the_arguments() {
    let calls = Arc::new(Calls::of_the_ship(store()));
    let asked = call("c1", "hire", json!({"agent": "captain"}));
    let answer = soon(calls.call(&connection(), asked)).await;
    assert_eq!(answer["error"]["code"], "refused");
    assert_eq!(
        answer["error"]["message"],
        "Not accepted: agent and from are not said by the caller."
    );
}

#[tokio::test]
async fn the_program_is_answered_by_the_id_of_its_request() {
    let mut stand = Stand::new();
    let request = |id: &str, op: &str| {
        json!({"v":1,"id":id,"op":op,"body":call("c1", "hire", json!({}))}).to_string()
    };
    let frames = format!(
        "{}\n{}\n",
        request("core-1", "function.call"),
        request("core-2", "channel.inbound")
    );
    std::fs::write(stand.folder.join("frames"), frames).unwrap();
    let mut answered = stand.events("answered");
    stand.run_with(Arc::new(|agent, name, _| {
        Box::pin(async move { Ok(format!("{agent} did {name}")) })
    }));
    stand.came_up().await;
    stand.ask("emit", json!({"file": "frames"})).await.unwrap();
    let mut answers =
        [soon(answered.recv()).await, soon(answered.recv()).await].map(Option::unwrap);
    answers.sort_by_key(|answer| answer["id"].to_string());
    assert_eq!(
        answers,
        [
            json!({"v":1,"id":"core-1","result":{"done":"mira did hire"}}),
            // No slice takes what came to no connection of its own: the core gives it again.
            json!({"v":1,"id":"core-2","error":{"code":"unavailable","retryable":true}}),
        ]
    );
}

#[tokio::test]
async fn what_came_from_outside_goes_to_who_takes_that_kind_of_connection() {
    on_inbound("stand", |event| {
        Box::pin(async move { event["whole"].as_bool() })
    });
    let came = |whole: Value| inbound::take(json!({ "connection_id": "stand-7", "whole": whole }));
    assert_eq!(came(true.into()).await["result"]["status"], "accepted");
    assert_eq!(came(false.into()).await["result"]["status"], "rejected");
    assert_eq!(came(Value::Null).await["error"]["retryable"], true);
}
