//! F45: one conversation journal of Antigravity, as 1.5.28 writes it:
//! `<home>/.gemini/antigravity-cli/brain/<conversation>/.system_generated/logs/transcript_full.jsonl`, one JSON
//! step a line with `type`, `source`, `status`, `step_index`, `content` and inner fields (`thinking`,
//! `tool_calls`). The compact `transcript.jsonl` beside it cuts long fields, and `history.jsonl` lists typed
//! prompts: neither is ever read.
//!
//! Pure: lines in, records out. No file and no tmux here.

use super::Record;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// The folder of the conversations, under the CLI's home.
pub(super) const BRAIN: &str = ".gemini/antigravity-cli/brain";
/// The whole journal, under a conversation's folder.
pub(super) const FULL: &str = ".system_generated/logs/transcript_full.jsonl";

/// The turn being asked: the letter, where every journal stood before it, and the step it became. The CLI's home
/// is shared by the agents of a profile and their letters begin alike, so the whole letter is compared.
#[derive(Default)]
pub(super) struct Turn {
    letter: String,
    before: HashMap<PathBuf, u64>,
    step: Option<u64>,
}

/// A text without its spaces and line breaks: the CLI keeps our words, not always our layout.
fn bare(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

impl Turn {
    /// `before`: what every journal held when the letter was about to be pasted.
    pub(super) fn new(letter: &str, before: HashMap<PathBuf, u64>) -> Self {
        Self {
            letter: bare(letter),
            before,
            step: None,
        }
    }

    /// Where the turn starts in a journal: what it held before the letter.
    pub(super) fn before(&self, journal: &Path) -> u64 {
        self.before.get(journal).copied().unwrap_or(0)
    }

    /// The step of our message, if this one is it. A zero `step_index` is left out by the CLI.
    fn asked(&self, step: &Value) -> Option<u64> {
        let content = step["content"].as_str()?;
        (step["type"] == "USER_INPUT"
            && !self.letter.is_empty()
            && bare(content).contains(&self.letter))
        .then(|| step["step_index"].as_u64().unwrap_or(0))
    }

    /// Whether this text of a journal holds the letter as a message of the person.
    pub(super) fn held_by(&self, text: &str) -> bool {
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|step| self.asked(&step).is_some())
    }

    /// New lines of the journal as `fold` takes them: our message, then its final answer and nothing else.
    /// Inner fields (thinking, tool calls) are never read out. A line that is not a step is passed over. Lines read
    /// again give our message again: a turn left behind by its request is read from its start.
    pub(super) fn records(&mut self, lines: &[&str]) -> Vec<Record> {
        let mut records = Vec::new();
        let mut answer: Option<(u64, String)> = None;
        for step in lines
            .iter()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        {
            if let Some(index) = self.asked(&step)
                && self.step.is_none_or(|ours| ours == index)
            {
                self.step = Some(index);
                records.push(Record::User);
            }
            let Some(ours) = self.step else { continue };
            let Some((index, text)) = final_of(&step).filter(|(index, _)| *index > ours) else {
                continue;
            };
            // A step written again is one step; the longer writing of it is the whole one.
            if answer
                .as_ref()
                .is_none_or(|(taken, kept)| *taken == index && kept.len() < text.len())
            {
                answer = Some((index, text.to_owned()));
            }
        }
        records.extend(answer.map(|(index, text)| Record::Assistant {
            text,
            message: Some(index.to_string()),
            stop: Some("end_turn".to_owned()),
            error: false,
            split: false,
        }));
        records
    }
}

/// The index and words of a final answer: the model's finished response that calls no tool. A response with tool
/// calls is a step on the way, its words are not the answer.
fn final_of(step: &Value) -> Option<(u64, &str)> {
    let calls = &step["tool_calls"];
    let is_final = step["type"] == "PLANNER_RESPONSE"
        && step["source"] == "MODEL"
        && step["status"] == "DONE"
        && (calls.is_null() || calls.as_array().is_some_and(Vec::is_empty));
    let text = step["content"]
        .as_str()
        .filter(|text| !text.trim().is_empty())?;
    Some((step["step_index"].as_u64()?, text)).filter(|_| is_final)
}

#[cfg(test)]
#[path = "../tests/antigravity_journal_tests.rs"]
mod tests;
