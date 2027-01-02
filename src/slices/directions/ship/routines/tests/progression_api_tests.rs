use super::model::Context;
use super::ship;
use super::service::Shared;
use super::tests::{Dir, fake_calls, service};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn f09_context_from_extracts_board_and_pause_defers_xp_until_resume() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut s = shared.lock().unwrap();
    let ctx = accepted_work(s.ctx.clone());
    assert!(ctx.lost.contains("old"));
    assert!(ctx.members.iter().all(|m| m.id != "old"));
    let t0 = Instant::now();
    s.poll(Some(ctx.clone()), t0, 0, true);
    assert!(s.state.people.is_empty(), "pause must not award XP");
    assert!(s.state.ledger.awarded_tasks.is_empty());
    for second in [2, 4] {
        let at = t0 + Duration::from_secs(second);
        s.poll(Some(ctx.clone()), at, 1, false);
        assert_eq!(s.state.people[0].progress.xp, 60 + 90, "never twice");
    }
}

#[test]
fn the_mounted_ship_credits_accepted_work_once_and_keeps_it_across_starts() {
    let dir = Dir::new();
    let open = || service(&dir, fake_calls(json!({})).1);
    let xp = |shared: &Shared| shared.lock().unwrap().state.people[0].progress.xp;
    let shared = open();
    let ctx = accepted_work(shared.lock().unwrap().ctx.clone());
    let mut before = ctx.clone();
    before.board = None;
    shared.lock().unwrap().take_in(&before);
    // Nothing but the experience changes now, and it is saved.
    assert!(shared.lock().unwrap().take_in(&ctx).is_none());
    assert_eq!(xp(&shared), 60 + 90);
    drop(shared);
    let shared = open();
    assert_eq!(xp(&shared), 60 + 90);
    shared.lock().unwrap().take_in(&ctx);
    assert_eq!(xp(&shared), 60 + 90, "never twice");
}

#[test]
fn whoever_is_removed_from_the_mounted_ship_leaves_at_once_and_keeps_their_career() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let ctx = accepted_work(shared.lock().unwrap().ctx.clone());
    let mut without = ctx.clone();
    without.members.clear();
    let mut s = shared.lock().unwrap();
    s.take_in(&ctx);
    s.take_in(&without);
    assert!(s.state.people.is_empty(), "the clock of this ship stands still");
    s.take_in(&ctx);
    assert_eq!(s.state.people[0].progress.xp, 60 + 90);
}

fn accepted_work(base: Context) -> Context {
    let board = json!({
        "scope": "ship-goal",
        "subgoals": [{ "id": "g1", "title": "Checks", "reason": "r" }],
        "items": [{
            "id": "t1", "goalId": "g1", "title": "Verify sensors", "detail": "Short",
            "ownerIds": ["a1"], "status": "done", "difficulty": 6,
            "output": { "text": "ok", "agentId": "a1", "at": 1000 },
            "acceptance": {
                "id": "acc:9:ship-goal:t1", "acceptedBy": "owner-1", "acceptedAt": 2000,
                "outputAgentId": "a1", "outputAt": 1000,
                "difficulty": 6, "goalId": "g1",
                "contributions": [{ "memberId": "a1", "share": 100 }]
            }
        }]
    });
    let crew = json!({
        "members": [
            { "id": "a1", "name": "Mira", "kind": "agent" },
            { "id": "old", "name": "Gone", "kind": "agent", "excluded": { "at": 1, "by": "owner" } }
        ]
    });
    ship::context_from(
        &|key| match key {
            "shared/assignments" => Some(board.clone()),
            "shared/crew" => Some(crew.clone()),
            _ => None,
        },
        BTreeSet::from([1]),
        Arc::clone(&base.catalog),
    )
}
