// F54: the owner's screens of the real CLIs (consent.rs SCREENS), the refusal and the mirror mark.
use super::*;

/// The screen as the captain reported it after a real Antigravity sign-in (key lines; the
/// exact wording of the long text is not known and is not relied on).
const TERMS: &str = "\
  Terms of Service & Data Use\n\
\n\
  By continuing you agree to the Google Terms of Service.\n\
  [x] Allow Google to use my data to help improve Google products and services\n\
\n\
                               [Previous]  [Done]\n\
\n\
  plan · Gemini Neon · high\n";

#[test]
fn the_consent_screen_of_antigravity_is_recognised_by_its_key_lines() {
    assert_eq!(owner_action("antigravity", TERMS), Some("terms"));
    // Other renderings of the same dialog: "and" for "&", other case, no brackets, one of
    // the two companions only.
    let and = "TERMS OF SERVICE AND DATA USE\n  Previous   Done\n";
    assert_eq!(owner_action("antigravity", and), Some("terms"));
    let choice = "Terms of Service & Data Use\n[ ] help improve Google products\n";
    assert_eq!(owner_action("antigravity", choice), Some("terms"));
}

/// Antigravity's trust dialog (1.5.28) waits for the owner: nothing is pasted into it, and the lane says
/// `trust`. Both lines of it are needed (one alone is a sentence anywhere), and no other CLI is asked.
#[test]
fn the_trust_dialog_of_antigravity_is_the_owners_trust() {
    let dialog = "Do you trust the contents of this project?\n❯ Yes, I trust this folder\n";
    assert_eq!(owner_action("antigravity", dialog), Some("trust"));
    let loud = "DO YOU TRUST THE CONTENTS OF THIS PROJECT?\n  yes, i trust this folder\n";
    assert_eq!(owner_action("antigravity", loud), Some("trust"));
    for half in [
        "Do you trust the contents of this project?\n",
        "Yes, I trust this folder\n",
    ] {
        assert_eq!(owner_action("antigravity", half), None, "{half:?}");
    }
    for other in ["claude", "kimi", "plan", "local_model", "api"] {
        assert_eq!(owner_action(other, dialog), None, "{other}");
    }
}

/// F46: the captain's screen is the first one Antigravity shows, before any answer, and its status
/// line already names the model and effort: they are read from there at once.
#[test]
fn the_first_screen_of_antigravity_already_names_its_model_and_effort() {
    use super::super::lane::runtime_facts::{Source, Via, antigravity_status};
    let f = antigravity_status(TERMS);
    assert_eq!(
        (f.model.as_deref(), f.effort.as_deref(), f.via),
        (Some("Gemini Neon"), Some("high"), Some(Via::StatusLine))
    );
    assert_eq!(
        (f.model_source, f.effort_source),
        (Some(Source::Cli), Some(Source::Cli))
    );
}

#[test]
fn a_reply_that_mentions_the_terms_or_another_cli_is_not_the_consent_screen() {
    for screen in [
        "",
        "Antigravity (stand-in)\n> ",
        // The heading alone, or its words on different lines, without the dialog.
        "Terms of Service & Data Use\n",
        "Read the Terms of Service.\nData use is described there.\nPrevious / Done\n",
        // Buttons without the heading.
        "[Previous]  [Done]\n[x] help improve\n",
        "Welcome to the Antigravity CLI. You are currently not signed in.\n",
    ] {
        assert_eq!(owner_action("antigravity", screen), None, "{screen:?}");
    }
    for cli in ["claude", "kimi", "plan", "local_model"] {
        assert_eq!(owner_action(cli, TERMS), None, "{cli}");
    }
}

/// Claude Code 2.1.341 that is not signed in shows no dialog: its status line says so. Both phrases on one
/// line are the screen; a reply of the model that says one of them, or the two on different lines, is not.
#[test]
fn claude_that_is_not_logged_in_is_the_owners_login_by_its_status_line() {
    let screen = "  ❯ \n  Not logged in · run /login\n";
    assert_eq!(owner_action("claude", screen), Some("login"));
    for other_rendering in [
        "NOT LOGGED IN - RUN /LOGIN",
        "  ? for shortcuts      Not logged in · run /login  ",
    ] {
        assert_eq!(
            owner_action("claude", other_rendering),
            Some("login"),
            "{other_rendering:?}"
        );
    }
    for not_the_screen in [
        "",
        "you are not logged in\n",
        "Not logged in\n",
        "run /login\n",
        "Not logged in\nrun /login\n",
        "> you are not logged in to GitHub, so I cannot push\n",
    ] {
        assert_eq!(
            owner_action("claude", not_the_screen),
            None,
            "{not_the_screen:?}"
        );
    }
    // Only Claude's own rows are asked of a Claude line.
    for cli in ["antigravity", "kimi", "plan", "local_model", "api"] {
        assert_eq!(owner_action(cli, screen), None, "{cli}");
    }
}

/// Screens of the real CLIs, as plain text the pane gives (`capture-pane -p`), each from the
/// source named in `SCREENS`.
const REAL: &[(&str, &str, &str)] = &[
    // qa/f66/matrix/antigravity/source.txt
    (
        "antigravity",
        "login",
        " Welcome to the Antigravity CLI. You are currently not signed in.\n Select login method:\n > 1. Continue with Google\n   2. Use enterprise SSO\n",
    ),
    // The binary of Antigravity 1.5.28 (qa/f66-cli/usr/local/bin/antigravity): "Do you trust the contents of
    // this project?" and "Yes, I trust this folder"; the captain's screen on 8598ea60 stood on them.
    (
        "antigravity",
        "trust",
        "  Do you trust the contents of this project?\n  ❯ Yes, I trust this folder\n    No, exit\n",
    ),
    // qa/f66-cli/usr/local/bin/claude: "Quick safety check: Is this a project you created or one you trust?"
    (
        "claude",
        "trust",
        " Quick safety check: Is this a project you created or one you trust? (Like your own code, a\n well-known open source project, or work from your team).\n",
    ),
    // the same binary: "Select login method:"
    ("claude", "login", " Select login method:\n"),
    // Claude Code 2.1.341 live in a clean HOME with the config the lane writes: no dialog, the input line and
    // the status line "Not logged in · run /login"; the binary holds "Not logged in" 8 times and "run /login".
    (
        "claude",
        "login",
        " ╭────────────╮\n │ ❯          │\n ╰────────────╯\n  Not logged in · run /login\n",
    ),
    // the same binary: "Choose the text style"
    (
        "claude",
        "other",
        " Choose the text style that looks best with your terminal\n",
    ),
    // qa/f66/matrix/kimi/source.txt
    (
        "kimi",
        "trust",
        "  Trust this project?\n  ↑↓ navigate · Enter select · Esc exit\n   ❯ Trust and continue\n     Exit\n",
    ),
    // qa/f66-cli/opt/hornhoof/kimi/main.mjs: "not set, run /login"
    ("kimi", "login", " Model: not set, run /login\n"),
    // qa/f66/matrix/codex/source.txt
    (
        "plan",
        "login",
        "  Welcome to Codex, OpenAI's command-line coding agent\n  Sign in with ChatGPT to use Codex as part of your paid plan\n  or connect an API key for usage-based billing\n> 1. Sign in with ChatGPT\n  Press enter to continue\n",
    ),
    // qa/f66-cli/usr/local/bin/codex: "Would you like to run the following command?"
    (
        "plan",
        "other",
        "  Would you like to run the following command?\n  $ ls\n",
    ),
];

#[test]
fn every_known_screen_of_a_real_cli_is_its_owners_decision() {
    assert_eq!(owner_action("antigravity", TERMS), Some("terms"));
    for (provider, kind, screen) in REAL {
        assert_eq!(
            owner_action(provider, screen),
            Some(*kind),
            "{provider}: {screen:?}"
        );
        // A CLI without rows waits for nobody, whatever its pane shows.
        for rowless in ["local_model", "api", "custom_api", "glm"] {
            assert_eq!(owner_action(rowless, screen), None, "{rowless}: {screen:?}");
        }
    }
}

/// A line is matched only against the rows of its own CLI (the provider of its profile): lines of
/// another CLI are never consulted, even where two CLIs share words ("Select login method").
#[test]
fn a_screen_is_matched_only_against_the_rows_of_the_lines_own_cli() {
    // Claude's sign-in row is "Select login method:" alone; Antigravity's needs "not signed in" too.
    let select_only = " Select login method:\n > 1. Continue with Google\n";
    assert_eq!(owner_action("claude", select_only), Some("login"));
    assert_eq!(owner_action("antigravity", select_only), None);
    // Antigravity's consent is no screen of Claude, Kimi or Codex.
    for provider in ["claude", "kimi", "plan"] {
        assert_eq!(owner_action(provider, TERMS), None, "{provider}");
    }
    // Codex's sign-in is no screen of Kimi or Claude; Kimi's trust is no screen of Claude or Codex.
    let codex_login = REAL
        .iter()
        .find(|r| r.0 == "plan" && r.1 == "login")
        .unwrap()
        .2;
    let kimi_trust = REAL
        .iter()
        .find(|r| r.0 == "kimi" && r.1 == "trust")
        .unwrap()
        .2;
    for provider in ["kimi", "claude", "antigravity"] {
        assert_eq!(owner_action(provider, codex_login), None, "{provider}");
    }
    for provider in ["claude", "plan", "antigravity"] {
        assert_eq!(owner_action(provider, kimi_trust), None, "{provider}");
    }
}

#[test]
fn a_ready_screen_of_a_real_cli_waits_for_nobody() {
    // qa/f66/matrix/claude/source.txt and opencode/source.txt (plain text): ready for work.
    let claude = " ▐▛███▜▌   Claude Code v2.1.341\n Opus 5.5 · API Usage Billing\n────\n❯ \n────\n  ⏸ plan mode on (shift+tab to cycle) · ← for agents\n";
    let opencode = "   ┃  Ask anything… \"What is the tech stack of this project?\"\n   ┃  Build · Big Pickle OpenCode\n  ● Tip Run /connect to add an AI provider and start coding\n";
    assert_eq!(owner_action("claude", claude), None);
    assert_eq!(owner_action("local_model", opencode), None);
    // The Antigravity status line alone is not the consent screen (fork-f02 reads it, F46).
    assert_eq!(
        owner_action("antigravity", "> \n  plan · Gemini Neon · high\n"),
        None
    );
    // A reply that talks about signing in or trust has the words, not the screen.
    let reply = "To use Codex, sign in with ChatGPT.\nThis is a project you trust.\n";
    for provider in ["claude", "plan", "kimi", "antigravity"] {
        assert_eq!(owner_action(provider, reply), None, "{provider}");
    }
}

const SIZE: Size = (120, 36);

/// An open terminal page changes the window, and the menu is drawn anew at the other size.
#[test]
fn a_screen_that_ignored_a_paste_stays_marked_when_its_window_changes_size() {
    let pane = std::path::PathBuf::from("/pane/menu-resized");
    ignored(&pane, SIZE, "  Select model  ");
    let smaller = (120, 35);
    // Not drawn anew yet, then drawn anew, then standing.
    assert_eq!(still_other(&pane, smaller, "Select model"), Some("other"));
    assert_eq!(still_other(&pane, smaller, "Select\nmodel"), Some("other"));
    std::thread::sleep(STILL);
    assert_eq!(still_other(&pane, smaller, "Select\nmodel"), Some("other"));
    assert_eq!(still_other(&pane, smaller, "Select\nmodel"), Some("other"));
    // The menu is gone.
    assert_eq!(still_other(&pane, smaller, "> "), None);
}

#[test]
fn a_cli_that_was_not_ready_is_other_until_its_screen_stands_still() {
    let pane = std::env::temp_dir().join(format!("hh-consent-other-{}", std::process::id()));
    // Nothing was said about this pane: it waits for nobody.
    assert_eq!(still_other(&pane, SIZE, "spinner |"), None);
    not_ready(&pane, "spinner |");
    assert_eq!(still_other(&pane, SIZE, "spinner /"), Some("other"));
    assert_eq!(still_other(&pane, SIZE, ""), Some("other"));
    assert_eq!(still_other(&pane, SIZE, "  > ready  "), Some("other"));
    std::thread::sleep(STILL + Duration::from_millis(100));
    // The same screen for longer than STILL: the CLI is ready; the pane is no longer watched.
    assert_eq!(still_other(&pane, SIZE, "> ready"), None);
    assert_eq!(still_other(&pane, SIZE, "spinner -"), None);
    // A new lane on the pane starts with nothing remembered.
    not_ready(&pane, "x");
    forget(&pane);
    assert_eq!(still_other(&pane, SIZE, "y"), None);
}

#[test]
fn a_refusal_names_the_decision_and_nothing_else_reads_as_one() {
    assert_eq!(refusal("terms"), OWNER_ACTION);
    for kind in KINDS {
        assert_eq!(refused(&refusal(kind)), Some(kind));
    }
    for error in [
        "",
        "owner_action_required:",
        "owner_action_required:other ",
        "Claude не вернул ответ",
        "terms",
    ] {
        assert_eq!(refused(error), None, "{error:?}");
    }
}

#[test]
fn a_live_answer_says_owner_action_and_keeps_everything_else_then_goes_back_to_live() {
    let live = json!({"state":"live","profileId":"p1","agentId":"mira","kind":"antigravity",
        "cols":120,"rows":36,"model":"gemini-3-pro","busy":false,"write":false});
    let mut shown = live.clone();
    mark_owner_action(&mut shown, Some("terms"));
    let mut expected = live.clone();
    expected["state"] = json!("owner-action");
    expected["ownerAction"] = json!({"kind":"terms","provider":"antigravity"});
    assert_eq!(shown, expected);
    // The screen is gone: the same answer stays live, with no trace of the owner's action.
    let mut back = live.clone();
    mark_owner_action(&mut back, None);
    assert_eq!(back, live);
    // A stopped, revoked or paused line is told as it is.
    for state in ["stopped", "revoked", "paused", "unavailable", "no-lane"] {
        let mut other = json!({"state": state, "kind": "antigravity"});
        mark_owner_action(&mut other, Some("terms"));
        assert_eq!(other, json!({"state": state, "kind": "antigravity"}));
    }
}
