//! The record of each action a model is asked for: kept in the mailbox, the one place that says what may
//! still be done about it. The compiled AICore rules change it by facts only, and it is written with the box,
//! so that an attempt is on the disk before the turn is handed over. An action is the letters of one turn.

use app_platform::turn_rules::{End, Error, Fact, Next, Record, Refusal, Report};
use axum::http::StatusCode;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use super::{DeliveryState, Failure, MailboxFile, fail, off_tab_worker};

/// By the id of the action. A route is the profile an attempt was given to.
pub(super) type Records = BTreeMap<String, Record>;

/// After so many turns that are over without an answer the letters are given up.
const TRIES: u32 = 3;

impl MailboxFile {
    /// Begins the record of `id` unless the box has one. `None`: it was begun; else whether the one kept is of
    /// this same content.
    pub(super) fn record_of(
        &mut self,
        id: &str,
        content: &str,
        tries: u32,
    ) -> Result<Option<bool>, Error> {
        if let Some(kept) = self.records.get(id) {
            return kept.matches(content).map(Some);
        }
        let record = Record::new(id, content, tries)?;
        self.records.insert(id.to_owned(), record);
        Ok(None)
    }

    /// Takes a fact about the action `id`; a refused one leaves the record as it was.
    pub(super) fn fact(&mut self, id: &str, fact: Fact) -> Result<(), Error> {
        // A box names no record it does not hold.
        let Some(record) = self.records.get(id) else {
            return Err(Error::Refused(Refusal::NoSuchAttempt));
        };
        let after = record.after(&fact)?;
        self.records.insert(id.to_owned(), after);
        Ok(())
    }

    fn record(&self, letter: &str) -> Option<&Record> {
        self.records.get(self.meta.get(letter)?.action.as_deref()?)
    }

    pub(super) fn next_of(&self, letter: &str) -> Option<Next> {
        self.record(letter).map(Record::next)
    }

    /// Whether an attempt of this letter may be at work, or nobody can tell how it ended.
    pub(super) fn out(&self, letter: &str) -> bool {
        matches!(self.next_of(letter), Some(Next::Ask(_) | Next::Stuck(_)))
    }

    /// Whether a turn of this letter may have done some work: it is given again with the same letters only.
    pub(super) fn begun(&self, letter: &str) -> bool {
        self.record(letter).is_some_and(Record::may_have_begun)
    }

    fn attempts_of(&self, letter: &str) -> Vec<Option<Report>> {
        self.record(letter).map_or_else(Vec::new, Record::attempts)
    }

    /// Whether the last attempt never reached a client.
    pub(super) fn unsent(&self, letter: &str) -> bool {
        self.attempts_of(letter).last() == Some(&Some(Report::NotSent))
    }

    /// The turns of this letter that are over without an answer.
    pub(super) fn failed(&self, letter: &str) -> u32 {
        let attempts = self.attempts_of(letter);
        let failed = attempts.iter().filter(|a| **a == Some(Report::Failed));
        u32::try_from(failed.count()).unwrap_or(u32::MAX)
    }

    fn action_of(&self, letters: &[String]) -> (String, String) {
        let metas = letters.iter().filter_map(|id| self.meta.get(id));
        let requests: Vec<&str> = metas.map(|m| m.request_id.as_str()).collect();
        let mailbox = self.load_mailbox().ok();
        let said: Vec<_> = mailbox
            .map(|mailbox| mailbox.chronological_letters())
            .unwrap_or_default()
            .into_iter()
            .filter(|l| letters.contains(&l.id))
            .map(|l| (l.text, l.task))
            .collect();
        let said = serde_json::to_vec(&(&requests, said)).unwrap_or_default();
        let content = app_platform::ports::linking::hex(&Sha256::digest(said));
        (self.action_id(letters), content)
    }

    /// The action of these letters: the one already asked with any of them, else the one they make.
    pub(super) fn action_id(&self, letters: &[String]) -> String {
        let metas: Vec<_> = letters.iter().filter_map(|id| self.meta.get(id)).collect();
        let asked = metas
            .iter()
            .filter_map(|m| m.action.clone())
            .find(|id| self.records.get(id).is_some_and(Record::may_have_begun));
        asked.unwrap_or_else(|| {
            let requests: Vec<&str> = metas.iter().map(|m| m.request_id.as_str()).collect();
            let id = off_tab_worker::batch_request_id(&requests);
            // Two senders may use one request id: the second one's action has a number of its own.
            let free = !self.records.contains_key(&id)
                || metas.iter().any(|m| m.action.as_deref() == Some(&id));
            match letters.first().filter(|_| !free) {
                Some(letter) => off_tab_worker::batch_request_id(&[&id, letter]),
                None => id,
            }
        })
    }

    /// The letters are about to be handed over under `claim`: the new attempt, written with the box.
    pub(super) fn send_record(
        &mut self,
        letters: &[String],
        claim: &str,
        now: u64,
    ) -> Result<(), Error> {
        let (action, content) = self.action_of(letters);
        // Words changed before any turn of them had begun are another request under the same id.
        let changed = self.records.get(&action);
        if let Some(record) = changed.filter(|r| !r.may_have_begun())
            && !record.matches(&content)?
        {
            self.records.remove(&action);
        }
        self.record_of(&action, &content, TRIES)?;
        // A new attempt after one that may have worked has a request id of its own.
        let again = self
            .records
            .get(&action)
            .is_some_and(Record::may_have_begun);
        let route = letters
            .iter()
            .find_map(|id| self.meta.get(id)?.binding.profile_id.clone())
            .unwrap_or_default();
        self.attempt(&action, claim, route, self.memory.since)?;
        for id in letters {
            if let Some(m) = self.meta.get_mut(id) {
                m.action = Some(action.clone());
                m.retry.again += u32::from(again);
                m.retry.sent_ms = now;
            }
        }
        Ok(())
    }

    /// A new attempt, resting on the memory of the agent that `generation` began.
    fn attempt(
        &mut self,
        action: &str,
        claim: &str,
        route: String,
        generation: u64,
    ) -> Result<(), Error> {
        let claim = claim.to_owned();
        self.fact(
            action,
            Fact::Claimed {
                claim: claim.clone(),
            },
        )?;
        // The crew is one audience: nothing is counted by audiences here.
        let authority = Some(json!({ "life": 1, "generation": generation, "audiences": {} }));
        self.fact(
            action,
            Fact::Sent {
                claim,
                route,
                authority,
            },
        )
    }

    fn actions(&self, letters: &[String]) -> Vec<String> {
        let metas = letters.iter().filter_map(|id| self.meta.get(id));
        let mut actions: Vec<String> = metas.filter_map(|m| m.action.clone()).collect();
        actions.dedup();
        actions
    }

    /// What is proven of the last attempt of these letters.
    pub(super) fn report(&mut self, letters: &[String], report: Report) -> Result<(), Failure> {
        for action in self.actions(letters) {
            let attempts = self.records.get(&action).map_or(0, |r| r.attempts().len());
            let Ok(attempt) = u32::try_from(attempts) else {
                continue;
            };
            match self.fact(&action, Fact::Reported { attempt, report }) {
                // Refused: nothing was ever sent, so there is nothing to report on.
                Ok(()) | Err(Error::Refused(_)) => {}
                Err(error) => return Err(unruled(error)),
            }
        }
        Ok(())
    }

    /// The answer of these letters' turn has come and is kept: whether it may be told.
    pub(super) fn may_tell(&mut self, letters: &[String], excluded: bool) -> Result<bool, Failure> {
        self.report(letters, Report::Answered)?;
        let floors = json!({ "life": 0, "generation": self.memory.since, "epochs": {} });
        let floors = (!excluded).then_some(floors);
        for action in self.actions(letters) {
            if let Some(record) = self.records.get(&action)
                && record.tell(floors.clone()).map_err(unruled)?.is_err()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `Stopped` or `GivenUp` for an action once none of its letters is left beside these.
    pub(super) fn end_records(&mut self, letters: &[String], fact: &Fact) {
        for action in self.actions(letters) {
            let held = self.meta.iter().any(|(id, m)| {
                m.action.as_ref() == Some(&action)
                    && !letters.contains(id)
                    && !matches!(
                        m.delivery_state,
                        DeliveryState::Completed | DeliveryState::Abandoned
                    )
            });
            if !held {
                let _ = self.fact(&action, fact.clone());
            }
        }
    }

    /// The letters closed because nobody could tell how their turn ended, by that turn, while its answer may
    /// still be told.
    pub(super) fn unheard(&self) -> Vec<Vec<String>> {
        let mut turns: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (id, m) in &self.meta {
            // Not the board's own letters: the captain has heard they are lost, and the board has moved on.
            if m.delivery_state == DeliveryState::Abandoned
                && m.sender_id != "task-turns"
                && m.error_code.as_deref() == Some("outcome_unknown")
                && let Some(action) = m.action.as_deref()
                && let Some(Next::Over(End::GivenUp)) = self.records.get(action).map(Record::next)
            {
                turns.entry(action).or_default().push(id.clone());
            }
        }
        turns.into_values().collect()
    }

    /// The holder of `claim` is gone; an attempt it sent stays open.
    pub(super) fn drop_claim(&mut self, letters: &[String], claim: &str) {
        for action in self.actions(letters) {
            let claim = claim.to_owned();
            let _ = self.fact(&action, Fact::Dropped { claim });
        }
    }

    /// A box from before the records: a turn that is out, or may have begun, becomes an open attempt, once.
    pub(super) fn upgrade(mut self) -> std::io::Result<Self> {
        let mut turns: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, m) in &self.meta {
            // The core's program keeps the record of its own turns.
            let core = |l: &super::ActiveLease| {
                l.holder == super::core_turn::HOLDER && l.letter_ids.contains(id)
            };
            if self.leases().any(core) {
                continue;
            }
            let repeat = m.retry.check || m.retry.lost || m.retry.again > 0;
            let out = m.delivery_state == DeliveryState::Claimed
                || m.delivery_state == DeliveryState::Pending && repeat;
            if out && m.action.is_none() {
                let held = self.leases().find(|l| l.letter_ids.contains(id));
                let turn = held
                    .map(|l| l.claim_id.clone())
                    .or_else(|| m.batch_id.clone())
                    .unwrap_or_else(|| id.clone());
                turns.entry(turn).or_default().push(id.clone());
            }
        }
        for (turn, letters) in turns {
            // It counted a repeat at the failure already: the turn in question had the number before.
            for id in &letters {
                if let Some(m) = self.meta.get_mut(id)
                    && m.delivery_state == DeliveryState::Pending
                    && (!m.retry.check || m.error_code.as_deref() == Some("outcome_unknown"))
                {
                    m.retry.again = m.retry.again.saturating_sub(1);
                    m.retry.check = true;
                }
            }
            let (action, content) = self.action_of(&letters);
            let Some(first) = letters.first().and_then(|id| self.meta.get(id)) else {
                continue;
            };
            let lost = first.retry.failures.saturating_sub(first.retry.unsent);
            let tries = TRIES.saturating_sub(lost.saturating_sub(1)).max(1);
            let route = first.binding.profile_id.clone().unwrap_or_default();
            let sent_ms = first.first_claimed_at_ms.unwrap_or(0);
            let held = self.leases().any(|l| l.claim_id == turn);
            let unruled = |error| std::io::Error::other(format!("{error:?}"));
            self.record_of(&action, &content, tries).map_err(unruled)?;
            let generation = if sent_ms < self.memory.since {
                0
            } else {
                self.memory.since
            };
            self.attempt(&action, &turn, route, generation)
                .map_err(unruled)?;
            for id in &letters {
                if let Some(m) = self.meta.get_mut(id) {
                    m.action = Some(action.clone());
                    m.retry.sent_ms = sent_ms;
                }
            }
            if !held {
                self.drop_claim(&letters, &turn);
            }
        }
        Ok(self)
    }

    /// Records of letters that are gone go with them, unless an attempt may still be at work.
    pub(super) fn forget_records(&mut self) {
        let meta = &self.meta;
        self.records.retain(|id, record| {
            !record.may_go() || meta.values().any(|m| m.action.as_deref() == Some(id))
        });
    }
}

pub(super) fn unruled(error: Error) -> Failure {
    let message = "The rules of a turn could not be applied";
    eprintln!("{message}: {error:?}");
    fail(StatusCode::INTERNAL_SERVER_ERROR, message)
}
