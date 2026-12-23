//! F07 10: the header of a check run, parsed strictly.
use super::*;
use serde_json::{Value, json};

fn good() -> Value {
    json!({
        "run": "a1".repeat(16),
        "commit": "b2".repeat(20),
        "image": format!("sha256:{}", "c3".repeat(32)),
        "argv": ["sh", "run-tests.sh"],
        "timeout": 120
    })
}

fn line(value: &Value) -> String {
    value.to_string()
}

#[test]
fn the_line_the_server_prints_is_a_run() {
    let head = parse(&line(&good())).unwrap();
    assert_eq!(head.run, "a1".repeat(16));
    assert_eq!(head.commit, "b2".repeat(20));
    assert_eq!(head.image, format!("sha256:{}", "c3".repeat(32)));
    assert_eq!(head.argv, ["sh", "run-tests.sh"]);
    assert_eq!(head.timeout, 120);
    // A 64-digit commit (sha256 repositories) and the limits of the contract are runs too.
    let mut edge = good();
    edge["commit"] = json!("d4".repeat(32));
    edge["timeout"] = json!(900);
    edge["argv"] = json!(vec!["x".repeat(256); 32]);
    assert!(parse(&line(&edge)).is_ok());
    edge["timeout"] = json!(1);
    edge["argv"] = json!(["é".repeat(256)]);
    assert!(parse(&line(&edge)).is_ok(), "256 characters, not bytes");
}

#[test]
fn anything_else_is_no_run() {
    for (name, key, value) in [
        ("run upper", "run", json!("A1".repeat(16))),
        ("run short", "run", json!("a1".repeat(15))),
        ("run long", "run", json!("a1".repeat(17))),
        ("run not text", "run", json!(5)),
        ("commit short", "commit", json!("b2".repeat(19))),
        (
            "commit 41",
            "commit",
            json!(format!("{}f", "b2".repeat(20))),
        ),
        ("commit upper", "commit", json!("B2".repeat(20))),
        ("commit not hex", "commit", json!("zz".repeat(20))),
        ("image tag", "image", json!("alpine:3")),
        ("image no prefix", "image", json!("c3".repeat(32))),
        (
            "image upper",
            "image",
            json!(format!("sha256:{}", "C3".repeat(32))),
        ),
        (
            "image short",
            "image",
            json!(format!("sha256:{}", "c3".repeat(31))),
        ),
        (
            "image of a name",
            "image",
            json!(format!("alpine@sha256:{}", "c3".repeat(32))),
        ),
        ("argv empty", "argv", json!([])),
        ("argv 33", "argv", json!(vec!["x"; 33])),
        ("argv empty word", "argv", json!(["sh", ""])),
        ("argv long word", "argv", json!(["x".repeat(257)])),
        ("argv control", "argv", json!(["sh", "a\u{0}b"])),
        ("argv newline", "argv", json!(["sh", "a\nb"])),
        ("argv c1", "argv", json!(["sh", "a\u{85}b"])),
        ("argv not text", "argv", json!(["sh", 1])),
        ("argv a string", "argv", json!("sh run-tests.sh")),
        ("timeout 0", "timeout", json!(0)),
        ("timeout 901", "timeout", json!(901)),
        ("timeout negative", "timeout", json!(-1)),
        ("timeout fraction", "timeout", json!(1.5)),
        ("timeout text", "timeout", json!("5")),
        ("timeout null", "timeout", Value::Null),
    ] {
        let mut changed = good();
        changed[key] = value;
        assert!(parse(&line(&changed)).is_err(), "{name}");
    }
}

#[test]
fn a_key_missing_or_added_and_a_line_that_is_not_one_object_are_no_run() {
    for key in ["run", "commit", "image", "argv", "timeout"] {
        let mut without = good();
        without.as_object_mut().unwrap().remove(key);
        assert!(parse(&line(&without)).is_err(), "without {key}");
    }
    for extra in ["note", "stdout", "path", "token"] {
        let mut more = good();
        more[extra] = json!("x");
        assert!(parse(&line(&more)).is_err(), "with {extra}");
    }
    let one = line(&good());
    for text in [
        "",
        "null",
        "[]",
        "\"run\"",
        "{",
        &format!("{one} {one}"),
        &format!("{one}\n{one}"),
        &format!("{one}x"),
        &format!("x{one}"),
    ] {
        assert!(parse(text).is_err(), "{text:?}");
    }
}

#[test]
fn nothing_of_the_line_is_echoed_in_the_refusal() {
    let mut odd = good();
    odd["argv"] = json!(["sh", "Секрет <b>"]);
    odd["image"] = json!("Секрет <b>");
    let said = parse(&line(&odd)).unwrap_err();
    assert!(!said.contains("Секрет") && !said.contains("<b>"), "{said}");
}
