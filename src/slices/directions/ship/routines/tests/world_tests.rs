use std::sync::Arc;

use super::*;
use super::{decision::Act, places, state::Spot};

fn context(names: &[&str], modules: &[u8]) -> Context {
    let mut cx = Context::new(Arc::new(Catalog::parse(include_str!("places.json"))));
    cx.members = names
        .iter()
        .map(|n| Member {
            id: (*n).to_owned(),
            name: (*n).to_owned(),
        })
        .collect();
    cx.modules = modules.iter().copied().collect();
    cx.settle()
}

fn world(names: &[&str], modules: &[u8]) -> (State, Context) {
    let cx = context(names, modules);
    let mut st = State::new(5);
    run(&mut st, &cx, 0.0);
    (st, cx)
}

/// The person decides and the world goes on for `seconds`.
fn decided(st: &mut State, cx: &Context, who: &str, json: &str, seconds: f64) -> Vec<Effect> {
    steps::decide(st, who, read(json).expect("a decision"));
    let mut effects = vec![];
    for _ in 0..(seconds * 2.0) as usize {
        st.t += 0.5;
        effects.extend(run(st, cx, st.t));
    }
    effects
}

fn read(json: &str) -> Option<decision::Decided> {
    decision::read(&serde_json::from_str(json).expect("json"))
}

fn told<'a>(st: &'a State, who: &str) -> &'a str {
    &st.person(who).unwrap().told
}

#[test]
fn what_a_model_writes_is_read_generously() {
    let full = read(
        r#"{"action":"aboard","steps":{"go":"window"},"with":"mira","minutes":"40","mood":1}"#,
    )
    .unwrap();
    assert_eq!(full.steps, vec![Act::Go("window".into())]);
    assert_eq!(full.with, Some(vec!["mira".to_owned()]));
    assert_eq!(full.minutes, Some(40.0));
    let odd = read(r#"{"steps":[{"fly":true},{"pose":"Stand"}]}"#).unwrap();
    assert!(matches!(odd.steps[0], Act::Unknown(_)));
    assert_eq!(odd.steps[1], Act::Pose("stand".into()));
    assert_eq!(read("[1]"), None);
}

#[test]
fn a_walk_takes_time_and_then_the_hand_takes_and_the_body_sits() {
    let (mut st, cx) = world(&["mira"], &[]);
    let json = r#"{"steps":[{"take":"mug","now":"full of tea"},{"pose":"sit"}],
        "doing":"drinking tea","manner":"calm","minutes":10}"#;
    decided(&mut st, &cx, "mira", json, 0.5);
    assert!(
        st.person("mira").unwrap().step.is_some(),
        "a step takes time"
    );
    decided_more(&mut st, &cx, 60.0);
    let p = st.person("mira").unwrap();
    assert_eq!((p.pose.as_str(), p.doing.as_str()), ("sit", "drinking tea"));
    let mug = st.thing(p.holding.as_deref().unwrap()).unwrap();
    assert_eq!(mug.state.as_deref(), Some("full of tea"));
    assert_eq!(cx.place(p.place.as_deref().unwrap()).unwrap().kind, "seat");
    assert_eq!(p.told, "Done as you decided.");
    assert!(st.events.iter().any(|e| e.key == "take"));
}

fn decided_more(st: &mut State, cx: &Context, seconds: f64) {
    for _ in 0..(seconds * 2.0) as usize {
        st.t += 0.5;
        run(st, cx, st.t);
    }
}

#[test]
fn only_physics_is_refused_and_each_step_in_one_sentence() {
    let (mut st, cx) = world(&["mira", "chen"], &[]);
    decided(&mut st, &cx, "mira", r#"{"steps":[{"go":"helm"}]}"#, 60.0);
    for (json, why) in [
        (
            r#"{"steps":[{"go":"helm"},{"pose":"stand"}]}"#,
            "The pilot seat is taken.",
        ),
        (
            r#"{"steps":[{"take":"piano"}]}"#,
            "There is no \"piano\" aboard.",
        ),
        (r#"{"steps":[{"put":"floor"}]}"#, "Your hands are empty."),
        (
            r#"{"steps":[{"take":"mug"},{"take":"kettle"}]}"#,
            "Your hands are full: you hold a mug.",
        ),
        (
            r#"{"steps":[{"go":"mess hall"}]}"#,
            "That compartment is not built.",
        ),
        (r#"{"steps":[{"give":"nobody"}]}"#, "nobody is not aboard."),
    ] {
        decided(&mut st, &cx, "chen", json, 60.0);
        assert_eq!(told(&st, "chen"), why, "{json}");
        assert!(st.person("chen").unwrap().steps.is_empty());
    }
}

#[test]
fn a_thing_given_is_something_that_happened_to_the_other() {
    let (mut st, cx) = world(&["mira", "chen"], &[]);
    st.people.iter_mut().for_each(|p| p.nudged = false);
    let json = r#"{"steps":[{"take":"mug"},{"give":"chen","now":"warm"}]}"#;
    decided(&mut st, &cx, "mira", json, 60.0);
    let chen = st.person("chen").unwrap();
    assert!(chen.nudged && chen.holding.is_some());
    assert!(st.person("mira").unwrap().holding.is_none());
    let due = moments::moments(&mut st, &cx);
    assert!(matches!(&due[..], [Effect::Send { who, .. }] if who == "chen"));
    assert!(moments::moments(&mut st, &cx).is_empty(), "one letter");
}

#[test]
fn a_moment_waits_for_the_goal_of_the_ship() {
    let (mut st, mut cx) = world(&["mira"], &[]);
    st.people.iter_mut().for_each(|p| p.nudged = true);
    cx.aimless = true;
    assert!(moments::moments(&mut st, &cx).is_empty());
    cx.aimless = false;
    let due = moments::moments(&mut st, &cx);
    assert!(matches!(&due[..], [Effect::Send { who, .. }] if who == "mira"));
}

#[test]
fn no_moment_while_working_or_with_the_initiative_off() {
    let (mut st, mut cx) = world(&["mira"], &[]);
    cx.work.insert(
        "mira".into(),
        Work {
            id: "t".into(),
            title: "Review".into(),
        },
    );
    assert!(moments::moments(&mut st, &cx).is_empty());
    cx.work.clear();
    st.alive = false;
    assert!(moments::moments(&mut st, &cx).is_empty());
    st.alive = true;
    assert_eq!(moments::moments(&mut st, &cx).len(), 1);
}

#[test]
fn an_empty_compartment_has_a_floor_to_stand_sit_and_lie_on() {
    let (mut st, cx) = world(&["mira"], &[9]);
    for pose in ["sit-floor", "lie-floor", "crouch", "stand"] {
        let json = format!(r#"{{"steps":[{{"go":"9"}},{{"pose":"{pose}"}}]}}"#);
        decided(&mut st, &cx, "mira", &json, 120.0);
        let p = st.person("mira").unwrap();
        assert_eq!((p.room, p.pose.as_str()), (9, pose), "{}", p.told);
    }
}

#[test]
fn two_characters_are_told_who_they_are_differently_and_now_stays_short() {
    let (mut st, cx) = world(&["mira", "chen", "noor", "ada", "bo", "eli"], &[10, 11, 12]);
    st.people[0].traits.sociability = 1;
    st.people[1].traits.sociability = 5;
    let scenes = scene::scenes(&st, &cx);
    assert_ne!(scenes["mira"].how, scenes["chen"].how);
    assert!(scenes["mira"].how.contains("speaks briefly"));
    assert!(scenes["chen"].how.contains("speaks openly"));
    for s in scenes.values() {
        assert!(s.now.chars().count() <= 900, "{}", s.now);
        assert!(s.now.starts_with("Ship time 07:00. You are in the Cockpit"));
    }
}

#[test]
fn the_captains_muster_walks_everybody_out() {
    let (mut st, mut cx) = world(&["mira"], &[10]);
    cx.alarm = Some(Alarm {
        id: 1,
        rooms: [1].into(),
        safe: Some(10),
        reason: "muster".into(),
        by: "captain".into(),
    });
    decided_more(&mut st, &cx, 120.0);
    let p = st.person("mira").unwrap();
    assert_eq!(p.room, 10);
    assert!(
        p.biography
            .memory
            .iter()
            .any(|m| m.key == "memory.evacuated")
    );
}

#[test]
fn a_thing_whose_place_is_gone_goes_to_the_nearest_free_one() {
    let (mut st, _) = world(&["mira"], &[]);
    let count = st.things.len();
    let galley = context(&["mira"], &[11]);
    run(&mut st, &galley, 0.0);
    assert!(st.things.len() > count);
    for thing in &st.things {
        if let Spot::Place { place, slot } = &thing.at {
            let place = galley.place(place).expect("there now");
            assert!(*slot < place.slots.len());
        }
    }
    let ids: std::collections::BTreeSet<_> = st.things.iter().map(|t| &t.id).collect();
    assert_eq!(ids.len(), st.things.len());
}

#[test]
fn a_walk_arrives_as_a_whole_and_a_broken_one_stops_on_the_way() {
    let (mut st, cx) = world(&["mira"], &[]);
    let from = st.person("mira").unwrap().at;
    let json = r#"{"steps":[{"go":{"room":1,"at":[4.0,-2.0]}}]}"#;
    decided(&mut st, &cx, "mira", json, 0.5);
    let p = st.person("mira").unwrap();
    assert_eq!(p.at, from, "they stay where they set out until they arrive");
    let step = p.step.clone().unwrap();
    st.t = (step.since + step.until) / 2.0;
    st.people[0].halt(st.t);
    let at = st.people[0].at;
    assert!((at[0] - (from[0] + 4.0) / 2.0).abs() < 0.01, "{at:?}");
    decided(&mut st, &cx, "mira", json, 60.0);
    assert_eq!(st.person("mira").unwrap().at, [4.0, -2.0]);
    decided(
        &mut st,
        &cx,
        "mira",
        r#"{"steps":[{"go":{"room":1,"at":[900,0]}}]}"#,
        1.0,
    );
    assert_eq!(told(&st, "mira"), "That spot is outside the compartment.");
}

#[test]
fn clothes_are_changed_by_one_step() {
    let (mut st, cx) = world(&["mira"], &[]);
    decided(&mut st, &cx, "mira", r#"{"steps":[{"wear":"field"}]}"#, 5.0);
    assert_eq!(st.person("mira").unwrap().biography.wardrobe_style, "field");
    assert!(
        scene::scenes(&st, &cx)["mira"]
            .now
            .contains("You wear the field outfit.")
    );
    decided(
        &mut st,
        &cx,
        "mira",
        r#"{"steps":[{"wear":"tuxedo"}]}"#,
        5.0,
    );
    assert!(told(&st, "mira").starts_with("There is no outfit \"tuxedo\""));
}

#[test]
fn the_captains_order_goes_first_and_frees_the_person() {
    let (mut st, cx) = world(&["mira"], &[]);
    st.people[0].hold = true;
    let order = read(r#"{"steps":[{"pose":"sit-floor"}]}"#).unwrap();
    assert!(steps::order(&mut st, "mira", order));
    decided_more(&mut st, &cx, 10.0);
    let p = st.person("mira").unwrap();
    assert_eq!((p.pose.as_str(), p.hold), ("sit-floor", false));
    assert!(p.told.starts_with("The captain"), "{}", p.told);
}

#[test]
fn the_lost_are_not_aboard_and_an_empty_ship_is_normal() {
    let (mut st, mut cx) = world(&["mira"], &[]);
    decided(&mut st, &cx, "mira", r#"{"steps":[{"take":"mug"}]}"#, 60.0);
    let at = st.person("mira").unwrap().at;
    cx.lost.insert("mira".into());
    cx.members.clear();
    st.t += 100.0;
    let at_once = st.t;
    run(&mut st, &cx, at_once);
    st.t += 100.0;
    let later = st.t;
    run(&mut st, &cx, later);
    assert!(st.people.is_empty() && scene::scenes(&st, &cx).is_empty());
    assert!(st.ledger.careers.contains_key("mira"));
    let held = st
        .things
        .iter()
        .any(|t| t.at == Spot::Floor { room: 1, floor: at });
    assert!(held, "what they held lies where they stood");
}

#[test]
fn the_whole_room_is_told_by_name_and_taken_by_name() {
    let (mut st, cx) = world(&["mira", "chen"], &[]);
    let now = scene::scenes(&st, &cx)["mira"].now.clone();
    for part in ["mugs", "window", "sink", "sleeping mats", "floor."] {
        assert!(now.contains(part), "{part}: {now}");
    }
    assert!(
        !now.contains(" more") && !now.contains("[01-"),
        "no ids: {now}"
    );
    let json = r#"{"steps":[{"take":"a mug"},{"pose":"sit"},{"go":"floor"}]}"#;
    decided(&mut st, &cx, "mira", json, 60.0);
    decided(&mut st, &cx, "chen", r#"{"steps":[{"go":"a mat"}]}"#, 60.0);
    assert_eq!(told(&st, "mira"), "Done as you decided.");
    assert_eq!(told(&st, "chen"), "Done as you decided.");
    let chen = &scene::scenes(&st, &cx)["chen"].now;
    assert!(chen.contains("mira (sitting on the chair"), "{chen}");
}

#[test]
fn every_thing_of_the_ship_as_drawn_has_a_place_to_be_put_on() {
    let catalog = Catalog::load();
    for kit in &catalog.kits {
        // The pilot's cabin alone and a ship with a module built are drawn by different models.
        for modules in [vec![1], vec![1, kit.room.max(2)]] {
            if !modules.contains(&kit.room) {
                continue;
            }
            let there = catalog.there(&modules.into_iter().collect(), &[]);
            for thing in &kit.things {
                let place = there.iter().find(|p| p.id == thing.place);
                assert!(place.is_some_and(|p| p.room == kit.room), "{}", thing.place);
            }
        }
    }
}

#[test]
fn whoever_did_not_say_when_is_asked_again_later() {
    let (mut st, cx) = world(&["mira"], &[]);
    decided(&mut st, &cx, "mira", r#"{"doing":"resting"}"#, 1.0);
    assert!(moments::moments(&mut st, &cx).is_empty());
    st.t += moments::LATER;
    assert_eq!(moments::moments(&mut st, &cx).len(), 1);
}

#[test]
fn a_name_copied_with_its_brackets_or_said_in_ones_own_words_is_found() {
    for word in [
        "pilot table [01-pilot-table]",
        "chair at the pilot table [break]",
        "a quiet corner at the pilot table.",
    ] {
        let (mut st, cx) = world(&["mira"], &[]);
        let json = format!(r#"{{"steps":[{{"go":"{word}"}}]}}"#);
        decided(&mut st, &cx, "mira", &json, 60.0);
        assert_eq!(told(&st, "mira"), "Done as you decided.", "{word}");
    }
}

#[test]
fn two_at_one_window_or_counter_stand_side_by_side() {
    for place in ["window", "counter"] {
        let (mut st, cx) = world(&["mira", "chen"], &[]);
        let json = format!(r#"{{"steps":[{{"go":"{place}"}}]}}"#);
        decided(&mut st, &cx, "mira", &json, 60.0);
        decided(&mut st, &cx, "chen", &json, 60.0);
        assert_eq!(told(&st, "chen"), "Done as you decided.", "{place}");
        // And they stay apart while the world goes on.
        decided_more(&mut st, &cx, 10.0);
        let (a, b) = (st.person("mira").unwrap(), st.person("chen").unwrap());
        assert_eq!(a.place, b.place, "{place}");
        assert!(places::apart(a.at, b.at) > 0.5, "{place}");
    }
}

#[test]
fn one_can_lean_at_a_window() {
    let (mut st, cx) = world(&["mira"], &[]);
    let json = r#"{"steps":[{"go":"window"},{"pose":"lean"}]}"#;
    decided(&mut st, &cx, "mira", json, 60.0);
    let p = st.person("mira").unwrap();
    assert_eq!(p.pose, "lean", "{}", p.told);
    assert_eq!(
        cx.place(p.place.as_deref().unwrap()).unwrap().kind,
        "window"
    );
}

#[test]
fn at_a_window_one_is_told_what_is_outside() {
    let (mut st, mut cx) = world(&["mira"], &[]);
    let now = |st: &State, cx: &Context| scene::scenes(st, cx)["mira"].now.clone();
    assert!(!now(&st, &cx).contains("Through the window"));
    decided(&mut st, &cx, "mira", r#"{"steps":[{"go":"window"}]}"#, 60.0);
    assert!(now(&st, &cx).contains("moored"));
    cx.sailed_km = 5150;
    assert!(now(&st, &cx).contains("open space; 5150 km sailed"));
}

#[test]
fn who_stands_at_a_side_spot_stays_there() {
    let (mut st, cx) = world(&["mira", "chen"], &[]);
    let json = r#"{"steps":[{"go":"window"}]}"#;
    decided(&mut st, &cx, "mira", json, 60.0);
    decided(&mut st, &cx, "chen", json, 60.0);
    let at = st.person("chen").unwrap().at;
    decided(&mut st, &cx, "mira", r#"{"steps":[{"go":"mug"}]}"#, 60.0);
    decided(&mut st, &cx, "chen", json, 60.0);
    assert_eq!(st.person("chen").unwrap().at, at);
}

#[test]
fn a_refused_step_does_not_keep_the_next_ones_from_being_done() {
    let (mut st, cx) = world(&["mira", "chen"], &[]);
    let json = r#"{"steps":[{"take":"mug"},{"take":"kettle"},{"give":"nobody"},{"go":"window"}]}"#;
    decided(&mut st, &cx, "mira", json, 60.0);
    let p = st.person("mira").unwrap();
    assert_eq!(
        p.told,
        "Your hands are full: you hold a mug. nobody is not aboard."
    );
    assert_eq!(
        cx.place(p.place.as_deref().unwrap()).unwrap().kind,
        "window"
    );
}

#[test]
fn the_tool_names_every_pose_and_outfit() {
    let tool = include_str!("../contract/operations.json");
    let named = |words: Vec<&str>| {
        let list = words.join(", ");
        assert!(tool.contains(&list), "{list}");
    };
    let poses = [
        "stand",
        "lean",
        "crouch",
        "sit",
        "sit-floor",
        "lie",
        "lie-floor",
    ];
    assert!(poses.iter().all(|pose| steps::poses().contains_key(*pose)));
    assert_eq!(poses.len(), steps::poses().len());
    named(poses.to_vec());
    named(biography::outfits().iter().map(String::as_str).collect());
}

#[test]
fn a_compartment_is_ordered_beside_one_named() {
    let (mut st, cx) = world(&["mira"], &[]);
    let json = r#"{"steps":[{"build":"Galley","beside":"the Cockpit"}]}"#;
    let effects = decided(&mut st, &cx, "mira", json, 1.0);
    assert!(
        matches!(
            &effects[..],
            [Effect::Build {
                room: 11,
                beside: Some(1),
                ..
            }]
        ),
        "{effects:?}"
    );
    let json = r#"{"steps":[{"build":"Galley","beside":"the moon"}]}"#;
    assert!(decided(&mut st, &cx, "mira", json, 1.0).is_empty());
    assert_eq!(told(&st, "mira"), "There is no compartment \"the moon\".");
}

#[test]
fn people_learn_what_is_being_built_what_is_new_and_who_had_it_built() {
    let (mut st, mut cx) = world(&["mira", "chen"], &[]);
    let now = |st: &State, cx: &Context, who: &str| scene::scenes(st, cx)[who].now.clone();
    assert!(!now(&st, &cx, "mira").contains("Newest"));
    st.event("mira", "built", &[("room", 11.into())], None);
    cx.building = Some(11);
    assert!(now(&st, &cx, "chen").contains("Being built: Galley, ordered by mira. "));
    assert!(now(&st, &cx, "mira").contains("Being built: Galley, ordered by you. "));
    cx.building = None;
    cx.modules.insert(11);
    run(&mut st, &cx, 0.0);
    assert!(now(&st, &cx, "chen").contains("Newest aboard: Galley, ordered by mira. "));
    cx.building = Some(10);
    assert!(
        now(&st, &cx, "chen").contains("Being built: Living Quarters, ordered by the captain. ")
    );
    cx.building = None;
    cx.modules.insert(10);
    run(&mut st, &cx, 0.0);
    assert!(
        now(&st, &cx, "mira").contains("Newest aboard: Living Quarters, ordered by the captain. ")
    );
}
