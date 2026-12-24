// F46 v2: the kept facts survive a restart, only reported values are kept, and another choice drops them.
use super::super::runtime_facts::{RuntimeFacts, Via};
use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

/// A test's own folder in the slice's temporary space, removed when dropped.
fn dir(name: &str) -> super::super::super::super::TempDir {
    super::super::super::super::resources()
        .temp(&format!("facts-{name}"))
        .unwrap()
}

fn choice(model: Option<&str>, effort: Option<&str>) -> Choice {
    (model.map(str::to_owned), effort.map(str::to_owned))
}

#[test]
fn what_the_cli_reported_is_read_back_after_a_restart() {
    let d = dir("restart");
    let path = d.path().join(FILE);
    let auto = choice(None, None);
    let said = RuntimeFacts::reported(
        Some("gpt-5-codex".into()),
        Some("medium".into()),
        Via::Protocol,
    );
    observe_in(&d, "main", "mira", &auto, &said, 1_000);
    // A restart: nothing in memory, only the file. The facts come back as `cli-cached`.
    let kept = kept_in(&d, "main", "mira", &auto).unwrap();
    assert_eq!(
        kept.to_json(),
        serde_json::json!({
            "model": "gpt-5-codex", "effort": "medium",
            "modelSource": "cli-cached", "effortSource": "cli-cached",
            "via": "protocol", "confirmedAt": 1000
        })
    );
    // Another member or profile has nothing.
    assert_eq!(kept_in(&d, "main", "hugo", &auto), None);
    assert_eq!(kept_in(&d, "p1", "mira", &auto), None);
    // The file is the server's own.
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn another_choice_drops_what_was_reported_under_the_old_one() {
    let d = dir("reset");
    let sonnet = choice(Some("sonnet"), Some("high"));
    let said = RuntimeFacts::reported(Some("claude-sonnet-5-5".into()), None, Via::Journal);
    observe_in(&d, "p1", "mira", &sonnet, &said, 10);
    assert!(kept_in(&d, "p1", "mira", &sonnet).is_some());
    // The member is given another model: the old fact is not shown and is gone for good.
    let opus = choice(Some("opus"), Some("high"));
    assert_eq!(kept_in(&d, "p1", "mira", &opus), None);
    assert_eq!(kept_in(&d, "p1", "mira", &sonnet), None);
    // Another effort is another choice too.
    observe_in(&d, "p1", "mira", &sonnet, &said, 20);
    assert_eq!(
        kept_in(&d, "p1", "mira", &choice(Some("sonnet"), Some("low"))),
        None
    );
    // An agent of another computer: its turn is kept under the order's choice (the first officer's level,
    // a model alone), and its card, with no choice here, is still told.
    let peer = format!("peer_{}", "a".repeat(64));
    observe_in(&d, "p1", &peer, &choice(None, Some("xhigh")), &said, 30);
    assert!(kept_in(&d, "p1", &peer, &choice(None, None)).is_some());
}

#[test]
fn only_values_the_cli_reported_are_kept() {
    let d = dir("only");
    let path = d.path().join(FILE);
    let auto = choice(None, None);
    // A setting alone, or a value kept from before, is not a new report: nothing is written.
    let setting = RuntimeFacts::default().or_setting(Some("sonnet"), Some("high"));
    observe_in(&d, "p1", "mira", &auto, &setting, 1);
    assert!(!path.exists());
    // Claude's journal names a model and no effort: the effort is not filled from the setting.
    let said = RuntimeFacts::reported(Some("claude-opus-5-5".into()), None, Via::Journal)
        .or_setting(None, Some("high"));
    observe_in(&d, "p1", "mira", &auto, &said, 2);
    let kept = kept_in(&d, "p1", "mira", &auto).unwrap();
    assert_eq!(
        (kept.model.as_deref(), kept.effort),
        (Some("claude-opus-5-5"), None)
    );
    // A later report keeps what was confirmed before for what it does not name.
    let status = RuntimeFacts::reported(
        Some("claude-opus-5-5".into()),
        Some("max".into()),
        Via::Journal,
    );
    observe_in(&d, "p1", "mira", &auto, &status, 3);
    let model_only = RuntimeFacts::reported(Some("claude-opus-5-5".into()), None, Via::Journal);
    observe_in(&d, "p1", "mira", &auto, &model_only, 4);
    let kept = kept_in(&d, "p1", "mira", &auto).unwrap();
    assert_eq!(kept.effort.as_deref(), Some("max"));
}

#[test]
fn a_damaged_or_foreign_file_is_no_facts() {
    let d = dir("damaged");
    let path = d.path().join(FILE);
    fs::write(&path, "{not json").unwrap();
    assert_eq!(kept_in(&d, "p1", "mira", &choice(None, None)), None);
    fs::write(&path, vec![b' '; (MAX_BYTES + 1) as usize]).unwrap();
    assert_eq!(kept_in(&d, "p1", "mira", &choice(None, None)), None);
}
