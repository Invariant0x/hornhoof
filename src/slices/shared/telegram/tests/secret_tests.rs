//! The bot token lives only in the slice's own private folder, the one `resources.json` grants (A1).

use super::live::{read_secret, write_secret};

const SECRET: &str = "secret.json";

#[test]
fn the_bot_secret_is_granted_only_as_the_slices_own_private_folder() {
    let grants = super::super::granted().grants();
    assert_eq!(grants.len(), 1, "{grants:?}");
    let secret = &grants[0];
    assert_eq!(
        (
            secret.name,
            format!("{:?}", secret.root),
            secret.sub,
            secret.write
        ),
        ("secret", "OwnPrivate".to_owned(), "", true)
    );
    assert!(secret.fallback.is_none(), "the token never goes to data");
    assert!(secret.only.is_empty());
}

#[test]
fn the_token_is_written_closed_and_read_back() {
    let temp = super::super::granted().temp("tgsecret").unwrap();
    let dir = temp.try_clone().unwrap();
    assert_eq!(read_secret(&dir), None, "nothing stored yet");
    write_secret(&dir, Some("123456:secret-part")).unwrap();
    assert_eq!(read_secret(&dir).as_deref(), Some("123456:secret-part"));
    assert_eq!(dir.stat(SECRET).unwrap().mode & 0o777, 0o600);
    write_secret(&dir, None).unwrap();
    assert_eq!(read_secret(&dir), None, "a removed bot leaves no token");
}

#[test]
fn a_secret_file_larger_than_the_old_quota_is_not_read() {
    let temp = super::super::granted().temp("tgsecret").unwrap();
    let dir = temp.try_clone().unwrap();
    let padding = "x".repeat(64 * 1024);
    let big = format!(r#"{{"token":"123456:secret-part","pad":"{padding}"}}"#);
    dir.write(SECRET, big.as_bytes(), 0o600).unwrap();
    assert_eq!(read_secret(&dir), None);
}
