//! The limits of a Claude subscription. A lane's status line is told them after every answer (`with_status_line`);
//! for a subscription nobody has answered on yet, or once those figures are old, Claude Code's own /usage screen is
//! read in a disposable pane. No interaction with an agent terminal. A year-long token is told nothing there: with no valid
//! figure at all, such a pane asks the cheapest model one shortest question, and its status line tells the figures.
use super::super::{Dir, TempDir, resources};
use super::{claude::Client, places, runtime::terminal, session, staging::Scratch};
use chrono::{DateTime, Datelike, Days, NaiveDateTime, NaiveTime, Utc};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn unavailable() -> Value {
    without("unavailable")
}

/// No figures, and why: `unavailable`, `limited` (Claude refuses its usage page for a while), `no_usage` (the
/// sign-in may not read it) or `signed_out`.
pub(super) fn without(status: &str) -> Value {
    json!({"available":false,"status":status,"windows":[]})
}

struct UsagePane {
    /// The short folder of the tmux socket, and nothing else.
    dir: TempDir,
    /// Where the CLI's own folders are, on disk beside the profile: it downloads tens of megabytes into its
    /// home while the page stands open, more than the temporary directory of a container holds.
    _room: Scratch,
    home: PathBuf,
    /// The profile's own home: the one place its sign-in is read from and renewed in.
    profile: PathBuf,
    work: Dir,
    /// The process of the pane, once it runs.
    client: Option<u32>,
    /// Asks a question for the status line, not the usage page.
    question: bool,
}

impl terminal::PaneTarget for UsagePane {
    fn dir(&self) -> &Dir {
        &self.dir
    }
    fn cwd(&self) -> PathBuf {
        self.work.path().to_owned()
    }
    fn command(&self) -> (PathBuf, Vec<String>) {
        let mut args = vec!["--no-chrome", "--strict-mcp-config", "--tools", ""];
        let status_line = with_status_line(r#"{"autoMemoryEnabled":false}"#, self.dir.path());
        if self.question {
            // Neither safe mode, which switches the status line off, nor plan mode, which asks a larger model.
            args.extend([
                "--permission-mode",
                "default",
                "--model",
                "haiku",
                "--system-prompt",
                "Answer with one word.",
                "--settings",
                &status_line,
                ".",
            ]);
        } else {
            args.extend(["--safe-mode", "--permission-mode", "plan", "/usage"]);
        }
        (
            Client::installed().binary().to_owned(),
            args.into_iter().map(str::to_owned).collect(),
        )
    }
    fn env(&self) -> Vec<(String, String)> {
        let home = self.home.to_string_lossy();
        let profile = self.profile.to_string_lossy();
        [
            ("HOME", home.as_ref()),
            ("CLAUDE_CONFIG_DIR", home.as_ref()),
            // A renewed token replaces the old one at Anthropic. Renewed in a copy that is thrown away, it
            // would leave the profile with a dead sign-in, so the CLI keeps the sign-in in the profile.
            ("CLAUDE_SECURESTORAGE_CONFIG_DIR", profile.as_ref()),
            ("TMPDIR", self.work.path().to_str().unwrap_or("/tmp")),
            ("LANG", "C.UTF-8"),
            ("TZ", "UTC"),
            ("PATH", "/usr/local/bin:/usr/bin:/bin"),
            ("SHELL", "/bin/sh"),
            ("DISABLE_TELEMETRY", "1"),
        ]
        .into_iter()
        .chain(super::claude::QUIET)
        .map(|(k, v)| (k.into(), v.into()))
        .chain(super::claude::imported_login(&self.profile).map(|(k, v)| (k.into(), v)))
        .collect()
    }
}

impl UsagePane {
    /// Hangs the CLI up while tmux still lives and waits for tmux to see it end: it goes on writing into its
    /// home for a while, and what it wrote after the folder's removal would stay. One that does not end is killed.
    async fn end(&self) {
        let Some(pid) = self.client else {
            return;
        };
        signal("HUP", pid);
        let gone = async {
            while terminal::session_alive(self).await {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        if tokio::time::timeout(Duration::from_secs(3), gone)
            .await
            .is_err()
        {
            signal("KILL", pid);
        }
    }
}

impl Drop for UsagePane {
    fn drop(&mut self) {
        terminal::kill_server_sync(self);
    }
}

fn signal(name: &str, pid: u32) {
    let _ = std::process::Command::new("/bin/kill")
        .args(["-s", name, &pid.to_string()])
        .status();
}

/// The limits of a Claude profile. The CLI is asked about the sign-in first: an ended one answers at once, where
/// its usage page takes long to say nothing. It is asked again after a page without figures: the page says
/// "limiting requests" for a dead sign-in as well, and the CLI empties such a sign-in only while it reads it.
pub(super) async fn claude(profile: &Path, lacking: bool) -> Value {
    if signed_out(profile).await {
        return without("signed_out");
    }
    let data = page(profile, false).await.unwrap_or_else(unavailable);
    if to_ask(lacking, &data)
        && super::claude::imported_login(profile).is_some()
        && let Some(figures) = page(profile, true).await
    {
        return figures;
    }
    if data["available"] == false && signed_out(profile).await {
        return without("signed_out");
    }
    data
}

/// A question is for a sign-in that may not read its usage page: one whose page answers is never asked.
fn to_ask(lacking: bool, data: &Value) -> bool {
    lacking && data["status"] == "no_usage"
}

/// The CLI's own word that nobody is signed in; a status that cannot be had is not one.
async fn signed_out(profile: &Path) -> bool {
    matches!(Client::installed().signed_in(profile).await, Ok(false))
}

async fn page(profile: &Path, question: bool) -> Option<Value> {
    let dir = resources().temp_short("rates").ok()?;
    let (grant, rel) = session::grant_of(profile)?;
    let beside = match rel.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => grant.sub(parent).ok()?,
        None => grant,
    };
    // One per profile: a profile is read by one process at a time.
    let name = format!(".hh-usage-{}", rel.file_name()?.to_string_lossy());
    let room = Scratch::named(&beside, name).ok()?;
    let space = beside.sub(room.0.file_name()?).ok()?;
    let work = space.sub_create("work", 0o700).ok()?;
    let home = places::prepare_usage(profile, &space, &work)?;
    let profile = profile.to_owned();
    let mut pane = UsagePane {
        dir,
        _room: room,
        home,
        profile,
        work,
        client: None,
        question,
    };
    terminal::start(&pane, 160, 52).await.ok()?;
    let show = [
        "display-message",
        "-p",
        "-t",
        terminal::SESSION,
        "#{pane_pid}",
    ];
    pane.client = terminal::run(&pane, &show, None)
        .await
        .and_then(|out| String::from_utf8_lossy(&out).trim().parse().ok());
    let answer = tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            tokio::time::sleep(Duration::from_millis(400)).await;
            if question && let Some(figures) = told(&pane.dir, Utc::now().timestamp()) {
                return Some(figures);
            }
            let bytes = terminal::run(
                &pane,
                &["capture-pane", "-p", "-t", terminal::SESSION],
                None,
            )
            .await?;
            let text = String::from_utf8_lossy(&bytes);
            if !question && let Some(answer) = answer(&text, Utc::now()) {
                return Some(answer);
            }
        }
    })
    .await;
    pane.end().await;
    answer.ok()?
}

/// What the screen says once it says something: the figures or why there are none. `None`: still loading.
fn answer(text: &str, now: DateTime<Utc>) -> Option<Value> {
    if text.contains("temporarily limiting requests") {
        return Some(without("limited"));
    }
    // A sign-in that may only ask the model: it holds, its usage cannot be read here. A year-long token nobody
    // has answered on yet is told the last of these.
    if text.contains("missing the user:profile scope")
        || text.contains("No usage limits to show for this sign-in")
        || text.contains("/usage is only available for subscription")
    {
        return Some(without("no_usage"));
    }
    if text.contains("Couldn't load usage data") || text.contains("Not logged in") {
        return Some(unavailable());
    }
    parse(text, now)
}

fn reset(value: &str, now: DateTime<Utc>) -> Option<i64> {
    let when = value
        .trim()
        .strip_prefix("Resets ")?
        .split_once(" (UTC)")?
        .0;
    let when = if when.contains(':') {
        when.to_owned()
    } else {
        when.replace("am", ":00am").replace("pm", ":00pm")
    };
    if let Ok(t) = NaiveTime::parse_from_str(&when, "%I:%M%P") {
        let date = now.date_naive().and_time(t).and_utc();
        return Some(
            if date <= now {
                date + Days::new(1)
            } else {
                date
            }
            .timestamp(),
        );
    }
    [now.year(), now.year() + 1]
        .into_iter()
        .filter_map(|year| {
            NaiveDateTime::parse_from_str(&format!("{year} {when}"), "%Y %b %e, %I:%M%P").ok()
        })
        .map(|v| v.and_utc())
        .find(|v| *v > now)
        .map(|v| v.timestamp())
}

fn parse(text: &str, now: DateTime<Utc>) -> Option<Value> {
    let mut windows = Vec::new();
    let lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
    let mut lines = lines.peekable();
    while let Some(label) = lines.next() {
        let minutes = match label {
            "Current session" | "Current session (all models)" => 300,
            "Current week (all models)" => 10080,
            _ => continue,
        };
        let Some(value) = lines.next()?.strip_suffix("% used") else {
            continue;
        };
        let Some(percent) = value
            .split_whitespace()
            .last()
            .and_then(|p| p.parse::<f64>().ok())
        else {
            continue;
        };
        // A window nobody has used since its reset has no such line: what follows is the next window.
        let Some(reset) = lines.peek().and_then(|l| reset(l, now)) else {
            if percent == 0.0 {
                windows.push(json!({"minutes":minutes,"percent":percent}));
            }
            continue;
        };
        windows.extend(window(minutes, percent, reset, now.timestamp()));
    }
    (!windows.is_empty()).then(|| json!({"available":true,"windows":windows}))
}

/// The plan windows in Z.ai's answer. `unit` 3 counts hours and 6 weeks; a window counted otherwise, and
/// `TIME_LIMIT` (the month of MCP calls), is not shown.
pub(super) fn glm(answer: &Value, now: i64) -> Option<Value> {
    let limits = answer["data"]["limits"].as_array()?.iter();
    let windows: Vec<Value> = limits
        .filter(|l| matches!(l["type"].as_str(), Some("CREDIT_LIMIT" | "TOKENS_LIMIT")))
        .filter_map(|l| {
            let unit: i64 = match l["unit"].as_i64()? {
                3 => 60,
                6 => 7 * 24 * 60,
                _ => return None,
            };
            let number = l["number"].as_i64().filter(|n| (1..=1000).contains(n))?;
            let (minutes, percent) = (unit * number, l["percentage"].as_f64()?);
            match l["nextResetTime"].as_i64() {
                Some(millis) => window(minutes, percent, millis / 1000, now),
                None => (percent == 0.0).then(|| json!({"minutes":minutes,"percent":percent})),
            }
        })
        .collect();
    (!windows.is_empty()).then(|| json!({"available":true,"windows":windows}))
}

/// A figure the CLI gave for a window of `minutes`; one that cannot be true of such a window is none.
fn window(minutes: i64, percent: f64, reset: i64, now: i64) -> Option<Value> {
    ((0.0..=100.0).contains(&percent) && reset > now && reset <= now + minutes * 60 + 120)
        .then(|| json!({"minutes":minutes,"percent":percent,"reset":reset}))
}

/// The file of a lane's folder its status line writes into.
const TOLD: &str = "rates.json";

/// `settings` (a Claude `--settings` value) with a status line that keeps what the CLI tells it in the lane's
/// folder and prints nothing. After an answer that holds the subscription's limits, for a year-long token too,
/// which the usage page and `claude -p /usage` do not tell them in full or at all. A setting here outranks an
/// owner's own status line.
pub(super) fn with_status_line(settings: &str, lane: &Path) -> String {
    let file = lane.join(TOLD).to_string_lossy().replace('\'', r"'\''");
    // Whole or not at all: it is read while the CLI runs.
    let command = format!("cat >'{file}.tmp' && mv '{file}.tmp' '{file}'");
    let mut all: Value = serde_json::from_str(settings).unwrap_or_else(|_| json!({}));
    all["statusLine"] = json!({"type":"command","command":command});
    all.to_string()
}

/// What the status line of a console of the core's program was told last in `home`, taken away with the look.
pub(super) fn taken(home: &Path, now: i64) -> Option<Value> {
    let (dir, rel) = session::grant_of(home)?;
    let file = rel.join(TOLD);
    let doc = serde_json::from_slice(&dir.read(&file).ok()?).ok()?;
    let _ = dir.remove_file(&file);
    windows(&doc, now)
}

/// The limits the status line was told. A window the plan has not is left out; none before the first answer.
pub(super) fn told(lane: &Dir, now: i64) -> Option<Value> {
    windows(&serde_json::from_slice(&lane.read(TOLD).ok()?).ok()?, now)
}

fn windows(doc: &Value, now: i64) -> Option<Value> {
    let windows: Vec<Value> = [("five_hour", 300), ("seven_day", 10080)]
        .into_iter()
        .filter_map(|(name, minutes)| {
            let one = &doc["rate_limits"][name];
            let percent = one["used_percentage"].as_f64()?;
            window(minutes, percent, one["resets_at"].as_i64()?, now)
        })
        .collect();
    (!windows.is_empty()).then(|| json!({"available":true,"windows":windows}))
}

#[cfg(test)]
#[path = "../tests/usage_tests.rs"]
mod tests;
