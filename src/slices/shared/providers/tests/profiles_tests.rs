use super::super::fake_core::alone;
use super::*;

fn row(id: &str) -> Profile {
    Profile {
        id: id.into(),
        name: id.into(),
        kind: "plan".into(),
    }
}

#[test]
fn changes_from_several_threads_are_all_kept() {
    if !alone() {
        return;
    }
    let ids: Vec<String> = (0..40).map(|n| format!("pb{n:x}")).collect();
    let threads: Vec<_> = ids
        .chunks(10)
        .map(|chunk| {
            let chunk = chunk.to_vec();
            std::thread::spawn(move || {
                for id in chunk {
                    update(|m| m.profiles.push(row(&id))).unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(load().unwrap().profiles.len(), ids.len() + 1);
}

#[test]
fn only_what_the_core_has_signed_in_is_listed_and_takes_a_place() {
    let meta = Meta {
        active: "pa2".into(),
        profiles: (1..=11).map(|n| row(&format!("pa{n}"))).collect(),
    };
    let told = |status| json!({ "status": status });
    let mut core: Known = (1..=9).map(|n| (format!("pa{n}"), told("connected"))).collect();
    core.insert("pa2".into(), told("disconnected"));
    let listed = view(&meta, &core, None);
    assert_eq!(listed["active"], "");
    assert_eq!(listed["profiles"].as_array().unwrap().len(), 8);
    assert!(room(&meta, &core).is_ok());
    core.insert("pa2".into(), told("connected"));
    core.insert("pa10".into(), told("connected"));
    assert!(room(&meta, &core).is_err());
}

#[test]
fn every_kind_has_a_client_of_the_core() {
    let kinds = ["plan", "codex_api", "claude", "kimi", "antigravity", "grok", "api", "glm", "custom_api", "local_model"];
    let programs: Vec<_> = kinds.iter().filter_map(|k| program(k)).collect();
    let opencode = ["opencode"; 4];
    assert_eq!(programs[..6], ["codex", "codex", "claude", "kimi", "antigravity", "grok"]);
    assert_eq!(programs[6..], opencode);
    let form: Vec<_> = kinds.iter().filter(|k| by_form(k)).collect();
    assert_eq!(form, [&"codex_api", &"api", &"glm", &"custom_api", &"local_model"]);
}

#[test]
fn a_row_says_whose_sign_in_it_is_as_far_as_the_core_tells() {
    let meta = Meta {
        active: "pa1".into(),
        profiles: vec![row("pa1"), row("pa2")],
    };
    let told = json!({"status":"connected","account":"d1","mail":"a@example.test","plan":"pro","source":"managed"});
    let core: Known = [("pa1".into(), told), ("pa2".into(), json!({"status":"connected"}))].into();
    assert_eq!(
        view(&meta, &core, None)["profiles"],
        json!([
            {"id":"pa1","kind":"plan","name":"pa1","account":"d1","mail":"a@example.test","plan":"pro"},
            {"id":"pa2","kind":"plan","name":"pa2"},
        ])
    );
}
