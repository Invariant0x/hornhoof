use super::*;

#[test]
fn the_cores_windows_become_the_pages_and_the_unknown_stays_unknown() {
    let told = json!({"status":"available","windows":[
        {"used_percent":40,"minutes":300,"reset_at":900},
        {"used_percent":"unknown","minutes":10080,"reset_at":"unknown"},
        {"used_percent":7,"minutes":"unknown","window":"monthly","reset_at":"unknown"}]});
    assert_eq!(
        limits(&told).unwrap(),
        json!({"available":true,"windows":[
            {"percent":40,"minutes":300,"reset":900},
            {"percent":7,"minutes":43200}]})
    );
    for (status, said) in [
        ("disconnected", "signed_out"),
        ("no_access", "no_usage"),
        ("limited", "unavailable"),
        ("unknown", "unavailable"),
    ] {
        let why = limits(&json!({"status":status,"windows":[]})).unwrap_err();
        assert_eq!(why["status"], said, "{status}");
    }
}

#[test]
fn a_refusal_by_the_limit_is_the_whole_subscriptions_unless_it_is_one_group() {
    let window = json!({"used_percent":100,"minutes":300,"reset_at":900});
    let one = limits(&json!({"status":"blocked","windows":[window]})).unwrap();
    assert_eq!((&one["spent"], refused_until(&one)), (&json!(true), Some(900)));
    let spend = json!({"status":"blocked","spend_control_reached":true,"windows":[]});
    assert_eq!(limits(&spend).unwrap()["spent"], true);
    let grouped = json!({"status":"blocked","windows":[window],
        "groups":[{"name":"Claude","windows":[window]}]});
    let grouped = limits(&grouped).unwrap();
    assert!(grouped["spent"].is_null());
    assert_eq!(grouped["groups"][0]["windows"][0]["percent"], 100);
}

#[test]
fn claudes_aliases_are_the_models_the_crew_record_names() {
    let told = json!({"status":"unknown","models":[],"aliases":["sonnet","opus"]});
    let listed = models(&told).unwrap();
    assert_eq!(listed["models"][1]["id"], "claude-opus");
    assert_eq!(listed["models"][1]["name"], "Claude Opus");
    assert_eq!(listed["models"][1]["default"], true);
    assert!(models(&json!({"status":"unknown","models":[]})).is_none());
}
