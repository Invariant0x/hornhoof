use super::*;

const TOKEN: &str = "sk-ant-oat01-abcdefghijklmnopqrstuvwxyz_-0123456789";

#[test]
fn a_token_is_read_whole_off_the_screen_wrapped_or_not() {
    let (head, tail) = TOKEN.split_at(30);
    for screen in [
        format!("Your OAuth token:\n\n{TOKEN}\n\nStore this token securely.\n"),
        format!("Your OAuth token:\n  {head}\n  {tail}\n\nStore this token securely.\n"),
        format!("export CLAUDE_CODE_OAUTH_TOKEN={TOKEN} now\nStore\n"),
    ] {
        assert_eq!(token_in(&screen).as_deref(), Some(TOKEN), "{screen}");
    }
    assert_eq!(token_in("Paste code here if prompted >"), None);
    assert_eq!(token_in("sk-ant-oat01-short\n"), None);
    assert_eq!(ended("text\nHH-END 1\n"), Some("1"));
    assert_eq!(ended("Paste code here"), None);
}
