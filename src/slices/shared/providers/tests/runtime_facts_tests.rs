use super::*;

#[test]
fn a_setting_is_named_as_one_and_auto_without_any_stays_empty() {
    // A setting has no `via` or time; "auto" with nothing reported has no field at all.
    assert_eq!(
        RuntimeFacts::default()
            .or_setting(Some("sonnet"), None)
            .to_json(),
        json!({"model":"sonnet","modelSource":"setting"})
    );
    assert_eq!(
        RuntimeFacts::default().or_setting(None, None).to_json(),
        json!({})
    );
}
