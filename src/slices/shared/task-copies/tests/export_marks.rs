//! F07 (the captain's return): an export of a task goes when the next export of the task by the same process
//! begins; an export another holder has stays.
use super::*;

#[test]
fn an_export_of_this_process_goes_at_its_next_one() {
    let d = desk("d-export-next");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    assert_eq!(
        d.accept(&mira, work_turn(&head)).unwrap()["outcome"],
        "taken"
    );
    let input = json!({ "taskId": "t1", "agentId": "mira", "have": "" });
    let export = |nonce: u8| {
        export_bundle_in(
            &d.store,
            &d.w.place,
            &ready_turn(),
            &owner(),
            &input,
            &hex32(nonce),
        )
        .unwrap()
    };
    let first = export(1);
    let first_dir = first.path().to_path_buf();
    let first_mark =
        d.w.place
            .root()
            .join("exports/t1")
            .join(format!("{}.open", hex32(1)));
    assert!(first_mark.is_file(), "the mark of the first export");
    drop(first);
    let again = export(2);
    assert!(!first_dir.exists(), "an export of the one before stays");
    assert!(!first_mark.exists(), "its mark stays");
    // Only the new export is there: its folder and its mark.
    let exports = d.w.place.root().join("exports/t1");
    let bundles: Vec<_> = files_under(&exports)
        .into_iter()
        .filter(|f| f.extension().is_none_or(|e| e != "open"))
        .collect();
    assert_eq!(bundles, vec![again.path().join("task-t1.bundle")]);
}

#[test]
fn an_export_that_another_holder_has_still_stays() {
    // What this process does not hold is not its own: an export whose mark a live holder has is left alone.
    let d = desk("d-export-foreign");
    let mira = app_platform::documents::crew_principal("mira", "Mira");
    let head = d.bundle_work(&mira, "a.txt");
    assert_eq!(
        d.accept(&mira, work_turn(&head)).unwrap()["outcome"],
        "taken"
    );
    let input = json!({ "taskId": "t1", "agentId": "mira", "have": "" });
    let export = |nonce: u8| {
        export_bundle_in(
            &d.store,
            &d.w.place,
            &ready_turn(),
            &owner(),
            &input,
            &hex32(nonce),
        )
    };
    // An export of another process: its folder and the mark it holds, here a lock of our own on the file.
    let exports = d.w.place.root().join("exports/t1");
    std::fs::create_dir_all(exports.join(hex32(9))).unwrap();
    std::fs::write(exports.join(hex32(9)).join("task-t1.bundle"), b"x").unwrap();
    let theirs = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(exports.join(format!("{}.open", hex32(9))))
        .unwrap();
    theirs.lock().unwrap();
    export(1).unwrap();
    assert!(
        exports.join(hex32(9)).exists(),
        "a live holder's export stays"
    );
    drop(theirs);
}
