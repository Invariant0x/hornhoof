//! F45: the steps of an Antigravity 1.5.28 journal. The lines are written by hand, without anybody's data.
use super::*;
use serde_json::{Value, json};

/// A letter as the lane pastes it: several lines, and the signs Go writes as `\u003c`, `\u003e`, `\u0026`.
const LETTER: &str = "SYSTEM:\nТы агент Мира.\nUSER: a < b && c > d?";

/// One line as Go writes it: `<`, `>` and `&` inside strings are escaped.
fn line(step: Value) -> String {
    step.to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

fn user(step: u64, letter: &str) -> String {
    let content = format!(
        "<USER_REQUEST>\n{letter}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>x</ADDITIONAL_METADATA>"
    );
    line(
        json!({"step_index":step,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":content}),
    )
}

fn planner(step: u64, status: &str, content: &str) -> Value {
    json!({"step_index":step,"source":"MODEL","type":"PLANNER_RESPONSE","status":status,"content":content,
        "thinking":"тайные мысли"})
}

fn with_tools(step: u64, content: &str) -> String {
    let mut v = planner(step, "DONE", content);
    v["tool_calls"] = json!([{"name":"view_file","args":{"path":"тайный путь"}}]);
    line(v)
}

fn turn() -> Turn {
    Turn::new(LETTER, HashMap::new())
}

fn records(turn: &mut Turn, lines: &[String]) -> Vec<Record> {
    turn.records(&lines.iter().map(String::as_str).collect::<Vec<_>>())
}

fn answered(step: u64, text: &str) -> Record {
    Record::Assistant {
        text: text.into(),
        message: Some(step.to_string()),
        stop: Some("end_turn".into()),
        error: false,
        split: false,
    }
}

#[test]
fn only_our_message_and_its_final_content_come_out() {
    let lines = [
        line(planner(1, "DONE", "ответ прошлого хода")),
        user(4, LETTER),
        with_tools(5, "Сейчас посмотрю"),
        line(
            json!({"step_index":6,"source":"MODEL","type":"VIEW_FILE","status":"DONE","content":"внутри файла"}),
        ),
        line(json!({"step_index":7,"type":"SOMETHING_NEW"})),
        "не json".into(),
        line(planner(8, "RUNNING", "Почти")),
        line(planner(8, "DONE", "Да")),
        line(planner(8, "DONE", "Да, верно.")),
        "{\"step_index\":9,\"type\":\"PLANNER_RESP".into(),
    ];
    let out = records(&mut turn(), &lines);
    // The longer repeat of one step is taken; thinking, tool calls and the text beside them are not.
    assert_eq!(out, [Record::User, answered(8, "Да, верно.")]);
    assert_eq!(
        super::super::fold(&out),
        super::super::Progress::Done(Ok("Да, верно.".into()))
    );
}

#[test]
fn another_agents_letter_with_the_same_first_line_is_not_ours() {
    let neighbour = user(0, "SYSTEM:\nТы агент Борис.\nUSER: a < b && c > d?");
    assert!(!turn().held_by(&neighbour));
    let lines = [neighbour, line(planner(1, "DONE", "чужой ответ"))];
    assert_eq!(records(&mut turn(), &lines), []);
}

#[test]
fn spaces_and_line_breaks_do_not_hide_our_letter() {
    let reshaped = user(0, "  SYSTEM:\r\n\tТы агент  Мира. USER: a < b && c > d?  ");
    assert!(turn().held_by(&reshaped));
    // Go leaves out a zero `step_index`: the first message of a conversation may have none.
    let mut first: Value = serde_json::from_str(&reshaped).unwrap();
    first.as_object_mut().unwrap().remove("step_index");
    let out = records(&mut turn(), &[line(first), line(planner(1, "DONE", "Ок"))]);
    assert_eq!(out, [Record::User, answered(1, "Ок")]);
    // A letter of nothing matches nothing.
    assert!(!Turn::new("  \n", HashMap::new()).held_by(&reshaped));
}

#[test]
fn a_turn_read_in_pieces_takes_no_answer_of_an_earlier_one() {
    let mut turn = turn();
    assert_eq!(records(&mut turn, &[user(10, LETTER)]), [Record::User]);
    // A late repeat of the answer before our letter, an answer without words, one still being written.
    let late = [
        line(planner(9, "DONE", "ответ прошлого хода")),
        line(planner(11, "DONE", "")),
        line(planner(12, "RUNNING", "пишу")),
    ];
    assert_eq!(records(&mut turn, &late), []);
    assert_eq!(
        records(&mut turn, &[line(planner(12, "DONE", "Готово"))]),
        [answered(12, "Готово")]
    );
}

#[test]
fn the_turn_read_again_has_ended_with_the_longer_writing_of_its_answer() {
    let mut turn = turn();
    let mut lines = vec![user(4, LETTER), line(planner(8, "DONE", "Да"))];
    assert_eq!(
        records(&mut turn, &lines),
        [Record::User, answered(8, "Да")]
    );
    lines.push(line(planner(8, "DONE", "Да, верно.")));
    lines.push(line(planner(9, "DONE", "Ещё один, более длинный шаг")));
    let out = records(&mut turn, &lines);
    assert_eq!(out, [Record::User, answered(8, "Да, верно.")]);
    assert_eq!(
        super::super::fold(&out),
        super::super::Progress::Done(Ok("Да, верно.".into()))
    );
}

#[test]
fn a_journal_is_read_from_where_it_stood_before_the_letter() {
    let journal = PathBuf::from("brain/c1/transcript_full.jsonl");
    let turn = Turn::new(LETTER, HashMap::from([(journal.clone(), 40)]));
    assert_eq!(turn.before(&journal), 40);
    assert_eq!(
        turn.before(&PathBuf::from("brain/new/transcript_full.jsonl")),
        0
    );
}
