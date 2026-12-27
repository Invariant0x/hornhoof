//! PORT A1.2: the app-server's socket is accepted only as a socket of its own in its own folder, or as the
//! codex daemon's standard link `<daemon>/<64 hex>` (a socket, ours, mode 0600). The daemon here is a test
//! folder of its own: the fixed `/tmp/codex-daemon-<euid>` may belong to a real codex and is never touched.
//! A socket of another user needs root to make, so that refusal has no test; the check is in the code.
use super::*;
use std::{
    fs,
    os::unix::{
        fs::{PermissionsExt, symlink},
        net::UnixListener,
    },
    path::Path,
};

/// The server's own sockets' folder, a daemon folder and a third folder, all short enough for a socket
/// name of 64 bytes; and this user's uid.
struct Fixture {
    own: TempDir,
    daemon: TempDir,
    elsewhere: TempDir,
    uid: u32,
    _sockets: Vec<UnixListener>,
}

impl Fixture {
    fn new() -> Self {
        let granted = resources();
        let own = granted.temp_short("own").unwrap();
        let uid = own.stat("").unwrap().uid;
        Fixture {
            own,
            daemon: granted.temp_short("dmn").unwrap(),
            elsewhere: granted.temp_short("else").unwrap(),
            uid,
            _sockets: vec![],
        }
    }
    /// A listening socket at `path` with `mode`.
    fn socket(&mut self, path: &Path, mode: u32) -> PathBuf {
        self._sockets.push(UnixListener::bind(path).unwrap());
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        path.to_path_buf()
    }
    /// The server's `app.sock` is a link to `to`.
    fn link(&self, to: &Path) {
        symlink(to, self.own.path().join("app.sock")).unwrap();
    }
    fn checked(&self) -> Option<(PathBuf, u32)> {
        let daemon = || self.daemon.try_clone().ok();
        checked_socket(&self.own, "app.sock", &daemon)
    }
}

fn hex(c: char) -> String {
    c.to_string().repeat(64)
}

#[test]
fn a_socket_of_its_own_in_its_own_folder_is_accepted() {
    let mut f = Fixture::new();
    let sock = f.socket(&f.own.path().join("app.sock"), 0o600);
    assert_eq!(f.checked(), Some((sock, f.uid)));
}

#[test]
fn the_daemons_standard_link_is_followed_to_the_daemons_socket() {
    let mut f = Fixture::new();
    let target = f.socket(&f.daemon.path().join(hex('a')), 0o600);
    f.link(&target);
    assert_eq!(f.checked(), Some((target, f.uid)));
}

#[test]
fn a_link_out_of_the_daemons_folder_is_refused() {
    let mut f = Fixture::new();
    let target = f.socket(&f.elsewhere.path().join(hex('a')), 0o600);
    f.link(&target);
    assert_eq!(f.checked(), None);
}

#[test]
fn a_link_to_a_name_that_is_not_64_hex_is_refused() {
    let mut f = Fixture::new();
    let target = f.socket(&f.daemon.path().join("app.sock"), 0o600);
    f.link(&target);
    assert_eq!(f.checked(), None);
}

#[test]
fn a_link_to_what_is_not_a_socket_is_refused() {
    let f = Fixture::new();
    let target = f.daemon.path().join(hex('b'));
    fs::write(&target, "not a socket").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    f.link(&target);
    assert_eq!(f.checked(), None);
}

#[test]
fn a_link_to_a_socket_others_may_use_is_refused() {
    let mut f = Fixture::new();
    let target = f.socket(&f.daemon.path().join(hex('c')), 0o660);
    f.link(&target);
    assert_eq!(f.checked(), None);
}

// ── A task line's socket (Mac, 21.12): the server of a task's line listens in the line's home ──────────
// `<socket_dir>/home/app.sock`; it is looked for in that home, held as a folder opened without following a
// link, never by path and never at the root. Every level is checked: the root and the home are folders of
// this user, mode 0700, never links.

/// A line's sockets' folder with its home, both 0700, short enough for a socket below the home.
fn line_root() -> TempDir {
    let root = resources().temp_short("line").unwrap();
    root.create_dir_all(LINE_HOME, 0o700).unwrap();
    root
}

fn none() -> Option<Dir> {
    None
}

#[test]
fn the_line_without_a_task_finds_its_socket_at_the_root_as_before() {
    let root = line_root();
    let uid = root.stat("").unwrap().uid;
    let sock = root.path().join("app.sock");
    let _served = UnixListener::bind(&sock).unwrap();
    assert_eq!(server_socket(&root, &none), Some((sock, uid)));
}

#[test]
fn a_sockets_folder_open_to_others_is_refused() {
    let root = line_root();
    let _served = UnixListener::bind(root.path().join("app.sock")).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(server_socket(&root, &none), None);
}

/// The server on the socket must be this user's, proven: a peer whose credentials cannot be read is
/// refused like a peer of another user (fail closed), and only this user's own is accepted.
#[test]
fn a_peer_whose_credentials_cannot_be_read_is_refused() {
    let uid = resources()
        .temp_short("peer")
        .unwrap()
        .stat("")
        .unwrap()
        .uid;
    let unreadable = std::io::Error::other("no credentials");
    assert!(!peer_ok(Err(unreadable), uid));
    assert!(!peer_ok(Ok(uid.wrapping_add(1)), uid));
    assert!(peer_ok(Ok(uid), uid));
}
