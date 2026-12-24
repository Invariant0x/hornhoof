//! V2 Mailbox: persistent per-agent mailbox, a native Rust port of mail/mailbox.go.
//! The state is the JSON array of deliveries, byte-compatible with the V2 format.
//! Locking and atomic persistence are the caller's job.
//! Status codes: 400 bad input, 404 unknown id, 409 request conflict,
//! 500 corrupt state or no entropy, 507 size limit.

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const MAX_TEXT: usize = 16384;
const MAX_REQUEST: usize = 80;
const MAX_STATE_BYTES: usize = 16 << 20;
const MAX_PAGE: usize = 200;
const MAX_IDS: usize = 200;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Sender of a letter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Party {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub department: Option<Value>,
}

/// One message in a mailbox. `unread` is the human read bit only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sender: Party,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub task: Option<Value>,
    #[serde(default = "zero_time")]
    pub received_at: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub unread: bool,
}

/// One screen of letters, newest first, with mailbox counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub letters: Vec<Letter>,
    pub total: usize,
    pub unread_count: usize,
    pub more: bool,
    pub mode: Option<String>,
    pub inherited_mode: String,
    pub effective_mode: String,
    pub can_change_mode: bool,
    pub can_mark_read: bool,
}

/// On-disk row. `state` is the agent receipt: "pending" until acked, then "done".
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Delivery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    state: String,
    #[serde(default, rename = "Request")]
    request: String,
    #[serde(rename = "Letter")]
    letter: Letter,
}

/// Mailbox of one agent.
#[derive(Debug, Default)]
pub struct Mailbox {
    rows: Vec<Delivery>,
}

fn zero_time() -> String {
    "0001-01-01T00:00:00Z".into()
}

fn rfc3339(secs: i64, nanos: u32) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let mut s = format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    );
    if nanos > 0 {
        s.push_str(format!(".{nanos:09}").trim_end_matches('0'));
    }
    s.push('Z');
    s
}

fn now() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    rfc3339(d.as_secs() as i64, d.subsec_nanos())
}

pub fn rfc3339_ms(ms: u64) -> String {
    let secs = (ms / 1_000) as i64;
    let nanos = ((ms % 1_000) * 1_000_000) as u32;
    rfc3339(secs, nanos)
}

fn new_id() -> Result<String, u16> {
    let mut b = [0u8; 26];
    OsRng.try_fill_bytes(&mut b).map_err(|_| 500u16)?;
    Ok(b.iter()
        .map(|x| ALPHABET[(x & 31) as usize] as char)
        .collect())
}

impl Mailbox {
    /// Restores a mailbox from its stored state (`None` or JSON null means empty).
    pub fn load(state: Option<&Value>) -> Result<Mailbox, u16> {
        let mut rows = match state {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => Vec::<Delivery>::deserialize(v).map_err(|_| 500u16)?,
        };
        // Older releases used the visible unread bit as the processing receipt.
        for r in &mut rows {
            if r.state.is_empty() && r.letter.unread {
                r.state = "pending".into();
            }
        }
        Ok(Mailbox { rows })
    }

    /// Serializes the current mailbox state without consuming it.
    pub fn to_state(&self) -> Value {
        serde_json::to_value(&self.rows).unwrap_or(Value::Null)
    }

    /// Returns the state to persist.
    #[cfg(test)]
    pub fn into_state(self) -> Value {
        self.to_state()
    }

    fn unread(&self) -> usize {
        self.rows.iter().filter(|r| r.letter.unread).count()
    }

    /// Adds a letter. Ok((letter, true)) when created, Ok((first letter, false)) on an
    /// idempotent repeat of the same sender+request id, Err(409) when the text differs.
    #[cfg(test)]
    pub fn send(&mut self, req: &str, text: &str, from: Party) -> Result<(Letter, bool), u16> {
        self.send_about(req, text, from, None)
    }

    /// Whether any letter was ever put in with this request id, whoever sent it.
    pub fn has_request(&self, req: &str) -> bool {
        self.rows.iter().any(|x| x.request == req)
    }

    /// The letter this sender already wrote under this request id, whatever its text.
    pub fn by_request(&self, req: &str, from: &Party) -> Option<&Letter> {
        self.rows
            .iter()
            .find(|x| {
                x.letter.sender.kind == from.kind
                    && x.letter.sender.id == from.id
                    && x.request == req
            })
            .map(|x| &x.letter)
    }

    /// Like [`Mailbox::send`], with the task the letter is about (`{id, title}`), for the reader to open.
    pub fn send_about(
        &mut self,
        req: &str,
        text: &str,
        from: Party,
        task: Option<Value>,
    ) -> Result<(Letter, bool), u16> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_TEXT || req.is_empty() || req.len() > MAX_REQUEST {
            return Err(400);
        }
        let dup = self.rows.iter().find(|x| {
            x.letter.sender.kind == from.kind && x.letter.sender.id == from.id && x.request == req
        });
        if let Some(x) = dup {
            return if x.letter.text == text {
                Ok((x.letter.clone(), false))
            } else {
                Err(409)
            };
        }
        let letter = Letter {
            id: new_id()?,
            sender: from,
            kind: "message".into(),
            source: None,
            task,
            received_at: now(),
            text: text.into(),
            unread: true,
        };
        self.rows.push(Delivery {
            state: "pending".into(),
            request: req.into(),
            letter: letter.clone(),
        });
        match serde_json::to_vec(&self.rows) {
            Ok(bytes) if bytes.len() <= MAX_STATE_BYTES => {}
            _ => {
                self.rows.pop();
                return Err(507);
            }
        }
        Ok((letter, true))
    }

    /// Up to `limit` letters, newest first, older than the letter id `before` ("" = from the newest).
    pub fn page(&self, before: &str, limit: usize) -> Result<Page, u16> {
        self.page_where(before, limit, |_| true)
    }

    /// Select before limiting: old pending work stays visible even behind a long delivered history.
    pub fn page_where(
        &self,
        before: &str,
        limit: usize,
        keep: impl Fn(&str) -> bool,
    ) -> Result<Page, u16> {
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(400);
        }
        let mut p = Page {
            letters: Vec::new(),
            total: self.rows.len(),
            unread_count: self.unread(),
            more: false,
            mode: None,
            inherited_mode: "inbox".into(),
            effective_mode: "inbox".into(),
            can_change_mode: false,
            can_mark_read: true,
        };
        let mut found = before.is_empty();
        for x in self.rows.iter().rev() {
            if !found {
                found = x.letter.id == before;
                continue;
            }
            if !keep(&x.letter.id) {
                continue;
            }
            if p.letters.len() == limit {
                p.more = true;
                break;
            }
            p.letters.push(x.letter.clone());
        }
        if found { Ok(p) } else { Err(400) }
    }

    /// The letters without an agent ack, the oldest first. Pulling consumes nothing.
    #[cfg(test)]
    pub fn pull(&self) -> Result<Vec<Letter>, u16> {
        self.pull_where(|_| true)
    }

    /// The pending letters the caller still delivers, the oldest first.
    pub fn pull_where(&self, keep: impl Fn(&str) -> bool) -> Result<Vec<Letter>, u16> {
        Ok(self
            .rows
            .iter()
            .filter(|r| r.state == "pending" && keep(&r.letter.id))
            .map(|r| r.letter.clone())
            .collect())
    }

    /// Returns true if the letter exists in the mailbox and has not received an agent ack.
    pub fn is_pending(&self, id: &str) -> bool {
        self.rows
            .iter()
            .any(|r| r.letter.id == id && r.state != "done")
    }

    /// Returns all letters in chronological order (oldest first).
    pub fn chronological_letters(&self) -> Vec<Letter> {
        self.rows.iter().map(|r| r.letter.clone()).collect()
    }

    /// Marks listed pending letters as abandoned (not processed, no agent receipt).
    /// Abandoned letters remain in history with their idempotency keys, are never pulled again,
    /// keep their human unread bit untouched, and never affect already done or other pending rows.
    /// Unknown id: Err(404), nothing changes.
    pub fn abandon(&mut self, ids: &[String]) -> Result<bool, u16> {
        if ids.is_empty() || ids.len() > MAX_IDS {
            return Err(400);
        }
        let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let known: HashSet<&str> = self.rows.iter().map(|r| r.letter.id.as_str()).collect();
        if wanted.iter().any(|id| !known.contains(id)) {
            return Err(404);
        }
        let mut changed = false;
        for r in &mut self.rows {
            if wanted.contains(r.letter.id.as_str()) && r.state == "pending" {
                r.state = "abandoned".into();
                changed = true;
            }
        }
        Ok(changed)
    }

    /// Takes these letters out of the box for good.
    pub fn remove(&mut self, ids: &HashSet<String>) {
        self.rows.retain(|r| !ids.contains(&r.letter.id));
    }

    /// Returns the chronological position of a letter (0 = oldest).
    pub fn order_index(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.letter.id == id)
    }

    /// Marks all letters or the listed ids as read by a human and returns `(unread_left, changed)`.
    /// With `agent_receipt` it also acks the pending letters. Unknown id: Err(404), nothing changes.
    pub fn mark_checked(
        &mut self,
        all: bool,
        ids: &[String],
        agent_receipt: bool,
    ) -> Result<(usize, bool), u16> {
        if all != ids.is_empty() || ids.len() > MAX_IDS {
            return Err(400);
        }
        let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let known: HashSet<&str> = self.rows.iter().map(|r| r.letter.id.as_str()).collect();
        if wanted.iter().any(|id| !known.contains(id)) {
            return Err(404);
        }
        let mut changed = false;
        for r in &mut self.rows {
            if all || wanted.contains(r.letter.id.as_str()) {
                if r.letter.unread {
                    r.letter.unread = false;
                    changed = true;
                }
                if agent_receipt && r.state == "pending" {
                    r.state = "done".into();
                    changed = true;
                }
            }
        }
        Ok((self.unread(), changed))
    }

    /// Marks all letters or the listed ids as read by a human and returns the unread count left.
    /// With `agent_receipt` it also acks the pending letters. Unknown id: Err(404), nothing changes.
    #[cfg(test)]
    pub fn mark(&mut self, all: bool, ids: &[String], agent_receipt: bool) -> Result<usize, u16> {
        self.mark_checked(all, ids, agent_receipt)
            .map(|(unread, _)| unread)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn owner() -> Party {
        Party {
            kind: "person".into(),
            id: "owner".into(),
            name: "Owner".into(),
            ..Party::default()
        }
    }

    fn ids(v: &[&Letter]) -> Vec<String> {
        v.iter().map(|l| l.id.clone()).collect()
    }

    #[test]
    fn send_then_page_shows_unread_letter_with_counts() {
        let mut b = Mailbox::default();
        let (l, created) = b.send("r1", "  Review the launch.  ", owner()).unwrap();
        assert!(created && l.text == "Review the launch." && l.unread && l.kind == "message");
        assert_eq!(l.sender, owner());
        assert_eq!(l.id.len(), 26);
        let p = b.page("", 10).unwrap();
        assert_eq!(p.letters.len(), 1);
        assert_eq!(p.letters[0].id, l.id);
        assert!((p.total, p.unread_count, p.more, p.can_mark_read) == (1, 1, false, true));
        assert_eq!(p.effective_mode, "inbox");
    }

    #[test]
    fn page_bounds_and_paging() {
        let mut b = Mailbox::default();
        let l: Vec<Letter> = ["a", "b", "c"]
            .iter()
            .map(|r| b.send(r, r, owner()).unwrap().0)
            .collect();
        assert_eq!(b.page("", 0).unwrap_err(), 400);
        assert_eq!(b.page("", 201).unwrap_err(), 400);
        let p = b.page("", 2).unwrap();
        assert!(p.more && p.letters.len() == 2 && p.letters[0].id == l[2].id);
        let p = b.page(&l[1].id, 2).unwrap();
        assert!(!p.more && ids(&p.letters.iter().collect::<Vec<_>>()) == vec![l[0].id.clone()]);
        assert_eq!(b.page("missing", 2).unwrap_err(), 400);
        let pending = |id: &str| id != l[1].id;
        let first = b.page_where("", 1, pending).unwrap();
        assert!(first.more);
        assert_eq!(first.letters[0].id, l[2].id);
        let last = b.page_where(&l[2].id, 1, pending).unwrap();
        assert!(!last.more);
        assert_eq!(last.letters[0].id, l[0].id);
        assert_eq!(b.page_where("", 2, |_| false).unwrap().letters.len(), 0);
        assert_eq!(b.page("", 3).unwrap().letters.len(), 3);
    }

    #[test]
    fn repeated_request_is_idempotent() {
        let mut b = Mailbox::default();
        let first = b.send("r1", "hello", owner()).unwrap().0;
        let (again, created) = b.send("r1", "hello", owner()).unwrap();
        assert!(!created && again.id == first.id);
        assert_eq!(b.send("r1", "other", owner()).unwrap_err(), 409);
        assert_eq!(b.page("", 10).unwrap().total, 1);
        let other = Party {
            kind: "agent".into(),
            id: "other".into(),
            ..Party::default()
        };
        assert!(b.send("r1", "hello", other).unwrap().1);
    }

    #[test]
    fn send_refuses_bad_input_and_accepts_limits() {
        let mut b = Mailbox::default();
        for (r, t) in [
            ("r", ""),
            ("r", " \n\t "),
            ("r", &"x".repeat(16385)),
            ("", "hi"),
            (&"r".repeat(81), "hi"),
        ] {
            assert_eq!(b.send(r, t, owner()).unwrap_err(), 400);
        }
        assert!(b.send(&"r".repeat(80), &"x".repeat(16384), owner()).is_ok());
    }

    #[test]
    fn pull_returns_everything_pending_until_agent_ack() {
        let mut b = Mailbox::default();
        let first = b.send("a", "one", owner()).unwrap().0;
        let second = b.send("b", "two", owner()).unwrap().0;
        let got = b.pull().unwrap();
        assert_eq!(
            got.iter().map(|l| l.id.clone()).collect::<Vec<_>>(),
            vec![first.id.clone(), second.id.clone()]
        );
        assert_eq!(b.pull().unwrap().len(), 2);
        assert_eq!(b.page("", 5).unwrap().unread_count, 2);
        assert_eq!(
            b.mark(false, std::slice::from_ref(&first.id), true)
                .unwrap(),
            1
        );
        let got = b.pull().unwrap();
        assert!(got.len() == 1 && got[0].id == second.id);
        for i in 0..20 {
            b.send(&"r".repeat(i + 3), "m", owner()).unwrap();
        }
        assert_eq!(b.pull().unwrap().len(), 21);
    }

    #[test]
    fn human_read_and_agent_ack_are_separate() {
        let mut b = Mailbox::default();
        let l = b.send("a", "one", owner()).unwrap().0;
        assert_eq!(
            b.mark(false, std::slice::from_ref(&l.id), false).unwrap(),
            0
        );
        assert_eq!(b.pull().unwrap().len(), 1, "human read must not ack");
        b.mark(false, std::slice::from_ref(&l.id), true).unwrap();
        assert!(b.pull().unwrap().is_empty());
        let mut c = Mailbox::default();
        let m = c.send("a", "one", owner()).unwrap().0;
        c.mark(false, std::slice::from_ref(&m.id), true).unwrap();
        assert_eq!(c.page("", 5).unwrap().unread_count, 0);
    }

    #[test]
    fn mark_by_ids_all_and_refusals() {
        let mut b = Mailbox::default();
        let a = b.send("a", "one", owner()).unwrap().0;
        b.send("b", "two", owner()).unwrap();
        b.send("c", "three", owner()).unwrap();
        assert_eq!(
            b.mark(false, std::slice::from_ref(&a.id), false).unwrap(),
            2
        );
        assert_eq!(b.mark(true, &[], false).unwrap(), 0);
        let mut c = Mailbox::default();
        let l = c.send("a", "one", owner()).unwrap().0;
        assert_eq!(c.mark(false, &[], false).unwrap_err(), 400);
        assert_eq!(
            c.mark(true, std::slice::from_ref(&l.id), false)
                .unwrap_err(),
            400
        );
        assert_eq!(
            c.mark(false, &vec!["x".to_string(); MAX_IDS + 1], false)
                .unwrap_err(),
            400
        );
        assert_eq!(
            c.mark(false, &[l.id.clone(), "missing".into()], true)
                .unwrap_err(),
            404
        );
        assert_eq!(c.page("", 5).unwrap().unread_count, 1);
        assert_eq!(c.pull().unwrap().len(), 1, "a refused mark changed state");
    }

    #[test]
    fn reload_keeps_receipts_without_loss_or_double_delivery() {
        let mut b = Mailbox::default();
        let a = b.send("a", "one", owner()).unwrap().0;
        b.send("b", "two", owner()).unwrap();
        b.mark(false, std::slice::from_ref(&a.id), true).unwrap();
        let st = b.into_state();
        let mut b = Mailbox::load(Some(&st)).unwrap();
        assert_eq!(b.page("", 10).unwrap().total, 2);
        let got = b.pull().unwrap();
        assert!(got.len() == 1 && got[0].text == "two");
        b.mark(false, std::slice::from_ref(&a.id), true).unwrap();
        assert_eq!(
            b.pull().unwrap().len(),
            1,
            "repeated ack must change nothing"
        );
        let (again, created) = b.send("a", "one", owner()).unwrap();
        assert!(
            !created && again.id == a.id,
            "redelivery after reload must be idempotent"
        );
        assert_eq!(b.page("", 10).unwrap().total, 2);
    }

    #[test]
    fn state_keeps_the_go_json_format() {
        let mut b = Mailbox::default();
        b.send("r", "hi", owner()).unwrap();
        let st = b.into_state();
        let row = &st[0];
        assert_eq!(row["state"], "pending");
        assert_eq!(row["Request"], "r");
        let l = &row["Letter"];
        assert_eq!(l["kind"], "message");
        assert_eq!(l["unread"], true);
        assert!(l["source"].is_null() && l["task"].is_null());
        assert!(l["sender"]["role"].is_null() && l["sender"]["department"].is_null());
        assert!(l["receivedAt"].as_str().unwrap().ends_with('Z'));
        let p =
            serde_json::to_value(Mailbox::load(Some(&st)).unwrap().page("", 1).unwrap()).unwrap();
        for k in [
            "unreadCount",
            "inheritedMode",
            "effectiveMode",
            "canChangeMode",
            "canMarkRead",
            "mode",
        ] {
            assert!(p.get(k).is_some(), "{k}");
        }
    }

    #[test]
    fn older_unread_letters_are_still_pending() {
        let st = json!([
            {"Request": "a", "Letter": {"id": "l1", "text": "old", "unread": true}},
            {"Request": "b", "Letter": {"id": "l2", "text": "read"}}
        ]);
        let b = Mailbox::load(Some(&st)).unwrap();
        let got = b.pull().unwrap();
        assert!(got.len() == 1 && got[0].id == "l1");
    }

    #[test]
    fn corrupt_state_is_a_server_error_and_empty_state_loads() {
        assert_eq!(Mailbox::load(Some(&json!({"x": 1}))).unwrap_err(), 500);
        assert_eq!(Mailbox::load(Some(&json!("bad"))).unwrap_err(), 500);
        assert!(Mailbox::load(None).unwrap().pull().unwrap().is_empty());
        assert!(
            Mailbox::load(Some(&Value::Null))
                .unwrap()
                .pull()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn rfc3339_formatting() {
        assert_eq!(rfc3339(0, 0), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339(1_709_208_000, 500_000_000),
            "2024-02-29T12:00:00.5Z"
        );
        assert_eq!(rfc3339_ms(1_709_208_000_500), "2024-02-29T12:00:00.5Z");
    }

    #[test]
    fn abandon_preserves_history_idempotency_and_other_pending_without_agent_ack() {
        let mut b = Mailbox::default();
        let a = b.send("a", "Prepare plan", owner()).unwrap().0;
        let other = b.send("b", "Check bearings", owner()).unwrap().0;

        assert_eq!(b.abandon(&[]).unwrap_err(), 400);
        assert_eq!(
            b.abandon(&[a.id.clone(), "missing".into()]).unwrap_err(),
            404
        );
        assert_eq!(b.pull().unwrap().len(), 2);

        assert!(b.abandon(std::slice::from_ref(&a.id)).unwrap());
        assert!(!b.abandon(std::slice::from_ref(&a.id)).unwrap());
        assert!(
            b.is_pending(&a.id),
            "abandoned letter must not have agent ack"
        );

        // Reload preserves abandoned state and keeps other pending intact
        let st = b.into_state();
        let mut reloaded = Mailbox::load(Some(&st)).unwrap();
        let pulled = reloaded.pull().unwrap();
        assert_eq!(pulled.len(), 1);
        assert_eq!(pulled[0].id, other.id);

        // History and unread bit preserved; idempotency and 409 conflict intact
        let page = reloaded.page("", 10).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.unread_count, 2);
        let (dup, created) = reloaded.send("a", "Prepare plan", owner()).unwrap();
        assert!(!created && dup.id == a.id);
        assert_eq!(
            reloaded.send("a", "Different text", owner()).unwrap_err(),
            409
        );

        // mark_checked with agent_receipt cannot retroactively mark an abandoned row as done
        reloaded
            .mark_checked(false, std::slice::from_ref(&a.id), true)
            .unwrap();
        assert!(reloaded.is_pending(&a.id));
    }
}
