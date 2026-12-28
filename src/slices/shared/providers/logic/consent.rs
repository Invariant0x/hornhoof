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

const REFUSAL: &str = "owner_action_required:";
/// The decisions contract 2 names (`ownerAction.kind`).
const KINDS: [&str; 4] = ["terms", "trust", "login", "other"];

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

/// The refusal of a turn whose console waits for a person, as a line's own screen would be told.
pub(super) fn waits_for_owner() -> String {
    format!("{REFUSAL}other")
}

/// The owner's decision behind a work error, if it is one (any other error is a failure).
pub(super) fn refused(error: &str) -> Option<&'static str> {
    let kind = error.strip_prefix(REFUSAL)?;
    KINDS.into_iter().find(|k| *k == kind)
}

#[cfg(test)]
#[path = "../tests/consent_screens.rs"]
mod tests;
