use super::*;

#[test]
fn the_captain_is_told_of_once_when_the_first_officer_is_first_there() {
    let captain = ("u1".to_owned(), "Ana".to_owned());
    let people = json!({ "firstOfficer": "mira", "members": [{ "id": "u1", "kind": "human" }] });
    let crew = json!({ "firstOfficer": "mira", "members": [{ "id": "mira", "kind": "agent" }] });
    for before in [&Value::Null, &people] {
        let told = letter(before, &crew, &captain).unwrap();
        assert_eq!(told["to"], "mira");
        assert_eq!(told["id"], "aboard-u1");
    }
    assert_eq!(letter(&crew, &crew, &captain), None);
    assert_eq!(letter(&Value::Null, &people, &captain), None);
}

#[test]
fn a_letter_the_mailbox_could_not_take_is_sent_again() {
    let sends = std::cell::Cell::new(0);
    until_taken(Duration::from_millis(1), || {
        sends.set(sends.get() + 1);
        match sends.get() {
            1 => Err(OperationError::Internal),
            _ => Ok(Value::Null),
        }
    });
    assert_eq!(sends.get(), 2);
}
