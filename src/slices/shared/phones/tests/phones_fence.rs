//! An action of an agent is fenced by the generation of the phone (V1 queue.ts phoneAction): the session and its
//! generation are checked before the work reaches adb and again after it, so that an answer that comes after a
//! Stop, an expired lease or a new generation is never given to an agent that no longer holds the phone.
//! The owners of the work and adb are stand-ins the test sets. Nothing identifies a real phone.
use super::phones_line::*;
use super::phones_rig::*;
use super::queue::{Agent, Reason, Status};
use super::*;
use std::future::Future;
use tokio::sync::oneshot;

#[tokio::test]
async fn an_action_runs_under_the_generation_of_its_session_and_of_its_phone() {
    let l = line();
    let a1 = l.works("a1");
    let first = l.take(&a1);
    let held = l
        .queue
        .act(&a1, &first.id, |held| async move { Ok(held) })
        .await
        .unwrap();
    let phone = l.queue.registry.get(&l.phone).unwrap();
    assert_eq!(
        (held.session.as_str(), held.phone.id.as_str()),
        (first.id.as_str(), l.phone.as_str())
    );
    assert!(
        held.generation > 0,
        "the phone was given out under a new generation"
    );
    assert_eq!(held.generation, phone.generation);
}

#[tokio::test]
async fn an_action_of_an_old_generation_is_refused_before_it_reaches_the_phone() {
    let l = line();
    let a1 = l.works("a1");
    let first = l.take(&a1);
    l.queue.registry.bump(&l.phone).unwrap();
    assert_eq!(
        reach(&l, &a1, &first.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(l.rig.stand.reached(), 0, "not one call went to adb");
}

/// An action that has reached the phone and then waits, without any sleep, for `meanwhile` to have happened: the
/// test says what comes in the middle, and the action answers only after it.
async fn held_up(
    l: &Line,
    me: &Agent,
    id: &str,
    meanwhile: impl Future<Output = ()>,
) -> Result<String> {
    let (reached_tx, reached_rx) = oneshot::channel::<()>();
    let (go_tx, go_rx) = oneshot::channel::<()>();
    let adb = l.rig.stand.adb();
    let acting = l.queue.act(me, id, move |_| async move {
        let said = adb.shell(7, "input tap 1 1", &[]).await;
        let _ = reached_tx.send(());
        let _ = go_rx.await;
        said
    });
    let disturbing = async {
        let _ = reached_rx.await;
        meanwhile.await;
        let _ = go_tx.send(());
    };
    tokio::join!(acting, disturbing).0
}
/// The owner of the phone stops it, as the Stop of the panel does.
fn stops(l: &Line) {
    let owner = principal("captain", true);
    l.queue
        .registry
        .set_lending(&owner, &l.phone, false)
        .unwrap();
    l.queue.stop(&l.phone);
}

#[tokio::test]
async fn a_stop_while_the_action_runs_discards_its_answer() {
    let l = line();
    let a1 = l.works("a1");
    let first = l.take(&a1);
    let answer = held_up(&l, &a1, &first.id, async { stops(&l) }).await;
    assert_eq!(
        answer.unwrap_err(),
        Error::Stopped,
        "adb answered, and the answer is not given"
    );
    assert_eq!(l.rig.stand.reached(), 1);
    assert_eq!(l.seen(&a1, &first).status, Status::Ended);
}

#[tokio::test]
async fn a_release_while_the_action_runs_discards_its_answer() {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    let release = async {
        l.queue.release(&a1, &first.id).unwrap();
    };
    let answer = held_up(&l, &a1, &first.id, release).await;
    assert_eq!(answer.unwrap_err(), Error::SessionGone);
    assert_eq!(
        l.seen(&a2, &second).status,
        Status::Active,
        "and it is not given to the next"
    );
}

#[tokio::test]
async fn a_lease_that_runs_out_while_the_action_runs_discards_its_answer_and_is_not_given_to_the_next()
 {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let (first, second) = (l.take(&a1), l.take(&a2));
    let before = l.queue.registry.get(&l.phone).unwrap().generation;
    let answer = held_up(&l, &a1, &first.id, async { l.rig.wait(31_000) }).await;
    assert_eq!(answer.unwrap_err(), Error::SessionGone);
    let (gone, next) = (l.seen(&a1, &first), l.seen(&a2, &second));
    assert_eq!(
        (gone.status, gone.reason),
        (Status::Ended, Some(Reason::Lost))
    );
    assert_eq!(
        next.status,
        Status::Active,
        "the next in line has the phone"
    );
    assert!(
        l.queue.registry.get(&l.phone).unwrap().generation > before,
        "under a newer generation"
    );
}

#[tokio::test]
async fn a_new_generation_while_the_action_runs_discards_its_answer() {
    let l = line();
    let a1 = l.works("a1");
    let first = l.take(&a1);
    let bump = async {
        l.queue.registry.bump(&l.phone).unwrap();
    };
    let answer = held_up(&l, &a1, &first.id, bump).await;
    assert_eq!(answer.unwrap_err(), Error::SessionGone);
    assert_eq!(l.rig.stand.reached(), 1);
    assert_eq!(
        reach(&l, &a1, &first.id, "tap").await.unwrap_err(),
        Error::SessionGone
    );
    assert_eq!(
        l.rig.stand.reached(),
        1,
        "and the next action does not reach it"
    );
}

#[tokio::test]
async fn a_session_that_was_stopped_and_resumed_or_passed_on_does_not_act_again() {
    let l = line();
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let first = l.take(&a1);
    stops(&l);
    let owner = principal("captain", true);
    l.queue
        .registry
        .set_lending(&owner, &l.phone, true)
        .unwrap();
    assert_eq!(
        reach(&l, &a1, &first.id, "tap").await.unwrap_err(),
        Error::Stopped
    );
    let (second, third) = (l.take(&a2), l.take(&a1));
    assert_eq!(
        (second.status, third.status),
        (Status::Active, Status::Queued)
    );
    l.queue.release(&a2, &second.id).unwrap();
    assert_eq!(
        reach(&l, &a1, &first.id, "tap").await.unwrap_err(),
        Error::Stopped
    );
    assert_eq!(
        l.rig.stand.reached(),
        0,
        "the old session never reached adb"
    );
    assert_eq!(l.seen(&a1, &third).status, Status::Active);
    reach(&l, &a1, &third.id, "tap").await.unwrap();
    assert_eq!(l.rig.stand.reached(), 1);
}

#[tokio::test]
async fn an_action_that_nothing_disturbs_keeps_its_answer_and_its_session() {
    let l = line();
    let a1 = l.works("a1");
    let first = l.take(&a1);
    assert!(reach(&l, &a1, &first.id, "tap").await.is_ok());
    assert!(reach(&l, &a1, &first.id, "capture").await.is_ok());
    assert_eq!(
        (l.seen(&a1, &first).status, l.rig.stand.reached()),
        (Status::Active, 2)
    );
}
