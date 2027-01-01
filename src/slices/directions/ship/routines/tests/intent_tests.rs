//! The life of one private command, from acknowledgement to its own result.
use super::*;

#[test]
fn an_acknowledged_act_names_itself_and_a_refused_one_does_not_succeed() {
    let taken = json!({"v":1,"kind":"took","ok":true,"re":"go-123"});
    assert_eq!(
        accepted(&taken, "go-123"),
        Ok(json!({"accepted":true,"id":"go-123","phase":"accepted"}))
    );
    let late = json!({"v":1,"kind":"took","ok":false,"re":"go-123","why":"late"});
    assert_eq!(
        accepted(&late, "go-123"),
        Err("This action is no longer current.")
    );
}

#[test]
fn the_own_body_says_how_the_act_ended_and_an_older_world_says_nothing() {
    let intent = json!({"id":"go-12","goal":"take mug-2","phase":"refused","reason":"hands full"});
    let body = json!({"id":"ada","room":10,"action":"sitting","holds":"mug-1","intent":intent});
    assert_eq!(own_observation(&body, "ada").unwrap()["intent"], intent);
    assert!(own_observation(&body, "bob").is_err());
    let older = json!({"id":"ada","room":1,"action":"standing"});
    assert_eq!(
        own_observation(&older, "ada").unwrap(),
        json!({"room":1,"action":"standing"})
    );
}
