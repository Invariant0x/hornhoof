use super::runtime::{self};
use app_core::crew_words::{ONE_ANSWER, RULES, TOOLS, talk_line};
use serde_json::{Value, json};

use super::MAX_HISTORY_TOTAL;
const KEEP_EVENTS: usize = 12;
pub(super) const REPLY_TOO_LARGE: &str = "The model's answer is too large";

#[derive(Debug, PartialEq)]
enum Role {
    User,
    Assistant,
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

/// The latest lines of the history and the letter of a request `validate_chat` let through.
fn parse(body: &Value) -> (Vec<(Role, String)>, String) {
    let all = body["history"].as_array().map_or(&[][..], Vec::as_slice);
    let last = &all[all.len().saturating_sub(KEEP_EVENTS)..];
    let history = last.iter().filter_map(|item| {
        let role = match item["role"] == "assistant" {
            true => Role::Assistant,
            false => Role::User,
        };
        let text = clean(item["text"].as_str()?);
        (!text.is_empty()).then_some((role, text))
    });
    let message = body["message"].as_str().unwrap_or_default();
    (history.collect(), message.to_owned())
}

/// What a talk that begins anew has to know of `history` (`[{role, text}]`).
pub(super) fn opening(history: &Value) -> String {
    let (history, _) = parse(&json!({ "history": history, "message": "" }));
    latest(&history, runtime::filters::PROMPT_BYTES)
}

/// The rules a chat's prompt opens with: a client with a system place gets them there.
fn visible(text: &str) -> String {
    text.lines()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            // A line of a sign-in goes whole, as does one that holds a secret.
            if app_core::secrets::hide(line, "") != line
                || [
                    "bearer ",
                    "access_token",
                    "refresh_token",
                    "authorization:",
                    "oauth/authorize?",
                    "api_key=",
                    "api-key:",
                    "user_code=",
                    "/o/oauth2/",
                ]
                .iter()
                .any(|key| lower.contains(key))
            {
                return "[…]".to_owned();
            }
            line.chars()
                .filter(|c| *c == '\t' || !c.is_control())
                .collect()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn rules(language: &str) -> String {
    format!("{RULES}\n{TOOLS}\n\n{}\n{ONE_ANSWER}", talk_line(language))
}

/// The latest lines of the history that fit in `bytes`, one under another.
fn latest(history: &[(Role, String)], mut bytes: usize) -> String {
    let mut chars = MAX_HISTORY_TOTAL;
    let mut lines: Vec<String> = Vec::new();
    for (role, text) in history.iter().rev() {
        let shown = clean(&visible(text));
        if shown.is_empty() {
            continue;
        }
        let line = match role {
            Role::User => format!("User: {shown}\n"),
            Role::Assistant => format!("Assistant: {shown}\n"),
        };
        let said = shown.chars().count();
        if line.len() > bytes || said > chars {
            // An answer goes with the question that did not fit.
            if lines.len() > 1 {
                lines.pop_if(|line| line.starts_with("Assistant: "));
            }
            break;
        }
        bytes -= line.len();
        chars -= said;
        lines.push(line);
    }
    lines.reverse();
    lines.concat()
}

fn build_prompt(history: &[(Role, String)], message: &str, language: &str) -> String {
    let header = format!("{}\n\n", rules(language));
    let tail = format!("User: {message}\nAssistant:");
    let room = runtime::filters::PROMPT_BYTES.saturating_sub(header.len() + tail.len());
    format!("{header}{}{tail}", latest(history, room))
}

pub(super) fn finalize_reply(raw: &str) -> Result<String, String> {
    let answer = clean(raw);
    if answer.is_empty() {
        return Err("No model reply".into());
    }
    if !runtime::filters::reply_within_bounds(&answer) {
        return Err(REPLY_TOO_LARGE.into());
    }
    Ok(answer)
}

pub(super) fn standing_of(message: &str, language: &str) -> Vec<String> {
    let mut standing = vec![rules(language)];
    app_core::standing::sift(message, |part| {
        standing.push(part.to_owned());
        false
    });
    standing
}

/// The prompt for a client that holds the rules of every chat already.
fn without_rules(prompt: String, language: &str) -> String {
    match prompt.strip_prefix(&rules(language)) {
        Some(rest) => rest.trim_start().to_owned(),
        None => prompt,
    }
}

/// F69 P3: the prompt of a turn on a fleet machine's line, whose session is new each turn (the history and the
/// message), and what stands beside it.
pub(super) fn fleet_prompts(body: &Value) -> (String, String) {
    let (history, message) = parse(body);
    let language = body["language"].as_str().unwrap_or_default();
    let standing = standing_of(&message, language);
    let message = app_core::standing::sift(&message, |_| false);
    let prompt = without_rules(build_prompt(&history, &message, language), language);
    (prompt, standing.join("\n\n"))
}

/// F65 H3: a letter with files to a lane whose CLI receives none (OpenCode in a task's copy) is refused
/// before the turn, never sent on without them.
pub(super) const ATTACHMENTS_UNSUPPORTED: &str =
    "This CLI takes no files: the letter with files was not sent";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_turn_sent_to_another_computer_names_no_language_nobody_chose() {
        let history = json!([{ "role": "user", "text": "раньше" }]);
        let body = json!({ "message": "Привет", "history": history });
        let (prompt, standing) = fleet_prompts(&body);
        // The session of this turn is new: it is given the whole talk.
        assert!(prompt.contains("раньше"), "{prompt}");
        assert!(standing.contains("in their language,"), "{standing}");
        let told = format!("{standing}{prompt}");
        assert!(!told.contains("The captain's language"), "{told}");
    }

    #[test]
    fn the_constant_block_goes_to_the_system_place_and_not_into_the_letter() {
        let letter = format!(
            "{}\nnews of today\n\nПривет",
            app_core::standing::mark("how to use the vault")
        );
        let body = json!({"message": letter, "history": [], "language": "ru"});
        let (asked, system) = fleet_prompts(&body);
        assert_eq!(system, format!("{}\n\nhow to use the vault", rules("ru")));
        assert!(
            asked.contains("news of today") && asked.contains("Привет"),
            "{asked}"
        );
        assert!(!asked.contains("how to use the vault"), "{asked}");
        assert!(!asked.contains(RULES), "{asked}");
    }

    #[test]
    fn a_prompt_holds_the_letter_as_written_and_the_latest_of_the_history() {
        assert_eq!(parse(&json!({"message": "  \nпривет\n"})).1, "  \nпривет\n");
        let items: Vec<Value> = (0..20)
            .map(|i| json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "text": format!("т{i}")}))
            .collect();
        let (history, message) = parse(&json!({"message": "привет", "history": items}));
        assert_eq!(history.len(), KEEP_EVENTS);
        assert_eq!(history[0].1, "т8");
        let prompt = build_prompt(&history, &message, "ru");
        assert!(prompt.ends_with("User: привет\nAssistant:"));
        assert!(!prompt.contains("JSON"));
        assert!(prompt.contains("The captain's language: Russian."));
        assert!(prompt.contains(ONE_ANSWER));
        // A language the screen does not offer yet is named by its code.
        assert!(build_prompt(&[], "Hello", "zh").contains("zh"));
        // Explicit separate plan request from first-officer passes through intact.
        let plan = build_prompt(
            &[],
            "Return only JSON matching {\"goal\":\"string\"}.",
            "en",
        );
        assert!(plan.contains("Return only JSON matching"));
        assert!(!plan.starts_with("If a JSON"));
    }

    #[test]
    fn reply_bound_preserves_valid_proposals_and_rejects_oversized() {
        // 12,000-char Cyrillic proposal (previously silently truncated at 8,000) stays intact.
        let valid_proposal = format!("{{\"plan\":\"{}\"}}", "п".repeat(12_000));
        assert_eq!(finalize_reply(&valid_proposal).unwrap(), valid_proposal);

        // The byte ceiling passes whole; past it the answer is too large, never cut.
        let exact = "я".repeat(runtime::filters::REPLY_BYTES / 2);
        assert_eq!(finalize_reply(&exact).unwrap(), exact);
        let over = format!("{exact}я");
        assert_eq!(finalize_reply(&over).unwrap_err(), REPLY_TOO_LARGE);
    }

    /// A letter with the crew's context around it, about 200 KB: the provider is given all of it, beside a
    /// history at its most.
    #[test]
    fn a_large_message_is_in_the_prompt_whole_beside_a_full_history() {
        let message = "Экипаж и навыки. ".repeat(6_000);
        let history = vec![(Role::Assistant, "x".repeat(MAX_HISTORY_TOTAL))];
        let prompt = build_prompt(&history, &message, "ru");
        assert!(prompt.contains(&message), "{}", prompt.len());
        assert!(prompt.contains(&history[0].1));
    }
}
