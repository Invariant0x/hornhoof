//! What a slice's `contract/operations.json` may say about the operations that return a folder. The build reads
//! it through this file (as it does `resources/rules.rs`), and the platform tests check it here.
//!
//! An operation with `"returns": "dir"` hands the caller a folder lent from the owner's own grant: the owner then
//! has `pub(super) fn open` in its `logic/operations.rs`, and the host registers it. Any non-JSON alternative value of
//! `returns` is refused, and so is `"dir"` without that file: nothing is registered by guess.

/// Whether the owner offers an operation that returns a folder, or why its contract is refused.
/// `contract` is the text of `contract/operations.json` when the slice has one; `has_operations_file` says
/// whether `logic/operations.rs` (where `open` lives) is there.
pub fn returns_dir(
    id: &str,
    contract: Option<&str>,
    has_operations_file: bool,
) -> Result<bool, String> {
    let Some(text) = contract else {
        return Ok(false);
    };
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("{id}: contract/operations.json is not JSON: {e}"))?;
    let Some(operations) = value.as_object() else {
        return Err(format!(
            "{id}: contract/operations.json must be an object of operations"
        ));
    };
    let mut lends = None;
    for (op, definition) in operations {
        let Some(definition) = definition.as_object() else {
            return Err(format!("{id}: operation {op} must be an object"));
        };
        match definition.get("returns") {
            None => {}
            Some(value) if value == "json" => {}
            Some(value) if value == "dir" => lends = lends.or(Some(op)),
            Some(other) => {
                return Err(format!(
                    "{id}: operation {op}: unsupported `returns` value {other}"
                ));
            }
        }
    }
    match lends {
        Some(op) if !has_operations_file => Err(format!(
            "{id}: operation {op} returns \"dir\", but logic/operations.rs (with `open`) is missing"
        )),
        found => Ok(found.is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = r#"{"open_copy": {"caller": "x", "returns": "dir"}}"#;

    fn refused(contract: &str, file: bool, mentions: &[&str]) {
        let error = returns_dir("shared/o", Some(contract), file).expect_err(contract);
        for word in mentions {
            assert!(error.contains(word), "{error} lacks {word}");
        }
    }

    #[test]
    fn a_slice_without_a_contract_or_without_returns_does_not_lend() {
        assert_eq!(returns_dir("shared/o", None, true), Ok(false));
        assert_eq!(returns_dir("shared/o", None, false), Ok(false));
        assert_eq!(returns_dir("shared/o", Some("{}"), false), Ok(false));
        let plain = r#"{"a": {"caller": "x"}, "b": {"output": {}}}"#;
        assert_eq!(returns_dir("shared/o", Some(plain), true), Ok(false));
    }

    #[test]
    fn one_operation_that_returns_a_folder_is_enough() {
        assert_eq!(returns_dir("shared/o", Some(DIR), true), Ok(true));
        let mixed = r#"{"a": {"caller": "x"}, "open_copy": {"returns": "dir"}}"#;
        assert_eq!(returns_dir("shared/o", Some(mixed), true), Ok(true));
    }

    #[test]
    fn returns_deeper_than_the_operation_itself_does_not_count() {
        let deep = r#"{"open_copy": {"output": {"returns": "dir"}, "input": {"returns": 5}}}"#;
        assert_eq!(returns_dir("shared/o", Some(deep), false), Ok(false));
    }

    #[test]
    fn a_folder_without_logic_operations_rs_is_refused() {
        refused(DIR, false, &["shared/o", "operations.rs", "open_copy"]);
    }

    #[test]
    fn any_other_value_of_returns_is_refused() {
        for value in [
            r#""file""#,
            r#""Dir""#,
            r#""""#,
            "5",
            "null",
            "true",
            r#"["dir"]"#,
        ] {
            let contract = format!(r#"{{"open_copy": {{"returns": {value}}}}}"#);
            refused(&contract, true, &["shared/o", "open_copy", "returns"]);
        }
    }

    #[test]
    fn a_contract_that_is_not_the_expected_shape_is_refused() {
        refused("not json", true, &["shared/o"]);
        refused("[1]", true, &["shared/o"]);
        refused(r#"{"open_copy": "dir"}"#, true, &["shared/o", "open_copy"]);
    }
}
