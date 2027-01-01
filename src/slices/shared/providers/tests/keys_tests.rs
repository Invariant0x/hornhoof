use super::*;

#[test]
fn f45_01_endpoint_policy_normalization_and_ssrf_blocks() {
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    for public in ["8.8.8.8", "2606:4700::1111"] {
        assert!(permitted(ip(public), false), "{public}");
        assert!(!permitted(ip(public), true), "{public}");
    }
    for lan in ["10.1.2.3", "192.168.1.5", "172.16.0.9", "fd00::1"] {
        assert!(permitted(ip(lan), true), "{lan}");
        assert!(!permitted(ip(lan), false), "{lan}");
    }
    for never in [
        "127.0.0.1",
        "::1",
        "0.0.0.0",
        "169.254.169.254",
        "fe80::1",
        "224.0.0.1",
        "255.255.255.255",
        "::ffff:127.0.0.1",
    ] {
        assert!(!permitted(ip(never), true), "{never}");
        assert!(!permitted(ip(never), false), "{never}");
    }
    for special in ["100.64.0.1", "198.18.0.1", "2001:db8::1", "::ffff:10.0.0.1"] {
        assert!(!permitted(ip(special), false), "{special}");
    }
    for bad in [
        "http://api.example.com/v1",
        "https://user@api.example.com/v1",
        "https://api.example.com/v1?key=1",
        "https://10.0.0.1/v1",
        "https://169.254.169.254/v1",
        "https://localhost/v1",
        "https://127.0.0.1/v1",
        "ftp://api.example.com",
        "not an address",
    ] {
        assert!(address(bad, false).is_err(), "{bad}");
    }
    assert!(address("https://8.8.8.8/v1", false).is_ok());
    // This computer by its own plain names, and only for a local model.
    for own in ["http://localhost:11434/v1", "http://127.0.0.1:8080", "http://[::1]:8080"] {
        assert_eq!(address(own, true), Ok(None), "{own}");
    }
    for disguised in ["http://2130706433/v1", "http://127.1/v1"] {
        assert!(address(disguised, true).is_err(), "{disguised}");
    }
}

#[tokio::test]
async fn each_kind_is_asked_of_the_core_in_its_own_words() {
    let sent = |kind: &'static str, body: Value| async move { request(kind, &body).await };
    assert_eq!(
        sent("api", json!({"key":"k"})).await.unwrap(),
        json!({"provider":"custom","endpoint":OPENAI,"model":"gpt-5","api_key":"k"})
    );
    assert_eq!(
        sent("codex_api", json!({"key":"k"})).await.unwrap(),
        json!({"provider":"openai","api_key":"k"})
    );
    let local = json!({"protocol":"openai","baseUrl":"http://localhost:11434/v1","model":"llama"});
    let told = sent("local_model", local.clone()).await.unwrap();
    assert_eq!(told["protocol"], "openai");
    assert_eq!((&told["provider"], told.get("api_key")), (&json!("local"), None));
    let mut with_key = local.clone();
    with_key["key"] = json!("k");
    let told = sent("local_model", with_key).await.unwrap();
    assert_eq!((&told["provider"], &told["api_key"]), (&json!("local"), &json!("k")));
    // A private address is a local model's too, by http as it was typed.
    let lan = json!({"protocol":"openai","baseUrl":"http://192.168.1.5:8080/v1","model":"m"});
    assert_eq!(sent("local_model", lan).await.unwrap()["endpoint"], "http://192.168.1.5:8080/v1");
    for (typed, inside) in [
        ("http://localhost:11434/v1", "http://host.docker.internal:11434/v1"),
        ("http://127.0.0.1:8080", "http://host.docker.internal:8080"),
        ("http://[::1]:8080/", "http://host.docker.internal:8080"),
        ("http://192.168.1.5:8080/v1", "http://192.168.1.5:8080/v1"),
    ] {
        assert_eq!(from_inside(typed, true), inside);
        assert_eq!(from_inside(typed, false), typed);
    }
    for (kind, body) in [
        ("glm", json!({"key":"k","model":"other"})),
        ("api", json!({})),
        ("codex_api", json!({})),
        ("codex_api", json!({"key":"k","model":"other"})),
        ("custom_api", local.clone()),
        ("local_model", json!({"protocol":"openai","baseUrl":"https://10.0.0.1","model":""})),
    ] {
        let (status, _) = sent(kind, body).await.unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
    }
    // The address goes as it was typed: the core appends the path of the protocol.
    for (kind, url, provider) in [
        ("local_model", "http://localhost:8080", "local"),
        ("custom_api", "https://8.8.8.8/api", "custom"),
    ] {
        let mut anthropic = json!({"protocol":"anthropic","baseUrl":url,"model":"m"});
        if provider == "custom" {
            anthropic["key"] = json!("k");
        }
        // Tests run in a container too.
        let inside = super::super::super::resources().in_container();
        let address = from_inside(url, inside);
        let told = sent(kind, anthropic).await.unwrap();
        assert_eq!(
            (&told["provider"], &told["endpoint"], &told["protocol"]),
            (&json!(provider), &json!(address), &json!("anthropic"))
        );
    }
    let mut unknown = local;
    unknown["protocol"] = json!("responses");
    let (status, _) = sent("local_model", unknown).await.unwrap_err();
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
