use super::*;
use serde_json::json;

fn catalog() -> Arc<Catalog> {
    Arc::new(Catalog::load())
}
fn members(n: usize) -> Vec<Member> {
    (0..n)
        .map(|i| Member {
            id: format!("m{i}"),
            name: format!("Member {i}"),
            kind: if i % 2 == 0 { "human" } else { "agent" }.into(),
        })
        .collect()
}
fn context(cat: &Arc<Catalog>, n: usize, rooms: &[u8]) -> Context {
    let mut cx = Context::new(cat.clone());
    cx.members = members(n);
    cx.modules = rooms.iter().copied().collect();
    cx
}
fn room_of(cat: &Catalog, surface: &str) -> u8 {
    cat.surfaces.iter().find(|s| s.id == surface).unwrap().room
}
fn sink_at(st: &State, cat: &Catalog, p: &str) -> bool {
    let p = st.people.iter().find(|x| x.id == p).unwrap();
    p.at_surface.as_deref().is_some_and(|s| {
        cat.surfaces
            .iter()
            .any(|x| x.id == s && x.kind == "sink" && x.room == p.room)
    })
}

#[derive(Default)]
struct Seen {
    washes: usize,
    chats: usize,
    tidies: usize,
    gives: usize,
    keys: BTreeMap<String, usize>,
}

/// Advance second by second, checking every invariant and every item move against the people.
fn run_audited(st: &mut State, cx: &Context, until: f64) -> Seen {
    let cat = &cx.catalog;
    let mut seen = Seen::default();
    let mut counted: BTreeSet<(u64, String, String)> = BTreeSet::new();
    let mut t = st.t;
    while t < until {
        let before_items = st.items.clone();
        let before_ids: BTreeSet<String> = st.items.iter().map(|i| i.id.clone()).collect();
        t += 0.5;
        advance(st, cx, t);
        check(st, cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
        let ids: BTreeSet<String> = st.items.iter().map(|i| i.id.clone()).collect();
        assert!(
            ids.is_superset(&before_ids),
            "item ids disappeared at t={t}"
        );
        for it in &st.items {
            let Some(old) = before_items.iter().find(|o| o.id == it.id) else {
                continue;
            };
            if old.at != it.at {
                match (&old.at, &it.at) {
                    (Place::Surface { surface, .. }, Place::Person { person }) => {
                        let p = st.people.iter().find(|p| p.id == *person).unwrap();
                        assert_eq!(
                            p.room,
                            room_of(cat, surface),
                            "{} picked {} from another room at t={t}",
                            p.id,
                            it.id
                        );
                        assert_eq!(p.holding.as_deref(), Some(it.id.as_str()));
                    }
                    (Place::Person { person }, Place::Surface { surface, .. }) => {
                        let p = st.people.iter().find(|p| p.id == *person).unwrap();
                        assert_eq!(
                            p.room,
                            room_of(cat, surface),
                            "{} put {} in another room at t={t}",
                            p.id,
                            it.id
                        );
                    }
                    (Place::Person { person: from }, Place::Person { person: to }) => {
                        // Only a recorded hand-over between two people standing in the same room.
                        let given = st.events.iter().any(|e| {
                            e.at > t - 0.5
                                && e.at <= t
                                && e.who == *from
                                && e.item.as_deref() == Some(it.id.as_str())
                                && e.key.starts_with("help.")
                                && e.params.as_ref().is_some_and(|p| p["with"] == to.as_str())
                        });
                        assert!(
                            given,
                            "{} passed from {from} to {to} without a help event at t={t}",
                            it.id
                        );
                        let (a, b) = (
                            st.people.iter().find(|p| p.id == *from).unwrap(),
                            st.people.iter().find(|p| p.id == *to).unwrap(),
                        );
                        assert_eq!(a.room, b.room, "hand-over across rooms at t={t}");
                        seen.gives += 1;
                    }
                    (a, b) => panic!("{} teleported {a:?} -> {b:?} at t={t}", it.id),
                }
            }
            if old.state == "dirty" && it.state == "clean" {
                let Place::Person { person } = &it.at else {
                    panic!("{} washed away from a person", it.id)
                };
                assert!(
                    sink_at(st, cat, person),
                    "{} cleaned away from a sink",
                    it.id
                );
                seen.washes += 1;
            }
        }
        for e in st.events.iter().filter(|e| e.at > t - 0.5 && e.at <= t) {
            match e.key.as_str() {
                "chat.line" => seen.chats += 1,
                "tidy.done" => seen.tidies += 1,
                _ => {}
            }
        }
        // Events raised at the start of a tick carry the previous tick's time, so look one tick back.
        for e in st.events.iter().filter(|e| e.at >= t - 0.5) {
            if counted.insert((e.at.to_bits(), e.who.clone(), e.key.clone())) {
                *seen.keys.entry(e.key.clone()).or_insert(0) += 1;
            }
        }
        for m in std::mem::take(&mut st.moves) {
            let p = st.people.iter().find(|p| p.id == m.person).unwrap();
            let _ = p;
            assert_eq!(
                m.room,
                room_of(cat, &m.surface),
                "move log: {} {} in the wrong room",
                m.person,
                m.item
            );
        }
    }
    for p in &st.people {
        let _ = p;
    }
    seen
}

#[test]
fn three_ship_days_keep_every_invariant() {
    let cat = catalog();
    let cx = context(&cat, 5, &[1, 10, 12]);
    let mut st = State::new(7);
    advance(&mut st, &cx, 0.0);
    let ids: BTreeSet<String> = st.items.iter().map(|i| i.id.clone()).collect();
    let mut kinds: BTreeSet<String> = BTreeSet::new();
    let mut activities: BTreeSet<String> = BTreeSet::new();
    let mut t = 0.0;
    let mut seen = Seen::default();
    while t < 3.0 * DAY {
        let part = run_audited(&mut st, &cx, t + 600.0);
        seen.washes += part.washes;
        seen.chats += part.chats;
        seen.tidies += part.tidies;
        t += 600.0;
        for p in &st.people {
            activities.insert(p.activity.clone());
        }
        kinds.extend(st.items.iter().map(|i| i.state.clone()));
    }
    // The set of items never changes once the rooms are installed.
    assert_eq!(
        st.items
            .iter()
            .map(|i| i.id.clone())
            .collect::<BTreeSet<_>>(),
        ids
    );
    assert!(seen.washes > 5, "washes {}", seen.washes);
    assert!(seen.chats > 0, "no chat lines in three days");
    for a in ["sleep", "eat", "drink"] {
        assert!(activities.contains(a), "never saw {a}: {activities:?}");
    }
    assert!(st.goods.reserve < 60, "the daily restock never ran");
    assert!(st.people.iter().any(|p| p.needs.nourishment > 0.0));
}

#[test]
fn personal_mugs_go_to_the_first_people_and_no_mug_is_created() {
    let cat = catalog();
    let cx = context(&cat, 6, &[1]);
    let mut st = State::new(3);
    advance(&mut st, &cx, 1.0);
    let mugs: Vec<&Item> = st.items.iter().filter(|i| i.kind == "mug").collect();
    assert_eq!(mugs.len(), 4);
    let owners: Vec<_> = mugs.iter().map(|m| m.owner.clone()).collect();
    assert_eq!(
        owners,
        vec![
            Some("m0".into()),
            Some("m1".into()),
            Some("m2".into()),
            Some("m3".into())
        ]
    );
    // Later arrivals do not add mugs or steal them.
    let mut more = cx.clone();
    more.members.push(Member {
        id: "late".into(),
        name: "Late".into(),
        kind: "human".into(),
    });
    advance(&mut st, &more, 2.0);
    assert_eq!(st.items.iter().filter(|i| i.kind == "mug").count(), 4);
    assert_eq!(
        st.items
            .iter()
            .filter(|i| i.kind == "mug" && i.owner.is_some())
            .count(),
        4
    );
}

#[test]
fn character_is_assigned_once_stays_stable_and_survives_serialization() {
    let a = traits_for(11, "ada");
    assert_eq!(a, traits_for(11, "ada"));
    assert_ne!(a.habits[0], a.habits[1]);
    assert!(HABITS.contains(&a.habits[0].as_str()));
    let varied: BTreeSet<String> = (0..40)
        .map(|i| format!("{:?}", traits_for(11, &format!("p{i}"))))
        .collect();
    assert!(varied.len() > 20, "characters do not differ");
    assert_ne!(
        traits_for(12, "ada"),
        a,
        "the installation seed must matter"
    );
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1]);
    let mut st = State::new(11);
    advance(&mut st, &cx, 100.0);
    let before = st.people[0].traits.clone();
    assert_eq!(before, traits_for(11, "m0"));
    cx.members[0].name = "Renamed".into();
    advance(&mut st, &cx, 5000.0);
    assert_eq!(st.people[0].name, "Renamed");
    assert_eq!(st.people[0].traits, before);
    let back = from_persisted(
        serde_json::from_str(&serde_json::to_string(&to_persisted(&st)).unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(back.people[0].traits, before);
    check(&back, &cat).unwrap();
}

#[test]
fn chronotype_shifts_wake_and_bed() {
    let mut t = traits_for(1, "x");
    t.chronotype = "early".into();
    assert!(in_bed_window(&t, 15.0 * HOUR - 7.0 * HOUR + 7.0 * HOUR)); // 22:00
    assert!(!in_bed_window(&t, 0.0)); // 07:00
    t.chronotype = "late".into();
    assert!(in_bed_window(&t, 0.0), "a late riser still sleeps at 07:00");
    assert!(!in_bed_window(&t, 2.0 * HOUR)); // 09:00
    assert!(in_bed_window(&t, 17.0 * HOUR)); // 00:00
}

#[test]
fn restart_continues_exactly_like_an_uninterrupted_run() {
    let cat = catalog();
    let cx = context(&cat, 5, &[1, 10, 12]);
    let mut whole = State::new(99);
    advance(&mut whole, &cx, 30_000.0);
    let mut first = State::new(99);
    advance(&mut first, &cx, 12_345.0);
    let mut second = from_persisted(
        serde_json::from_str(&serde_json::to_string(&to_persisted(&first)).unwrap()).unwrap(),
    )
    .unwrap();
    advance(&mut second, &cx, 30_000.0);
    let (a, b) = (
        serde_json::to_value(&whole).unwrap(),
        serde_json::to_value(&second).unwrap(),
    );
    for (k, v) in a.as_object().unwrap() {
        if k == "people" {
            for (x, y) in v.as_array().unwrap().iter().zip(b[k].as_array().unwrap()) {
                for (f, fv) in x.as_object().unwrap() {
                    assert_eq!(fv, &y[f], "person field {f}");
                }
            }
        } else {
            assert_eq!(v, &b[k], "state field {k}");
        }
    }
    assert!(whole.revision > 100);
}

#[test]
fn work_interrupts_daily_life_and_the_item_is_put_down_in_the_current_room() {
    let cat = catalog();
    let mut cx = context(&cat, 2, &[1, 10, 12]);
    let mut st = State::new(5);
    let mut t = 0.0;
    // Wait until somebody carries something.
    let who = loop {
        t += 1.0;
        advance(&mut st, &cx, t);
        if let Some(p) = st.people.iter().find(|p| p.holding.is_some()) {
            break p.id.clone();
        }
        assert!(t < 2.0 * DAY, "nobody ever carried anything");
    };
    let item = st
        .people
        .iter()
        .find(|p| p.id == who)
        .unwrap()
        .holding
        .clone()
        .unwrap();
    cx.working.insert(who.clone());
    t += 0.5;
    advance(&mut st, &cx, t);
    let room_at_interrupt = st.people.iter().find(|p| p.id == who).unwrap().room;
    for _ in 0..60 {
        t += 1.0;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap();
    }
    let p = st.people.iter().find(|p| p.id == who).unwrap();
    assert_eq!(p.activity, "work");
    let it = st.items.iter().find(|i| i.id == item).unwrap();
    match &it.at {
        Place::Surface { surface, .. } => assert_eq!(
            room_of(&cat, surface),
            room_at_interrupt,
            "put down in another room"
        ),
        Place::Person { person } => assert_eq!(
            person, &who,
            "kept in hand is allowed only when no slot is free"
        ),
    }
    assert!(
        st.events
            .iter()
            .any(|e| e.key == "work.interrupt" && e.who == who)
    );
    // After the task, daily life resumes.
    cx.working.clear();
    for _ in 0..120 {
        t += 1.0;
        advance(&mut st, &cx, t);
    }
    let p = st.people.iter().find(|p| p.id == who).unwrap();
    assert_ne!(p.activity, "work");
    check(&st, &cat).unwrap();
}

#[test]
fn captain_hold_pauses_daily_life_at_a_step_boundary_and_keeps_the_item() {
    let cat = catalog();
    let cx = context(&cat, 2, &[1]);
    let mut st = State::new(8);
    let mut t = 0.0;
    loop {
        t += 1.0;
        advance(&mut st, &cx, t);
        if st.people[0].holding.is_some() {
            break;
        }
        assert!(t < DAY);
    }
    let held = st.people[0].holding.clone();
    assert!(set_hold(&mut st, "m0", true));
    assert!(!set_hold(&mut st, "ghost", true));
    for _ in 0..40 {
        t += 1.0;
        advance(&mut st, &cx, t);
    }
    let p = &st.people[0];
    assert_eq!(p.activity, "hold");
    assert!(p.step.is_none());
    assert_eq!(p.holding, held, "the item stays in hand");
    set_hold(&mut st, "m0", false);
    for _ in 0..200 {
        t += 1.0;
        advance(&mut st, &cx, t);
    }
    assert_ne!(st.people[0].activity, "hold");
    check(&st, &cat).unwrap();
}

fn eager_catalog() -> Arc<Catalog> {
    let mut cat = Catalog::load();
    cat.initiative.threshold = 3.0;
    cat.initiative.min_gain = 0.2;
    Arc::new(cat)
}
fn run_until_effect(st: &mut State, cx: &Context, limit: f64) -> Option<Effect> {
    let mut t = st.t;
    while t < limit {
        t += 1.0;
        let mut fx = advance(st, cx, t);
        if let Some(e) = fx.pop() {
            return Some(e);
        }
    }
    None
}
fn impatient(st: &mut State) {
    for p in &mut st.people {
        p.traits.patience = 1;
    }
}

#[test]
fn impatient_crew_moves_furniture_but_never_a_captain_group() {
    let cat = eager_catalog();
    let mut cx = context(&cat, 4, &[1]);
    let mut st = State::new(21);
    advance(&mut st, &cx, 1.0);
    impatient(&mut st);
    let Some(Effect::Furniture {
        by, code, to, from, ..
    }) = run_until_effect(&mut st, &cx, 6.0 * DAY)
    else {
        panic!("the crew never decided to rearrange");
    };
    assert_eq!(code, 2);
    assert_eq!(to.by.as_deref(), Some(by.as_str()));
    assert!(from.is_none(), "home pose has no record");
    assert!(st.pending.iter().any(|p| p.code == 2));

    // The same crew with a captain-placed table: nothing is ever proposed for it.
    let mut st = State::new(21);
    cx.layout = vec![Placement {
        code: 2,
        room: 1,
        x: 4.747,
        y: -2.505,
        turn: 0,
        hidden: None,
        by: None,
    }];
    advance(&mut st, &cx, 1.0);
    impatient(&mut st);
    assert!(
        run_until_effect(&mut st, &cx, 6.0 * DAY).is_none(),
        "captain group was touched"
    );
    check(&st, &cat).unwrap();
}

#[test]
fn with_module_12_the_crew_never_moves_the_pilot_table_or_the_cabin_table_that_are_not_there() {
    let cat = eager_catalog();
    // Without 12 the pilot table (code 2) is there and gets moved, as in the test above.
    let cx = context(&cat, 4, &[1]);
    let mut st = State::new(21);
    advance(&mut st, &cx, 1.0);
    impatient(&mut st);
    assert!(matches!(
        run_until_effect(&mut st, &cx, 6.0 * DAY),
        Some(Effect::Furniture { code: 2, .. })
    ));
    for rooms in [vec![1u8, 12], vec![1, 10, 12], vec![1, 10, 11, 12]] {
        for seed in [21u64, 22, 23] {
            let cx = context(&cat, 4, &rooms);
            let mut st = State::new(seed);
            advance(&mut st, &cx, 1.0);
            impatient(&mut st);
            let mut t = st.t;
            let limit = t + 6.0 * DAY;
            while t < limit {
                t += 30.0;
                for e in advance(&mut st, &cx, t) {
                    let Effect::Furniture { code, .. } = e;
                    assert!(
                        code != 2 && code != 3,
                        "{rooms:?} seed {seed}: the crew moved code {code}, which is not in the ship"
                    );
                }
                assert!(
                    st.pending.iter().all(|p| p.code != 2 && p.code != 3),
                    "{rooms:?}: proposal for an absent group"
                );
            }
        }
    }
}

#[test]
fn initiative_switch_and_reverted_groups_stop_the_crew() {
    let cat = eager_catalog();
    let cx = context(&cat, 4, &[1]);
    let mut st = State::new(21);
    advance(&mut st, &cx, 1.0);
    impatient(&mut st);
    set_initiative(&mut st, false);
    assert!(run_until_effect(&mut st, &cx, 4.0 * DAY).is_none());
    set_initiative(&mut st, true);
    st.reverted.insert(2);
    assert!(run_until_effect(&mut st, &cx, 8.0 * DAY).is_none());
}

#[test]
fn decor_refusal_is_recorded_without_breaking_the_state() {
    let cat = eager_catalog();
    let cx = context(&cat, 4, &[1]);
    let mut st = State::new(21);
    advance(&mut st, &cx, 1.0);
    impatient(&mut st);
    let Some(Effect::Furniture {
        initiative_id,
        code,
        ..
    }) = run_until_effect(&mut st, &cx, 6.0 * DAY)
    else {
        panic!("no effect")
    };
    apply_furniture_result(&mut st, &initiative_id, Err("Неизвестный документ".into()));
    assert!(st.pending.is_empty());
    assert!(st.initiatives.is_empty());
    assert!(st.events.iter().any(|e| e.key == "rearrange.blocked"));
    assert!(
        st.cooldown[&code] > st.t,
        "the group must rest for a ship day"
    );
    check(&st, &cat).unwrap();
    // No second attempt during the pause, and the world keeps running.
    let now = st.t;
    assert!(run_until_effect(&mut st, &cx, now + DAY / 2.0).is_none());
    check(&st, &cat).unwrap();
    // A success is recorded as an initiative that can be reverted.
    let mut st2 = State::new(21);
    advance(&mut st2, &cx, 1.0);
    impatient(&mut st2);
    let Some(Effect::Furniture { initiative_id, .. }) = run_until_effect(&mut st2, &cx, 6.0 * DAY)
    else {
        panic!("no effect")
    };
    apply_furniture_result(&mut st2, &initiative_id, Ok(()));
    assert_eq!(st2.initiatives[0].state, "done");
    let (code, _, _) = revert_target(&st2, &initiative_id).unwrap();
    mark_reverted(&mut st2, &initiative_id);
    assert_eq!(st2.initiatives[0].state, "reverted");
    assert!(st2.reverted.contains(&code));
    assert_eq!(revert_target(&st2, &initiative_id).unwrap_err().0, 409);
    assert_eq!(revert_target(&st2, "nope").unwrap_err().0, 404);
}

#[test]
fn a_new_room_installs_its_kit_exactly_once() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1]);
    let mut st = State::new(2);
    advance(&mut st, &cx, 10.0);
    let base: Vec<String> = st.items.iter().map(|i| i.id.clone()).collect();
    assert!(
        !base.iter().any(|i| i.contains("-10-")),
        "room 10 is not built yet"
    );
    cx.modules.insert(10);
    advance(&mut st, &cx, 20.0);
    let with_ten: Vec<String> = st.items.iter().map(|i| i.id.clone()).collect();
    let kit10 = cat
        .kits
        .iter()
        .find(|k| k.room == 10)
        .unwrap()
        .items
        .iter()
        .map(|i| i.count)
        .sum::<usize>();
    assert_eq!(with_ten.len(), base.len() + kit10);
    assert!(base.iter().all(|i| with_ten.contains(i)));
    // Losing and regaining the room never duplicates it.
    cx.modules.remove(&10);
    advance(&mut st, &cx, 40.0);
    cx.modules.insert(10);
    advance(&mut st, &cx, 60.0);
    assert_eq!(st.items.len(), with_ten.len());
    assert_eq!(
        st.items
            .iter()
            .map(|i| &i.id)
            .collect::<BTreeSet<_>>()
            .len(),
        st.items.len()
    );
    check(&st, &cat).unwrap();
}

#[test]
fn empty_stores_fall_back_to_water_and_basic_rations_and_never_go_negative() {
    let cat = catalog();
    let cx = context(&cat, 4, &[1, 11, 12]);
    let mut st = State::new(4);
    advance(&mut st, &cx, 1.0);
    st.goods = Goods {
        tea: 0,
        cocoa: 0,
        rations: 0,
        reserve: 0,
        order: 50.0,
    };
    let _ = run_audited(&mut st, &cx, 2.0 * DAY);
    assert_eq!(st.goods.tea, 0);
    assert_eq!(st.goods.rations, 0);
    assert!(
        st.events.iter().any(|e| e.key == "eat.basic")
            || st.people.iter().all(|p| p.needs.nourishment > 0.0)
    );
    for p in &st.people {
        assert!(p.needs.nourishment >= 0.0);
    }
    // A restock tops stores up from the finite reserve and stops when it runs out.
    let mut st = State::new(4);
    advance(&mut st, &cx, 1.0);
    st.goods = Goods {
        tea: 0,
        cocoa: 0,
        rations: 0,
        reserve: 15,
        order: 50.0,
    };
    st.next_refill = 100.0;
    advance(&mut st, &cx, 101.0);
    let g = &st.goods;
    // 15 units from the reserve went into the stores (nothing is eaten before the 100 s mark).
    assert_eq!(g.tea + g.cocoa + g.rations, 15);
    assert_eq!(g.reserve, 0);
    assert_eq!(st.next_refill, 100.0 + DAY);
    assert!(st.events.iter().any(|e| e.key == "goods.restocked"));
}

fn holding_someone(st: &mut State, cx: &Context) -> (String, String) {
    let mut t = st.t;
    loop {
        t += 1.0;
        advance(st, cx, t);
        if let Some(p) = st.people.iter().find(|p| p.holding.is_some()) {
            return (p.id.clone(), p.holding.clone().unwrap());
        }
        assert!(t < 3.0 * DAY, "nobody carried anything");
    }
}

#[test]
fn a_member_who_leaves_puts_the_item_down_in_the_room_they_stand_in() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(6);
    // Find a moment when somebody carries an item away from its home room.
    let (who, item, home_room) = loop {
        let (who, item) = holding_someone(&mut st, &cx);
        let k = st.items.iter().find(|i| i.id == item).unwrap();
        let hr = room_of(&cat, &k.home);
        let pr = st.people.iter().find(|p| p.id == who).unwrap().room;
        let free_here = cat
            .surfaces
            .iter()
            .filter(|x| x.room == pr && !matches!(x.kind.as_str(), "sink" | "bunk" | "locker"))
            .map(|x| {
                x.slots.len()
                    - st.items
                        .iter()
                        .filter(
                            |i| matches!(&i.at, Place::Surface { surface, .. } if *surface == x.id),
                        )
                        .count()
            })
            .sum::<usize>();
        if (hr != pr && free_here > 0) || st.t > 2.0 * DAY {
            break (who, item, hr);
        }
        // Not far from home yet: let them finish and look again.
        {
            let to = st.t + 400.0;
            advance(&mut st, &cx, to);
        }
    };
    let room = st.people.iter().find(|p| p.id == who).unwrap().room;
    let _ = home_room;
    cx.members.retain(|m| m.id != who);
    {
        let to = st.t + 1.0;
        advance(&mut st, &cx, to);
    }
    assert!(
        st.people.iter().any(|p| p.id == who),
        "a gap must not erase anybody at once"
    );
    assert_ne!(
        st.people
            .iter()
            .find(|p| p.id == who)
            .unwrap()
            .activity
            .as_str(),
        "work"
    );
    {
        let to = st.t + 40.0;
        advance(&mut st, &cx, to);
    }
    {
        let to = st.t + 1.0;
        advance(&mut st, &cx, to);
    }
    assert!(
        !st.people.iter().any(|p| p.id == who),
        "after the grace period they are gone"
    );
    let k = st.items.iter().find(|i| i.id == item).unwrap();
    match &k.at {
        Place::Surface { surface, .. } => assert_eq!(
            room_of(&cat, surface),
            room,
            "the item must stay in the room of the one who left"
        ),
        other => panic!("item still in hand: {other:?}"),
    }
    check(&st, &cat).unwrap();
}

#[test]
fn a_short_absence_keeps_character_needs_and_mug_and_the_person_resumes() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10, 12]);
    let mut st = State::new(6);
    advance(&mut st, &cx, 2000.0);
    let before = st.people.iter().find(|p| p.id == "m1").unwrap().clone();
    let mug = st
        .items
        .iter()
        .find(|i| i.owner.as_deref() == Some("m1"))
        .map(|i| i.id.clone());
    let hold = cx.members.remove(1);
    let t0 = st.t;
    for k in 1..=20 {
        advance(&mut st, &cx, t0 + k as f64);
        let p = st
            .people
            .iter()
            .find(|p| p.id == "m1")
            .expect("still present");
        assert!(p.absent_since.is_some());
        assert!(p.step.is_none(), "an absent member plans nothing");
    }
    assert_eq!(
        st.items
            .iter()
            .find(|i| i.owner.as_deref() == Some("m1"))
            .map(|i| i.id.clone()),
        mug
    );
    cx.members.insert(1, hold);
    advance(&mut st, &cx, t0 + 21.0);
    let after = st.people.iter().find(|p| p.id == "m1").unwrap();
    assert!(after.absent_since.is_none());
    assert_eq!(after.traits, before.traits);
    assert!(after.step.is_some(), "back to life");
    advance(&mut st, &cx, t0 + 3000.0);
    check(&st, &cat).unwrap();
    assert_eq!(st.people.len(), 3);
}

#[test]
fn surfaces_use_absolute_source_room_coordinates() {
    let cat = catalog();
    // Every slot and approach point lies inside (or at the doorstep of) its own room.
    for s in &cat.surfaces {
        let c = cat.rooms[&s.room.to_string()];
        for p in s.slots.iter().map(|p| [p[0], p[1]]).chain([s.approach]) {
            assert!(
                (p[0] - c[0]).abs() < 6.0 && (p[1] - c[1]).abs() < 4.0,
                "{} is not in room {} frame: {p:?} vs {c:?}",
                s.id,
                s.room
            );
        }
    }
    let galley = cat.surfaces.iter().find(|s| s.id == "11-sink").unwrap();
    assert!((galley.approach[0] - (4.79 + 1.488)).abs() < 1e-9);
    assert!(
        cat.surfaces
            .iter()
            .all(|s| s.id != "10-locker" && s.id != "12-shelf")
    );
    assert!(
        cat.surfaces
            .iter()
            .find(|s| s.id == "01-helm")
            .unwrap()
            .slots
            .is_empty()
    );
}

#[test]
fn snapshot_surfaces_ignore_the_layout_so_the_client_moves_them_once() {
    let cat = catalog();
    let mut cx = context(&cat, 2, &[1]);
    let mut st = State::new(1);
    advance(&mut st, &cx, 5.0);
    let before = serde_json::to_value(snapshot(&st, &cx, false).surfaces).unwrap();
    cx.layout = vec![Placement {
        code: 2,
        room: 1,
        x: 5.5,
        y: -3.0,
        turn: 1,
        hidden: None,
        by: Some("m0".into()),
    }];
    let after = serde_json::to_value(snapshot(&st, &cx, false).surfaces).unwrap();
    assert_eq!(before, after);
    let table = after
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "01-pilot-table")
        .unwrap();
    assert_eq!(table["furniture"], 2);
    assert_eq!(table["approach"], serde_json::json!([6.14, -2.395]));
    // The model itself does use the moved pose for distances.
    let moved = Geo::new(&cat, &cx.layout);
    assert_ne!(moved.surfaces["01-pilot-table"].approach, [6.14, -2.395]);
}

#[test]
fn rotation_matches_decor_footprint_quarter_turns() {
    // decor/api.rs footprint(): turn 1 maps a local offset (lx, ly) to (-ly, lx), counter-clockwise in XY.
    assert_eq!(rotate([2.0, 1.0], 0), [2.0, 1.0]);
    assert_eq!(rotate([2.0, 1.0], 1), [-1.0, 2.0]);
    assert_eq!(rotate([2.0, 1.0], 2), [-2.0, -1.0]);
    assert_eq!(rotate([2.0, 1.0], 3), [1.0, -2.0]);
    assert_eq!(rotate([2.0, 1.0], 5), rotate([2.0, 1.0], 1));
    assert_eq!(rotate([2.0, 1.0], -1), rotate([2.0, 1.0], 3));
}

#[test]
fn tidy_credit_comes_when_the_item_is_really_home() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(7);
    let mut t = 0.0;
    let mut checked = 0;
    while t < 2.0 * DAY && checked < 3 {
        t += 0.5;
        advance(&mut st, &cx, t);
        for e in st
            .events
            .iter()
            .filter(|e| e.key == "tidy.done" && e.at > t - 0.5 && e.at <= t)
        {
            let item = st
                .items
                .iter()
                .find(|i| Some(i.id.as_str()) == e.item.as_deref())
                .unwrap();
            assert!(
                matches!(&item.at, Place::Surface { surface, .. } if *surface == item.home),
                "{} credited before it was home",
                item.id
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "nobody tidied in two days");
}

#[test]
fn a_realistic_crew_rearranges_within_a_ship_day_and_the_result_is_recorded() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(1);
    advance(&mut st, &cx, 1.0);
    assert!(st.initiative);
    assert!(
        st.people.iter().any(|p| p.traits.patience <= 2),
        "scenario needs an impatient member"
    );
    let Some(Effect::Furniture {
        initiative_id,
        by,
        code,
        to,
        ..
    }) = run_until_effect(&mut st, &cx, 2.0 * DAY)
    else {
        panic!("no rearrangement in two ship days");
    };
    let first = st.t;
    eprintln!("FIRST INITIATIVE at {first} s (ship day = {DAY} s)");
    assert!(
        first < DAY,
        "the first initiative took {first} s, more than a ship day"
    );
    assert_eq!(code, 2);
    assert_eq!(to.by.as_deref(), Some(by.as_str()));
    let gain = st
        .pending
        .iter()
        .find(|p| p.id == initiative_id)
        .unwrap()
        .gain;
    assert!(gain >= cat.initiative.min_gain, "gain {gain} m");
    apply_furniture_result(&mut st, &initiative_id, Ok(()));
    let snap = snapshot(&st, &cx, false);
    let done = snap
        .initiatives
        .iter()
        .find(|i| i.id == initiative_id)
        .expect("initiative in the snapshot");
    assert_eq!(done.state, "done");
    assert_eq!(done.reason, "route");
    assert!(done.gain >= 1.0);
    assert!(
        snap.events
            .iter()
            .any(|e| e.key == "rearrange.done" && e.who == by)
    );
}

fn migrated_state(cat: &Arc<Catalog>) -> (State, Context) {
    let cx = context(cat, 3, &[1, 10]);
    let mut st = State::new(3);
    advance(&mut st, &cx, 3000.0);
    (st, cx)
}

#[test]
fn a_changed_catalog_relays_items_and_keeps_the_life() {
    let cat = catalog();
    let (mut st, cx) = migrated_state(&cat);
    let (t, people, journal) = (st.t, st.people.clone(), st.events.len());
    // Remove one slot's worth, point one item at a vanished surface, double-book another slot.
    let on_surface: Vec<usize> = st
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i.at, Place::Surface { .. }))
        .map(|(k, _)| k)
        .take(3)
        .collect();
    st.items[on_surface[0]].at = Place::Surface {
        surface: "01-shelf".into(),
        slot: 99,
    };
    st.items[on_surface[1]].at = Place::Surface {
        surface: "01-old-cabinet".into(),
        slot: 0,
    };
    let twin = st.items[on_surface[2]].at.clone();
    let other = st
        .items
        .iter()
        .position(|i| {
            i.at != twin
                && matches!(i.at, Place::Surface { .. })
                && !on_surface.contains(&st.items.iter().position(|x| x.id == i.id).unwrap())
        })
        .unwrap();
    st.items[other].at = twin;
    assert!(check(&st, &cat).is_err());
    let moved = migrate(&mut st, &cat);
    assert!(moved >= 3, "moved {moved}");
    check(&st, &cat).unwrap();
    assert_eq!(st.t, t);
    assert_eq!(
        st.people
            .iter()
            .map(|p| (&p.id, &p.traits, &p.needs))
            .collect::<Vec<_>>(),
        people
            .iter()
            .map(|p| (&p.id, &p.traits, &p.needs))
            .collect::<Vec<_>>()
    );
    assert!(st.events.len() > journal || st.events.len() == MAX_EVENTS);
    assert!(st.events.iter().any(|e| e.key == "life.migrated"));
    assert_eq!(
        room_of(
            &cat,
            match &st.items[on_surface[1]].at {
                Place::Surface { surface, .. } => surface,
                _ => panic!("still in hand"),
            }
        ),
        1,
        "stays in the room it lay in"
    );
    // The migrated state keeps living.
    let mut later = st.clone();
    let to = t + 600.0;
    advance(&mut later, &cx, to);
    check(&later, &cat).unwrap();
}

#[test]
fn migration_does_not_hide_identity_violations() {
    let cat = catalog();
    let (mut st, _) = migrated_state(&cat);
    let dup = st.items[0].clone();
    st.items.push(dup);
    migrate(&mut st, &cat);
    assert!(
        check(&st, &cat).is_err(),
        "duplicate IDs must still be refused"
    );
    let (mut st, _) = migrated_state(&cat);
    st.items[0].at = Place::Person {
        person: "ghost".into(),
    };
    migrate(&mut st, &cat);
    assert!(
        check(&st, &cat).is_err(),
        "an item in the hands of a person who does not exist"
    );
}

#[test]
fn kits_fit_their_homes_and_visible_slots_do_not_overlap() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10, 11, 12]);
    let mut st = State::new(5);
    advance(&mut st, &cx, 1.0);
    // Every item of every kit starts at its own home, one per slot.
    for it in &st.items {
        match &it.at {
            Place::Surface { surface, .. } => {
                assert_eq!(*surface, it.home, "{} did not fit its home", it.id)
            }
            other => panic!("{} starts in {other:?}", it.id),
        }
    }
    // Visible slots of one room keep 0.1 m between centres (lockers are abstract door points).
    let visible: Vec<_> = cat.surfaces.iter().filter(|s| s.kind != "locker").collect();
    for (a, sa) in visible.iter().enumerate() {
        for sb in visible.iter().skip(a) {
            if sa.room != sb.room {
                continue;
            }
            for (i, p) in sa.slots.iter().enumerate() {
                for (j, q) in sb.slots.iter().enumerate() {
                    if sa.id == sb.id && j <= i {
                        continue;
                    }
                    // Upper and lower bunks share the floor plan but not the height.
                    let d =
                        (euclid([p[0], p[1]], [q[0], q[1]]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
                    assert!(
                        d >= 0.1,
                        "{}#{i} and {}#{j} are {d:.3} m apart",
                        sa.id,
                        sb.id
                    );
                }
            }
        }
    }
    // Closed storage exists where the dishes live and holds more than its kit.
    for locker in ["01-locker", "11-locker"] {
        let s = cat.surfaces.iter().find(|s| s.id == locker).unwrap();
        assert!(s.slots.len() >= 8 && s.seats.is_empty());
        assert!(
            st.items.iter().filter(|i| i.home == locker).count() <= s.slots.len(),
            "{locker} is not over-booked"
        );
    }
    // A day of life never duplicates anything and dishes go back into the lockers.
    let before: BTreeSet<String> = st.items.iter().map(|i| i.id.clone()).collect();
    let _ = run_audited(&mut st, &cx, DAY);
    assert_eq!(
        st.items
            .iter()
            .map(|i| i.id.clone())
            .collect::<BTreeSet<_>>(),
        before
    );
    let mut seen = BTreeSet::new();
    for it in &st.items {
        if let Place::Surface { surface, slot } = &it.at {
            assert!(seen.insert((surface.clone(), *slot)), "slot shared");
        }
    }
}

#[test]
fn a_saved_life_from_the_older_catalog_survives_the_new_homes() {
    let cat = catalog();
    let (mut st, _) = migrated_state(&cat);
    // The old catalog kept dishes on a shelf with slots; the new one has none there and uses lockers.
    let dish = st.items.iter().position(|i| i.id == "plate-01-0").unwrap();
    st.items[dish].at = Place::Surface {
        surface: "01-shelf".into(),
        slot: 1,
    };
    st.items[dish].home = "01-shelf".into();
    let moved = migrate(&mut st, &cat);
    assert!(moved >= 1);
    check(&st, &cat).unwrap();
    assert_eq!(st.items[dish].home, "01-locker");
    assert!(matches!(&st.items[dish].at, Place::Surface { surface, .. } if surface == "01-locker"));
    assert!(st.events.iter().any(|e| e.key == "life.migrated"));
}

#[test]
fn small_talk_follows_the_ship_clock() {
    for hour in [6.0, 9.9, 10.0, 12.4, 21.9] {
        let t = chat_topics(hour);
        assert!(!t.contains(&0) && !t.contains(&9), "night talk at {hour}");
    }
    for hour in [22.0, 23.5, 0.0, 3.0, 5.9] {
        let t = chat_topics(hour);
        assert!(
            t.contains(&0) && t.contains(&9) && !t.contains(&8),
            "night at {hour}: {t:?}"
        );
    }
    assert!(chat_topics(7.0).contains(&8) && chat_topics(9.9).contains(&8));
    assert!(!chat_topics(10.0).contains(&8) && !chat_topics(12.4).contains(&8));
    for hour in [0.0, 8.0, 12.0, 23.0] {
        assert!((1..=7).all(|n| chat_topics(hour).contains(&n)));
    }
}

#[test]
fn every_chat_line_in_three_days_fits_its_hour() {
    let cat = catalog();
    let cx = context(&cat, 5, &[1, 10, 12]);
    let mut st = State::new(17);
    let mut seen = 0;
    let mut all: Vec<Event> = vec![];
    let mut t = 0.0;
    while t < 3.0 * DAY {
        t += 300.0;
        advance(&mut st, &cx, t);
        let fresh: Vec<Event> = st
            .events
            .iter()
            .filter(|e| e.key == "chat.line" && !all.iter().any(|a| a.at == e.at && a.who == e.who))
            .cloned()
            .collect();
        all.extend(fresh);
    }
    for e in &all {
        let topic = e.params.as_ref().unwrap()["topic"].as_u64().unwrap() as u8;
        assert!(
            chat_topics(ship_hour(e.at)).contains(&topic),
            "topic {topic} at ship hour {:.1}",
            ship_hour(e.at)
        );
        seen += 1;
    }
    assert!(seen >= 5, "only {seen} chat lines to judge");
}

#[test]
fn hold_takes_effect_on_the_next_tick_in_the_middle_of_a_long_step() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10, 12]);
    let mut st = State::new(13);
    let mut t = 0.0;
    // Wait for somebody in the middle of a long `use` of an item lying on a table.
    let who = loop {
        t += 5.0;
        advance(&mut st, &cx, t);
        let mid = st.people.iter().find(|p| {
            p.step.as_ref().is_some_and(|s| {
                matches!(
                    &s.op,
                    Op::Use {
                        kind: UseKind::Eat | UseKind::Drink,
                        item: Some(_),
                        ..
                    }
                ) && s.until - t > 60.0
            })
        });
        if let Some(p) = mid {
            break p.id.clone();
        }
        assert!(t < 3.0 * DAY, "nobody ate or drank");
    };
    let items_before: Vec<_> = st
        .items
        .iter()
        .map(|i| (i.id.clone(), i.at.clone()))
        .collect();
    assert!(set_hold(&mut st, &who, true));
    let rev = st.revision;
    t += 0.5;
    advance(&mut st, &cx, t);
    let p = st.people.iter().find(|p| p.id == who).unwrap();
    assert_eq!(p.activity, "hold");
    assert!(p.step.is_none() && p.plan.is_empty());
    assert!(st.revision > rev, "clients must see the change");
    let items_after: Vec<_> = st
        .items
        .iter()
        .map(|i| (i.id.clone(), i.at.clone()))
        .collect();
    assert_eq!(items_before, items_after, "nothing may move or vanish");
    check(&st, &cat).unwrap();
    // It stays put for as long as the order lasts, then everyday life resumes at once.
    for _ in 0..40 {
        t += 0.5;
        advance(&mut st, &cx, t);
    }
    assert!(
        st.people
            .iter()
            .find(|p| p.id == who)
            .unwrap()
            .step
            .is_none()
    );
    set_hold(&mut st, &who, false);
    t += 0.5;
    advance(&mut st, &cx, t);
    let p = st.people.iter().find(|p| p.id == who).unwrap();
    assert_ne!(p.activity, "hold");
    assert!(p.step.is_some());
    check(&st, &cat).unwrap();
}

#[test]
fn a_use_step_never_points_at_an_item_that_is_elsewhere() {
    // `check` carries the invariant; run it on every half second of three ship days, with work and holds mixed in.
    let cat = catalog();
    let mut cx = context(&cat, 5, &[1, 10, 11, 12]);
    let mut st = State::new(23);
    let mut t = 0.0;
    while t < 3.0 * DAY {
        t += 0.5;
        if (t as u64).is_multiple_of(3000) && t.fract() == 0.0 {
            let id = format!("m{}", (t as u64 / 3000) % 5);
            if cx.working.contains(&id) {
                cx.working.remove(&id);
            } else {
                cx.working.insert(id);
            }
        }
        if (t as u64).is_multiple_of(4700) && t.fract() == 0.0 {
            let id = format!("m{}", (t as u64 / 4700) % 5);
            let held = st
                .people
                .iter()
                .find(|p| p.id == id)
                .is_some_and(|p| p.hold);
            set_hold(&mut st, &id, !held);
        }
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
}

// ───────────────────────── relations, help, evacuation ─────────────────────────

fn sim<'a>(st: &'a mut State, cx: &'a Context, geo: &'a Geo, cat: &'a Catalog) -> Sim<'a> {
    let now = st.t;
    Sim {
        st,
        cx,
        geo,
        cat,
        now,
        fx: vec![],
    }
}
fn set_affinity(st: &mut State, a: &str, b: &str, v: f64) {
    st.relations.insert(pair_key(a, b), v);
}
fn person<'a>(st: &'a State, id: &str) -> &'a Person {
    st.people.iter().find(|p| p.id == id).unwrap()
}
fn events_of<'a>(st: &'a State, key: &str) -> Vec<&'a Event> {
    st.events.iter().filter(|e| e.key == key).collect()
}
fn with_of(e: &Event) -> &str {
    e.params
        .as_ref()
        .and_then(|p| p["with"].as_str())
        .unwrap_or("")
}

#[test]
fn affinity_changes_by_what_people_do_and_friendship_has_events() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let geo = Geo::new(&cat, &cx.layout);
    let mut st = State::new(2);
    advance(&mut st, &cx, 1.0);
    // Everyone starts as strangers.
    assert!(st.relations.is_empty());
    for p in st.people.iter_mut() {
        p.traits.habits = vec!["own-mug".into()];
    }
    st.people[1].traits.tidiness = 5;
    st.people[2].traits.tidiness = 1;
    let mug = st
        .items
        .iter()
        .position(|i| i.kind == "mug" && i.owner.as_deref() == Some("m0"))
        .expect("m0 owns a mug");
    let table = cat
        .surfaces
        .iter()
        .find(|s| s.id == "01-pilot-table")
        .unwrap();
    assert!(!table.slots.is_empty());
    {
        let mut s = sim(&mut st, &cx, &geo, &cat);
        // m1 takes m0's own mug: m0 likes m1 less.
        s.use_relations(1, mug, Some("01-pilot-table"));
        assert_eq!(s.affinity("m0", "m1"), -4.0);
        // m2 (untidy) left a dirty plate on the table where tidy m1 sits down: m1 minds, once.
        let plate = s.st.items.iter().position(|i| i.kind == "plate").unwrap();
        s.st.items[plate].state = "dirty".into();
        s.st.items[plate].used_by = Some("m2".into());
        s.st.items[plate].at = Place::Surface {
            surface: "01-pilot-table".into(),
            slot: 0,
        };
        let other =
            s.st.items
                .iter()
                .position(|i| i.kind == "mug" && i.owner.is_none())
                .unwrap_or(mug);
        s.use_relations(1, other, Some("01-pilot-table"));
        assert_eq!(s.affinity("m1", "m2"), -3.0);
        s.use_relations(1, other, Some("01-pilot-table"));
        assert_eq!(
            s.affinity("m1", "m2"),
            -3.0,
            "the same mess is held against them once"
        );
    }
    // Friendship crosses the threshold with an event, and cools again.
    let mut s = sim(&mut st, &cx, &geo, &cat);
    s.st.relations.insert(pair_key("m0", "m1"), 39.0);
    s.rel_add("m0", "m1", 0.1);
    assert!(
        s.st.events.iter().all(|e| e.key != "relation.friends"),
        "39 is not enough"
    );
    s.rel_add("m0", "m1", 100.0);
    let friends = events_of(s.st, "relation.friends");
    assert_eq!((friends.len(), with_of(friends[0])), (1, "m1"));
    s.rel_add("m0", "m1", 1.0);
    assert_eq!(
        events_of(s.st, "relation.friends").len(),
        1,
        "no repeat while they stay friends"
    );
    s.rel_add("m0", "m1", -40.0);
    assert_eq!(events_of(s.st, "relation.cooled").len(), 1);
    // Bounds.
    s.rel_add("m0", "m2", 500.0);
    s.rel_add("m1", "m2", -500.0);
    assert_eq!(
        (s.affinity("m0", "m2"), s.affinity("m2", "m1")),
        (100.0, -100.0)
    );
}

#[test]
fn talk_shared_meals_and_returned_mugs_grow_affinity_and_it_fades_slowly() {
    let cat = catalog();
    let cx = context(&cat, 4, &[1, 10, 12]);
    let mut st = State::new(5);
    advance(&mut st, &cx, 1.0);
    let _ = run_audited(&mut st, &cx, 2.0 * DAY);
    let growth: f64 = st.relations.values().filter(|v| **v > 0.0).sum();
    assert!(
        growth > 10.0,
        "two ship days of living together should bring people closer: {:?}",
        st.relations
    );
    assert!(st.relations.values().all(|v| (-100.0..=100.0).contains(v)));
    // Fading: one hour changes 50 into 50 * 0.997, a day into about 0.5 % less than that per hour — never to zero at once.
    let geo = Geo::new(&cat, &cx.layout);
    set_affinity(&mut st, "m0", "m1", 50.0);
    let mut s = sim(&mut st, &cx, &geo, &cat);
    s.decay();
    assert_eq!(s.affinity("m0", "m1"), 50.0 * DECAY);
    for _ in 0..24 {
        s.decay();
    }
    let a = s.affinity("m0", "m1");
    assert!(a > 40.0 && a < 48.0, "a ship day later {a}");
}

#[test]
fn a_free_friend_brings_a_drink_with_real_steps_and_the_goods_go_once() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(3);
    advance(&mut st, &cx, 1.0);
    set_affinity(&mut st, "m0", "m1", 50.0);
    st.people[2].hold = true; // keep the third out of it
    let (tea, cocoa) = (st.goods.tea, st.goods.cocoa);
    st.people[1].needs.energy = 20.0;
    st.people[1].traits.drink = "tea".into();
    st.people[0].needs.energy = 90.0;
    st.people[0].next_drink = 1e9;
    st.people[1].next_drink = 1e9;
    for p in st.people.iter_mut().take(2) {
        p.step = None;
        p.plan.clear();
        p.activity = "rest".into();
    }
    st.people[1].plan.push_back(Op::Wait { secs: 300.0 });
    let mut t = st.t;
    let mut steps = BTreeSet::new();
    let given = loop {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
        if let Some(s) = &person(&st, "m0").step {
            steps.insert(step_kind(&s.op));
        }
        if let Some(e) = st.events.iter().find(|e| e.key == "help.drink") {
            break e.clone();
        }
        assert!(t < 2000.0, "nobody brought a drink; steps {steps:?}");
    };
    assert_eq!((given.who.as_str(), with_of(&given)), ("m0", "m1"));
    for kind in ["go", "pick", "fill", "give"] {
        assert!(steps.contains(kind), "missing step {kind} in {steps:?}");
    }
    // The item is in the friend's hand (or already being used), nobody teleported it.
    let item = st
        .items
        .iter()
        .find(|i| Some(i.id.as_str()) == given.item.as_deref())
        .unwrap();
    assert!(
        !matches!(&item.at, Place::Surface { .. })
            || item.state != "full"
            || person(&st, "m1").holding.is_none()
    );
    assert_eq!(person(&st, "m0").holding, None);
    // Tea or cocoa was taken exactly once for that mug.
    assert_eq!(
        (tea - st.goods.tea) + (cocoa - st.goods.cocoa),
        1,
        "one drink, one portion"
    );
    // It counts for both: affinity grew and the helped counter says 1.
    assert!(st.relations[&pair_key("m0", "m1")] > 50.0);
    assert_eq!(st.helped[&pair_key("m0", "m1")], 1);
    // Not repeated: a second bring within the cooldown does not happen.
    let t_end = t + 800.0;
    while t < t_end {
        t += 0.5;
        advance(&mut st, &cx, t);
    }
    assert_eq!(events_of(&st, "help.drink").len(), 1);
}

#[test]
fn a_hungry_friend_gets_a_dish_and_eats_it_and_dishes_are_washed_for_a_friend() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(4);
    advance(&mut st, &cx, 1.0);
    set_affinity(&mut st, "m0", "m1", 60.0);
    st.people[2].hold = true;
    st.people[1].needs.nourishment = 15.0;
    st.people[0].needs.nourishment = 90.0;
    st.people[0].next_drink = 1e9;
    for p in st.people.iter_mut().take(2) {
        p.step = None;
        p.plan.clear();
        p.activity = "rest".into();
    }
    st.people[1].plan.push_back(Op::Wait { secs: 300.0 });
    let rations = st.goods.rations;
    let mut t = st.t;
    loop {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
        if !events_of(&st, "help.food").is_empty() && person(&st, "m1").needs.nourishment > 40.0 {
            break;
        }
        assert!(
            t < 3000.0,
            "no dish was brought and eaten: {:?} {:?}",
            st.events
                .iter()
                .map(|e| (e.at, &e.who, &e.key))
                .collect::<Vec<_>>(),
            st.people
                .iter()
                .map(|p| (
                    &p.id,
                    &p.activity,
                    &p.motive,
                    p.holding.clone(),
                    p.needs.nourishment
                ))
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(rations - st.goods.rations, 1, "the portion is spent once");
    // Washing up after a friend: a dirty mug the friend left lies on a table.
    let k = st
        .items
        .iter()
        .position(|i| {
            i.kind == "mug"
                && i.owner.is_none()
                && matches!(&i.at, Place::Surface { surface, .. } if room_of(&cat, surface) == 1)
        })
        .expect("a shared mug in room 1");
    // The mug lies out on a surface that is not its home (that is "left out"); its home is the locker.
    assert!(
        matches!(&st.items[k].at, Place::Surface { surface, .. } if room_of(&cat, surface) == 1),
        "a room-1 mug"
    );
    st.items[k].home = "01-shelf".into();
    st.items[k].state = "dirty".into();
    st.items[k].used_by = Some("m1".into());
    st.items[k].reserved = None;
    for p in st.people.iter_mut().take(2) {
        p.needs.nourishment = 90.0;
        p.needs.energy = 90.0;
        p.next_drink = 1e9;
        p.last_meal = t;
        p.cared = 0.0;
        p.next_help = 0.0;
        p.step = None;
        p.plan.clear();
    }
    set_hold(&mut st, "m1", true);
    let id = st.items[k].id.clone();
    let end = t + 1500.0;
    while t < end && events_of(&st, "help.dishes").is_empty() {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
    let washed = events_of(&st, "help.dishes");
    assert_eq!(washed.len(), 1, "somebody washed the friend's mug");
    assert_eq!((washed[0].who.as_str(), with_of(washed[0])), ("m0", "m1"));
    assert_eq!(washed[0].item.as_deref(), Some(id.as_str()));
}

#[test]
fn help_never_interrupts_work_hold_or_evacuation() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(6);
    advance(&mut st, &cx, 1.0);
    set_affinity(&mut st, "m0", "m1", 80.0);
    set_affinity(&mut st, "m0", "m2", 80.0);
    for p in st.people.iter_mut() {
        p.needs.energy = 15.0;
        p.needs.nourishment = 15.0;
        p.next_drink = 1e9;
    }
    // m0 works, m1 is held: nobody may bring them anything and m0 must not be pulled off the task.
    cx.working.insert("m0".into());
    set_hold(&mut st, "m1", true);
    let mut t = st.t;
    while t < 900.0 {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
        assert!(
            person(&st, "m0").activity != "help" && person(&st, "m1").activity == "hold",
            "t={t}"
        );
        assert!(
            person(&st, "m1").holding.is_none(),
            "held member received something"
        );
    }
    assert!(
        events_of(&st, "help.drink")
            .iter()
            .all(|e| with_of(e) != "m0" && with_of(e) != "m1")
    );
    // Under evacuation the helper does nothing either.
    cx.working.clear();
    set_hold(&mut st, "m1", false);
    cx.alarm = Some(Alarm {
        id: 1,
        rooms: BTreeSet::from([1]),
        safe: Some(10),
        reason: "muster".into(),
        by: "captain".into(),
    });
    let before = events_of(&st, "help.drink").len() + events_of(&st, "help.food").len();
    for _ in 0..120 {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
    assert_eq!(
        events_of(&st, "help.drink").len() + events_of(&st, "help.food").len(),
        before
    );
}

#[test]
fn evacuation_empties_the_rooms_without_carrying_things_and_life_resumes_after_clear() {
    let cat = catalog();
    let mut cx = context(&cat, 4, &[1, 10, 12]);
    let mut st = State::new(8);
    advance(&mut st, &cx, 1.0);
    let _ = run_audited(&mut st, &cx, 1500.0);
    // Somebody in room 10 or 12 holds a mug at the moment the alarm sounds.
    let zone = BTreeSet::from([10u8, 12u8]);
    let mut t = st.t;
    while !st.people.iter().any(|p| zone.contains(&p.room)) && t < 5000.0 {
        t += 5.0;
        advance(&mut st, &cx, t);
    }
    let victim = st
        .people
        .iter()
        .find(|p| zone.contains(&p.room))
        .expect("somebody in the zone")
        .id
        .clone();
    let k = st
        .items
        .iter()
        .position(|i| i.kind == "mug" && matches!(i.at, Place::Surface { .. }))
        .unwrap();
    {
        let v = st.people.iter().position(|p| p.id == victim).unwrap();
        if st.people[v].holding.is_none() {
            st.items[k].at = Place::Person {
                person: victim.clone(),
            };
            st.people[v].holding = Some(st.items[k].id.clone());
            st.items[k].state = "clean".into();
            st.people[v].step = None;
            st.people[v].plan.clear();
        }
    }
    let victim_room = person(&st, &victim).room;
    let held = person(&st, &victim).holding.clone().unwrap();
    cx.alarm = Some(Alarm {
        id: 7,
        rooms: zone.clone(),
        safe: Some(1),
        reason: "muster".into(),
        by: "captain".into(),
    });
    advance(&mut st, &cx, t + 0.5);
    t += 0.5;
    check(&st, &cat).unwrap();
    // The item was put down where the person stood, not carried away.
    let it = st.items.iter().find(|i| i.id == held).unwrap();
    match &it.at {
        Place::Surface { surface, .. } => assert_eq!(
            room_of(&cat, surface),
            victim_room,
            "left in the room it was dropped in"
        ),
        Place::Person { .. } => {}
    }
    assert_eq!(person(&st, &victim).activity, "evacuate");
    assert_eq!(person(&st, &victim).motive, "motive.evacuate");
    assert_eq!(
        st.events
            .iter()
            .filter(|e| e.key == "evacuation.start")
            .count(),
        1
    );
    let rooms_seen: BTreeSet<u8> = {
        let mut seen = BTreeSet::new();
        let end = t + 240.0;
        while t < end {
            t += 0.5;
            advance(&mut st, &cx, t);
            check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
            for p in &st.people {
                if p.room != 1 || p.step.as_ref().is_some_and(|s| zone.contains(&s.room)) {
                    seen.insert(p.room);
                }
            }
        }
        seen
    };
    assert!(
        st.people.iter().all(|p| p.room == 1),
        "everyone is in the safe room: {:?}",
        st.people
            .iter()
            .map(|p| (&p.id, p.room, &p.activity))
            .collect::<Vec<_>>()
    );
    let _ = rooms_seen;
    assert!(!events_of(&st, "evacuation.safe").is_empty());
    assert!(
        events_of(&st, "evacuation.safe")
            .iter()
            .all(|e| e.room == Some(1))
    );
    // While the order stands nobody goes back, plans nothing there, and no furniture is moved.
    let end = t + 1200.0;
    while t < end {
        t += 0.5;
        let fx = advance(&mut st, &cx, t);
        assert!(fx.is_empty(), "no initiative during an evacuation");
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
        assert!(
            st.people.iter().all(|p| !zone.contains(&p.room)
                && p.step.as_ref().is_none_or(|s| !zone.contains(&s.room))),
            "t={t}"
        );
    }
    // Clear: over event, and daily life reaches the rooms again.
    cx.alarm = None;
    t += 0.5;
    advance(&mut st, &cx, t);
    assert_eq!(events_of(&st, "evacuation.over").len(), 1);
    assert!(st.alarm.is_none());
    let end = t + 1.5 * DAY;
    let mut back = false;
    while t < end && !back {
        t += 5.0;
        advance(&mut st, &cx, t);
        back = st.people.iter().any(|p| zone.contains(&p.room));
    }
    check(&st, &cat).unwrap();
    assert!(back, "after the clear somebody goes to the rooms again");
}

#[test]
fn what_cannot_be_put_down_stays_in_hand_and_hold_overrides_the_evacuation() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(9);
    advance(&mut st, &cx, 1.0);
    // Fill every slot of room 10 with items from elsewhere, then give m0 an item in room 10.
    let victim = st
        .people
        .iter()
        .position(|p| p.room == 10)
        .map(|v| st.people[v].id.clone())
        .expect("somebody sleeps in 10");
    let mut free: Vec<(String, usize)> = vec![];
    for s in cat
        .surfaces
        .iter()
        .filter(|s| s.room == 10 && !matches!(s.kind.as_str(), "sink" | "bunk" | "locker"))
    {
        for n in 0..s.slots.len() {
            if !st.items.iter().any(|i| matches!(&i.at, Place::Surface { surface, slot } if *surface == s.id && *slot == n)) {
                free.push((s.id.clone(), n));
            }
        }
    }
    let movers: Vec<usize> = st.items.iter().enumerate().filter(|(_, i)| matches!(&i.at, Place::Surface { surface, .. } if room_of(&cat, surface) != 10)).map(|(k, _)| k).collect();
    assert!(movers.len() > free.len(), "enough items to fill the room");
    for (n, (surface, slot)) in free.iter().enumerate() {
        st.items[movers[n]].at = Place::Surface {
            surface: surface.clone(),
            slot: *slot,
        };
    }
    let carried = st.items[movers[free.len()]].id.clone();
    st.items[movers[free.len()]].at = Place::Person {
        person: victim.clone(),
    };
    let v = st.people.iter().position(|p| p.id == victim).unwrap();
    st.people[v].holding = Some(carried.clone());
    st.people[v].step = None;
    st.people[v].plan.clear();
    // m_other is held by the captain in room 10: the order of the captain beats the evacuation.
    let other = st
        .people
        .iter()
        .find(|p| p.id != victim && p.room == 10)
        .map(|p| p.id.clone());
    if let Some(o) = &other {
        set_hold(&mut st, o, true);
    }
    check(&st, &cat).unwrap();
    cx.alarm = Some(Alarm {
        id: 1,
        rooms: BTreeSet::from([10]),
        safe: None,
        reason: "muster".into(),
        by: "captain".into(),
    });
    let mut t = st.t;
    t += 0.5;
    advance(&mut st, &cx, t);
    assert_eq!(
        person(&st, &victim).holding.as_deref(),
        Some(carried.as_str()),
        "no slot in the room: the item stays in hand"
    );
    assert_eq!(person(&st, &victim).activity, "evacuate");
    for _ in 0..240 {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
    assert_eq!(person(&st, &victim).room, 1, "the person still left");
    if let Some(o) = other {
        assert_eq!(person(&st, &o).activity, "hold");
        assert_eq!(person(&st, &o).room, 10, "a captain's hold is an order too");
    }
}

#[test]
fn only_a_task_given_to_this_very_person_wakes_a_sleeper() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(10);
    advance(&mut st, &cx, 1.0);
    // Deep night: everybody sleeps.
    let mut t = 10_800.0;
    advance(&mut st, &cx, t);
    for _ in 0..200 {
        t += 5.0;
        advance(&mut st, &cx, t);
    }
    let sleepers: Vec<String> = st
        .people
        .iter()
        .filter(|p| p.activity == "sleep")
        .map(|p| p.id.clone())
        .collect();
    assert!(
        sleepers.len() >= 2,
        "two people asleep at night: {:?}",
        st.people
            .iter()
            .map(|p| (&p.id, &p.activity))
            .collect::<Vec<_>>()
    );
    let (woken, other) = (sleepers[0].clone(), sleepers[1].clone());
    // A task without an executor or for somebody else (not in `working`) wakes nobody.
    t += 5.0;
    advance(&mut st, &cx, t);
    assert!(events_of(&st, "work.woken").is_empty());
    assert_eq!(person(&st, &other).activity, "sleep");
    // Assigned to one of them personally.
    cx.working.insert(woken.clone());
    cx.tasks.insert(woken.clone(), "task-7".into());
    t += 1.0;
    advance(&mut st, &cx, t);
    let woke = events_of(&st, "work.woken");
    assert_eq!(woke.len(), 1);
    assert_eq!(woke[0].who, woken);
    let params = woke[0].params.as_ref().unwrap();
    assert_eq!(params["task"], "task-7");
    assert!(params["slept"].as_i64().unwrap() >= 0);
    assert_eq!(events_of(&st, "work.interrupt").len(), 1);
    assert_eq!(
        person(&st, &other).activity,
        "sleep",
        "the other keeps sleeping"
    );
    assert_ne!(person(&st, &woken).activity, "sleep");
    check(&st, &cat).unwrap();
}

#[test]
fn a_slot_is_free_right_after_the_pick_and_the_next_person_may_use_it() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(11);
    advance(&mut st, &cx, 1.0);
    for p in st.people.iter_mut() {
        p.hold = true;
    }
    advance(&mut st, &cx, 2.0);
    let k = st
        .items
        .iter()
        .position(|i| {
            i.kind == "mug"
                && room_of(
                    &cat,
                    match &i.at {
                        Place::Surface { surface, .. } => surface,
                        _ => "",
                    },
                ) == 1
        })
        .unwrap();
    let Place::Surface { surface, slot } = st.items[k].at.clone() else {
        unreachable!()
    };
    let mug = st.items[k].id.clone();
    // A stands at the surface and picks the mug; B holds another mug and will put it on the same surface.
    let b = st.people.iter().position(|p| p.id == "m1").unwrap();
    let a = st.people.iter().position(|p| p.id == "m0").unwrap();
    let other = st
        .items
        .iter()
        .position(|i| i.kind == "plate" && matches!(i.at, Place::Surface { .. }))
        .unwrap();
    let other_id = st.items[other].id.clone();
    st.items[other].at = Place::Person {
        person: "m1".into(),
    };
    for q in [a, b] {
        st.people[q].room = 1;
        st.people[q].at_surface = Some(surface.clone());
        st.people[q].hold = false;
        st.people[q].step = None;
        st.people[q].activity = "tidy".into();
    }
    st.people[b].holding = Some(other_id.clone());
    st.people[a].plan = VecDeque::from([Op::Pick { item: mug.clone() }]);
    st.people[a].activity = "tidy".into();
    st.items[k].reserved = Some("m0".into());
    st.people[b].plan = VecDeque::from([
        Op::Wait { secs: 3.0 },
        Op::Put {
            target: Target::Surface {
                id: surface.clone(),
            },
            leave: false,
        },
    ]);
    st.people[2].hold = true;
    check(&st, &cat).unwrap();
    let mut t = st.t;
    let mut freed_at = None;
    let limit = t + 30.0;
    while t < limit {
        t += 0.5;
        advance(&mut st, &cx, t);
        check(&st, &cat).unwrap_or_else(|e| panic!("t={t}: {e}"));
        let snap = snapshot(&st, &cx, false);
        let on_slot = snap.items.iter().find(|i| matches!(&i.at, Place::Surface { surface: s, slot: n } if *s == surface && *n == slot));
        if freed_at.is_none() && person(&st, "m0").holding.as_deref() == Some(mug.as_str()) {
            assert!(
                on_slot.is_none(),
                "the slot is free the moment the mug is in the hand"
            );
            freed_at = Some(t);
        }
        if st
            .items
            .iter()
            .any(|i| i.id == other_id && matches!(i.at, Place::Surface { .. }))
        {
            break;
        }
    }
    assert!(freed_at.is_some(), "m0 picked the mug");
    let placed = st.items.iter().find(|i| i.id == other_id).unwrap();
    assert!(
        matches!(&placed.at, Place::Surface { surface: s, .. } if *s == surface),
        "the other item was put on the same surface"
    );
    // No reservation outlives its plan, whatever stopped it.
    for p in st.people.iter_mut() {
        p.hold = true;
    }
    t += 0.5;
    advance(&mut st, &cx, t);
    assert!(
        st.items.iter().all(|i| i.reserved.is_none()),
        "hold clears every reservation"
    );
    cx_has_no_reservation_after_evacuation(&cat);
}

fn cx_has_no_reservation_after_evacuation(cat: &Arc<Catalog>) {
    let mut cx = context(cat, 3, &[1, 10]);
    let mut st = State::new(12);
    advance(&mut st, &cx, 1.0);
    let mut t = st.t;
    while !st.items.iter().any(|i| i.reserved.is_some()) && t < 600.0 {
        t += 0.5;
        advance(&mut st, &cx, t);
    }
    assert!(
        st.items.iter().any(|i| i.reserved.is_some()),
        "somebody planned something"
    );
    cx.alarm = Some(Alarm {
        id: 2,
        rooms: BTreeSet::from([1, 10]),
        safe: None,
        reason: "test".into(),
        by: "t".into(),
    });
    t += 0.5;
    advance(&mut st, &cx, t);
    // Nowhere to go: they wait in place, with nothing reserved.
    assert!(
        st.items.iter().all(|i| i.reserved.is_none()),
        "evacuation drops reservations"
    );
    check(&st, cat).unwrap();
}

#[test]
fn three_days_with_help_work_hold_and_evacuation_keep_every_invariant() {
    let cat = catalog();
    let mut cx = context(&cat, 5, &[1, 10, 11, 12]);
    let mut st = State::new(31);
    let mut t = 0.0;
    let mut gives = 0;
    let mut keys: BTreeMap<String, usize> = BTreeMap::new();
    while t < 3.0 * DAY {
        // Give people friends to help, then shake things up regularly.
        if (t as u64).is_multiple_of(7200) {
            for (a, b) in [("m0", "m1"), ("m2", "m3"), ("m1", "m4")] {
                if st.people.iter().any(|p| p.id == a) && st.people.iter().any(|p| p.id == b) {
                    set_affinity(&mut st, a, b, 55.0);
                }
            }
            for p in st
                .people
                .iter_mut()
                .filter(|p| p.activity != "sleep")
                .take(2)
            {
                p.needs.nourishment = p.needs.nourishment.min(30.0);
            }
        }
        cx.alarm = match (t as u64) / 3000 % 7 {
            3 => Some(Alarm {
                id: 1 + (t as u64) / 3000,
                rooms: BTreeSet::from([10, 12]),
                safe: Some(1),
                reason: "muster".into(),
                by: "captain".into(),
            }),
            5 => Some(Alarm {
                id: 100 + (t as u64) / 3000,
                rooms: BTreeSet::from([1]),
                safe: None,
                reason: "breach".into(),
                by: "t".into(),
            }),
            _ => None,
        };
        let part = run_audited(&mut st, &cx, t + 1000.0);
        gives += part.gives;
        for (k, n) in part.keys {
            *keys.entry(k).or_insert(0) += n;
        }
        t += 1000.0;
        if (t as u64).is_multiple_of(5000) {
            let id = format!("m{}", (t as u64 / 5000) % 5);
            cx.working.insert(id.clone());
            cx.tasks.insert(id, format!("job-{t}"));
        } else if (t as u64).is_multiple_of(3000) {
            cx.working.clear();
            cx.tasks.clear();
        }
    }
    eprintln!(
        "hand-overs in three days: {gives}; relations: {:?}",
        st.relations
    );
    assert!(gives >= 1, "somebody helped somebody");
    eprintln!("events in three days: {keys:?}");
    assert!(
        keys.get("evacuation.start").copied().unwrap_or(0) >= 2
            && keys.get("evacuation.over").copied().unwrap_or(0) >= 2,
        "{keys:?}"
    );
    assert!(
        keys.get("evacuation.safe").copied().unwrap_or(0) >= 1,
        "{keys:?}"
    );
}

#[test]
fn an_old_state_without_the_new_fields_loads_and_keeps_living() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(14);
    advance(&mut st, &cx, 4000.0);
    let mut v = to_persisted(&st);
    let obj = v.as_object_mut().unwrap();
    for key in [
        "relations",
        "helped",
        "friends",
        "grudges",
        "next_decay",
        "alarm",
    ] {
        assert!(obj.remove(key).is_some(), "{key} was part of the new state");
    }
    for p in obj["people"].as_array_mut().unwrap() {
        let p = p.as_object_mut().unwrap();
        p.remove("next_help");
        p.remove("cared");
    }
    for i in obj["items"].as_array_mut().unwrap() {
        i.as_object_mut().unwrap().remove("used_by");
    }
    let mut old = from_persisted(v).expect("an older file still loads");
    check(&old, &cat).unwrap();
    assert!(old.relations.is_empty() && old.alarm.is_none());
    let mut t = old.t;
    let limit = t + DAY;
    while t < limit {
        t += 1.0;
        advance(&mut old, &cx, t);
    }
    check(&old, &cat).unwrap();
    assert!(old.next_decay > old.t - DECAY_EVERY, "decay timer set up");
}

#[test]
fn character_lines_are_descriptive_in_three_languages_and_follow_relations() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let mut st = State::new(15);
    advance(&mut st, &cx, 1.0);
    let before = character_lines(&st);
    assert_eq!(before.len(), 3);
    for (_, lines) in &before {
        for (n, line) in lines.iter().enumerate() {
            assert!(line.chars().count() <= 600, "{line}");
            let lower = line.to_lowercase();
            for banned in [
                "always",
                "must",
                "never",
                "should",
                "do not",
                "всегда",
                "должен",
                "никогда",
                "нужно",
                "обязан",
                "sempre",
                "deve",
                "nunca",
            ] {
                assert!(
                    !lower.contains(banned),
                    "imperative word {banned:?} in {line}"
                );
            }
            assert!(line.contains("/5"), "{line}");
            let _ = n;
        }
        assert!(
            lines[0].starts_with("Patience ")
                && lines[1].starts_with("Терпение ")
                && lines[2].starts_with("Paciência ")
        );
    }
    assert!(before.iter().all(|(_, l)| !l[0].contains("close to")));
    // A friendship adds the names; cooling removes them.
    let geo = Geo::new(&cat, &cx.layout);
    {
        let mut s = sim(&mut st, &cx, &geo, &cat);
        s.st.relations.insert(pair_key("m0", "m1"), 39.0);
        s.rel_add("m0", "m1", 100.0);
    }
    let after = character_lines(&st);
    assert_ne!(before, after);
    let m0 = after.iter().find(|(id, _)| id == "m0").unwrap();
    assert!(
        m0.1[0].contains("close to Member 1")
            && m0.1[1].contains("дружит с Member 1")
            && m0.1[2].contains("próximo de Member 1"),
        "{:?}",
        m0.1
    );
    let t = &person(&st, "m0").traits;
    assert!(m0.1[0].contains(&format!(
        "Patience {}/5, tidiness {}/5, sociability {}/5",
        t.patience, t.tidiness, t.sociability
    )));
    {
        let mut s = sim(&mut st, &cx, &geo, &cat);
        s.rel_add("m0", "m1", -90.0);
    }
    let strained = character_lines(&st);
    let m0 = strained.iter().find(|(id, _)| id == "m0").unwrap();
    assert!(
        !m0.1[0].contains("close to") && m0.1[0].contains("strained with Member 1"),
        "{:?}",
        m0.1
    );
}

#[test]
fn the_snapshot_shows_relations_alarm_and_the_give_step() {
    let cat = catalog();
    let mut cx = context(&cat, 6, &[1, 10, 12]);
    let mut st = State::new(16);
    advance(&mut st, &cx, 1.0);
    for (n, other) in ["m1", "m2", "m3", "m4", "m5"].iter().enumerate() {
        set_affinity(
            &mut st,
            "m0",
            other,
            10.0 * (n as f64 + 1.0) * if n == 2 { -1.0 } else { 1.0 },
        );
    }
    st.helped.insert(pair_key("m0", "m5"), 3);
    cx.alarm = Some(Alarm {
        id: 5,
        rooms: BTreeSet::from([12]),
        safe: Some(1),
        reason: "breach".into(),
        by: "directions/ship/evacuation".into(),
    });
    advance(&mut st, &cx, 2.0);
    let snap = serde_json::to_value(snapshot(&st, &cx, false)).unwrap();
    let m0 = snap["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "m0")
        .unwrap();
    let rel = m0["relations"].as_array().unwrap();
    assert_eq!(rel.len(), 5);
    assert_eq!(rel[0]["with"], "m5");
    assert_eq!(
        (rel[0]["affinity"].as_i64(), rel[0]["helped"].as_u64()),
        (Some(50), Some(3))
    );
    assert!(
        rel.windows(2)
            .all(|w| w[0]["affinity"].as_i64().unwrap().abs()
                >= w[1]["affinity"].as_i64().unwrap().abs()),
        "strongest first"
    );
    assert_eq!(snap["alarm"]["id"], 5);
    assert_eq!(snap["alarm"]["rooms"], json!([12]));
    assert_eq!(snap["alarm"]["safe"], 1);
    assert_eq!(snap["alarm"]["reason"], "breach");
    assert_eq!(step_kind(&Op::Give { to: "x".into() }), "give");
    cx.alarm = None;
    advance(&mut st, &cx, 3.0);
    let snap = serde_json::to_value(snapshot(&st, &cx, false)).unwrap();
    assert!(snap.get("alarm").is_none());
}

/// Six ship days of a small crew, nobody told who likes whom: the day of the first friendship and
/// of the first help (with its kind), and where every pair ended up.
struct Course {
    st: State,
    first_friends: Option<f64>,
    first_help: Option<(f64, String)>,
}
fn six_days_of_relations(seed: u64) -> Course {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10, 11, 12]);
    let mut st = State::new(seed);
    let (mut t, mut first_friends, mut first_help) = (0.0, None, None);
    while t < 6.0 * DAY {
        t += 5.0;
        advance(&mut st, &cx, t);
        for e in st.events.iter().filter(|e| e.at >= t - 5.0) {
            if first_friends.is_none() && e.key == "relation.friends" {
                first_friends = Some(e.at);
            }
            if first_help.is_none() && e.key.starts_with("help.") {
                first_help = Some((e.at, e.key.clone()));
            }
        }
    }
    Course {
        st,
        first_friends,
        first_help,
    }
}

#[test]
fn six_days_make_friends_and_strangers_not_a_crew_of_best_friends() {
    let mut failures = vec![];
    for seed in [1u64, 2, 3, 7] {
        let Course {
            st,
            first_friends,
            first_help,
        } = six_days_of_relations(seed);
        let pairs: Vec<(String, f64)> = st.relations.iter().map(|(k, v)| (k.clone(), *v)).collect();
        let max = pairs.iter().map(|p| p.1).fold(f64::MIN, f64::max);
        let min = pairs.iter().map(|p| p.1).fold(f64::MAX, f64::min);
        eprintln!(
            "SEED {seed}: first friendship day {:?}, first help {:?}, pairs {:?}",
            first_friends.map(|t| (t / DAY * 100.0).round() / 100.0),
            first_help
                .as_ref()
                .map(|(t, k)| ((t / DAY * 100.0).round() / 100.0, k.clone())),
            pairs
                .iter()
                .map(|(k, v)| format!("{k}={v:.1}"))
                .collect::<Vec<_>>(),
        );
        assert_eq!(pairs.len(), 3, "three people, three pairs (seed {seed})");
        if !(first_friends.is_some_and(|t| t <= 3.0 * DAY)) {
            failures.push(format!(
                "seed {seed}: the first friendship within three ship days: {first_friends:?}"
            ));
        }
        if !(first_help.as_ref().is_some_and(|h| h.0 <= 3.0 * DAY)) {
            failures.push(format!(
                "seed {seed}: the first help within three ship days: {first_help:?}"
            ));
        }
        if max < FRIENDS {
            failures.push(format!("seed {seed}: best pair {max:.1}"));
        }
        if min > COOLED && max - min < 25.0 {
            failures.push(format!(
                "seed {seed}: pairs differ (min {min:.1}, max {max:.1})"
            ));
        }
        if max >= 97.0 {
            failures.push(format!("seed {seed}: nobody saturates ({max:.1})"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn compatible_characters_grow_closer_faster_and_the_steps_shrink_towards_the_ends() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10]);
    let geo = Geo::new(&cat, &cx.layout);
    let mut st = State::new(5);
    advance(&mut st, &cx, 1.0);
    // m0 and m1 alike, m0 and m2 opposite.
    st.people[0].traits = Traits {
        patience: 3,
        tidiness: 4,
        sociability: 4,
        chronotype: "early".into(),
        drink: "tea".into(),
        habits: vec![],
    };
    st.people[1].traits = Traits {
        patience: 3,
        tidiness: 4,
        sociability: 4,
        chronotype: "early".into(),
        drink: "tea".into(),
        habits: vec![],
    };
    st.people[2].traits = Traits {
        patience: 3,
        tidiness: 1,
        sociability: 1,
        chronotype: "late".into(),
        drink: "cocoa".into(),
        habits: vec![],
    };
    let mut s = sim(&mut st, &cx, &geo, &cat);
    assert!((s.likeness("m0", "m1") - 1.7).abs() < 1e-9);
    assert!(s.likeness("m0", "m2") < 0.6);
    assert!((0.3..=1.7).contains(&s.compatibility("m0", "m1")));
    s.rel_add("m0", "m1", 10.0);
    s.rel_add("m0", "m2", 10.0);
    assert!(
        (s.affinity("m0", "m1") - 10.0 * GAIN * s.compatibility("m0", "m1").powf(1.5)).abs() < 1e-9
    );
    assert!(
        s.affinity("m0", "m1") > s.affinity("m0", "m2"),
        "likeness counts: {} vs {}",
        s.affinity("m0", "m1"),
        s.affinity("m0", "m2")
    );
    // Diminishing: the same step is smaller at 80 than at 10, and losses are bigger between friends.
    s.st.relations.insert(pair_key("m1", "m2"), 80.0);
    s.rel_add("m1", "m2", 10.0);
    assert!(
        s.affinity("m1", "m2") - 80.0 < 1e-9,
        "above its ceiling nothing more is gained"
    );
    s.rel_add("m1", "m2", -10.0);
    let after_loss = s.affinity("m1", "m2");
    assert!(after_loss < 80.0, "{after_loss}");
    s.st.relations.insert(pair_key("m1", "m2"), -80.0);
    s.rel_add("m1", "m2", -10.0);
    assert!(
        s.affinity("m1", "m2") > -82.5,
        "losses shrink near −100: {}",
        s.affinity("m1", "m2")
    );
}

#[test]
fn table_tops_clear_the_baked_fruit_bowl_and_the_room_10_bunks_are_the_real_six() {
    let cat = catalog();
    let table = cat.surfaces.iter().find(|s| s.id == "10-table").unwrap();
    assert!(
        table.slots.iter().all(|s| s[2] == 0.9465),
        "one top for every cup slot: {:?}",
        table.slots
    );
    // The fruit bowl baked into the mess hall (centre and radius from the art scripts); the biggest thing that
    // lies on a table is the plate of the 3D model (radius 0.11).
    let (bowl, bowl_r, plate_r) = ([-2.943, 14.263], 0.186, 0.11);
    let long = cat
        .surfaces
        .iter()
        .find(|s| s.id == "12-long-table")
        .unwrap();
    let xy: Vec<[f64; 3]> = long.slots.clone();
    assert_eq!(
        xy,
        [
            [-3.875, 14.41, 0.816],
            [-1.855, 14.41, 0.816],
            [-4.85, 14.41, 0.816],
            [-1.0, 14.41, 0.816]
        ],
        "no place in front of the fruit bowl any more"
    );
    for (n, s) in long.slots.iter().enumerate() {
        let d = euclid([s[0], s[1]], bowl);
        assert!(
            d >= bowl_r + plate_r + 0.05,
            "12-long-table slot {n} is {d:.3} m from the bowl centre"
        );
    }
    let bunks: Vec<&Surface> = cat
        .surfaces
        .iter()
        .filter(|s| s.room == 10 && s.kind == "bunk")
        .collect();
    assert_eq!(bunks.len(), 6);
    let expected = [
        ("10-bunk-0", [-6.962, -0.537, 0.746], [-6.576, -1.484]),
        ("10-bunk-1", [-6.962, -0.537, 1.630], [-6.713, -1.484]),
        ("10-bunk-2", [-4.595, -0.537, 0.746], [-4.201, -1.539]),
        ("10-bunk-3", [-4.595, -0.537, 1.630], [-4.346, -1.526]),
        ("10-bunk-4", [-6.962, -4.483, 0.746], [-6.713, -3.5]),
        ("10-bunk-5", [-4.595, -4.483, 0.746], [-4.346, -3.5]),
    ];
    for (id, slot, approach) in expected {
        let b = bunks
            .iter()
            .find(|b| b.id == id)
            .unwrap_or_else(|| panic!("{id}"));
        assert_eq!(
            (b.slots.as_slice(), b.approach),
            (&[slot][..], approach),
            "{id}"
        );
    }
    // Which bunks exist depends on module 12: lower ones always, upper ones only without it, the singles only with it.
    // Always four places and four blankets; with 12 the blankets of the upper beds live on the singles.
    for (rooms, beds, homes) in [
        (
            vec![1u8, 10],
            ["10-bunk-0", "10-bunk-1", "10-bunk-2", "10-bunk-3"],
            ["10-bunk-0", "10-bunk-1", "10-bunk-2", "10-bunk-3"],
        ),
        (
            vec![1, 10, 12],
            ["10-bunk-0", "10-bunk-2", "10-bunk-4", "10-bunk-5"],
            ["10-bunk-0", "10-bunk-4", "10-bunk-2", "10-bunk-5"],
        ),
    ] {
        let cx = context(&cat, 1, &rooms);
        let mut st = State::new(1);
        advance(&mut st, &cx, 1.0);
        let blankets: Vec<&Item> = st.items.iter().filter(|i| i.kind == "blanket").collect();
        assert_eq!(blankets.len(), 4, "rooms {rooms:?}");
        for (b, home) in blankets.iter().zip(homes) {
            assert_eq!(b.home, home, "{}", b.id);
            assert!(
                matches!(&b.at, Place::Surface { surface, slot: 0 } if *surface == b.home),
                "{}",
                b.id
            );
        }
        let snap = snapshot(&st, &cx, false);
        let mut shown: Vec<&str> = snap
            .surfaces
            .iter()
            .filter(|s| s.kind == "bunk" && s.room == 10)
            .map(|s| s.id.as_str())
            .collect();
        shown.sort_unstable();
        assert_eq!(
            shown, beds,
            "the client sees only the bunks that exist ({rooms:?})"
        );
        let geo = Geo::for_modules(&cat, &cx.layout, Some(&cx.modules));
        let s = sim(&mut st, &cx, &geo, &cat);
        let bed = s.pick_bed(0).unwrap();
        assert!(
            beds.contains(&bed.as_str()) || bed.starts_with("01-"),
            "pick_bed chose {bed}"
        );
        check(&st, &cat).unwrap();
    }
    for s in &cat.surfaces {
        for n in &s.stand_ins {
            assert!(
                cat.surfaces.iter().any(|b| b.id == *n),
                "{} has a stand-in that exists in the catalog: {n}",
                s.id
            );
        }
    }
    assert_eq!(
        cat.surfaces
            .iter()
            .find(|s| s.id == "01-mat")
            .unwrap()
            .capacity,
        Some(4)
    );
}

#[test]
fn building_and_removing_module_12_moves_the_upper_blankets_to_the_singles_and_back() {
    let cat = catalog();
    let without = context(&cat, 3, &[1, 10]);
    let with = context(&cat, 3, &[1, 10, 12]);
    let mut st = State::new(6);
    advance(&mut st, &without, 3000.0);
    let ids_before: BTreeSet<String> = st.items.iter().map(|i| i.id.clone()).collect();
    let n = st.items.len();
    let home = |st: &State, id: &str| st.items.iter().find(|i| i.id == id).unwrap().home.clone();
    assert_eq!(
        (home(&st, "blanket-10-1"), home(&st, "blanket-10-3")),
        ("10-bunk-1".into(), "10-bunk-3".into())
    );
    let mut t = st.t;
    // Build 12.
    t += 1.0;
    advance(&mut st, &with, t);
    check_in(&st, &cat, &with.modules).unwrap();
    assert_eq!(
        (home(&st, "blanket-10-1"), home(&st, "blanket-10-3")),
        ("10-bunk-4".into(), "10-bunk-5".into())
    );
    assert_eq!(
        (home(&st, "blanket-10-0"), home(&st, "blanket-10-2")),
        ("10-bunk-0".into(), "10-bunk-2".into())
    );
    let ids: BTreeSet<String> = st
        .items
        .iter()
        .filter(|i| ids_before.contains(&i.id))
        .map(|i| i.id.clone())
        .collect();
    assert_eq!(ids, ids_before, "nothing lost");
    let kit12 = cat
        .kits
        .iter()
        .find(|k| k.room == 12)
        .map_or(0, |k| k.items.iter().map(|i| i.count).sum::<usize>());
    assert_eq!(
        st.items.len(),
        n + kit12,
        "only room 12's own kit is new; the blankets are the same four things"
    );
    assert_eq!(st.items.iter().filter(|i| i.kind == "blanket").count(), 4);
    for id in ["blanket-10-1", "blanket-10-3"] {
        let b = st.items.iter().find(|i| i.id == id).unwrap();
        assert!(
            !matches!(&b.at, Place::Surface { surface, .. } if surface.starts_with("10-bunk-1") || surface == "10-bunk-3"),
            "{id} is not on a bed that is gone"
        );
    }
    let moved = st
        .events
        .iter()
        .rev()
        .find(|e| e.key == "life.migrated")
        .expect("announced");
    let p = moved.params.as_ref().unwrap();
    let mv = p["moved"].as_str().unwrap();
    assert!(
        mv.contains("blanket-10-1:10-bunk-1>10-bunk-4,blanket-10-3:10-bunk-3>10-bunk-5"),
        "{mv}"
    );
    // Run on: the blankets get back to their homes, nobody is lost, nothing duplicated.
    t += 900.0;
    advance(&mut st, &with, t);
    check_in(&st, &cat, &with.modules).unwrap();
    let again = st
        .events
        .iter()
        .filter(|e| {
            e.key == "life.migrated" && e.params.as_ref().is_some_and(|p| p.get("moved").is_some())
        })
        .count();
    assert_eq!(again, 1, "a transfer is announced once");
    // Tear 12 down again.
    t += 1.0;
    advance(&mut st, &without, t);
    check_in(&st, &cat, &without.modules).unwrap();
    assert_eq!(
        (home(&st, "blanket-10-1"), home(&st, "blanket-10-3")),
        ("10-bunk-1".into(), "10-bunk-3".into())
    );
    assert_eq!(st.items.iter().filter(|i| i.kind == "blanket").count(), 4);
    let all: Vec<&str> = st.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        all.iter().collect::<BTreeSet<_>>().len(),
        all.len(),
        "no duplicates"
    );
    for id in ["blanket-10-1", "blanket-10-3"] {
        let b = st.items.iter().find(|i| i.id == id).unwrap();
        assert!(
            !matches!(&b.at, Place::Surface { surface, .. } if surface == "10-bunk-4" || surface == "10-bunk-5"),
            "{id}"
        );
    }
}

#[test]
fn a_blanket_in_hand_or_in_use_moves_home_and_is_put_down_there_later() {
    let cat = catalog();
    let without = context(&cat, 3, &[1, 10]);
    let with = context(&cat, 3, &[1, 10, 12]);
    let mut st = State::new(6);
    advance(&mut st, &without, 3000.0);
    let k = st
        .items
        .iter()
        .position(|i| i.id == "blanket-10-1")
        .unwrap();
    let who = st
        .people
        .iter()
        .position(|p| p.holding.is_none())
        .expect("someone has empty hands");
    let pid = st.people[who].id.clone();
    st.items[k].at = Place::Person { person: pid };
    st.people[who].holding = Some("blanket-10-1".into());
    let t = st.t + 1.0;
    advance(&mut st, &with, t);
    assert_eq!(
        st.items
            .iter()
            .find(|i| i.id == "blanket-10-1")
            .unwrap()
            .home,
        "10-bunk-4"
    );
    check_in(&st, &cat, &with.modules).unwrap();
    // A legacy blanket for a stand-in place is dropped, not duplicated.
    let mut legacy = st
        .items
        .iter()
        .find(|i| i.id == "blanket-10-0")
        .unwrap()
        .clone();
    legacy.id = "blanket-10-4".into();
    legacy.at = Place::Surface {
        surface: "10-bunk-4".into(),
        slot: 1,
    };
    st.items.push(legacy);
    let t = st.t + 1.0;
    advance(&mut st, &with, t);
    assert!(st.items.iter().all(|i| i.id != "blanket-10-4"));
}

#[test]
fn nothing_lies_on_a_place_that_is_not_there_and_the_check_says_so() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10, 11, 12]);
    let mut st = State::new(8);
    advance(&mut st, &cx, 2000.0);
    check_in(&st, &cat, &cx.modules).unwrap();
    // The old behaviour: a blanket laid on a desk of a room that was never built.
    let k = st
        .items
        .iter()
        .position(|i| i.id == "blanket-10-1")
        .unwrap();
    st.items[k].at = Place::Surface {
        surface: "05-desk-t2".into(),
        slot: 0,
    };
    let e = check_in(&st, &cat, &cx.modules).unwrap_err();
    assert!(e.contains("not there"), "{e}");
    // A home that should have moved with the module.
    let mut st = State::new(8);
    advance(&mut st, &cx, 2000.0);
    let k = st
        .items
        .iter()
        .position(|i| i.id == "blanket-10-1")
        .unwrap();
    st.items[k].home = "10-bunk-1".into();
    let e = check_in(&st, &cat, &cx.modules).unwrap_err();
    assert!(
        e.contains("not right now") || e.contains("not there"),
        "{e}"
    );
    // No sleeper, no item and no relaying ever picks a place that is absent.
    for rooms in [vec![1u8, 10], vec![1, 10, 12], vec![1, 10, 11, 12]] {
        let cx = context(&cat, 3, &rooms);
        let mut st = State::new(21);
        let mut t = 0.0;
        while t < 2.0 * DAY {
            t += 60.0;
            advance(&mut st, &cx, t);
            check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("{rooms:?} at {t}: {e}"));
        }
    }
}

/// The state seen on the QA installation: modules 1/10/11/12, the older catalog's six blankets, two of them on a
/// desk of a room that was never built.
fn qa_state(cat: &Arc<Catalog>, cx: &Context) -> State {
    let mut st = State::new(5);
    advance(&mut st, cx, 3000.0);
    let proto = st
        .items
        .iter()
        .find(|i| i.id == "blanket-10-0")
        .unwrap()
        .clone();
    st.items.retain(|i| i.kind != "blanket");
    let put = |id: &str, home: &str, surface: &str, slot: usize| Item {
        id: id.into(),
        home: home.into(),
        at: Place::Surface {
            surface: surface.into(),
            slot,
        },
        ..proto.clone()
    };
    st.items
        .push(put("blanket-10-0", "10-bunk-0", "10-bunk-0", 0));
    st.items
        .push(put("blanket-10-1", "10-bunk-1", "05-desk-t2", 0));
    st.items
        .push(put("blanket-10-2", "10-bunk-2", "10-bunk-2", 0));
    st.items
        .push(put("blanket-10-3", "10-bunk-3", "05-desk-t2", 1));
    st.items
        .push(put("blanket-10-4", "10-bunk-4", "10-bunk-4", 0));
    st.items
        .push(put("blanket-10-5", "10-bunk-5", "10-bunk-5", 0));
    for p in &mut st.people {
        p.seat = None;
    }
    let _ = cat;
    st
}

#[test]
fn the_qa_state_with_blankets_on_a_missing_desk_is_put_right_by_migration_once() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10, 11, 12]);
    let mut st = qa_state(&cat, &cx);
    assert!(check_in(&st, &cat, &cx.modules).is_err());
    let others: BTreeMap<String, Place> = st
        .items
        .iter()
        .filter(|i| i.kind != "blanket")
        .map(|i| (i.id.clone(), i.at.clone()))
        .collect();
    migrate(&mut st, &cat);
    check_in(&st, &cat, &cx.modules).unwrap();
    let mut blankets: Vec<(&str, &str)> = st
        .items
        .iter()
        .filter(|i| i.kind == "blanket")
        .map(|i| (i.id.as_str(), i.home.as_str()))
        .collect();
    blankets.sort_unstable();
    assert_eq!(
        blankets,
        [
            ("blanket-10-0", "10-bunk-0"),
            ("blanket-10-1", "10-bunk-4"),
            ("blanket-10-2", "10-bunk-2"),
            ("blanket-10-3", "10-bunk-5")
        ]
    );
    let ev = st.events.iter().find(|e| e.key == "life.migrated").unwrap();
    let p = ev.params.as_ref().unwrap();
    assert_eq!(p["removed"], "blanket-10-4,blanket-10-5");
    let moved = p["moved"].as_str().unwrap();
    assert!(
        moved.contains("blanket-10-1:10-bunk-1>10-bunk-4")
            && moved.contains("blanket-10-3:10-bunk-3>10-bunk-5"),
        "{moved}"
    );
    for (id, at) in &others {
        assert_eq!(
            st.items.iter().find(|i| i.id == *id).map(|i| &i.at),
            Some(at),
            "{id} did not stay put"
        );
    }
    // It is the same on a normal tick (the refit does what the migration does) and nothing changes after.
    let mut st2 = qa_state(&cat, &cx);
    let t = st2.t + 1.0;
    advance(&mut st2, &cx, t);
    check_in(&st2, &cat, &cx.modules).unwrap();
    for s in [&mut st, &mut st2] {
        let t = s.t + 600.0;
        advance(s, &cx, t);
        check_in(s, &cat, &cx.modules).unwrap();
        for (id, home) in [
            ("blanket-10-0", "10-bunk-0"),
            ("blanket-10-1", "10-bunk-4"),
            ("blanket-10-2", "10-bunk-2"),
            ("blanket-10-3", "10-bunk-5"),
        ] {
            let b = s.items.iter().find(|i| i.id == id).unwrap();
            assert_eq!(b.home, home);
            assert!(
                matches!(&b.at, Place::Surface { surface, .. } if *surface == home),
                "{id} is {:?}",
                b.at
            );
        }
        assert_eq!(s.items.iter().filter(|i| i.kind == "blanket").count(), 4);
        assert_eq!(
            s.events.iter().filter(|e| e.key == "life.migrated").count(),
            1
        );
    }
    let again = migrate(&mut st, &cat);
    assert_eq!(again, 0);
    assert_eq!(
        st.events
            .iter()
            .filter(|e| e.key == "life.migrated")
            .count(),
        1,
        "a second migration changes nothing"
    );
}

fn needs_now(st: &State, cx: &Context, who: &str) -> Needs {
    snapshot(st, cx, false)
        .people
        .iter()
        .find(|p| p.id == who)
        .unwrap()
        .needs
        .clone()
}

#[test]
fn somebody_with_a_task_that_never_ends_still_eats_sips_and_naps_and_goes_back_to_work() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10, 11, 12]);
    cx.working.insert("m0".into());
    cx.tasks.insert("m0".into(), "chart the belt".into());
    let mut st = State::new(4);
    advance(&mut st, &cx, 1.0);
    let (mut min_food, mut min_energy) = (100.0f64, 100.0f64);
    let mut t = st.t;
    let limit = t + 2.0 * DAY;
    let mut working_ticks = 0;
    while t < limit {
        t += 20.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
        let n = needs_now(&st, &cx, "m0");
        min_food = min_food.min(n.nourishment);
        min_energy = min_energy.min(n.energy);
        assert!(cx.working.contains("m0") && person(&st, "m0").absent_since.is_none());
        if person(&st, "m0").activity == "work" {
            working_ticks += 1;
        }
    }
    eprintln!(
        "work: min nourishment {min_food:.1}, min energy {min_energy:.1}, working ticks {working_ticks}"
    );
    assert!(min_food > 10.0, "nourishment fell to {min_food}");
    assert!(min_energy > 5.0, "energy fell to {min_energy}");
    let breaks = events_of(&st, "work.break");
    let resumes = events_of(&st, "work.resume");
    assert!(
        !breaks.is_empty() && !resumes.is_empty(),
        "{} breaks, {} resumes",
        breaks.len(),
        resumes.len()
    );
    let reasons: BTreeSet<&str> = breaks
        .iter()
        .filter_map(|e| e.params.as_ref()?["reason"].as_str())
        .collect();
    assert!(reasons.contains("hunger"), "{reasons:?}");
    assert!(resumes.len() + 1 >= breaks.len());
    assert!(
        working_ticks > 500,
        "most of the time still goes to the task: {working_ticks}"
    );
    // Others were never asked to work.
    assert!(events_of(&st, "work.break").iter().all(|e| e.who == "m0"));
}

#[test]
fn a_friend_brings_food_to_somebody_at_work_who_eats_and_goes_on() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10, 11, 12]);
    cx.working.insert("m0".into());
    let mut st = State::new(9);
    advance(&mut st, &cx, 1.0);
    set_affinity(&mut st, "m0", "m1", 80.0);
    set_affinity(&mut st, "m0", "m2", 5.0);
    for p in st.people.iter_mut() {
        p.needs.energy = 70.0;
        p.needs.nourishment = 70.0;
        p.next_drink = 1e9;
    }
    st.people[0].needs.nourishment = 34.0;
    let mut t = st.t;
    let limit = t + 3000.0;
    while t < limit && events_of(&st, "help.food").is_empty() {
        t += 1.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
    let gave = events_of(&st, "help.food");
    assert_eq!(gave.len(), 1, "somebody brought the meal");
    assert_eq!(with_of(gave[0]), "m0");
    assert!(
        events_of(&st, "work.break").is_empty(),
        "no break was needed: the meal came to the desk"
    );
    assert_eq!(gave[0].who, "m1");
    // The receiver ate (nourishment up), and is back at the task with nothing in hand.
    let before = needs_now(&st, &cx, "m0").nourishment;
    let limit = t + 1500.0;
    while t < limit {
        t += 5.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
    assert!(
        needs_now(&st, &cx, "m0").nourishment > before + 15.0,
        "it was eaten"
    );
    assert!(events_of(&st, "work.break").is_empty());
    assert_eq!(person(&st, "m0").activity, "work");
    assert!(person(&st, "m0").holding.is_none() && person(&st, "m0").on_break.is_none());
}

#[test]
fn an_evacuation_in_the_middle_of_a_break_gets_priority_and_the_task_stays() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10, 11, 12]);
    cx.working.insert("m0".into());
    let mut st = State::new(3);
    advance(&mut st, &cx, 1.0);
    for p in st.people.iter_mut() {
        p.next_drink = 1e9;
    }
    st.people[0].needs.nourishment = 20.0;
    let mut t = st.t;
    let limit = t + 600.0;
    while t < limit && events_of(&st, "work.break").is_empty() {
        t += 1.0;
        advance(&mut st, &cx, t);
    }
    assert_eq!(events_of(&st, "work.break").len(), 1);
    let room = person(&st, "m0").room;
    cx.alarm = Some(Alarm {
        id: 1,
        rooms: BTreeSet::from([room]),
        safe: Some(if room == 1 { 10 } else { 1 }),
        reason: "muster".into(),
        by: "captain".into(),
    });
    let mut left = false;
    for _ in 0..200 {
        t += 1.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
        left |= person(&st, "m0").room != room;
    }
    assert!(
        left,
        "the member left the zone before anything else: room {room}, now {} {:?} {} alarm {:?}",
        person(&st, "m0").room,
        person(&st, "m0").step,
        person(&st, "m0").activity,
        cx.alarm
    );
    cx.alarm = None;
    let limit = t + 3000.0;
    while t < limit {
        t += 5.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
    }
    assert!(cx.working.contains("m0"));
    assert_eq!(
        person(&st, "m0").activity,
        "work",
        "back at the task after the alarm"
    );
    let fed = needs_now(&st, &cx, "m0").nourishment;
    assert!(
        fed > 22.0,
        "and fed: {fed}, activity {}, break {:?}",
        person(&st, "m0").activity,
        person(&st, "m0").on_break
    );
    assert!(!events_of(&st, "work.resume").is_empty());
}

#[test]
fn only_real_exhaustion_puts_somebody_at_work_to_bed_and_it_is_a_short_nap() {
    let cat = catalog();
    let mut cx = context(&cat, 3, &[1, 10, 11, 12]);
    cx.working.insert("m0".into());
    let mut st = State::new(12);
    advance(&mut st, &cx, 1.0);
    for p in st.people.iter_mut() {
        p.next_drink = 1e9;
    }
    // Tired (12) is a sip, not a bed.
    st.people[0].needs.energy = 12.0;
    let mut t = st.t;
    let limit = t + 900.0;
    let mut slept = false;
    while t < limit {
        t += 2.0;
        advance(&mut st, &cx, t);
        slept |= person(&st, "m0").activity == "sleep";
    }
    assert!(!slept, "a sip is enough at 12");
    assert!(
        events_of(&st, "work.break")
            .iter()
            .any(|e| e.params.as_ref().unwrap()["reason"] == "tired")
    );
    // Exhausted (5): a nap, then back.
    st.people[0].needs.energy = 5.0;
    st.people[0].next_break = 0.0;
    let limit = t + 2500.0;
    let mut slept_secs = 0.0;
    while t < limit {
        t += 2.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
        if person(&st, "m0").activity == "sleep" {
            slept_secs += 2.0;
        }
    }
    assert!(
        slept_secs > 600.0 && slept_secs < 1800.0,
        "a short nap: {slept_secs}"
    );
    assert!(
        events_of(&st, "work.break")
            .iter()
            .any(|e| e.params.as_ref().unwrap()["reason"] == "exhausted")
    );
    assert_eq!(person(&st, "m0").activity, "work");
    assert!(needs_now(&st, &cx, "m0").energy > 15.0);
}

fn rooms_sets() -> Vec<Vec<u8>> {
    vec![
        vec![1],
        vec![1, 10],
        vec![1, 11],
        vec![1, 12],
        vec![1, 10, 11],
        vec![1, 10, 12],
        vec![1, 10, 11, 12],
    ]
}

#[test]
fn every_set_of_modules_has_a_place_for_every_thing_and_two_days_keep_every_invariant() {
    let cat = catalog();
    eprintln!("modules            things  visible+stove slots  locker slots");
    for rooms in rooms_sets() {
        let cx = context(&cat, 3, &rooms);
        let mut st = State::new(17);
        advance(&mut st, &cx, 1.0);
        let present: Vec<&Surface> = cat
            .surfaces
            .iter()
            .filter(|s| s.exists(&cx.modules))
            .collect();
        let visible: usize = present
            .iter()
            .filter(|s| !matches!(s.kind.as_str(), "sink" | "bunk" | "locker"))
            .map(|s| s.slots.len())
            .sum();
        let lockers: usize = present
            .iter()
            .filter(|s| s.kind == "locker")
            .map(|s| s.slots.len())
            .sum();
        let things = st.items.iter().filter(|i| i.kind != "blanket").count();
        eprintln!("{rooms:<18?} {things:>6} {visible:>20} {lockers:>13}");
        assert!(
            things <= visible + lockers,
            "{rooms:?}: {things} things, {} places",
            visible + lockers
        );
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("{rooms:?}: {e}"));
        for s in &present {
            for n in &s.stand_ins {
                assert!(cat.surfaces.iter().any(|b| b.id == *n));
            }
        }
        // Nothing lives on, stands at or walks to a surface that is not there.
        let gone: BTreeSet<&str> = cat
            .surfaces
            .iter()
            .filter(|s| !s.exists(&cx.modules))
            .map(|s| s.id.as_str())
            .collect();
        let mut t = st.t;
        let limit = t + 2.0 * DAY;
        while t < limit {
            t += 60.0;
            advance(&mut st, &cx, t);
            check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("{rooms:?} t={t}: {e}"));
            for p in &st.people {
                assert!(
                    p.at_surface.as_deref().is_none_or(|s| !gone.contains(s)),
                    "{rooms:?}: {} stands at {:?}",
                    p.id,
                    p.at_surface
                );
                assert!(
                    p.step
                        .as_ref()
                        .is_none_or(|s| s.surface.as_deref().is_none_or(|x| !gone.contains(x))),
                    "{rooms:?}: {} goes to {:?}",
                    p.id,
                    p.step
                );
            }
            for it in &st.items {
                assert!(
                    it.home.is_empty() || !gone.contains(it.home.as_str()),
                    "{rooms:?}: {} has the home {}",
                    it.id,
                    it.home
                );
            }
        }
    }
}

#[test]
fn building_all_modules_and_taking_them_away_again_keeps_the_same_things_and_gives_the_homes_back()
{
    let cat = catalog();
    let small = context(&cat, 3, &[1, 10]);
    let big = context(&cat, 3, &[1, 10, 11, 12]);
    let mut st = State::new(6);
    advance(&mut st, &small, 3000.0);
    let homes_before: BTreeMap<String, String> = st
        .items
        .iter()
        .map(|i| (i.id.clone(), i.home.clone()))
        .collect();
    let mut t = st.t;
    t += 1.0;
    advance(&mut st, &big, t);
    check_in(&st, &cat, &big.modules).unwrap();
    // The things of room 1 and 10 are the same things, now living where the scene has places.
    for (id, home) in &homes_before {
        let it = st
            .items
            .iter()
            .find(|i| i.id == *id)
            .unwrap_or_else(|| panic!("{id} lost"));
        let canon_there = cat
            .surfaces
            .iter()
            .find(|s| s.id == *home)
            .is_some_and(|s| s.exists(&big.modules));
        assert_eq!(it.home == *home, canon_there, "{id}: {home} → {}", it.home);
    }
    let moved = st
        .events
        .iter()
        .rev()
        .find(|e| e.key == "life.migrated")
        .and_then(|e| e.params.as_ref())
        .and_then(|p| p["moved"].as_str().map(str::to_owned))
        .expect("the moves are announced");
    assert!(
        moved.contains("mug-01-0:01-pilot-table>") && moved.contains("mug-10-0:10-table>"),
        "{moved}"
    );
    t += 1200.0;
    advance(&mut st, &big, t);
    check_in(&st, &cat, &big.modules).unwrap();
    for gone in [
        "01-counter",
        "01-pilot-table",
        "10-table",
        "01-locker",
        "01-stove",
    ] {
        assert!(
            st.items
                .iter()
                .all(|i| !matches!(&i.at, Place::Surface { surface, .. } if surface == gone)),
            "something lies on {gone}"
        );
    }
    // Back to the small ship.
    t += 1.0;
    advance(&mut st, &small, t);
    t += 1500.0;
    advance(&mut st, &small, t);
    check_in(&st, &cat, &small.modules).unwrap();
    let homes_after: BTreeMap<String, String> = st
        .items
        .iter()
        .filter(|i| homes_before.contains_key(&i.id))
        .map(|i| (i.id.clone(), i.home.clone()))
        .collect();
    assert_eq!(homes_after, homes_before, "the homes came back");
    assert_eq!(
        st.items
            .iter()
            .map(|i| &i.id)
            .collect::<BTreeSet<_>>()
            .len(),
        st.items.len()
    );
}

#[test]
fn the_qa_installation_with_modules_11_and_12_never_uses_the_surfaces_that_are_not_in_the_scene() {
    let cat = catalog();
    let cx = context(&cat, 3, &[1, 10, 11, 12]);
    // The state as it was on the installation: things homed and lying on the old wall.
    let small = context(&cat, 3, &[1, 10]);
    let mut st = State::new(5);
    advance(&mut st, &small, 3000.0);
    assert!(st.items.iter().any(|i| matches!(&i.at, Place::Surface { surface, .. } if surface == "01-counter" || surface == "01-pilot-table" || surface == "10-table")));
    migrate_with(&mut st, &cat, &cx);
    let gone = [
        "01-counter",
        "01-pilot-table",
        "01-sink",
        "01-stove",
        "01-shelf",
        "01-locker",
        "10-table",
    ];
    let mut t = st.t;
    let limit = t + DAY;
    while t < limit {
        t += 20.0;
        advance(&mut st, &cx, t);
        check_in(&st, &cat, &cx.modules).unwrap_or_else(|e| panic!("t={t}: {e}"));
        for p in &st.people {
            assert!(
                p.at_surface.as_deref().is_none_or(|s| !gone.contains(&s)),
                "{} uses {:?} at {t}",
                p.id,
                p.at_surface
            );
        }
        for it in &st.items {
            assert!(
                !matches!(&it.at, Place::Surface { surface, .. } if gone.contains(&surface.as_str())),
                "{} lies on {:?} at {t}",
                it.id,
                it.at
            );
        }
    }
    assert!(
        st.items
            .iter()
            .filter(|i| i.kind == "mug")
            .all(|i| !gone.contains(&i.home.as_str()))
    );
}

/// What opening the saved life does under these modules: the migration, then the first ticks.
fn migrate_with(st: &mut State, cat: &Arc<Catalog>, cx: &Context) {
    st.installed.extend(cx.modules.iter().copied());
    migrate(st, cat);
    let t = st.t + 1.0;
    advance(st, cx, t);
}

/// Where an item of radius `r` centred at `p` stands against a rectangle (centre, half sizes, turn): the gap, < 0 if they overlap.
fn gap_to_box(p: [f64; 2], centre: [f64; 2], half: [f64; 2], turn: f64) -> f64 {
    let (s, c) = turn.sin_cos();
    let d = [p[0] - centre[0], p[1] - centre[1]];
    let local = [d[0] * c + d[1] * s, -d[0] * s + d[1] * c];
    let out = [
        (local[0].abs() - half[0]).max(0.0),
        (local[1].abs() - half[1]).max(0.0),
    ];
    out[0].hypot(out[1])
}

/// What B reported from the art scripts: the table top (rectangle) and what is baked on it (cups and thermoses
/// are cut away by the flight scene, so they do not count). Radii of the 3D models come from life/items.ts.
#[test]
fn every_place_on_every_surface_takes_the_biggest_thing_that_can_lie_there() {
    let cat = catalog();
    type Top = ([f64; 2], [f64; 2]);
    // (surface, top as [x0,x1],[y0,y1], radius of the biggest thing that can come, circles, boxes (centre, half, turn))
    struct Spec {
        id: &'static str,
        top: Top,
        r: f64,
        circles: Vec<[f64; 3]>,
        boxes: Vec<([f64; 2], [f64; 2], f64)>,
    }
    let cutlery = |ys: f64, xs: &[f64]| {
        xs.iter()
            .map(|x| ([*x, ys], [0.0135, 0.1255], 0.0))
            .collect::<Vec<_>>()
    };
    let specs = vec![
        Spec {
            id: "12-long-table",
            top: ([-4.9905, -0.8175], [13.992, 14.744]),
            r: 0.11,
            circles: vec![
                [-4.440, 14.437, 0.223],
                [-3.429, 14.437, 0.223],
                [-2.418, 14.437, 0.223],
                [-1.407, 14.437, 0.223],
                [-2.943, 14.263, 0.20],
            ],
            boxes: cutlery(
                14.402,
                &[
                    -4.721, -4.159, -3.710, -3.148, -2.699, -2.137, -1.688, -1.126,
                ],
            ),
        },
        Spec {
            id: "12-table-west",
            top: ([-5.2805, -4.3235], [11.3625, 12.1295]),
            r: 0.11,
            circles: vec![],
            boxes: vec![
                ([-4.766, 11.760], [0.1545, 0.2275], -0.133),
                ([-4.813, 11.792], [0.0595, 0.1245], 0.0),
            ],
        },
        Spec {
            id: "12-table-east",
            top: ([-1.6265, -0.6695], [11.3625, 12.1295]),
            r: 0.11,
            circles: vec![],
            boxes: vec![
                ([-1.112, 11.760], [0.1545, 0.2275], 0.133),
                ([-1.159, 11.792], [0.0595, 0.1245], 0.0),
            ],
        },
        Spec {
            id: "10-table",
            top: ([-5.940, -4.186], [-3.8505, -2.7695]),
            r: 0.11,
            circles: vec![],
            boxes: vec![([-4.6955, -3.8720], [0.2340, 0.0965], 0.0)],
        },
        Spec {
            id: "11-counter",
            top: ([1.7985, 7.7815], [14.5575, 15.3305]),
            r: 0.13,
            circles: vec![[2.713, 14.960, 0.264], [3.483, 14.960, 0.264]],
            boxes: vec![
                ([6.278, 14.953], [0.626, 0.3485], 0.0),
                ([3.071, 14.959], [0.909, 0.3605], 0.0),
            ],
        },
        Spec {
            id: "11-island",
            top: ([2.9605, 6.3595], [11.324, 12.312]),
            r: 0.13,
            circles: vec![
                [5.744, 12.095, 0.093],
                [5.961, 12.038, 0.101],
                [5.321, 11.756, 0.273],
            ],
            boxes: vec![
                ([4.066, 11.855], [0.5645, 0.3505], 0.0),
                ([4.13, 12.059], [0.241, 0.047], 0.0),
                ([4.496, 12.086], [0.1215, 0.0385], 0.0),
            ],
        },
        Spec {
            id: "11-shelf",
            top: ([4.96, 7.728], [15.0145, 15.3695]),
            r: 0.11,
            circles: [5.263, 5.616, 5.969, 6.322, 6.675, 7.028, 7.381]
                .iter()
                .map(|x| [*x, 15.146, 0.116])
                .collect(),
            boxes: vec![],
        },
        Spec {
            id: "01-pilot-table",
            top: ([4.163, 5.331], [-2.8615, -2.1485]),
            r: 0.11,
            circles: vec![[4.956, -2.757, 0.037]],
            boxes: vec![([5.13, -2.704], [0.030, 0.011], 0.0)],
        },
        Spec {
            id: "01-counter",
            top: ([3.1, 5.656], [-1.0855, -0.2965]),
            r: 0.13,
            circles: vec![[3.471, -0.443, 0.04], [3.731, -0.443, 0.04]],
            boxes: vec![
                ([4.947, -0.703], [0.3455, 0.355], 0.0),
                ([3.614, -0.734], [0.329, 0.204], 0.0),
                ([4.382, -0.307], [1.268, 0.0235], 0.0),
            ],
        },
    ];
    let eps = 0.012; // a centimetre of slack for how the slots were measured
    let mut report = vec![];
    for sp in &specs {
        let s = cat
            .surfaces
            .iter()
            .find(|s| s.id == sp.id)
            .unwrap_or_else(|| panic!("{}", sp.id));
        for (n, slot) in s.slots.iter().enumerate() {
            let p = [slot[0], slot[1]];
            let inside = [
                p[0] - sp.r - sp.top.0[0],
                sp.top.0[1] - (p[0] + sp.r),
                p[1] - sp.r - sp.top.1[0],
                sp.top.1[1] - (p[1] + sp.r),
            ];
            if inside.iter().any(|g| *g < -eps) {
                report.push(format!(
                    "{}#{n} at {p:?} sticks out of the top by {:.3}",
                    sp.id,
                    -inside.iter().cloned().fold(f64::MAX, f64::min)
                ));
            }
            for c in &sp.circles {
                let gap = euclid(p, [c[0], c[1]]) - c[2] - sp.r;
                if gap < -eps {
                    report.push(format!(
                        "{}#{n} at {p:?} overlaps the baked circle {c:?} by {:.3}",
                        sp.id, -gap
                    ));
                }
            }
            for (centre, half, turn) in &sp.boxes {
                let gap = gap_to_box(p, *centre, *half, *turn) - sp.r;
                if gap < -eps {
                    report.push(format!(
                        "{}#{n} at {p:?} overlaps the baked box at {centre:?} by {:.3}",
                        sp.id, -gap
                    ));
                }
            }
        }
    }
    assert!(report.is_empty(), "{report:#?}");
}
