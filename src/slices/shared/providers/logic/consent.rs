//! F54/F45: a decision only the owner may take, shown by the CLI in its own screen: sign-in,
//! trust of a folder, Antigravity's "Terms of Service & Data Use", or a CLI that is not ready and
//! shows nothing known (`other`). It is recognised from the text of the pane by the real lines of
//! each CLI (`SCREENS`, each with its source). No program rule here answers it: no key, no flag, no
//! consent on the owner's behalf. The owner answers in the real terminal (F66 input), and a hired duty
//! engineer may press a key on any of these but a sign-in (F73, mirror.rs `press`); when the screen is gone the line is live again, with the same profile, session and readiness.
//!
//! Contract 2 (handoff20/URGENT3-STATUS.md): the mirror shows `state:"owner-action"` with
//! `ownerAction:{kind:"terms"|"trust"|"login"|"other",provider}`; `chat` answers
//! `409 {"error":"owner_action_required","kind":…}`; this is not a failure of the line.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::runtime::terminal::{self, PaneTarget};

/// What a lane's work answers while the screen waits for the owner (mapped to 409 by `chat`).
/// Production builds the answer with `refusal(kind)`; the tests compare against this one.
#[cfg(test)]
pub(super) const OWNER_ACTION: &str = "owner_action_required:terms";
const REFUSAL: &str = "owner_action_required:";
/// The decisions contract 2 names (`ownerAction.kind`).
const KINDS: [&str; 4] = ["terms", "trust", "login", "other"];
/// The mirror is read many times a second: the screen is looked at no more often than this.
const FRESH: Duration = Duration::from_secs(1);
const KEEP: usize = 256;

/// When a pane was last looked at, and the owner's decision it showed then.
type Seen = HashMap<PathBuf, (Instant, Option<&'static str>)>;
static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Mutex::default);

/// One screen that waits for its owner. It is on the pane when every group is: a group is there
/// when one of its alternatives is, and an alternative is there when one line of the screen holds
/// all its words (case-insensitive). Only lines of the real CLI are used, each with its source;
/// a CLI whose screen is not known has no row and is covered by `other` (`not_ready`).
struct Screen {
    provider: &'static str,
    kind: &'static str,
    all: &'static [&'static [&'static [&'static str]]],
}

const SCREENS: &[Screen] = &[
    // Antigravity consent after sign-in: the binary of the pinned CLI (qa/f66-cli/usr/local/bin/
    // antigravity) holds "Terms of Service & Data Use" and "Yes, I agree to help improve %s by
    // allowing"; the captain's screen (#10) shows the heading and [Previous] [Done].
    Screen {
        provider: "antigravity",
        kind: "terms",
        all: &[
            &[&["terms of service", "data use"]],
            &[&["previous", "done"], &["help improve"]],
        ],
    },
    // Antigravity trust of the folder (1.5.28): the binary (qa/f66-cli/usr/local/bin/antigravity) holds "Do you
    // trust the contents of this project?" and "Yes, I trust this folder"; the captain's screen on 8598ea60
    // stood on them. The lane trusts the folder it works in (`NativeLane::command`); should the dialog
    // show all the same, nothing is pasted into it.
    Screen {
        provider: "antigravity",
        kind: "trust",
        all: &[
            &[&["do you trust the contents of this project?"]],
            &[&["yes, i trust this folder"]],
        ],
    },
    // Antigravity sign-in: the real CLI in a clean profile (qa/f66/matrix/antigravity/source.txt):
    // "Welcome to the Antigravity CLI. You are currently not signed in." / "Select login method:".
    Screen {
        provider: "antigravity",
        kind: "login",
        all: &[
            &[&["you are currently not signed in"]],
            &[&["select login method"]],
        ],
    },
    // Claude Code trust: the binary (qa/f66-cli/usr/local/bin/claude) holds "Quick safety check:
    // Is this a project you created or one you trust?".
    Screen {
        provider: "claude",
        kind: "trust",
        all: &[&[&["quick safety check"]], &[&["one you trust"]]],
    },
    // Claude Code 2.1.358 asks in other words (its screen, seen live 27 Dec): "Trust this folder?" with
    // "No, exit" and "Yes, I trust this folder". Older clients keep the row above.
    Screen {
        provider: "claude",
        kind: "trust",
        all: &[&[&["trust this folder?"]], &[&["yes, i trust this folder"]]],
    },
    // Claude Code sign-in: the binary holds "Select login method:".
    Screen {
        provider: "claude",
        kind: "login",
        all: &[&[&["select login method:"]]],
    },
    // Claude Code 2.1.341 that is not signed in shows no dialog: with the config the lane writes (onboarding done,
    // its own folder trusted) the screen is the input line `❯` and the status line "Not logged in · run /login"
    // (live in a clean HOME; the binary holds "Not logged in" 8 times and "run /login"). Both phrases on ONE line:
    // a model's sentence that says it is not logged in somewhere is not this screen.
    Screen {
        provider: "claude",
        kind: "login",
        all: &[&[&["not logged in", "run /login"]]],
    },
    // Claude Code first-run choice of the theme: the binary holds "Choose the text style"; it has
    // no kind of its own in contract 2, so it is the owner's "other".
    Screen {
        provider: "claude",
        kind: "other",
        all: &[&[&["choose the text style"]]],
    },
    // Kimi trust: the real CLI (qa/f66/matrix/kimi/source.txt; qa/f66-cli/opt/hornhoof/kimi/
    // main.mjs): "Trust this project?" with "❯ Trust and continue".
    Screen {
        provider: "kimi",
        kind: "trust",
        all: &[&[&["trust this project?"]], &[&["trust and continue"]]],
    },
    // Kimi sign-in: main.mjs holds "run /login or /provider" and "not set, run /login".
    Screen {
        provider: "kimi",
        kind: "login",
        all: &[&[&["run /login or /provider"], &["not set, run /login"]]],
    },
    // Codex sign-in: the real CLI in a clean profile (qa/f66/matrix/codex/source.txt): "Sign in
    // with ChatGPT to use Codex as part of your paid plan" … "Press enter to continue".
    Screen {
        provider: "plan",
        kind: "login",
        all: &[
            // 0.179.0 says "Choose how you want to use Codex." and lists the ways (its screen, seen live).
            &[
                &["sign in with chatgpt to use codex"],
                &["choose how you want to use codex"],
            ],
            &[&["press enter to continue"]],
        ],
    },
    // Codex asks to approve a command: the binary (qa/f66-cli/usr/local/bin/codex) holds "Would you
    // like to run the following command?"; contract 2 has no kind for it, so it is "other". No
    // trust dialog text was found in that binary: Codex trust is not recognised by text.
    Screen {
        provider: "plan",
        kind: "other",
        all: &[&[&["would you like to run the following command?"]]],
    },
];
// OpenCode: its real screen (qa/f66/matrix/opencode/source.txt) shows no owner's dialog: no row
// here. A screen of its lane that ignored a paste is still the owner's `other`.

/// CLIs whose pane is looked at for the owner's screens (a row above, or a native lane's `other`).
fn watched(provider: &str) -> bool {
    matches!(
        provider,
        "antigravity" | "claude" | "kimi" | "opencode" | "plan"
    )
}

/// The owner's decision this screen waits for, if any (the first row of `SCREENS` that is on it).
pub(super) fn owner_action(provider: &str, screen: &str) -> Option<&'static str> {
    let lines: Vec<String> = screen.lines().map(str::to_lowercase).collect();
    let line_has = |words: &[&str]| lines.iter().any(|l| words.iter().all(|w| l.contains(w)));
    SCREENS
        .iter()
        .filter(|s| s.provider == provider)
        .find(|s| {
            s.all
                .iter()
                .all(|group| group.iter().any(|alt| line_has(alt)))
        })
        .map(|s| s.kind)
}

/// Why a pane is the owner's `other`.
enum Other {
    /// A CLI that was not ready within the lane's start time: its last screen and since when it has stood; ready
    /// once it stands still for `STILL`, the same rule as the start.
    Starting(String, Instant),
    /// A menu is open, until somebody presses a key: the screen before the paste it ignored, and its size.
    Menu(String, (u16, u16)),
}
type Others = HashMap<PathBuf, Other>;
static OTHER: LazyLock<Mutex<Others>> = LazyLock::new(Mutex::default);
const STILL: Duration = Duration::from_millis(700);

/// The lane's CLI drew a screen that is none of the known ones and does not stand still: the owner looks (`other`).
pub(super) fn not_ready(pane: &Path, screen: &str) {
    let screen = screen.trim().to_owned();
    wait_on(pane, Other::Starting(screen, Instant::now()));
}

/// The screen ignored a paste: a menu is open.
pub(super) fn ignored(pane: &Path, before: &str, size: (u16, u16)) {
    wait_on(pane, Other::Menu(before.to_owned(), size));
}

/// The screen taken for a menu has changed since with no key pressed and at its old size: the paste was only
/// drawn late, and its words stand in the input.
pub(super) async fn drawn_late(t: &dyn PaneTarget) -> bool {
    let menu = OTHER
        .lock()
        .ok()
        .and_then(|other| match other.get(t.dir().path()) {
            Some(Other::Menu(before, size)) => Some((before.clone(), *size)),
            _ => None,
        });
    match menu {
        Some((before, was)) => picture(t).await != before && size(t).await == was,
        None => false,
    }
}

fn wait_on(pane: &Path, mark: Other) {
    if let Ok(mut other) = OTHER.lock() {
        other.insert(pane.to_path_buf(), mark);
    }
    remember(pane, Some("other"));
}

/// A key went into the pane: the menu may be closed, and the next letter finds out.
pub(super) fn pressed(pane: &Path) {
    let menu = OTHER
        .lock()
        .is_ok_and(|other| matches!(other.get(pane), Some(Other::Menu(..))));
    if menu {
        forget(pane);
    }
}

/// A new lane on this pane starts with nothing remembered.
pub(super) fn forget(pane: &Path) {
    if let Ok(mut other) = OTHER.lock() {
        other.remove(pane);
    }
    if let Ok(mut seen) = SEEN.lock() {
        seen.remove(pane);
    }
}

/// `other` while a menu is open, and while the pane of a CLI that was not ready keeps changing or is empty; none
/// once its screen has stood still for `STILL`.
fn still_other(pane: &Path, screen: &str) -> Option<&'static str> {
    let mut other = OTHER.lock().ok()?;
    let Other::Starting(last, since) = other.get_mut(pane)? else {
        return Some("other");
    };
    let screen = screen.trim();
    if screen.is_empty() || screen != last.as_str() {
        *last = screen.to_owned();
        *since = Instant::now();
        return Some("other");
    }
    if since.elapsed() < STILL {
        return Some("other");
    }
    other.remove(pane);
    None
}

/// The error a lane's work gets while the owner's decision `kind` is due.
pub(super) fn refusal(kind: &str) -> String {
    format!("{REFUSAL}{kind}")
}

/// The owner's decision behind a work error, if it is one (any other error is a failure).
pub(super) fn refused(error: &str) -> Option<&'static str> {
    let kind = error.strip_prefix(REFUSAL)?;
    KINDS.into_iter().find(|k| *k == kind)
}

/// A live mirror answer becomes `owner-action` while the owner's decision is due; every other
/// field (profile, agent, kind, model, size) stays as it is. Any other state is left alone.
pub(super) fn mark_owner_action(answer: &mut Value, kind: Option<&str>) {
    let Some(kind) = kind else { return };
    if answer["state"] != "live" {
        return;
    }
    answer["state"] = json!("owner-action");
    answer["ownerAction"] = json!({"kind": kind, "provider": answer["kind"].clone()});
}

/// Remembers what the screen of this pane showed (the lane's readiness check already read it).
pub(super) fn remember(pane: &Path, found: Option<&'static str>) {
    let Ok(mut seen) = SEEN.lock() else { return };
    if seen.len() >= KEEP {
        seen.retain(|_, (at, _)| at.elapsed() < FRESH);
    }
    seen.insert(pane.to_path_buf(), (Instant::now(), found));
}

/// The pane's picture, the same for the look before a paste and for every look after it: they are compared.
pub(super) async fn picture(t: &dyn PaneTarget) -> String {
    terminal::run(t, &["capture-pane", "-p", "-t", terminal::SESSION], None)
        .await
        .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
        .unwrap_or_default()
}

/// The columns and rows of the pane's window, zeros when tmux does not tell.
pub(super) async fn size(t: &dyn PaneTarget) -> (u16, u16) {
    let facts = terminal::facts(t).await;
    facts.map_or((0, 0), |f| (f.cols, f.rows))
}

/// What the pane waits for now. `fresh`: look at the screen whatever was seen a moment ago
/// (before handing work to the CLI); otherwise a look less than `FRESH` old is reused.
pub(super) async fn seen(t: &dyn PaneTarget, provider: &str, fresh: bool) -> Option<&'static str> {
    if !watched(provider) {
        return None;
    }
    if !fresh
        && let Some((at, found)) = SEEN
            .lock()
            .ok()
            .and_then(|s| s.get(t.dir().path()).copied())
        && at.elapsed() < FRESH
    {
        return found;
    }
    let screen = picture(t).await;
    let found = owner_action(provider, &screen).or_else(|| still_other(t.dir().path(), &screen));
    remember(t.dir().path(), found);
    found
}

#[cfg(test)]
#[path = "../tests/consent_tests.rs"]
mod stand_in;

#[cfg(test)]
#[path = "../tests/consent_screens.rs"]
mod tests;
