//! A task marked "with code" works in the ship's repository, and the server's git takes the vault's key.
use super::*;
use serde_json::json;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

fn board() -> Value {
    json!({ "items": [
        { "id": "marked", "code": true },
        { "id": "named", "repository": { "departmentId": "d", "repositoryId": "r" } },
        { "id": "plain" },
    ] })
}

fn ship() -> Ship {
    Ship {
        url: "https://example.test/team/ship.git".into(),
        branch: "main".into(),
        entry: "e1".into(),
    }
}

#[test]
fn a_task_with_code_and_no_repository_of_its_own_works_in_the_ships() {
    let target = choose(&board(), "marked", Some(ship())).unwrap();
    assert_eq!(target.url, ship().url);
    assert_eq!(target.base, "main");
    assert_eq!(target.department_id, SHIP);
    assert_eq!(
        choose(&board(), "plain", Some(ship())).unwrap_err().code,
        "no_repository"
    );
    assert_eq!(
        choose(&board(), "absent", Some(ship())).unwrap_err().code,
        "no_task"
    );
}

/// A task that names a repository of a department (an earlier version's) gets no copy.
#[test]
fn a_named_repository_gets_no_copy_and_neither_does_code_without_the_ships() {
    for (task, ship) in [("named", Some(ship())), ("named", None), ("marked", None)] {
        assert_eq!(
            choose(&board(), task, ship).unwrap_err().code,
            "no_repository"
        );
    }
}

#[test]
fn another_address_is_another_mirror() {
    let other = Ship {
        url: "https://example.test/team/other.git".into(),
        ..ship()
    };
    let folder = |s: Ship| choose(&board(), "marked", Some(s)).unwrap().folder;
    assert_ne!(folder(ship()), folder(other));
}

#[test]
fn the_servers_git_is_given_the_key_and_no_other_helper() {
    let mut git = Command::new("git");
    let key = (String::new(), "k'ey $(x)".into());
    super::super::git::with_key(&mut git, "https://example.test/team/ship.git", &key);
    let mut child = git
        .args(["credential", "fill"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"protocol=https\nhost=example.test\n\n")
        .unwrap();
    let said = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    assert!(said.contains("username=x-access-token\n"), "{said}");
    assert!(said.contains("password=k'ey $(x)\n"), "{said}");
}

/// Answers every request with `reply(path)` and keeps what was asked.
fn server(
    reply: impl Fn(&str) -> String + Send + 'static,
) -> (String, std::sync::Arc<std::sync::Mutex<String>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let asked = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let kept = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 8192];
            let got = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..got]).into_owned();
            let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
            kept.lock().unwrap().push_str(&request);
            let head = reply(&path);
            let _ = write!(
                stream,
                "HTTP/1.1 {head}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
    });
    (origin, asked)
}

#[test]
fn a_redirect_to_another_host_is_given_no_key() {
    let asks = |_: &str| "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"r\"".to_owned();
    let (own, to_own) = server(asks);
    let (other, to_other) = server(asks);
    let elsewhere = other.clone();
    let (moved, _) =
        server(move |path| format!("301 Moved Permanently\r\nLocation: {elsewhere}{path}"));
    let key = (String::new(), "secret".to_owned());
    let ask = |url: &str| {
        let mut git = Command::new("git");
        super::super::git::with_key(&mut git, url, &key);
        git.args(["ls-remote", url])
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
    };
    // Its own host gets the key; a host it is sent on to does not.
    ask(&format!("{own}/r.git"));
    assert!(to_own.lock().unwrap().contains("Authorization: Basic"));
    ask(&format!("{moved}/r.git"));
    let seen = to_other.lock().unwrap();
    assert!(!seen.is_empty(), "the redirect was not followed");
    assert!(!seen.contains("Authorization"), "{seen}");
}
