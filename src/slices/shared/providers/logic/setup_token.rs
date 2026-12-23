//! F45: `claude setup-token`, the sign-in that gives a token for a year. It asks for a terminal, so it runs in a
//! private tmux pane nobody watches; only its sign-in link and, at the end, its token are read off the screen.
//! Neither the screen nor the token is logged, kept or put into an error.
use super::super::{Dir, TempDir, resources};
use super::claude::verification_link;
use super::runtime::terminal;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const TOKEN_START: &str = "sk-ant-oat01-";
/// Wide enough that the program wraps neither its link nor its token.
const COLS: u16 = 1000;
const ROWS: u16 = 100;
const POLL: Duration = Duration::from_millis(200);
/// Printed after the program with its exit code. The shell then waits: a pane that ends takes its screen along.
const ENDED: &str = "HH-END ";
const RUN: &str = r#""$1" setup-token; echo; echo "HH-END $?"; exec sleep 600"#;

pub(super) struct SignInPane {
    dir: TempDir,
    binary: PathBuf,
    home: PathBuf,
    work: PathBuf,
}

impl terminal::PaneTarget for SignInPane {
    fn dir(&self) -> &Dir {
        &self.dir
    }
    fn cwd(&self) -> PathBuf {
        self.work.clone()
    }
    fn mark_tmux_started(&self) {}
    fn command(&self) -> (PathBuf, Vec<String>) {
        let binary = self.binary.to_string_lossy().into_owned();
        let args = ["-c", RUN, "sh"].map(str::to_owned);
        (
            PathBuf::from("/bin/sh"),
            args.into_iter().chain([binary]).collect(),
        )
    }
    fn env(&self) -> Vec<(String, String)> {
        let home = self.home.to_string_lossy();
        [
            ("HOME", home.as_ref()),
            ("CLAUDE_CONFIG_DIR", home.as_ref()),
            ("TMPDIR", self.work.to_str().unwrap_or("/tmp")),
            ("PATH", "/usr/bin:/bin"),
            ("SHELL", "/bin/sh"),
            ("LANG", "C.UTF-8"),
            ("BROWSER", "/usr/bin/false"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ]
        .into_iter()
        .chain(super::claude::QUIET)
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }
}

impl Drop for SignInPane {
    fn drop(&mut self) {
        terminal::kill_server_sync(self);
    }
}

impl SignInPane {
    pub(super) async fn start(binary: &Path, home: &Path, work: &Path) -> Option<Self> {
        let pane = Self {
            dir: resources().temp_short("signin").ok()?,
            binary: binary.to_owned(),
            home: home.to_owned(),
            work: work.to_owned(),
        };
        terminal::start(&pane, COLS, ROWS).await.ok()?;
        Some(pane)
    }

    async fn screen(&self) -> Option<String> {
        let args = ["capture-pane", "-p", "-J", "-t", terminal::SESSION];
        let bytes = terminal::run(self, &args, None).await?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The sign-in link, once two looks in a row show the same one, so that one half drawn is not given.
    /// `None`: the program ended without one.
    pub(super) async fn link(&self) -> Option<String> {
        let mut seen = None;
        loop {
            tokio::time::sleep(POLL).await;
            let screen = self.screen().await?;
            let link = screen
                .split_whitespace()
                .find(|word| verification_link(word));
            if link.is_some() && link == seen.as_deref() {
                return seen;
            }
            if ended(&screen).is_some() {
                return None;
            }
            seen = link.map(str::to_owned);
        }
    }

    /// Whether it shows a sign-in link that is not the one Hornhoof accepts.
    pub(super) async fn shows_another_link(&self) -> bool {
        self.screen().await.is_some_and(|screen| {
            screen.split_whitespace().any(|word| {
                word.starts_with("https://") && word.contains("oauth") && !verification_link(word)
            })
        })
    }

    /// Types the one-time code. Enter goes by itself, a moment later: with it the code reads as a paste.
    pub(super) async fn enter(&self, code: &str) -> Option<()> {
        terminal::keys(self, code.as_bytes()).await.ok()?;
        tokio::time::sleep(POLL).await;
        terminal::keys(self, b"\r").await.ok()
    }

    /// The token, once the program has said all of it. `None`: it refused the code or ended without one.
    pub(super) async fn token(&self) -> Option<String> {
        loop {
            tokio::time::sleep(POLL).await;
            let screen = self.screen().await?;
            if screen.contains("OAuth error") || screen.contains("Invalid code") {
                return None;
            }
            match ended(&screen) {
                Some("0") => return token_in(&screen),
                Some(_) => return None,
                None if screen.contains("Store this token") => return token_in(&screen),
                None => {}
            }
        }
    }
}

/// The exit code of the program, once it has ended.
fn ended(screen: &str) -> Option<&str> {
    screen
        .lines()
        .find_map(|line| line.trim().strip_prefix(ENDED))
}

fn token_byte(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// The last token on the screen. A screen may wrap it, so lines of token letters alone that follow it are
/// its rest (V1 `tokenIn`).
pub(super) fn token_in(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim).collect();
    let (row, at) = lines
        .iter()
        .enumerate()
        .rev()
        .find_map(|(row, line)| Some((row, line.rfind(TOKEN_START)?)))?;
    let first = &lines[row][at..];
    let length = first.find(|c| !token_byte(c)).unwrap_or(first.len());
    let mut token = first[..length].to_owned();
    if length == first.len() {
        lines[row + 1..]
            .iter()
            .take_while(|line| !line.is_empty() && line.chars().all(token_byte))
            .for_each(|line| token.push_str(line));
    }
    (token.len() >= TOKEN_START.len() + 20).then_some(token)
}

#[cfg(test)]
#[path = "../tests/setup_token_tests.rs"]
mod tests;
