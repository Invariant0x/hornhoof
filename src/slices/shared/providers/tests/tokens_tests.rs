//! The spent tokens: real lines of each program (V1's recordings and our Claude 2.1.355 turn).
use super::super::session::rig_root;
use super::*;

const CLAUDE: &str = include_str!("tokens/claude-transcript-usage.jsonl");
const CLAUDE_355: &str = include_str!("claude_355_turn.jsonl");
const CODEX: &str = include_str!("tokens/codex-rollout-usage.jsonl");
const EXEC: &str = include_str!("tokens/codex-new.jsonl");

fn counts(input: u64, output: u64, cache_read: u64, cache_write: Option<u64>) -> Value {
    json!({ "input": input, "output": output, "cacheRead": cache_read, "cacheWrite": cache_write })
}

fn journal(home: &Path, name: &str, text: &str) {
    let path = home.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// What all time holds after one more reading.
fn all(home: &Path, kind: &str) -> Value {
    catch_up(home, kind);
    report(home, kind, now())["all"].clone()
}

#[test]
fn claude_counts_a_repeated_message_once_and_a_restart_counts_nothing_twice() {
    let home = rig_root("tokens-claude");
    let file = "projects/-work/session.jsonl";
    // Cut between the two blocks of one message, and in the middle of a line.
    let second = CLAUDE.match_indices("\"msg_first\"").nth(1).unwrap().0;
    let cut = CLAUDE[..second].rfind('\n').unwrap() + 1;
    journal(&home, file, &CLAUDE[..cut + 40]);
    assert_eq!(all(&home, "claude"), counts(5, 368, 46992, Some(17389)));
    journal(&home, file, CLAUDE);
    let whole = counts(7, 546, 90873, Some(17799));
    assert_eq!(all(&home, "claude"), whole);
    // A restart reads the marks from the file: the same journal adds nothing.
    assert_eq!(all(&home, "claude"), whole);
    // Shorter than it was (rewritten): only what is later than the last time kept.
    let kept: String = CLAUDE.lines().skip(5).map(|l| format!("{l}\n")).collect();
    journal(&home, file, &kept);
    assert_eq!(all(&home, "claude"), whole);
    // A second journal, a subagent's, two levels below: its own mark.
    journal(
        &home,
        "projects/-work/session/subagents/a.jsonl",
        CLAUDE_355,
    );
    assert_eq!(all(&home, "claude"), counts(9, 1569, 103985, Some(25942)));
}

#[test]
fn codex_counts_a_repeated_report_once_and_takes_the_cache_out_of_the_input() {
    let home = rig_root("tokens-codex");
    journal(&home, "sessions/2026/11/15/rollout-a.jsonl", CODEX);
    let whole = counts(7816, 165, 45288, None);
    assert_eq!(all(&home, "plan"), whole);
    assert_eq!(all(&home, "plan"), whole);
    // `exec --ephemeral` keeps no journal: its last event tells the turn.
    let done = EXEC.lines().last().unwrap();
    let done: Value = serde_json::from_str(done).unwrap();
    assert_eq!(
        serde_json::to_value(openai(&done["usage"])).unwrap(),
        counts(3316, 5, 12288, Some(0))
    );
}

#[test]
fn an_answer_is_counted_as_it_passes_however_it_is_cut() {
    let home = rig_root("tokens-answer");
    let messages = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":4,\"output_tokens\":1}}}\n\n",
        "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":20}}\n\n",
    );
    let chat = concat!(
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":7,",
        "\"prompt_tokens_details\":{\"cached_tokens\":60}}}\n\ndata: [DONE]\n\n",
    );
    let responses = concat!(
        "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":50,",
        "\"input_tokens_details\":{\"cached_tokens\":30},\"output_tokens\":5}}}\n\n",
    );
    // One body, no line end, as a request that asked no stream is answered.
    let body = "{\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}";
    for answer in [messages, chat, responses, body] {
        let mut meter = Meter::new(Some(&home));
        for part in answer.as_bytes().chunks(7) {
            meter.push(part);
        }
    }
    assert_eq!(
        report(&home, "api", 0)["all"],
        counts(10 + 40 + 20 + 3, 20 + 7 + 5 + 2, 4 + 60 + 30, None)
    );
}

#[test]
fn the_periods_start_at_the_viewers_midnight_and_old_days_are_folded() {
    let home = rig_root("tokens-periods");
    let midnight = now() / DAY * DAY;
    let one = |n| Counts {
        input: Some(n),
        ..Counts::default()
    };
    change(&home, |_, spent| {
        spent.add(midnight + 60, one(1));
        spent.add(midnight - 60, one(10));
        spent.add(midnight - 6 * DAY, one(100));
        spent.add(midnight - 29 * DAY, one(1000));
        spent.add(midnight - 45 * DAY, one(10000));
        Some(())
    });
    let report = report(&home, "api", midnight);
    let input = |period: &str| report[period]["input"].as_u64().unwrap();
    assert_eq!(
        ["today", "week", "month", "all"].map(input),
        [1, 111, 1111, 11111]
    );
    // What was never told stays untold.
    assert!(report["today"]["output"].is_null());
    let kept = load(&folder(&home).unwrap()).unwrap();
    assert_eq!((kept.hours.len(), kept.old), (4, one(10000)));
}

/// F97: a move and a move back, each told twice: nothing is lost and nothing counted twice.
#[test]
fn what_was_spent_goes_along_with_a_move_and_is_added_once() {
    let (tablet, desk) = (rig_root("tokens-from"), rig_root("tokens-to"));
    let spend = |home: &Path, input| {
        change(home, |_, spent| {
            let counts = Counts {
                input: Some(input),
                ..Counts::default()
            };
            spent.add(now(), counts);
            Some(())
        });
    };
    let all = |home: &Path| report(home, "api", 0)["all"]["input"].as_u64().unwrap();
    // As the order carries them: through JSON.
    let carry = |from: &Path, to: &Path| {
        let sent = serde_json::to_value(give(from, "api").unwrap()).unwrap();
        assert!(take(to, serde_json::from_value(sent).unwrap()));
    };
    spend(&tablet, 5);
    spend(&desk, 1);
    carry(&tablet, &desk);
    carry(&tablet, &desk);
    assert_eq!(all(&desk), 6);
    // Back to a folder that stayed: its own sums, come back, are not added again.
    carry(&desk, &tablet);
    assert_eq!(all(&tablet), 6);
}

#[test]
fn a_profile_told_nothing_has_no_block() {
    let home = rig_root("tokens-none");
    assert_eq!(
        report(&home, "antigravity", 0),
        json!({ "available": false })
    );
    assert_eq!(report(&home, "kimi", 0), json!({ "available": false }));
}

/// Sums that cannot be read are not written over with this reading alone.
#[test]
fn unreadable_sums_are_left_as_they_are() {
    let home = rig_root("tokens-cut");
    journal(&home, "projects/-work/a.jsonl", CLAUDE_355);
    std::fs::write(home.join(FILE), "{cut").unwrap();
    catch_up(&home, "claude");
    spent(&home, anthropic(&json!({"input_tokens": 1})));
    assert_eq!(std::fs::read(home.join(FILE)).unwrap(), b"{cut");
    assert_eq!(
        report(&home, "claude", 0),
        json!({ "available": false, "unread": true })
    );
    assert!(give(&home, "claude").is_some_and(|sums| sums.is_empty()));
}

/// A folder that does not list once keeps its journals' marks: nothing is counted twice after it.
#[test]
fn a_folder_that_does_not_list_once_is_not_counted_twice() {
    use std::os::unix::fs::PermissionsExt;
    let home = rig_root("tokens-unlisted");
    journal(&home, "projects/-work/a.jsonl", CLAUDE_355);
    journal(&home, "projects/-other/b.jsonl", CLAUDE);
    let whole = all(&home, "claude");
    let shut = home.join("projects/-work");
    let mode =
        |bits| std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(bits)).unwrap();
    mode(0o000);
    catch_up(&home, "claude");
    mode(0o700);
    assert_eq!(all(&home, "claude"), whole);
}

/// Codex's input counts what it wrote to the cache too: it is not counted again as new.
#[test]
fn what_openai_wrote_to_its_cache_is_taken_out_of_the_input() {
    let usage = json!({"input_tokens": 100, "output_tokens": 10,
        "input_tokens_details": {"cached_tokens": 40, "cache_write_tokens": 60}});
    let told = json!({"input": 0, "output": 10, "cacheRead": 40, "cacheWrite": 60});
    assert_eq!(serde_json::to_value(openai(&usage)).unwrap(), told);
    let rolled = json!({"input_tokens": 100, "output_tokens": 10,
        "cached_input_tokens": 40, "cache_write_input_tokens": 60});
    assert_eq!(serde_json::to_value(openai(&rolled)).unwrap(), told);
}

/// Kimi's and Antigravity's own journals, in the shape of their programs' lines; the copies beside them are not.
#[test]
fn kimi_and_antigravity_tell_their_own_journals() {
    let kimi = r#"{"type":"usage.record","time":1798000000000,"model":"k","usage":{"inputOther":7,"output":3,"inputCacheRead":100,"inputCacheCreation":5},"usageScope":"turn"}
{"type":"context.append_loop_event","time":1798000000000,"event":{"type":"step.end","usage":{"inputOther":7,"output":3}}}
"#;
    let home = rig_root("tokens-kimi");
    journal(&home, "sessions/wd/s1/agents/main/wire.jsonl", kimi);
    catch_up(&home, "kimi");
    let told = json!({"input": 7, "output": 3, "cacheRead": 100, "cacheWrite": 5});
    assert_eq!(all(&home, "kimi"), told);

    let agy = r#"{"step_index":2,"type":"PLANNER_RESPONSE","created_at":"2026-12-22T10:00:00Z","input_tokens":7,"cache_read_tokens":100,"output_tokens":3}
{"step_index":3,"type":"RUN_COMMAND","created_at":"2026-12-22T10:00:01Z"}
"#;
    let home = rig_root("tokens-agy");
    let logs = ".gemini/antigravity-cli/brain/c1/.system_generated/logs";
    for name in [
        "transcript_full.jsonl",
        "transcript.jsonl",
        "chunks/transcript_full/00000000.jsonl",
    ] {
        journal(&home, &format!("{logs}/{name}"), agy);
    }
    catch_up(&home, "antigravity");
    let told = json!({"input": 7, "output": 3, "cacheRead": 100, "cacheWrite": null});
    assert_eq!(all(&home, "antigravity"), told);
}

/// OpenAI answers a call without a stream with JSON spread over lines.
#[test]
fn an_answer_spread_over_lines_is_counted() {
    let home = rig_root("tokens-pretty");
    let body =
        "{\n  \"usage\": {\n    \"prompt_tokens\": 9,\n    \"completion_tokens\": 2\n  }\n}\n";
    let mut meter = Meter::new(Some(&home));
    body.as_bytes().chunks(7).for_each(|part| meter.push(part));
    drop(meter);
    let told = json!({"input": 9, "output": 2, "cacheRead": null, "cacheWrite": null});
    assert_eq!(all(&home, "api"), told);
}
