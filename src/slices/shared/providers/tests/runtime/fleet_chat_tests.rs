//! F69 P3: the point a fleet machine's line is given is its own relay on this machine, read as the address it is
//! (loopback, plain http, a port and nothing else) and kept so in a container too.
use super::super::endpoint::{Endpoint, HostMode, Protocol, host_mode_for};
use super::super::filters::Secret;
use super::super::store::{Roots, Store};
use super::super::{Runtime, Target, endpoint, resources};
use super::*;
use serde_json::{Value, json};

const TOKEN: &str = "fleet-token-0123456789";

fn named(endpoint: &str) -> Value {
    json!({
        "endpoint": endpoint, "token": TOKEN, "kind": "api",
        "protocol": "openai", "model": "fleet-model",
    })
}

#[test]
fn only_the_loopback_of_this_machine_is_a_point() {
    for (given, kept) in [
        ("http://127.0.0.1:4711", "http://127.0.0.1:4711"),
        ("http://[::1]:4711", "http://[::1]:4711"),
        ("http://127.0.0.1:4711/", "http://127.0.0.1:4711"),
    ] {
        let point = point(&named(given)).unwrap_or_else(|code| panic!("{given}: {code}"));
        assert_eq!(point.endpoint.base_url, kept, "{given}");
        assert_eq!(point.endpoint.key.as_str(), TOKEN);
        assert_eq!(point.endpoint.model, "fleet-model");
        assert_eq!(point.endpoint.protocol, Protocol::OpenAi);
    }
    for refused in [
        "http://localhost:4711",
        "http://10.0.0.5:4711",
        "http://192.168.1.2:4711",
        "http://127.0.0.2:4711",
        "http://0.0.0.0:4711",
        "http://[::2]:4711",
        "http://127.0.0.1.example.com:4711",
        "https://127.0.0.1:4711",
        "http://user:secret@127.0.0.1:4711",
        "http://127.0.0.1:4711/v1",
        "http://127.0.0.1:4711?x=1",
        "http://127.0.0.1:4711#top",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.1:4711",
        "127.0.0.1:4711",
        "",
    ] {
        assert_eq!(
            point(&named(refused)).err(),
            Some(StatusCode::BAD_REQUEST),
            "{refused}"
        );
    }
    // Not a kind of line OpenCode runs, not a protocol, no token, or a model that is no name.
    for (field, value) in [
        ("kind", json!("plan")),
        ("kind", json!(7)),
        ("protocol", json!("grpc")),
        ("token", json!("")),
        ("token", json!("two words")),
        ("model", json!("")),
        ("model", json!("a\nb")),
    ] {
        let mut runtime = named("http://127.0.0.1:4711");
        runtime[field] = value.clone();
        assert_eq!(
            point(&runtime).err(),
            Some(StatusCode::BAD_REQUEST),
            "{field}: {value}"
        );
    }
    assert_eq!(point(&json!(null)).err(), Some(StatusCode::BAD_REQUEST));
}

/// F69 4C.5: `session` is optional (absent or `null` is none) and a name when given: 1 to 128 letters, digits, `-`
/// and `_`; anything else is no point. The same point with another session is not refused for it.
#[test]
fn a_session_is_a_name_of_letters_digits_dash_and_underscore() {
    let with = |session: Value| {
        let mut runtime = named("http://127.0.0.1:4711");
        runtime["session"] = session;
        point(&runtime)
    };
    assert!(point(&named("http://127.0.0.1:4711")).is_ok());
    for given in [
        json!("s1"),
        json!("Task_7-b"),
        json!("0"),
        json!("a".repeat(128)),
        json!(null),
    ] {
        assert!(with(given.clone()).is_ok(), "{given}");
    }
    for refused in [
        json!(""),
        json!("a".repeat(129)),
        json!("a b"),
        json!("a/b"),
        json!("../x"),
        json!("a.b"),
        json!("сеанс"),
        json!("a\nb"),
        json!(7),
        json!(true),
        json!(["s1"]),
        json!({"name": "s1"}),
    ] {
        assert_eq!(
            with(refused.clone()).err(),
            Some(StatusCode::BAD_REQUEST),
            "{refused}"
        );
    }
}

/// The platform finds out that the server is in a container and `normalize` then reads every local address as
/// the host's (`host.docker.internal`). A fleet machine's relay is in the very process of this installation: its
/// loopback is its own, so its runtime reads addresses as a native host does, in a container too.
#[tokio::test]
async fn in_a_container_the_fleet_point_stays_on_loopback() {
    assert_eq!(host_mode_for(true, true), HostMode::Container);
    let base = resources().temp("fleet-mode").unwrap();
    let rt = Runtime::over(&base).unwrap();
    assert_eq!(rt.mode(), HostMode::Native);
    let ep = Endpoint {
        model: "fleet-model".into(),
        protocol: Protocol::OpenAi,
        base_url: "http://127.0.0.1:4711".into(),
        key: Secret::new(TOKEN.into()),
        revision: String::new(),
        served: String::new(),
    };
    let id = "p0123456789abcdef0123";
    let target = Target {
        id: id.into(),
        kind: "local_model".into(),
        home: base
            .path()
            .join("private/provider")
            .join("local_model")
            .join(id),
    };
    let read_in = |mode| {
        let store = Store::open_with(Roots::under(&base).unwrap(), mode).unwrap();
        let loc = store.location(&target, "mira").unwrap();
        store.save(&loc, &ep).unwrap();
        store.read(&loc, false).unwrap().base_url
    };
    assert_eq!(read_in(rt.mode()), "http://127.0.0.1:4711");
    // What a container's reading does to a local point, so the check above is one.
    assert!(read_in(HostMode::Container).contains("host.docker.internal"));
    // And the client of the runtime reaches the loopback; a container's would refuse it.
    assert!(rt.upstream(&ep, true).await.is_ok());
    assert!(
        endpoint::client_for(&ep, true, HostMode::Container)
            .await
            .is_err()
    );
}
