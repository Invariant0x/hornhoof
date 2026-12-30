use super::super::fake_core::Stand;
use super::*;

#[tokio::test]
async fn a_program_that_is_not_here_is_brought_once_and_a_failure_is_told_once() {
    let stand = Stand::default();
    let core = stand.core();
    let mut coming = Coming::default();
    let told = json!({"status":"fetching","client":"claude","version":"2.1.355"});
    stand.set().client = "missing";
    stand.set().refuse = Some(("client.update", "network_error"));
    assert_eq!(coming.wait(&core, "claude").await.unwrap(), Some(told.clone()));
    // It is on its way: asked again, the page hears the same and nothing begins a second time.
    assert_eq!(coming.wait(&core, "claude").await.unwrap(), Some(told.clone()));
    tokio::task::yield_now().await;
    assert_eq!(stand.bodies("client.update").len(), 1);
    let failed = coming.wait(&core, "claude").await.unwrap_err();
    assert_eq!(failed.code, Some(FAILED));

    stand.set().refuse = None;
    assert_eq!(coming.wait(&core, "claude").await.unwrap(), Some(told));
    tokio::task::yield_now().await;
    stand.set().client = "ready";
    assert_eq!(coming.wait(&core, "claude").await.unwrap(), None);
    assert_eq!(coming.wait(&core, "claude").await.unwrap(), None);
    assert_eq!(stand.bodies("client.update").len(), 2);
}

#[tokio::test]
async fn the_page_sees_the_version_in_use_and_what_is_coming() {
    let stand = Stand::default();
    for (status, state, in_use) in [
        ("ready", "current", Some("2.1.355")),
        ("unchecked", "current", Some("2.1.355")),
        ("missing", "current", None),
        ("verifying", "downloading", None),
        ("failed", "failed", None),
    ] {
        stand.set().client = status;
        let told = versions(&stand.core()).await.unwrap();
        let rows = told["clients"].as_array().unwrap();
        assert_eq!((rows.len(), rows[0]["client"].as_str()), (5, Some("claude")));
        assert_eq!((rows[0]["state"].as_str(), rows[0]["inUse"].as_str()), (Some(state), in_use));
        assert_eq!(rows[0]["error"].is_string(), state == "failed");
    }
}
