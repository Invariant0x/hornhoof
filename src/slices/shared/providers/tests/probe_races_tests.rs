//! F45 (K1), the probe of a profile nobody has probed yet (`settle`, and the list's `migrated`) waits for the
//! provider client for seconds. The profiles file has no lock, and its other writers read and write it with no
//! wait in between: whatever they write while a probe runs must still be there when the probe has written its
//! answer, and the answer must change nothing else. The probe's client is the stand-in Codex held by a `hold`
//! file for as long as the test says.
use super::*;
use std::{future::Future, time::Duration};

const PROBED: &str = "pf6";
const GONE: &str = "pe7";
const NEW: &str = "pe8";
const MARKED: &str = "pd9";

/// The confirmed profile, one that others will delete, and the one to be probed; "main" is not in the file.
fn write_race_profiles(root: &Path) {
    let meta = json!({"active": SIGNED, "profiles": [
        row(SIGNED, Some(true)), row(GONE, Some(true)), row(PROBED, None), row(MARKED, Some(false))]});
    private(&root.join("provider"));
    fs::write(root.join("provider/profiles.json"), meta.to_string()).unwrap();
    for id in [SIGNED, GONE, PROBED, MARKED] {
        private(&root.join("provider/profiles").join(id));
    }
}

fn file(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("provider/profiles.json")).unwrap()).unwrap()
}

fn row_of(meta: &Value, id: &str) -> Option<Value> {
    meta["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .cloned()
}

/// While `probing` waits for the client, others write the file: a mark on another profile, the removal of one
/// and the adding of one (written straight to the file, as the other writers leave it); after it, all three are
/// there, and the probed profile has its answer.
async fn others_write_during(root: &Path, probing: impl Future<Output = ()> + Send + 'static) {
    fs::write(root.join("hold"), []).unwrap();
    let probe = tokio::spawn(probing);
    // The probe has started the client and waits for it (the test waits for that, not for a time).
    for _ in 0..1000 {
        if calls(root, "login") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        calls(root, "login"),
        1,
        "the probe never reached the client"
    );
    assert!(!probe.is_finished());
    profiles::mark_confirmed(MARKED).unwrap();
    let mut meta = file(root);
    meta["profiles"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["id"] != GONE);
    meta["profiles"]
        .as_array_mut()
        .unwrap()
        .push(row(NEW, Some(true)));
    fs::write(root.join("provider/profiles.json"), meta.to_string()).unwrap();
    fs::remove_file(root.join("hold")).unwrap();
    probe.await.unwrap();

    let after = file(root);
    assert_eq!(
        row_of(&after, MARKED).unwrap()["confirmed"],
        true,
        "a mark was lost: {after}"
    );
    assert!(
        row_of(&after, GONE).is_none(),
        "a removed profile came back: {after}"
    );
    assert!(
        row_of(&after, NEW).is_some(),
        "an added profile was lost: {after}"
    );
    assert_eq!(
        row_of(&after, PROBED).unwrap()["confirmed"],
        true,
        "{after}"
    );
}

#[tokio::test]
async fn a_probe_of_one_profile_loses_no_write_made_while_the_client_answers() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_race_profiles);
        return;
    };
    let state: Shared = Arc::new(Bridge::default());
    others_write_during(&root, async move {
        let _ = profiles::settle(PROBED, &state.runtime).await;
    })
    .await;
    fs::write(root.join("tested"), []).unwrap();
}

#[tokio::test]
async fn a_list_that_probes_loses_no_write_made_while_the_client_answers() {
    let Some(root) = env::var_os(CHILD).map(std::path::PathBuf::from) else {
        run_in_child(std::thread::current().name().unwrap(), write_race_profiles);
        return;
    };
    let state: Shared = Arc::new(Bridge::default());
    others_write_during(&root, async move {
        profiles::list(&state.runtime).await.unwrap();
    })
    .await;
    fs::write(root.join("tested"), []).unwrap();
}
