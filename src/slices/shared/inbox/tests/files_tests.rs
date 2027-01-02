//! The files of letters: taken by a person's, passed on by an agent.

use super::{
    chat::Draft,
    stand_in::{FILE, Rig, agent, code, person, rig},
};
use serde_json::json;

#[test]
fn a_file_is_taken_for_its_letter_and_a_draft_again_when_it_could_not_be_written() {
    let rig = rig("files");
    let steps = |rig: &Rig| {
        let steps = std::mem::take(&mut *rig.ship.media.lock().unwrap());
        steps
            .into_iter()
            .map(|(op, asked)| {
                format!(
                    "{op} {} {}",
                    asked["thread"].as_str().unwrap(),
                    asked["who"].as_str().unwrap()
                )
            })
            .collect::<Vec<_>>()
    };
    let line = format!("Look\n[[hh-file:{FILE}:7:application/pdf:report.pdf]]");
    rig.send(&person("captain"), "anna", &line).unwrap();
    assert_eq!(
        steps(&rig),
        ["attach direct:anna captain", "confirm direct:anna captain"]
    );
    rig.send(&person("vera"), "group:dept-1", &line).unwrap();
    assert_eq!(steps(&rig).len(), 4, "for each agent of the group");
    let lost = line.replace(":7:", ":404:");
    assert_eq!(
        code(rig.send(&person("captain"), "anna", &lost)),
        "media_not_found"
    );
    assert_eq!(steps(&rig), ["attach direct:anna captain"]);
    app_platform::storage::disk_takes(&rig.ship.dir, false);
    assert_eq!(
        code(rig.send(&person("captain"), "anna", &line)),
        "storage_error"
    );
    assert_eq!(
        steps(&rig),
        ["attach direct:anna captain", "release direct:anna captain"]
    );
    app_platform::storage::disk_takes(&rig.ship.dir, true);
    let pass = |to: &str, file: &str| {
        let draft = Draft {
            to: vec![to.into()],
            text: "Here, the key is sk-abcdefgh12345678".into(),
            files: vec![file.into()],
            ..Draft::default()
        };
        rig.chat.send(&agent("anna"), draft)
    };
    let letter = pass("Ivan", "plan.pdf").unwrap();
    assert_eq!(
        letter.text,
        format!("Here, the key is [private]\n[[hh-file:{FILE}:7:application/pdf:plan.pdf]]")
    );
    let handed = rig.ship.media.lock().unwrap()[0].1.clone();
    assert_eq!(
        (&handed["thread"], &handed["person"]),
        (&json!("direct:anna"), &json!("captain"))
    );
    assert_eq!(code(pass("Ivan", "lost.pdf")), "media_not_found");
    // Into the group, wherever its address stands.
    let draft = Draft {
        to: vec!["carl".into(), "group:crew".into()],
        files: vec!["plan.pdf".into()],
        ..Draft::default()
    };
    rig.chat.send(&agent("anna"), draft).unwrap();
    assert_eq!(
        rig.ship.media.lock().unwrap().last().unwrap().1["thread"],
        "group:crew"
    );
}

#[test]
fn a_file_sent_into_a_group_without_agents_is_taken_and_sent() {
    let rig = rig("files-people");
    let people = json!({ "id": "dept-2", "name": "Office", "agentIds": [], "personIds": ["vera"] });
    rig.ship.crew.lock().unwrap()["departments"]
        .as_array_mut()
        .unwrap()
        .push(people);
    let line = format!("[[hh-file:{FILE}:7:application/pdf:report.pdf]]");
    rig.send(&person("captain"), "group:dept-2", &line).unwrap();
    let steps = rig.ship.media.lock().unwrap();
    let steps: Vec<&str> = steps.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(steps, ["attach", "confirm"]);
}
