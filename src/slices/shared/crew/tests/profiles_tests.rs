//! F06 P2: an agent's profiles on the server: catalog ids held once, the coordination only on the first officer,
//! changed only by who may edit the crew, and read back as saved.
use super::*;
use serde_json::json;

fn owner() -> Principal {
    Principal {
        id: "captain".into(),
        name: "Captain".into(),
        email: "".into(),
        owner: true,
    }
}
fn directory() -> Value {
    json!({
        "members":[
            {"id":"captain","name":"Captain","role":"Owner","kind":"human"},
            {"id":"mira","name":"Mira","role":"Officer","kind":"agent","subscriptionId":"primary"}
        ],
        "machines":[{"id":"installation","name":"Home","platform":"Linux","online":true}],
        "subscriptions":[{"id":"primary","name":"Primary","provider":"Claude","ownerId":"captain",
        "machineId":"installation","profileId":"p123","enabled":true}]
    })
}
fn guest() -> Principal {
    Principal {
        owner: false,
        id: "guest".into(),
        ..owner()
    }
}
fn with_profiles(member: usize, profiles: Value) -> Value {
    let mut crew = directory();
    crew["members"].as_array_mut().unwrap().push(
        json!({"id":"lara","name":"Lara","role":"Developer","kind":"agent","subscriptionId":"primary"}),
    );
    crew["members"][member]["profiles"] = profiles;
    crew
}

#[test]
fn a_profile_is_a_catalog_id_held_once_and_unknown_ids_are_refused() {
    for ok in [
        json!(["software"]),
        json!(["software", "security"]),
        json!([]),
    ] {
        assert!(
            save(&owner(), &Value::Null, with_profiles(2, ok.clone())).is_ok(),
            "{ok}"
        );
    }
    for bad in [
        json!(["no-such"]),
        json!(["software", "software"]),
        json!("software"),
        json!([7]),
    ] {
        assert!(
            save(&owner(), &Value::Null, with_profiles(2, bad.clone())).is_err(),
            "{bad}"
        );
    }
    // A person holds no profile: profiles are the agents' work.
    assert!(
        save(
            &owner(),
            &Value::Null,
            with_profiles(0, json!(["software"]))
        )
        .is_err()
    );
}

#[test]
fn the_coordination_profile_is_the_first_officers_alone() {
    assert!(
        save(
            &owner(),
            &Value::Null,
            with_profiles(1, json!(["coordination"]))
        )
        .is_ok()
    );
    assert!(
        save(
            &owner(),
            &Value::Null,
            with_profiles(2, json!(["coordination"]))
        )
        .is_err()
    );
    assert!(
        save(
            &owner(),
            &Value::Null,
            with_profiles(2, json!(["software", "coordination"]))
        )
        .is_err()
    );
}

#[test]
fn the_coordination_profile_follows_the_officers_role() {
    let mut crew = with_profiles(2, json!(["coordination"]));
    crew["members"][2]["role"] = json!("First officer");
    assert!(save(&owner(), &Value::Null, crew).is_ok());
}

#[test]
fn only_who_may_edit_the_card_changes_profiles_and_a_saved_choice_reads_back_the_same() {
    let before = with_profiles(2, json!(["software"]));
    let stored = save(&owner(), &Value::Null, before.clone()).unwrap().value;
    assert_eq!(stored["members"][2]["profiles"], json!(["software"]));
    assert_eq!(
        stored["members"], before["members"],
        "saved and read back unchanged"
    );
    let mut changed = stored.clone();
    changed["members"][2]["profiles"] = json!(["software", "security"]);
    assert!(save(&guest(), &stored, changed.clone()).is_err());
    let again = save(&owner(), &stored, changed.clone()).unwrap().value;
    assert_eq!(
        again["members"][2]["profiles"],
        json!(["software", "security"])
    );
}

// F06 migration (Liza 21.12): the client migrates an old crew when it reads it; the owner's next save brings it here.
#[test]
fn an_old_crew_migrated_by_the_client_is_saved_as_it_is() {
    let old: Value = serde_json::from_str(include_str!("old-crew.json")).unwrap();
    let migrated: Value = serde_json::from_str(include_str!("old-crew-migrated.json")).unwrap();
    let stored = save(&owner(), &old, migrated.clone()).unwrap().value;
    let (sent, kept) = (
        migrated["members"].as_array().unwrap(),
        stored["members"].as_array().unwrap(),
    );
    assert_eq!(sent.len(), kept.len());
    for (before, after) in sent.iter().zip(kept) {
        for field in [
            "id",
            "role",
            "skills",
            "customSkills",
            "prompt",
            "excluded",
            "managerId",
            "profiles",
            "skillsetVersion",
            "skillsetFrom",
        ] {
            assert_eq!(before[field], after[field], "{} {field}", before["id"]);
        }
    }
}

#[test]
fn the_version_before_the_migration_is_a_known_small_number_or_nothing() {
    for bad in [json!("1"), json!(-1), json!(3), json!(1.5)] {
        let mut crew = with_profiles(2, Value::Null);
        crew["members"][2]["skillsetFrom"] = bad.clone();
        assert!(save(&owner(), &Value::Null, crew).is_err(), "{bad}");
    }
    for good in [0, 1, 2] {
        let mut crew = with_profiles(2, Value::Null);
        crew["members"][2]["skillsetFrom"] = json!(good);
        assert!(save(&owner(), &Value::Null, crew).is_ok(), "{good}");
    }
}
