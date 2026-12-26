use super::*;
use app_core::access::Principal;

fn rooms(ids: &[u8]) -> BTreeSet<u8> {
    ids.iter().copied().collect()
}

#[test]
fn a_move_replaces_one_pose_and_keeps_the_rest_and_the_built_rooms() {
    let to = json!({"code": 2, "room": 1, "x": 5.2, "y": -3.0, "turn": 0, "by": "m0"});
    let modules = rooms(&[1, 10]);
    // No decor record yet must not block the crew.
    let fresh = crew_move(&Value::Null, &modules, 2, &to).unwrap();
    assert_eq!(fresh, json!({"rooms": [1, 10], "items": [to.clone()]}));
    let other = json!({"code": 7, "room": 2, "x": 1.0, "y": 1.0, "turn": 0});
    let old = json!({"rooms": [1], "items": [{"code": 2, "room": 1, "x": 0.0, "y": 0.0, "turn": 1}, other.clone()]});
    assert_eq!(
        crew_move(&old, &modules, 2, &to).unwrap(),
        json!({"rooms": [1, 10], "items": [to.clone(), other]})
    );
    assert_eq!(crew_move(&json!("junk"), &modules, 2, &to), None);
}

#[test]
fn putting_back_returns_the_captain_piece_where_they_had_it_and_as_theirs() {
    use super::super::super::document::save;
    let (captain, mira) = (
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: "".into(),
            owner: true,
        },
        app_platform::documents::crew_principal("mira", "Mira"),
    );
    let had = json!({"code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1});
    let before = save(
        &captain,
        &Value::Null,
        json!({"rooms": [1], "items": [had.clone()]}),
    )
    .unwrap()
    .value;
    let to = json!({"code": 1, "room": 1, "x": 1.2, "y": -2.2, "turn": 1});
    let mut signed = to.clone();
    signed["by"] = "mira".into();
    let moved = crew_move(&before, &rooms(&[1]), 1, &signed).unwrap();
    let moved = save(&mira, &before, moved).unwrap().value;
    let mismatch = Cell::new(false);
    let back = revert(&moved, &rooms(&[1]), 1, Some(&had), &to, &mismatch).unwrap();
    assert_eq!(save(&captain, &moved, back).unwrap().value, before);
    // Sent home by the crew, the record keeps nothing of it: it is still put back.
    let home = json!({"code": 1, "room": 1, "x": 7.109, "y": -2.298, "turn": 0});
    let mut signed = home.clone();
    signed["by"] = "mira".into();
    let sent = crew_move(&before, &rooms(&[1]), 1, &signed).unwrap();
    let sent = save(&mira, &before, sent).unwrap().value;
    assert_eq!(sent["items"], json!([]));
    let back = revert(&sent, &rooms(&[1]), 1, Some(&had), &home, &mismatch).unwrap();
    assert_eq!(save(&captain, &sent, back).unwrap().value, before);
    // Moved again since: nothing is put back.
    assert!(revert(&before, &rooms(&[1]), 1, Some(&had), &to, &mismatch).is_none());
    assert!(mismatch.get());
}
