//! The Antigravity queries (`models`, usage) run the CLI with a working folder in the slice's own temporary space
//! (`Scratch::temporary()`), never a raw temp path: a fixture CLI answers both, and neither query is `None`.
//! No account, network or real client is used.
use super::*;
use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

const CHILD: &str = "HORNHOOF_NATIVE_QUERY_FIXTURE";
/// Answers only from a fresh `.hh-claude-…` folder in the slice's `staging` scratch folder, which is also its
/// `TMPDIR`.
const AGY: &str = r#"#!/bin/sh
set -eu
test "$AGY_CLI_DISABLE_AUTO_UPDATE" = true
case "$(pwd)" in */hornhoof-*-staging/.hh-claude-*) ;; *) exit 3;; esac
test "$TMPDIR" = "$(pwd)"
case "$*" in
  models) printf 'gemini-pro-high  Gemini Pro (High)\ngemini-pro-low  Gemini Pro (Low)\n';;
  '--print=/usage --output-format json')
    echo '{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"buckets":[{"window":"7d","disabled":true,"reset_time":"2028-01-01T00:00:00Z"}]}]}}}';;
  *) exit 2;;
esac
"#;

#[tokio::test]
async fn antigravity_queries_run_in_the_slices_own_temporary_space() {
    let Some(root) = env::var_os(CHILD).map(PathBuf::from) else {
        let temp = super::super::super::resources().temp("native").unwrap();
        let root = temp.path();
        let agy = root.join("agy");
        fs::write(&agy, AGY).unwrap();
        fs::set_permissions(&agy, fs::Permissions::from_mode(0o700)).unwrap();
        let run = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_clear()
            .env(CHILD, root)
            .env("HOME", root)
            .env("TMPDIR", root)
            .env("APP_DATA_DIR", root.join("data"))
            .env("HORNHOOF_PRIVATE_DIR", root.join("private"))
            .env("HORNHOOF_ANTIGRAVITY_BIN", &agy)
            .output()
            .unwrap();
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(run.status.success(), "{output}");
        assert!(root.join("tested").exists(), "{output}");
        return;
    };
    // A profile home is in the data grant, named from the grant's real path.
    let data = super::super::super::resources().dir("data").unwrap();
    let target = Target {
        id: "p1".into(),
        kind: "antigravity".into(),
        home: data.path().join("profiles").join("p1"),
    };
    let models = query_antigravity(&target, true).await.expect("models");
    assert_eq!(models["models"][0]["id"], "gemini-pro", "{models}");
    assert!(query_antigravity(&target, false).await.is_some(), "usage");
    // Another kind is never asked.
    let other = Target {
        kind: "kimi".into(),
        ..target
    };
    assert!(query_antigravity(&other, true).await.is_none());
    fs::write(root.join("tested"), []).unwrap();
}
