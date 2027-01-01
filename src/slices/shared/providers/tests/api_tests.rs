use super::*;
use axum::http::HeaderValue;

fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.append(*name, HeaderValue::from_static(value));
    }
    map
}

#[test]
fn requires_bridge_header() {
    assert!(check(&headers(&[("host", "127.0.0.1:3000")]), false).is_err());
    assert!(
        check(
            &headers(&[("host", "127.0.0.1:3000"), ("x-hornhoof", "other")]),
            false
        )
        .is_err()
    );
    assert!(
        check(
            &headers(&[("host", "127.0.0.1:3000"), ("x-hornhoof", "bridge")]),
            false
        )
        .is_ok()
    );
}

#[test]
fn requires_local_host() {
    for host in ["127.0.0.1", "localhost:5173", "[::1]:8080", "LOCALHOST"] {
        let map = headers(&[("host", host), ("x-hornhoof", "bridge")]);
        assert!(check(&map, false).is_ok(), "{host}");
    }
    for host in [
        "evil.com",
        "localhost.evil.com",
        "127.0.0.1.nip.io",
        "localhost:",
        "[::1]x",
        "10.0.0.1:80",
    ] {
        let map = headers(&[("host", host), ("x-hornhoof", "bridge")]);
        assert!(check(&map, false).is_err(), "{host}");
    }
    assert!(check(&headers(&[("x-hornhoof", "bridge")]), false).is_err());
    // Through the published address the platform's gate is the one that matches Host.
    let outside = headers(&[("host", "ship.example"), ("x-hornhoof", "bridge")]);
    assert!(check(&outside, true).is_ok() && check(&outside, false).is_err());
}

#[test]
fn origin_must_match_host() {
    let vite = headers(&[
        ("host", "localhost:5173"),
        ("origin", "http://localhost:5173"),
        ("x-hornhoof", "bridge"),
    ]);
    assert!(check(&vite, false).is_ok());
    let foreign = headers(&[
        ("host", "localhost:5173"),
        ("origin", "http://evil.com"),
        ("x-hornhoof", "bridge"),
    ]);
    assert!(check(&foreign, false).is_err());
    let null = headers(&[
        ("host", "127.0.0.1:3000"),
        ("origin", "null"),
        ("x-hornhoof", "bridge"),
    ]);
    assert!(check(&null, false).is_err());
}

#[test]
fn rates_need_one_explicit_profile() {
    assert_eq!(
        rate_profile(&headers(&[("x-hornhoof-profile", "main")])),
        Some("main")
    );
    assert_eq!(
        rate_profile(&headers(&[("x-hornhoof-profile", "paf1")])),
        Some("paf1")
    );
    assert!(rate_profile(&headers(&[])).is_none());
    assert!(rate_profile(&headers(&[("x-hornhoof-profile", "../main")])).is_none());
    assert!(
        rate_profile(&headers(&[
            ("x-hornhoof-profile", "p1"),
            ("x-hornhoof-profile", "p2")
        ]))
        .is_none()
    );
}

#[tokio::test]
async fn json_bytes_have_a_bound() {
    let payload = json!({"name":"🚀".repeat(MAX_BODY / 4)}).to_string();
    let response = read_object(Body::from(payload)).await.unwrap_err();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

/// The operation `limits` of another slice answers what the `rates` route answers.
#[test]
fn another_slice_is_told_the_limits_the_page_is_told() {
    if !fake_core::alone() {
        return;
    }
    let stand = fake_core::Stand::default();
    stand.set().limits = json!({"status":"available","windows":[{"used_percent":40,"minutes":300}]});
    let looks = looks::Looks::new(stand.core());
    let told = limits_in(looks.clone(), "pa1").unwrap();
    assert_eq!(told["windows"][0]["percent"], 40);
    assert_eq!(aicore::wait(looks.limits("pa1")), Some(told));
    assert_eq!(stand.bodies("subscription.limits").len(), 1);
}
