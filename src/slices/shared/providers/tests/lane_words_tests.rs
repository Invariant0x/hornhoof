//! F66: a lane's failure is told in the name of the lane's own client (Claude Code, Kimi, Antigravity,
//! OpenCode), never in another's; a failure inside Hornhoof names no client at all. Stand-in CLIs only.

use super::tests::Rig;
use super::*;

const ALL: [Cli; 4] = [Cli::Claude, Cli::Kimi, Cli::Antigravity, Cli::OpenCode];

#[test]
fn every_client_of_a_lane_has_its_own_name() {
    let names: Vec<&str> = ALL.iter().map(|cli| cli.title()).collect();
    assert_eq!(names, ["Claude Code", "Kimi", "Antigravity", "OpenCode"]);
}

#[test]
fn a_failure_is_said_in_the_name_of_its_own_client_and_of_no_other() {
    let table = [
        (Cli::Claude, Said::Missing, "Claude Code CLI недоступен"),
        (Cli::Claude, Said::Failed, "Claude Code не вернул ответ"),
        (
            Cli::Claude,
            Said::Limit,
            "Временно исчерпан лимит Claude Code",
        ),
        (Cli::Kimi, Said::Missing, "Kimi CLI недоступен"),
        (Cli::Kimi, Said::Failed, "Kimi не вернул ответ"),
        (Cli::Kimi, Said::Limit, "Временно исчерпан лимит Kimi"),
        (
            Cli::Antigravity,
            Said::Missing,
            "Antigravity CLI недоступен",
        ),
        (
            Cli::Antigravity,
            Said::Failed,
            "Antigravity не вернул ответ",
        ),
        (
            Cli::Antigravity,
            Said::Limit,
            "Временно исчерпан лимит Antigravity",
        ),
        (Cli::OpenCode, Said::Missing, "OpenCode CLI недоступен"),
        (Cli::OpenCode, Said::Failed, "OpenCode не вернул ответ"),
        (
            Cli::OpenCode,
            Said::Limit,
            "Временно исчерпан лимит OpenCode",
        ),
    ];
    for (cli, what, words) in table {
        let said = cli.says(what);
        assert_eq!(said, words, "{cli:?} {what:?}");
        for other in ALL.into_iter().filter(|other| *other != cli) {
            assert!(!said.contains(other.title()), "{cli:?} {what:?}: {said}");
        }
        if cli != Cli::Claude {
            assert!(!said.contains("Claude"), "{cli:?} {what:?}: {said}");
        }
    }
}

#[test]
fn a_failure_inside_hornhoof_names_no_client() {
    for words in [BROKEN, BUSY, PAUSED, OLD_TMUX, PREPARE, COPY_MOVED] {
        assert!(!words.trim().is_empty());
        for cli in ALL {
            assert!(!words.contains(cli.title()), "{cli:?}: {words}");
        }
        assert!(!words.contains("Claude"), "{words}");
    }
}

/// Each of the four kinds of lane, its CLI not there: the start refuses in that client's name, and nothing runs.
#[tokio::test]
async fn a_lane_without_its_cli_is_unavailable_in_its_own_clients_name() {
    for cli in ALL {
        let rig = Rig::new(&format!("words-missing-{}", cli.name()));
        let lanes = Lanes::default();
        let mut spec = rig.spec();
        spec.cli = cli;
        spec.bin = rig.target.home.join("no-such-cli");
        assert!(spec.bin.is_absolute());
        let refused = lanes.ensure(&rig.target, "mira", spec).await.err();
        assert_eq!(refused, Some(cli.says(Said::Missing)), "{cli:?}");
        if cli != Cli::Claude {
            assert!(!refused.unwrap_or_default().contains("Claude"), "{cli:?}");
        }
        assert_eq!(rig.count(), 0, "{cli:?}");
    }
}

/// F45: the refusal as Claude Code 2.1.330 and 2.1.337 wrote it for the weekly limit. No line of the
/// five-hour limit has been seen: `five_hour` is presumed to come in the same fields.
const REFUSED: &str = r#"{"type":"assistant","isApiErrorMessage":true,"error":"rate_limit","apiErrorStatus":429,"apiError":"usage_limit_reached","apiErrorType":"rate_limit_error","quotaLimits":{"status":"rejected","resetsAt":1796540400,"rateLimitType":"seven_day"},"message":{"model":"<synthetic>","stop_reason":"stop_sequence","content":[{"type":"text","text":"You've hit your weekly limit · resets Dec 6 at 4am"}]}}"#;

const OURS: &str = r#"{"type":"user","message":{"content":"the letter"}}"#;
const TOOL: &str =
    r#"{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"tool_use"}]}}"#;
const NOW: i64 = 1_796_000_000;

fn since(lines: &[&str]) -> Since {
    since_in(lines.join("\n").as_bytes(), NOW)
}

#[test]
fn a_refusal_by_limit_is_read_from_its_fields() {
    let refused = Since {
        worked: false,
        until: Some(1_796_540_400),
    };
    assert_eq!(since(&[OURS, REFUSED]), refused);
    assert!(since(&[OURS, TOOL, REFUSED]).worked);
    // What the turn before wrote is not ours.
    assert_eq!(since(&[TOOL, REFUSED, OURS, REFUSED]), refused);
    assert_eq!(since(&[REFUSED, OURS]).until, None);
    // Without a reset time, a fixed wait; an overloaded server or words alone are no usage limit.
    let bare = REFUSED.replace("\"resetsAt\":1796540400,", "");
    assert_eq!(since(&[OURS, &bare]).until, Some(NOW + LIMIT_WAIT));
    let overloaded = r#"{"type":"assistant","isApiErrorMessage":true,"apiError":"overloaded","message":{"content":[{"type":"text","text":"rate limit"}]}}"#;
    assert_eq!(since(&[OURS, overloaded]).until, None);
}

/// F45: the letter of a turn that may have worked is never given again, whatever it failed by.
#[test]
fn work_is_told_apart_from_a_recognised_refusal() {
    let given_again = |left: Since, reason| {
        let error = failure::left(left.worked, left.until, Some(reason), "said".into());
        failure::nothing_done(&error, false)
    };
    let unauthorised = r#"{"type":"assistant","isApiErrorMessage":true,"apiErrorStatus":401,"message":{"content":[]}}"#;
    let words = r#"{"type":"assistant","isApiErrorMessage":true,"message":{"content":[{"type":"text","text":"usage limit reached"}]}}"#;
    assert!(!given_again(
        since(&[OURS, TOOL, unauthorised]),
        failure::Reason::SignIn
    ));
    assert!(!given_again(
        since(&[OURS, TOOL, words]),
        failure::Reason::Limit
    ));
    let long = " ".repeat(CAP);
    assert!(!given_again(
        since(&[OURS, &long, REFUSED]),
        failure::Reason::Limit
    ));
    assert!(given_again(
        since(&[OURS, unauthorised]),
        failure::Reason::SignIn
    ));
    assert!(given_again(since(&[OURS, REFUSED]), failure::Reason::Limit));
}

#[test]
fn a_late_end_of_the_turn_before_ends_nothing() {
    assert_eq!(
        fold(&[Record::User, Record::End]),
        Progress::Writing {
            text: String::new(),
            tail: Tail::Open
        }
    );
    // An interrupted turn that said nothing is still over for the next message.
    assert!(over(&[Record::User, Record::End], Duration::ZERO));
    assert!(!over(&[Record::End, Record::User], Duration::ZERO));
}
