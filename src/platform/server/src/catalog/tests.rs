use super::*;
use app_core::access::Principal;
use serde_json::{Value, json};

fn rule(_: &Principal, _: &Value, next: Value) -> Result<crate::documents::Change, &'static str> {
    Ok(crate::documents::Change::set(next))
}
fn first(_: &Value, _: &str) -> Result<String, &'static str> {
    Ok("first".into())
}
fn second(_: &Value, _: &str) -> Result<String, &'static str> {
    Ok("second".into())
}
fn echo(_: &Principal, op: &str, input: Value) -> Result<Value, crate::operations::OperationError> {
    Ok(json!({ "op": op, "input": input }))
}

#[test]
fn answers_by_public_id_and_keeps_discovery_order() {
    let catalog = Catalog::new(
        vec![("shared/a", rule)],
        vec![("shared/a", first), ("directions/ship/b", second)],
        vec![(
            "shared/a",
            Service::new(echo, r#"{"show":{"callers":["shared/b"]}}"#),
        )],
    );
    assert_eq!(catalog.document_rule("shared/a").unwrap().0, "shared/a");
    assert!(catalog.document_rule("shared/missing").is_none());
    assert!(catalog.instruction_compiler("directions/ship/b").is_some());
    let order: Vec<_> = catalog
        .instruction_compilers()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(order, ["shared/a", "directions/ship/b"]);
    assert!(catalog.operation_service("shared/a").is_some());
    assert!(catalog.operation_service("shared/b").is_none());
}
