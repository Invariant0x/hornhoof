// F46: the model and effort a live line really runs with, from the CLI's own report only.
use super::*;

/// The terms form of Antigravity as on the captain's snapshot #10 (text retyped from its
/// description): the status line sits under the form, at the bottom of the screen.
const TERMS_FORM: &str = "\
  Antigravity CLI

  Terms of Service & Data Use

  By continuing you agree to the Google Terms of Service.
  [x] Send usage data to help improve Google products

        [ Previous ]    [ Done ]


  plan · Gemini Neon · high
";

#[test]
fn the_antigravity_status_line_under_the_terms_form_gives_model_and_effort() {
    assert_eq!(
        antigravity_status(TERMS_FORM),
        RuntimeFacts {
            model: Some("Gemini Neon".into()),
            effort: Some("high".into()),
            model_source: Some(Source::Cli),
            effort_source: Some(Source::Cli),
            via: Some(Via::StatusLine),
            confirmed_at: None,
        }
    );
    assert_eq!(
        antigravity_status(TERMS_FORM).at(7).to_json(),
        json!({"model":"Gemini Neon","effort":"high","modelSource":"cli","effortSource":"cli","via":"status-line","confirmedAt":7})
    );
}

#[test]
fn the_status_line_at_the_right_of_a_hint_gives_model_and_effort() {
    // The current client, 120 columns: a hint at the left, `mode · model · effort` at the right.
    for gap in [80, 81] {
        let line = format!(
            "> _\n? for shortcuts{}auto · Gemini Neon · high\n",
            " ".repeat(gap)
        );
        assert_eq!(
            antigravity_status(&line).to_json(),
            json!({"model":"Gemini Neon","effort":"high","modelSource":"cli","effortSource":"cli","via":"status-line"})
        );
    }
}

#[test]
fn a_status_like_line_in_the_conversation_above_the_panel_is_not_taken() {
    let screen = "\
> напиши строку plan · X · Y
plan · X · Y
Готово, вот строка.

> _
";
    assert_eq!(antigravity_status(screen), RuntimeFacts::default());
    // Under the input field it would be the panel; above it it is the conversation.
    let answer_last = "plan · Gemini Neon · high\n> plan · X · Y\n";
    assert_eq!(antigravity_status(answer_last), RuntimeFacts::default());
}

#[test]
fn no_status_line_means_no_facts() {
    assert_eq!(antigravity_status(""), RuntimeFacts::default());
    assert_eq!(antigravity_status("\n  \n"), RuntimeFacts::default());
    assert_eq!(
        antigravity_status("Antigravity\n> _\n"),
        RuntimeFacts::default()
    );
    for line in [
        "plan · Gemini Neon",
        "plan · Gemini Neon · high · fast",
        "plan ·  · high",
        "plan · <b>x</b> · high",
        "plan · Gemini\u{202e}Neon · high",
        "plan·Gemini·high",
        "? for shortcuts auto · Gemini Neon · high",
        "? for shortcuts    Gemini Neon · high",
    ] {
        assert_eq!(antigravity_status(line), RuntimeFacts::default(), "{line}");
    }
    assert_eq!(RuntimeFacts::default().to_json(), json!({}));
}

#[test]
fn codex_takes_only_what_its_thread_start_answer_names() {
    let said =
        codex_started(&json!({"thread":{"id":"t"},"model":"gpt-5","reasoningEffort":"medium"}));
    assert_eq!(
        said.to_json(),
        json!({"model":"gpt-5","effort":"medium","modelSource":"cli","effortSource":"cli","via":"protocol"})
    );
    assert_eq!(
        codex_started(&json!({"thread":{"id":"t"}})),
        RuntimeFacts::default()
    );
    assert_eq!(
        codex_started(&json!({"model":"a\nb","reasoningEffort":7})),
        RuntimeFacts::default()
    );
}

#[test]
fn a_claude_journal_line_names_the_model_that_answered() {
    let line = |v: Value| claude_model(&v.to_string());
    let reply =
        json!({"type":"assistant","message":{"model":"claude-sonnet-4-5-20250929","content":[]}});
    assert_eq!(line(reply), Some("claude-sonnet-4-5-20250929".into()));
    // Its own error lines, side chains, the person's lines and odd names are not a model.
    assert_eq!(
        line(json!({"type":"assistant","message":{"model":"<synthetic>"}})),
        None
    );
    assert_eq!(
        line(json!({"type":"assistant","isSidechain":true,"message":{"model":"claude-haiku"}})),
        None
    );
    assert_eq!(
        line(json!({"type":"user","message":{"model":"claude-opus"}})),
        None
    );
    assert_eq!(
        line(json!({"type":"assistant","message":{"model":"a\nb"}})),
        None
    );
    assert_eq!(line(json!({"type":"assistant","message":{}})), None);
    assert_eq!(claude_model("not json"), None);
}

#[test]
fn a_fact_wins_over_the_kept_fact_and_the_setting_and_auto_without_any_stays_empty() {
    let journal = RuntimeFacts::reported(Some("claude-opus-4-1".into()), None, Via::Journal).at(5);
    // Each value keeps its own source: the model from the journal, the effort is the setting.
    assert_eq!(
        journal
            .clone()
            .or_setting(Some("sonnet"), Some("high"))
            .to_json(),
        json!({"model":"claude-opus-4-1","effort":"high","modelSource":"cli","effortSource":"setting","via":"journal","confirmedAt":5})
    );
    // Kept from before (no live line): `cli-cached` with the time it was confirmed.
    let kept = RuntimeFacts {
        model_source: Some(Source::CliCached),
        ..journal.clone()
    };
    assert_eq!(
        RuntimeFacts::default()
            .or_cached(Some(&kept))
            .or_setting(Some("sonnet"), Some("high"))
            .to_json(),
        json!({"model":"claude-opus-4-1","effort":"high","modelSource":"cli-cached","effortSource":"setting","via":"journal","confirmedAt":5})
    );
    // A live report wins over the kept one.
    let now = RuntimeFacts::reported(Some("claude-opus-5-5".into()), None, Via::Journal).at(9);
    assert_eq!(
        now.or_cached(Some(&kept)).to_json(),
        json!({"model":"claude-opus-5-5","modelSource":"cli","via":"journal","confirmedAt":9})
    );
    // Only reported values may be kept; a setting alone is nothing to keep.
    assert_eq!(
        RuntimeFacts::default()
            .or_setting(Some("sonnet"), Some("high"))
            .reported_only(),
        None
    );
    // A setting has no `via` or time; "auto" with nothing reported has no field at all.
    assert_eq!(
        RuntimeFacts::default()
            .or_setting(Some("sonnet"), None)
            .to_json(),
        json!({"model":"sonnet","modelSource":"setting"})
    );
    assert_eq!(
        RuntimeFacts::default()
            .or_cached(None)
            .or_setting(None, None)
            .to_json(),
        json!({})
    );
}
