use super::*;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn f09_context_from_extracts_board_and_pause_defers_xp_until_resume() {
    let dir = std::env::temp_dir().join(format!(
        "keel-routines-f09-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    super::super::ensure_catalog();
    let store = app_platform::storage::Store::new(dir.clone(), 8 * 1024 * 1024)
        .for_slice(SLICE_ID)
        .unwrap();
    let cat = Arc::new(Catalog::load());
    let decor: Decor = Arc::new(|_who, _op, _input| Ok(json!({ "items": [] })));
    let mut service = Service::open(store, Arc::clone(&cat), 77, decor);
    let ctx = accepted_work(cat);
    assert!(ctx.lost.contains("old"));
    assert!(ctx.members.iter().all(|m| m.id != "old"));
    let t0 = Instant::now();
    service.tick(1.0, true, ctx.clone(), t0);
    assert!(
        service.state.people.is_empty(),
        "pause must not advance people or award XP"
    );
    assert!(service.state.ledger.awarded_tasks.is_empty());

    service.tick(1.0, false, ctx.clone(), t0 + Duration::from_secs(2));
    assert_eq!(service.state.people[0].progress.xp, 60 + 90);
    service.tick(1.0, false, ctx, t0 + Duration::from_secs(4));
    assert_eq!(
        service.state.people[0].progress.xp,
        60 + 90,
        "repeated ticks must never double-award"
    );
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn accepted_work(cat: Arc<Catalog>) -> Context {
    let board = json!({
        "scope": "ship-goal",
        "subgoals": [{ "id": "g1", "title": "Checks", "reason": "r" }],
        "items": [{
            "id": "t1",
            "goalId": "g1",
            "title": "Verify sensors",
            "detail": "Short",
            "ownerIds": ["a1"],
            "status": "done",
            "difficulty": 6,
            "output": { "text": "ok", "agentId": "a1", "at": 1000 },
            "acceptance": {
                "id": "acc:9:ship-goal:t1",
                "acceptedBy": "owner-1",
                "acceptedAt": 2000,
                "resultHash": "hash-t1",
                "outputAgentId": "a1",
                "outputAt": 1000,
                "difficulty": 6,
                "goalId": "g1",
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
    context_from(
        &|key| match key {
            "shared/assignments" => Some(board.clone()),
            "shared/crew" => Some(crew.clone()),
            _ => None,
        },
        BTreeSet::from([1]),
        cat,
    )
}
