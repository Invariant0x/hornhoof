use super::*;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::OsString,
    io::{self, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

thread_local! {
    static ENV: RefCell<BTreeMap<String, OsString>> = const { RefCell::new(BTreeMap::new()) };
}

fn lookup(name: &str) -> Option<OsString> {
    ENV.with(|env| env.borrow().get(name).cloned())
}

fn set(name: &str, value: impl Into<OsString>) {
    ENV.with(|env| env.borrow_mut().insert(name.to_owned(), value.into()));
}

static OPEN: &[Grant] = &[
    Grant {
        name: "own",
        root: Root::Data,
        sub: "owned",
        write: true,
        only: &[],
        fallback: None,
    },
    Grant {
        name: "view",
        root: Root::Data,
        sub: "viewed",
        write: false,
        only: &[],
        fallback: None,
    },
    Grant {
        name: "private",
        root: Root::Private,
        sub: "",
        write: true,
        only: &["identity.pk8", "run"],
        fallback: None,
    },
    Grant {
        name: "hulls",
        root: Root::Hulls,
        sub: "",
        write: false,
        only: &[],
        fallback: None,
    },
    Grant {
        name: "system",
        root: Root::System,
        sub: "canon",
        write: true,
        only: &[],
        fallback: None,
    },
];

fn slice(env: &'static [&'static str]) -> Resources {
    Resources::new("shared/probe", env, OPEN).with_lookup(lookup)
}

/// A fresh data folder with its own environment, removed when dropped.
struct World {
    root: PathBuf,
    _folder: TempDir,
}
impl World {
    fn new() -> Self {
        let folder = Resources::new("shared/probe-world", &[], &[])
            .temp("world")
            .unwrap();
        let root = folder.path().to_owned();
        std::fs::create_dir_all(root.join("data")).unwrap();
        ENV.with(|env| env.borrow_mut().clear());
        set("APP_DATA_DIR", root.join("data"));
        Self {
            root,
            _folder: folder,
        }
    }
    fn data(&self, sub: &str) -> PathBuf {
        self.root.join("data").join(sub)
    }
    fn outside(&self) -> PathBuf {
        let dir = self.root.join("outside");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("secret.txt"), b"secret").unwrap();
        dir
    }
}

/// A world and the slice's own folder in it.
fn world_and_own() -> (World, Dir) {
    let world = World::new();
    let own = slice(&[]).dir("own").unwrap();
    (world, own)
}

/// A world, a folder outside it with a secret, and the slice's own folder.
fn outside_and_own() -> (World, PathBuf, Dir) {
    let (world, own) = world_and_own();
    let outside = world.outside();
    (world, outside, own)
}

/// What was outside the granted folder is as it was.
fn secret_is_intact(outside: &Path) {
    assert_eq!(
        std::fs::read(outside.join("secret.txt")).unwrap(),
        b"secret"
    );
}

fn canonical_temp() -> PathBuf {
    std::fs::canonicalize(std::env::temp_dir()).unwrap()
}

fn refused<T: std::fmt::Debug>(result: io::Result<T>) {
    let error = result.expect_err("must be refused");
    assert_ne!(
        error.kind(),
        io::ErrorKind::NotFound,
        "refused for the right reason, not by chance: {error}"
    );
}

static FALLING: &[Grant] = &[
    Grant {
        name: "agent",
        root: Root::Private,
        sub: "agent-runtime",
        write: true,
        only: &[],
        fallback: Some(Root::Data),
    },
    Grant {
        name: "none",
        root: Root::Private,
        sub: "agent-runtime",
        write: true,
        only: &[],
        fallback: None,
    },
];

/// What a test leaves in `/tmp` at its place (a folder, a file or a link) is removed at the end.
struct Gone(PathBuf);
impl Drop for Gone {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0)
            .or_else(|_| std::fs::remove_file(&self.0))
            .ok();
    }
}

mod attack;
mod disjoint;
mod door;
mod grants;
mod lend;
mod links;
mod lock;
mod machine;
mod paths;
mod roots;
mod short;
