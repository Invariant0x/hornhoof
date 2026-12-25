use super::*;

#[test]
fn unknown_operations_and_malformed_input_are_refused_before_any_write() {
    let crew = documents::crew_principal("m0", "Mira");
    for (op, input, wanted) in [
        ("paint", json!({}), OperationError::UnknownOperation),
        (
            "revert",
            json!({"code": 2, "from": null}),
            OperationError::Invalid("pose"),
        ),
        ("crew_move", json!({}), OperationError::Invalid("code")),
        (
            "crew_move",
            json!({"code": 2, "room": 1, "x": 1.0, "turn": 0}),
            OperationError::Invalid("y"),
        ),
        ("pieces", json!({}), OperationError::Invalid("room")),
    ] {
        assert_eq!(handle(&crew, op, input), Err(wanted), "{op}");
    }
}
