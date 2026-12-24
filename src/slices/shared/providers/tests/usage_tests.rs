use super::*;

#[test]
fn the_overall_week_is_not_the_fable_allowance() {
    let now = "2026-12-22T01:00:00Z".parse().unwrap();
    let data = parse("Current week (all models)\n ███ 26% used\n Resets Dec 27, 7am (UTC) · day 2 of 7\n Current week (Fable)\n 0% used\n Resets Dec 27, 7am (UTC)", now).unwrap();
    let rows = data["windows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["percent"], 26.0);
    assert_eq!(rows[0]["minutes"], 10080);
    assert!(parse("Couldn't load usage data", now).is_none());
}
#[test]
fn the_clock_crosses_midnight_and_new_year() {
    let now = "2026-12-31T23:10:00Z".parse().unwrap();
    let data = parse("Current session\n 0% used\n Resets 2:30am (UTC)\n Current week (all models)\n 100% used\n Resets Jan 4, 11pm (UTC)", now).unwrap();
    assert_eq!(data["windows"][0]["reset"], now.timestamp() + 12000);
    assert_eq!(data["windows"][1]["percent"], 100.0);
}
#[test]
fn a_refused_usage_page_is_an_answer_at_once_and_a_loading_one_is_not() {
    let now = "2026-12-22T11:00:00Z".parse().unwrap();
    let screen = "✘ Claude is temporarily limiting requests to the usage page (not your usage limit).\n Try again in a moment.";
    assert_eq!(answer(screen, now).unwrap()["status"], "limited");
    assert_eq!(
        answer("Error: Couldn't load usage data", now).unwrap()["status"],
        "unavailable"
    );
    assert!(answer("Settings  Status  Config  Usage\n Loading usage data…", now).is_none());
    // A year-long token nobody has answered on: said at once, not after the whole wait.
    let none = "No usage limits to show for this sign-in. To see your usage, open https://claude.ai/settings/usage";
    assert_eq!(answer(none, now).unwrap()["status"], "no_usage");
}
#[test]
fn the_sign_in_is_renewed_in_the_profile_and_never_in_the_thrown_away_home() {
    use super::terminal::PaneTarget;
    let dir = resources().temp_short("rates").unwrap();
    let work = dir.sub_create("work", 0o700).unwrap();
    let profile = super::super::session::rig_root("usage-sign-in");
    std::fs::write(profile.join(".credentials.json"), b"SIGN-IN").unwrap();
    let home = lane::prepare_usage(&profile, &dir, &work).unwrap();
    let room = super::super::staging::Scratch::temporary().unwrap();
    assert!(!home.join(".credentials.json").exists());
    let pane = UsagePane {
        dir,
        _room: room,
        home: home.clone(),
        profile: profile.clone(),
        work,
        client: None,
        question: false,
    };
    let env = pane.env();
    let value = |name: &str| env.iter().find(|(k, _)| k == name).unwrap().1.clone();
    assert_eq!(value("CLAUDE_CONFIG_DIR"), home.to_string_lossy());
    assert_eq!(
        value("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL"),
        "1"
    );
    assert_eq!(
        value("CLAUDE_SECURESTORAGE_CONFIG_DIR"),
        profile.to_string_lossy()
    );
}

/// A stand-in CLI that notes every start beside itself and tells the sign-in the test chose.
#[tokio::test]
async fn an_ended_sign_in_is_answered_without_starting_the_usage_page() {
    use std::os::unix::fs::PermissionsExt;
    const CHILD: &str = "HORNHOOF_CLAUDE_USAGE_FIXTURE";
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let root = super::super::staging::Scratch::temporary().unwrap();
        let binary = root.0.join("client");
        let script = r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/calls"
if test "$1 $2" = "auth status"; then
  echo '{"loggedIn":false,"authMethod":"none"}'
  exit 1
fi
echo "Couldn't load usage data"
sleep 5
"#;
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env_clear()
            .env(CHILD, &root.0)
            .env("HOME", &root.0)
            .env("TMPDIR", &root.0)
            .env("APP_DATA_DIR", &root.0)
            .env("HORNHOOF_PRIVATE_DIR", &root.0)
            .env("HORNHOOF_CLAUDE_BIN", &binary)
            .output()
            .unwrap();
        assert!(
            run.status.success() && root.0.join("tested").exists(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
        return;
    };
    let profile = super::super::session::rig_root("usage-ended");
    assert_eq!(claude(&profile, false).await, without("signed_out"));
    assert_eq!(
        std::fs::read_to_string(root.join("calls")).unwrap(),
        "auth status --json\n"
    );
    std::fs::write(root.join("tested"), []).unwrap();
}
/// The CLI writes into its home for a while after the hangup: the folder is removed after it has ended,
/// or what it writes then would stay in the temporary folder.
#[tokio::test]
async fn the_thrown_away_home_is_removed_after_its_client_has_ended() {
    use std::os::unix::fs::PermissionsExt;
    const CHILD: &str = "HORNHOOF_CLAUDE_HOME_FIXTURE";
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let root = super::super::staging::Scratch::temporary().unwrap();
        let binary = root.0.join("client");
        let script = r#"#!/bin/sh
if test "$1 $2" = "auth status"; then
  echo '{"loggedIn":true,"authMethod":"claude.ai"}'
  exit 0
fi
trap 'sleep 0.5; mkdir -p "$CLAUDE_CONFIG_DIR/cache"; echo late > "$CLAUDE_CONFIG_DIR/cache/changelog.md"; exit' HUP
echo "$CLAUDE_CONFIG_DIR" > "$(dirname "$0")/home"
printf 'Current week (all models)\n 33%% used\n Resets 11:59pm (UTC)\n'
while :; do sleep 0.1; done
"#;
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env_clear()
            .env(CHILD, &root.0)
            .env("HOME", &root.0)
            .env("TMPDIR", &root.0)
            .env("APP_DATA_DIR", &root.0)
            .env("HORNHOOF_PRIVATE_DIR", &root.0)
            .env("HORNHOOF_CLAUDE_BIN", &binary)
            .output()
            .unwrap();
        assert!(
            run.status.success() && root.0.join("tested").exists(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
        return;
    };
    let profile = super::super::session::rig_root("usage-home");
    // What a server killed in the middle of a read left behind: the next read clears it.
    let left = profile.with_file_name(".hh-usage-usage-home");
    std::fs::create_dir_all(left.join("home/cache")).unwrap();
    assert_eq!(claude(&profile, false).await["windows"][0]["percent"], 33.0);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let home = std::fs::read_to_string(root.join("home")).unwrap();
    assert!(!Path::new(home.trim()).exists(), "{home}");
    // Beside the profile, on disk, not in the folder of the tmux socket.
    let beside = profile.parent().unwrap();
    assert!(Path::new(home.trim()).starts_with(beside), "{home}");
    assert!(!left.exists(), "{}", left.display());
    std::fs::write(root.join("tested"), []).unwrap();
}

/// The status line's JSON holds the limits after an answer; a window the plan has not is left out, and
/// before the first answer there is none.
#[test]
fn the_status_line_of_a_lane_tells_the_limits_after_an_answer() {
    let lane = resources().temp_short("told").unwrap();
    let settings = with_status_line(r#"{"kept":true}"#, lane.path());
    let settings: Value = serde_json::from_str(&settings).unwrap();
    assert_eq!(settings["kept"], true);
    let command = settings["statusLine"]["command"].as_str().unwrap();
    let now = 1_798_000_000;
    let show = |input: &str| {
        use std::io::Write;
        let mut shell = std::process::Command::new("/bin/sh")
            .args(["-c", command])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        shell
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        // Nothing is printed: the screen of the lane stays as it is.
        assert!(shell.wait_with_output().unwrap().stdout.is_empty());
        told(&lane, now)
    };
    assert_eq!(show(r#"{"model":{"id":"m"}}"#), None);
    let week = format!(
        r#"{{"rate_limits":{{"seven_day":{{"used_percentage":37,"resets_at":{}}}}}}}"#,
        now + 100
    );
    assert_eq!(
        show(&week),
        Some(
            json!({"available":true,"windows":[{"minutes":10080,"percent":37.0,"reset":now + 100}]})
        )
    );
    forget_told(&lane);
    assert_eq!(told(&lane, now), None);
}

#[test]
fn a_window_with_no_reset_does_not_take_the_next_one_with_it() {
    let now = "2026-12-22T11:00:00Z".parse().unwrap();
    let screen = "Current session\n 0% used\n Current week (all models)\n 100% used\n Resets Dec 27, 7am (UTC)";
    let data = answer(screen, now).unwrap();
    assert_eq!(
        super::super::threshold::used(&data, false, now.timestamp()),
        Some(100.0)
    );
    // A week nobody has used, last on the page: the session before it stays.
    let screen =
        "Current session\n 40% used\n Resets 2pm (UTC)\n Current week (all models)\n 0% used";
    let data = answer(screen, now).unwrap();
    assert_eq!(data["windows"].as_array().unwrap().len(), 1);
}

#[test]
fn a_sign_in_that_is_told_its_week_alone_gives_it() {
    let now = "2026-12-22T11:00:00Z".parse().unwrap();
    let screen = "  Current week (all models)\n  ████████▌                 33% used\n  Resets Dec 27, 7am (UTC)\n\n  Other limits and usage credits aren't shown for this sign-in.";
    let data = answer(screen, now).unwrap();
    let rows = data["windows"].as_array().unwrap();
    assert_eq!((rows.len(), &rows[0]["minutes"]), (1, &json!(10080)));
    // The threshold has the week to compare with, and nothing else.
    let at = now.timestamp();
    assert_eq!(super::super::threshold::used(&data, false, at), Some(33.0));
}

/// F45: a year-long token tells no figures on the usage page, and nobody may be on the subscription to get an
/// answer: with no valid figure one shortest question is asked, and the status line tells it.
#[tokio::test]
async fn a_year_long_token_with_no_figure_is_asked_one_question_and_with_a_figure_none() {
    use super::super::{limits_cache::LimitsCache, profiles::Target, runtime::Runtime};
    use std::{
        os::unix::fs::PermissionsExt, path::PathBuf, sync::Arc, sync::Mutex, time::Duration,
    };
    const CHILD: &str = "HORNHOOF_CLAUDE_QUESTION_FIXTURE";
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let root = super::super::staging::Scratch::temporary().unwrap();
        let binary = root.0.join("client");
        let script = r#"#!/bin/sh
here="$(dirname "$0")"
if test "$1 $2" = "auth status"; then
  echo '{"loggedIn":true,"authMethod":"oauth_token"}'
  exit 0
fi
case "$*" in
*/usage)
  echo '/usage is only available for subscription plans'
  sleep 5 ;;
*)
  echo "$*" >> "$here/questions"
  test -e "$here/refused" && exit 1
  test -e "$here/hangs" && sleep 20
  command=$(printf '%s' "$*" | sed 's/.*"command":"\([^"]*\)".*/\1/')
  printf '{"rate_limits":{"five_hour":{"used_percentage":23,"resets_at":%s}}}' "$(($(date +%s)+3000))" | sh -c "$command"
  sleep 5 ;;
esac
"#;
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env_clear()
            .env(CHILD, &root.0)
            .env("HOME", &root.0)
            .env("TMPDIR", &root.0)
            .env("APP_DATA_DIR", &root.0)
            .env("HORNHOOF_PRIVATE_DIR", &root.0)
            .env("HORNHOOF_CLAUDE_BIN", &binary)
            .output()
            .unwrap();
        assert!(
            run.status.success() && root.0.join("tested").exists(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
        return;
    };
    let token = |name: &str| {
        let home = super::super::session::rig_root(name);
        let file = home.join("claude-oauth-token");
        std::fs::write(&file, "sk-ant-oat01-test").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        Target {
            id: name.into(),
            kind: "claude".into(),
            home,
        }
    };
    let time = Arc::new(Mutex::new(Duration::ZERO));
    let clock = time.clone();
    let disk = Arc::new(|| super::super::super::resources().dir("data").ok());
    let cache = LimitsCache::new(
        Duration::from_secs(60),
        2,
        Arc::new(move || *clock.lock().unwrap()),
        disk.clone(),
    );
    let later = |seconds| *time.lock().unwrap() += Duration::from_secs(seconds);
    let asked = || std::fs::read_to_string(root.join("questions")).unwrap_or_default();
    let runtime = Runtime::default();
    let target = token("usage-token");
    let first = cache.of(&target.id, &target, &runtime).await;
    assert_eq!(first["windows"][0]["percent"], 23.0, "{first}");
    let question = asked();
    assert_eq!(question.lines().count(), 1, "{question}");
    assert!(
        question.contains("--model haiku") && question.contains("--tools  "),
        "{question}"
    );
    assert!(!question.contains("--safe-mode"), "{question}");
    // The figure holds: the ordinary reading finds nothing and nobody is asked.
    later(301);
    let again = cache.of(&target.id, &target, &runtime).await;
    assert_eq!(again["windows"][0]["percent"], 23.0, "{again}");
    assert_eq!(asked().lines().count(), 1);
    // It is shown as every other figure, not as one that could not be read again.
    assert!(again["status"].is_null(), "{again}");
    // A server started anew does not know when the figure was measured: one question.
    let anew = LimitsCache::new(
        Duration::from_secs(60),
        2,
        Arc::new(|| Duration::ZERO),
        disk,
    );
    let kept = anew.of(&target.id, &target, &runtime).await;
    assert_eq!(kept["windows"][0]["percent"], 23.0, "{kept}");
    assert_eq!(asked().lines().count(), 2);
    // A question that fails is not asked again for an hour, and takes no figure an earlier pane was told.
    std::fs::write(root.join("refused"), []).unwrap();
    let other = token("usage-token-refused");
    let refused = cache.of(&other.id, &other, &runtime).await;
    assert_eq!(refused["status"], "no_usage", "{refused}");
    assert_eq!(refused["windows"], serde_json::json!([]), "{refused}");
    later(301);
    assert_eq!(
        cache.of(&other.id, &other, &runtime).await["status"],
        "no_usage"
    );
    assert_eq!(asked().lines().count(), 3);
    later(3300);
    assert_eq!(
        cache.of(&other.id, &other, &runtime).await["status"],
        "no_usage"
    );
    assert_eq!(asked().lines().count(), 4);
    // The company's pause calls no model: nothing is asked, and it is once the pause is over.
    std::fs::remove_file(root.join("refused")).unwrap();
    let held = token("usage-token-paused");
    app_core::pause::set(true);
    assert_eq!(
        cache.of(&held.id, &held, &runtime).await["status"],
        "no_usage"
    );
    assert_eq!(asked().lines().count(), 4);
    app_core::pause::set(false);
    later(301);
    let resumed = cache.of(&held.id, &held, &runtime).await;
    assert_eq!(resumed["windows"][0]["percent"], 23.0, "{resumed}");
    assert_eq!(asked().lines().count(), 5);
    // The reader leaves while the question runs: it has gone out, and is not sent again within the hour.
    std::fs::write(root.join("hangs"), []).unwrap();
    let left = token("usage-token-left");
    tokio::select! {
        answer = cache.of(&left.id, &left, &runtime) => panic!("{answer}"),
        () = async {
            while asked().lines().count() == 5 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        } => {}
    }
    std::fs::remove_file(root.join("hangs")).unwrap();
    assert_eq!(
        cache.of(&left.id, &left, &runtime).await["status"],
        "no_usage"
    );
    assert_eq!(asked().lines().count(), 6);
    std::fs::write(root.join("tested"), []).unwrap();
}

#[test]
fn a_page_that_answers_is_never_asked_a_question() {
    assert!(to_ask(true, &without("no_usage")));
    assert!(!to_ask(false, &without("no_usage")));
    for status in ["limited", "unavailable", "signed_out"] {
        assert!(!to_ask(true, &without(status)), "{status}");
    }
    assert!(!to_ask(
        true,
        &serde_json::json!({"available":true,"windows":[]})
    ));
}
