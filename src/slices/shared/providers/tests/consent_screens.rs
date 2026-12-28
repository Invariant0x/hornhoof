// F54: the owner's screens of the real CLIs (consent.rs SCREENS), the refusal and the mirror mark.
use super::*;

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
    for cli in ["kimi", "plan", "local_model", "api"] {
        assert_eq!(owner_action(cli, screen), None, "{cli}");
    }
}

/// Screens of the real CLIs, as plain text the pane gives (`capture-pane -p`), each from the
/// source named in `SCREENS`.
const REAL: &[(&str, &str, &str)] = &[
    // qa/f66-cli/usr/local/bin/claude: "Quick safety check: Is this a project you created or one you trust?"
    (
        "claude",
        "trust",
        " Quick safety check: Is this a project you created or one you trust? (Like your own code, a\n well-known open source project, or work from your team).\n",
    ),
    // Claude Code 2.1.358 live, 27 Dec
    (
        "claude",
        "trust",
        " Trust this folder?\n Files here can run code without asking\n > No, exit\n   Yes, I trust this folder\n",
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
    // Codex's sign-in is no screen of Claude, and Claude's is none of Codex.
    let codex_login = REAL
        .iter()
        .find(|r| r.0 == "plan" && r.1 == "login")
        .unwrap()
        .2;
    let claude_trust = REAL
        .iter()
        .find(|r| r.0 == "claude" && r.1 == "trust")
        .unwrap()
        .2;
    assert_eq!(owner_action("claude", codex_login), None);
    assert_eq!(owner_action("plan", claude_trust), None);
}

#[test]
fn a_ready_screen_of_a_real_cli_waits_for_nobody() {
    // qa/f66/matrix/claude/source.txt and opencode/source.txt (plain text): ready for work.
    let claude = " ▐▛███▜▌   Claude Code v2.1.341\n Opus 5.5 · API Usage Billing\n────\n❯ \n────\n  ⏸ plan mode on (shift+tab to cycle) · ← for agents\n";
    let opencode = "   ┃  Ask anything… \"What is the tech stack of this project?\"\n   ┃  Build · Big Pickle OpenCode\n  ● Tip Run /connect to add an AI provider and start coding\n";
    assert_eq!(owner_action("claude", claude), None);
    assert_eq!(owner_action("local_model", opencode), None);
    // A reply that talks about signing in or trust has the words, not the screen.
    let reply = "To use Codex, sign in with ChatGPT.\nThis is a project you trust.\n";
    for provider in ["claude", "plan", "kimi"] {
        assert_eq!(owner_action(provider, reply), None, "{provider}");
    }
}
