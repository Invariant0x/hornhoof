//! Run the CLI against a temporary Docker stub. All unexpected changes
//! are recorded by the stub and rejected without touching any container.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

const STUB: &str = r#"#!/bin/sh
echo "$*" >> "$STUB_LOG"
case "$1 $2" in
  "context "*|"version"*) echo default; exit 0 ;;
  "info "*) echo "8 8000000000 linux aarch64"; exit 0 ;;
  "image inspect") echo "Error: No such image: x" >&2; exit 1 ;;
  "inspect --type") echo "$STUB_RUNNING"; exit 0 ;;
  "port "*) echo "127.0.0.1:49153"; exit 0 ;;
  "exec "*)
    [ "$2" = "$STUB_INSTANCE" ] && [ "$3" = "/app/app-server" ] && [ "$4" = "owner-link" ] && [ "$#" -eq 4 ] || exit 96
    printf '%s' "$STUB_TOKEN"
    echo "private diagnostic" >&2
    exit 0 ;;
  "container inspect"|"volume inspect")
    if [ "$1" = container ]; then s="$STUB_CONTAINER"; n="/$STUB_INSTANCE"; else s="$STUB_VOLUME"; n="$5"; fi
    case "$s" in
      none) echo "Error: No such $1: x" >&2; exit 1 ;;
      mine) printf '{"name":"%s","labels":{"app.hornhoof.kit":"hornhoof-trading"}}\n' "$n" ;;
      *) printf '{"name":"%s","labels":{"other":"x"}}\n' "$n" ;;
    esac
    exit 0 ;;
esac
echo "MUTATION $*" >> "$STUB_LOG"
exit 97
"#;

static N: AtomicU32 = AtomicU32::new(0);

/// Return the captured launcher output and the Docker call log.
fn run(args: &[&str], container: &str, volume: &str, running: &str) -> (Output, String) {
    run_instance(args, container, volume, running, "", "")
}

fn run_instance(
    args: &[&str],
    container: &str,
    volume: &str,
    running: &str,
    profile: &str,
    token: &str,
) -> (Output, String) {
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hornhoof-lc-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let stub = dir.join("docker");
    std::fs::write(&stub, STUB).expect("write Docker stub");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let log = dir.join("calls.log");
    let path = format!("{}:/usr/bin:/bin", dir.display());
    let out = Command::new(env!("CARGO_BIN_EXE_hornhoof-launcher"))
        .args(args)
        .current_dir(&dir)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &dir)
        .env("HORNHOOF_NO_OPEN", "1")
        .env("DOCKER_HOST", "unix:///nonexistent/hornhoof-test.sock")
        .env("STUB_LOG", &log)
        .env("STUB_CONTAINER", container)
        .env("STUB_VOLUME", volume)
        .env("STUB_RUNNING", running)
        .env("HORNHOOF_INSTANCE", profile)
        .env(
            "STUB_INSTANCE",
            if profile.is_empty() {
                "hornhoof-trading".to_owned()
            } else {
                format!("hornhoof-{profile}")
            },
        )
        .env("STUB_TOKEN", token)
        .stdin(Stdio::null())
        .output()
        .expect("run hornhoof-launcher");
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    (out, calls)
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn no_mutations(calls: &str) {
    assert!(
        !calls.contains("MUTATION"),
        "Unexpected Docker changes:\n{calls}"
    );
}

#[test]
fn refuses_to_stop_foreign_container() {
    let (o, calls) = run(&["stop"], "foreign", "mine", "true");
    assert!(!o.status.success(), "Expected failure: {}", text(&o));
    assert!(text(&o).contains("does not belong"), "{}", text(&o));
    no_mutations(&calls);
}

#[test]
fn foreign_volume_never_touched() {
    let (o, calls) = run(&["install"], "none", "foreign", "false");
    assert!(!o.status.success(), "Expected failure: {}", text(&o));
    no_mutations(&calls);
}

#[test]
fn status_when_missing() {
    let (o, calls) = run(&["status"], "none", "none", "false");
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("Not installed"), "{}", text(&o));
    no_mutations(&calls);
}

#[test]
fn stop_already_stopped_owner() {
    let (o, calls) = run(&["stop"], "mine", "mine", "false");
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("already stopped"), "{}", text(&o));
    no_mutations(&calls);
    let (o, calls) = run(&["stop"], "none", "none", "false");
    assert!(
        o.status.success() && text(&o).contains("Nothing to stop"),
        "{}",
        text(&o)
    );
    no_mutations(&calls);
}

#[test]
fn wizard_cancelled_on_eof() {
    let (o, calls) = run(&[], "none", "none", "false");
    assert!(
        !text(&o).contains("panicked"),
        "The wizard panicked: {}",
        text(&o)
    );
    no_mutations(&calls);
}

#[test]
fn explicit_login_only_prints_the_selected_instances_one_time_url() {
    let reply = format!("{}-_X", "a".repeat(40));
    let (out, calls) = run_instance(&["login"], "mine", "mine", "true", "my-ship", &reply);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "http://127.0.0.1:49153/?v={}#login={reply}\n",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_eq!(
        calls
            .matches("exec hornhoof-my-ship /app/app-server owner-link")
            .count(),
        1
    );
    assert!(calls.contains("port hornhoof-my-ship 8080/tcp"));
    assert!(!calls.contains(&reply));
    no_mutations(&calls);
}

#[test]
fn login_rejects_unexpected_output_without_echoing_it() {
    let key = "z".repeat(43);
    for output in [
        format!("{key}\n"),
        format!(" {key}"),
        format!("{key}x"),
        key[..42].to_owned(),
        format!("/{}", &key[1..]),
    ] {
        let (out, calls) = run_instance(&["login"], "mine", "mine", "true", "keel", &output);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!text(&out).contains(&key[..36]));
        assert!(!text(&out).contains("private diagnostic"));
        no_mutations(&calls);
    }
}

#[test]
fn login_never_starts_or_replaces_a_container() {
    for (state, running) in [("none", "false"), ("foreign", "true"), ("mine", "false")] {
        let (out, calls) = run(&["login"], state, "mine", running);
        assert!(!out.status.success());
        assert!(!calls.contains("owner-link"));
        no_mutations(&calls);
    }
    let (_, calls) = run(&["open"], "none", "none", "false");
    assert!(!calls.contains("owner-link"));
}

#[test]
fn invalid_instance_is_rejected_before_docker() {
    let (out, calls) = run_instance(&["login"], "mine", "mine", "true", "bad--name", "");
    assert!(!out.status.success());
    assert!(calls.is_empty());
}

// ---------------------------------------------------------------------------
// Full stateful I6 lifecycle harness:
// Copies the real compiled hornhoof-launcher binary into a temporary verified
// kit (<dir>/bin/hornhoof-launcher + manifest.json + image tar), starts a real
// local TCP /api/health server, and runs a stateful Docker stub backed by real
// host directories and real /usr/bin/tar for volume backup/restore/rollback.
// ---------------------------------------------------------------------------

use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::PathBuf;

const STATEFUL_STUB: &str = r#"#!/bin/sh
set -eu
echo "$*" >> "$STUB_LOG"
STATE="$STUB_STATE"
mkdir -p "$STATE/containers" "$STATE/volumes" "$STATE/networks" "$STATE/images"

case "$1" in
  context|version)
    echo default
    exit 0
    ;;
  info)
    echo "8 17179869184 linux aarch64"
    exit 0
    ;;
  load)
    printf 'hornhoof-trading\n' > "$STATE/images/$STUB_IMAGE_ID"
    exit 0
    ;;
  image)
    if [ "$2" = inspect ]; then
      ref="$5"
      if [ -f "$STATE/images/$ref" ]; then
        lbl="$(cat "$STATE/images/$ref")"
        printf '%s|%s\n' "$ref" "$lbl"
        exit 0
      fi
      echo "Error: No such image: $ref" >&2
      exit 1
    fi
    ;;
  ps)
    for f in "$STATE/containers"/*.meta; do
      [ -f "$f" ] || continue
      name="$(basename "$f" .meta)"
      lbl="$(sed -n '1p' "$f")"
      running="$(sed -n '2p' "$f")"
      if [ "$lbl" = "hornhoof-trading" ]; then
        if [ "$running" = "true" ]; then st="running"; else st="exited"; fi
        printf '%s|%s\n' "$name" "$st"
      fi
    done
    exit 0
    ;;
  port)
    name="$2"
    if [ -f "$STATE/containers/$name.meta" ]; then
      printf '127.0.0.1:%s\n' "${STUB_HEALTH_PORT:-49153}"
      exit 0
    fi
    echo "Error: No such container: $name" >&2
    exit 1
    ;;
  inspect)
    name="$6"
    if [ -f "$STATE/containers/$name.meta" ]; then
      sed -n '2p' "$STATE/containers/$name.meta"
      exit 0
    fi
    echo "Error: No such container: $name" >&2
    exit 1
    ;;
  container)
    if [ "$2" = inspect ]; then
      fmt="$4"
      name="$5"
      if [ ! -f "$STATE/containers/$name.meta" ]; then
        echo "Error: No such container: $name" >&2
        exit 1
      fi
      lbl="$(sed -n '1p' "$STATE/containers/$name.meta")"
      img="$(sed -n '3p' "$STATE/containers/$name.meta")"
      nano="$(sed -n '4p' "$STATE/containers/$name.meta")"
      mem="$(sed -n '5p' "$STATE/containers/$name.meta")"
      quota="$(sed -n '6p' "$STATE/containers/$name.meta")"
      cid="$(sed -n '7p' "$STATE/containers/$name.meta")"
      case "$fmt" in
        *'{"name":'*)
          printf '{"name":"/%s","labels":{"app.hornhoof.kit":"%s"}}\n' "$name" "$lbl"
          ;;
        *'{{.Id}}|'*)
          printf '%s|%s\n' "$cid" "$lbl"
          ;;
        '{{.Image}}')
          printf '%s\n' "$img"
          ;;
        *'NanoCpus'*)
          printf '%s\n%s\nAPP_DATA_QUOTA_BYTES=%s\n' "$nano" "$mem" "$quota"
          ;;
        *'APP_DATA_QUOTA_BYTES'*)
          printf 'APP_DATA_QUOTA_BYTES=%s\n' "$quota"
          ;;
      esac
      exit 0
    fi
    ;;
  network)
    sub="$2"
    case "$sub" in
      inspect)
        name="$5"
        if [ ! -f "$STATE/networks/$name.lbl" ]; then
          echo "Error: No such network: $name" >&2
          exit 1
        fi
        lbl="$(cat "$STATE/networks/$name.lbl")"
        printf '{"name":"%s","labels":{"app.hornhoof.kit":"%s"}}\n' "$name" "$lbl"
        exit 0
        ;;
      create)
        eval "name=\${$#}"
        printf 'hornhoof-trading\n' > "$STATE/networks/$name.lbl"
        exit 0
        ;;
      rm)
        rm -f "$STATE/networks/$3.lbl"
        exit 0
        ;;
    esac
    ;;
  volume)
    sub="$2"
    case "$sub" in
      ls)
        for f in "$STATE/volumes"/*.lbl; do
          [ -f "$f" ] || continue
          name="$(basename "$f" .lbl)"
          lbl="$(cat "$f")"
          if [ "$lbl" = "hornhoof-trading" ]; then
            printf '%s\n' "$name"
          fi
        done
        exit 0
        ;;
      inspect)
        name="$5"
        if [ ! -f "$STATE/volumes/$name.lbl" ]; then
          echo "Error: No such volume: $name" >&2
          exit 1
        fi
        lbl="$(cat "$STATE/volumes/$name.lbl")"
        printf '{"name":"%s","labels":{"app.hornhoof.kit":"%s"}}\n' "$name" "$lbl"
        exit 0
        ;;
      create)
        eval "name=\${$#}"
        printf 'hornhoof-trading\n' > "$STATE/volumes/$name.lbl"
        mkdir -p "$STATE/volumes/$name.dir"
        exit 0
        ;;
      rm)
        rm -rf "$STATE/volumes/$3.lbl" "$STATE/volumes/$3.dir"
        exit 0
        ;;
    esac
    ;;
  start)
    if [ "${STUB_FAIL_START:-0}" = "1" ]; then
      echo "simulated start failure" >&2
      exit 1
    fi
    target="$2"
    for f in "$STATE/containers"/*.meta; do
      [ -f "$f" ] || continue
      name="$(basename "$f" .meta)"
      cid="$(sed -n '7p' "$f")"
      if [ "$name" = "$target" ] || [ "$cid" = "$target" ]; then
        awk 'NR==2{$0="true"} {print}' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
        exit 0
      fi
    done
    echo "Error: No such container: $target" >&2
    exit 1
    ;;
  stop)
    target="$2"
    for f in "$STATE/containers"/*.meta; do
      [ -f "$f" ] || continue
      name="$(basename "$f" .meta)"
      cid="$(sed -n '7p' "$f")"
      if [ "$name" = "$target" ] || [ "$cid" = "$target" ]; then
        awk 'NR==2{$0="false"} {print}' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
        exit 0
      fi
    done
    echo "Error: No such container: $target" >&2
    exit 1
    ;;
  rename)
    old="$2"
    new="$3"
    for f in "$STATE/containers"/*.meta; do
      [ -f "$f" ] || continue
      name="$(basename "$f" .meta)"
      cid="$(sed -n '7p' "$f")"
      if [ "$name" = "$old" ] || [ "$cid" = "$old" ]; then
        mv "$f" "$STATE/containers/$new.meta"
        exit 0
      fi
    done
    echo "Error: No such container: $old" >&2
    exit 1
    ;;
  rm)
    shift
    [ "${1-}" = "-f" ] && shift
    target="$1"
    for f in "$STATE/containers"/*.meta; do
      [ -f "$f" ] || continue
      name="$(basename "$f" .meta)"
      cid="$(sed -n '7p' "$f")"
      if [ "$name" = "$target" ] || [ "$cid" = "$target" ]; then
        rm -f "$f"
        exit 0
      fi
    done
    echo "Error: No such container: $target" >&2
    exit 1
    ;;
  run)
    shift
    vol_mount=""
    entrypoint=""
    cname=""
    quota="21474836480"
    cpus="4"
    mem="8589934592"
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --entrypoint) entrypoint="$2"; shift 2 ;;
        -v) vol_mount="$2"; shift 2 ;;
        --name) cname="$2"; shift 2 ;;
        --cpus) cpus="$2"; shift 2 ;;
        --memory) mem="$2"; shift 2 ;;
        -e)
          case "$2" in
            APP_DATA_QUOTA_BYTES=*) quota="${2#APP_DATA_QUOTA_BYTES=}" ;;
          esac
          shift 2 ;;
        --pull|--network|--tmpfs|--cap-drop|--security-opt|--pids-limit|--log-opt|-p|--label|--restart|--memory-swap)
          shift 2 ;;
        -d|--rm|-i|--read-only) shift ;;
        *) break ;;
      esac
    done
    img="${1-}"
    if [ "$entrypoint" = "/bin/tar" ]; then
      vol="${vol_mount%%:*}"
      dir="$STATE/volumes/$vol.dir"
      mkdir -p "$dir"
      /usr/bin/tar -cf - -C "$dir" .
      exit 0
    fi
    if [ "$entrypoint" = "/bin/sh" ]; then
      vol="${vol_mount%%:*}"
      if [ "${STUB_FAIL_PRIVATE_RESTORE:-0}" = "1" ] && [ "${vol%-data-private}" != "$vol" ]; then
        echo "simulated ENOSPC on private restore" >&2
        exit 1
      fi
      dir="$STATE/volumes/$vol.dir"
      mkdir -p "$dir"
      find "$dir" -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +
      /usr/bin/tar -xf - -C "$dir"
      exit 0
    fi
    nano="$(awk -v c="$cpus" 'BEGIN { printf "%.0f", c * 1000000000 }')"
    cid="cid-${cname}-$$"
    if [ "${STUB_FAIL_CANDIDATE:-0}" = "1" ]; then
      vol="${cname}-data"
      mkdir -p "$STATE/volumes/$vol.dir/state"
      printf '{"corrupted":true}\n' > "$STATE/volumes/$vol.dir/state/project.json"
      printf 'hornhoof-trading\nfalse\n%s\n%s\n%s\n%s\n%s\n' \
        "$img" "$nano" "$mem" "$quota" "$cid" > "$STATE/containers/$cname.meta"
      exit 0
    fi
    printf 'hornhoof-trading\ntrue\n%s\n%s\n%s\n%s\n%s\n' \
      "$img" "$nano" "$mem" "$quota" "$cid" > "$STATE/containers/$cname.meta"
    exit 0
    ;;
esac
echo "UNHANDLED $*" >> "$STUB_LOG"
exit 97
"#;

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

struct Harness {
    root: PathBuf,
    launcher: PathBuf,
    state: PathBuf,
    log: PathBuf,
    image_id: String,
}

impl Harness {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("hornhoof-i6-{}-{n}", std::process::id()));
        let kit = root.join("kit");
        let bin_dir = kit.join("bin");
        let img_dir = kit.join("image");
        let state = root.join("docker-state");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&img_dir).unwrap();
        std::fs::create_dir_all(state.join("containers")).unwrap();
        std::fs::create_dir_all(state.join("volumes")).unwrap();
        std::fs::create_dir_all(state.join("networks")).unwrap();
        std::fs::create_dir_all(state.join("images")).unwrap();

        let launcher = bin_dir.join("hornhoof-launcher");
        std::fs::copy(env!("CARGO_BIN_EXE_hornhoof-launcher"), &launcher).unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        let launcher_bytes = std::fs::read(&launcher).unwrap();

        let image_bytes = b"hornhoof-verified-image-payload-0.3.3";
        std::fs::write(img_dir.join("hornhoof-trading-0.3.3.tar.gz"), image_bytes).unwrap();
        let image_id = format!("sha256:{}", "cd".repeat(32));
        let manifest = format!(
            "{{\"image_id\":\"{image_id}\",\"image_sha256\":\"{}\",\"launcher_sha256\":\"{}\"}}",
            sha256_hex(image_bytes),
            sha256_hex(&launcher_bytes)
        );
        std::fs::write(kit.join("manifest.json"), manifest).unwrap();
        std::fs::write(state.join("images").join(&image_id), "hornhoof-trading\n").unwrap();

        let stub = root.join("docker");
        std::fs::write(&stub, STATEFUL_STUB).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        Self {
            log: root.join("docker.log"),
            root,
            launcher,
            state,
            image_id,
        }
    }

    /// Seed an owned installed instance (container + network + both volumes).
    fn seed_instance(&self, short: &str, is_running: bool) {
        let cname = format!("hornhoof-{short}");
        let meta = format!(
            "hornhoof-trading\n{}\n{}\n4000000000\n8589934592\n21474836480\ncid-{cname}-seed\n",
            if is_running { "true" } else { "false" },
            self.image_id
        );
        std::fs::write(
            self.state.join("containers").join(format!("{cname}.meta")),
            meta,
        )
        .unwrap();
        std::fs::write(
            self.state
                .join("networks")
                .join(format!("{cname}-network.lbl")),
            "hornhoof-trading\n",
        )
        .unwrap();
        for suffix in ["data", "data-private"] {
            let v = format!("{cname}-{suffix}");
            std::fs::write(
                self.state.join("volumes").join(format!("{v}.lbl")),
                "hornhoof-trading\n",
            )
            .unwrap();
            std::fs::create_dir_all(self.vol_dir(&v)).unwrap();
        }
    }

    fn run(
        &self,
        args: &[&str],
        instance: &str,
        fail_candidate: bool,
        stdin_text: Option<&str>,
    ) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.root.display());
        let mut cmd = Command::new(&self.launcher);
        cmd.args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("PATH", path)
            .env("HOME", &self.root)
            .env("HORNHOOF_NO_OPEN", "1")
            .env("HORNHOOF_INSTANCE", instance)
            .env("DOCKER_HOST", "unix:///nonexistent/hornhoof-i6.sock")
            .env("STUB_LOG", &self.log)
            .env("STUB_STATE", &self.state)
            .env("STUB_IMAGE_ID", &self.image_id)
            .env("STUB_HEALTH_PORT", "49153")
            .env(
                "STUB_FAIL_CANDIDATE",
                if fail_candidate { "1" } else { "0" },
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if stdin_text.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        let mut child = cmd.spawn().expect("spawn hornhoof-launcher");
        if let Some(input) = stdin_text {
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(input.as_bytes()).unwrap();
        }
        child.wait_with_output().expect("wait hornhoof-launcher")
    }

    fn vol_dir(&self, name: &str) -> PathBuf {
        self.state.join("volumes").join(format!("{name}.dir"))
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn i6_list_backup_restore_and_remove_preserve_or_confirm_data() {
    let h = Harness::new();

    // Empty list before any installation.
    let out = h.run(&["list"], "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("No Hornhoof installations found."),
        "{}",
        text(&out)
    );

    // Seed keel (stopped) + alpha (running) + rollback container (must be hidden in list).
    h.seed_instance("keel", false);
    h.seed_instance("alpha", true);
    std::fs::write(
        h.state
            .join("containers/hornhoof-keel-backup-1700000000-0.meta"),
        format!(
            "hornhoof-trading\nfalse\n{}\n4000000000\n8589934592\n21474836480\ncid-bak\n",
            h.image_id
        ),
    )
    .unwrap();

    // Seed real data inside both keel volumes (including dotfiles).
    let data_dir = h.vol_dir("hornhoof-keel-data");
    let priv_dir = h.vol_dir("hornhoof-keel-data-private");
    std::fs::create_dir_all(data_dir.join("state")).unwrap();
    std::fs::write(data_dir.join("state/.initialized"), "hornhoof-trading\n").unwrap();
    std::fs::write(
        data_dir.join("state/project.json"),
        r#"{"ship":"Keel","rev":7}"#,
    )
    .unwrap();
    std::fs::write(priv_dir.join("vault.key"), "private-key-material-v1").unwrap();

    // List shows owned instances cleanly and surfaces orphaned rollback containers in a separate footer.
    let out = h.run(&["list"], "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    let listed = text(&out);
    assert!(
        listed.contains("alpha  container=hornhoof-alpha  state=running (http://127.0.0.1:49153/)"),
        "{listed}"
    );
    assert!(
        listed.contains("keel  container=hornhoof-keel  state=exited  volumes=data+private"),
        "{listed}"
    );
    assert!(
        !listed.contains("container=hornhoof-keel-backup-1700000000"),
        "{listed}"
    );
    assert!(
        listed.contains("Orphaned rollback containers: hornhoof-keel-backup-1700000000-0"),
        "{listed}"
    );

    // Explicit backup with real tar + SHA-256 + 0700/0600 permissions.
    let backup_dir = h.root.join("my-backup");
    let out = h.run(
        &["backup", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(backup_dir.join("backup.json").is_file());
    assert!(backup_dir.join("data.tar").is_file());
    assert!(backup_dir.join("private.tar").is_file());
    let dir_mode = std::fs::metadata(&backup_dir).unwrap().permissions().mode() & 0o777;
    let file_mode = std::fs::metadata(backup_dir.join("private.tar"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(file_mode, 0o600);

    // Wipe volume data and restore from verified backup.
    std::fs::write(data_dir.join("state/project.json"), "WIPED").unwrap();
    std::fs::write(priv_dir.join("vault.key"), "WIPED").unwrap();
    let out = h.run(
        &["restore", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(
        std::fs::read_to_string(data_dir.join("state/project.json")).unwrap(),
        r#"{"ship":"Keel","rev":7}"#
    );
    assert_eq!(
        std::fs::read_to_string(data_dir.join("state/.initialized")).unwrap(),
        "hornhoof-trading\n"
    );
    assert_eq!(
        std::fs::read_to_string(priv_dir.join("vault.key")).unwrap(),
        "private-key-material-v1"
    );

    // Cross-instance restore is rejected before touching Docker.
    let before_calls = h.calls().len();
    let out = h.run(
        &["restore", backup_dir.to_str().unwrap()],
        "other",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(
        text(&out).contains("belongs to instance 'hornhoof-keel'"),
        "{}",
        text(&out)
    );
    assert!(!h.calls()[before_calls..].contains("stop "));

    // Remove container only -> preserves both data volumes!
    let out = h.run(&["remove"], "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("Data volumes preserved"),
        "{}",
        text(&out)
    );
    assert!(!h.state.join("containers/hornhoof-keel.meta").exists());
    assert!(data_dir.join("state/project.json").is_file());
    assert!(priv_dir.join("vault.key").is_file());

    // Status and list report both preserved volumes after container removal.
    let out = h.run(&["status"], "keel", false, None);
    let st = text(&out);
    assert!(
        out.status.success()
            && st.contains("preserved")
            && st.contains("hornhoof-keel-data")
            && st.contains("hornhoof-keel-data-private"),
        "{st}"
    );
    let out = h.run(&["list"], "keel", false, None);
    assert!(
        out.status.success() && text(&out).contains("removed (data preserved)"),
        "{}",
        text(&out)
    );

    // Deleting data without explicit matching confirmation fails and preserves volumes.
    let out = h.run(&["remove", "--delete-data"], "keel", false, Some("yes\n"));
    assert!(!out.status.success());
    assert!(
        text(&out).contains("Data deletion cancelled"),
        "{}",
        text(&out)
    );
    assert!(data_dir.join("state/project.json").is_file());

    let out = h.run(
        &["remove", "--delete-data", "--confirm", "wrong"],
        "keel",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(
        text(&out).contains("Confirmation mismatch"),
        "{}",
        text(&out)
    );
    assert!(data_dir.join("state/project.json").is_file());

    // Explicit matching confirmation permanently removes both data volumes.
    let out = h.run(
        &["remove", "--delete-data", "--confirm", "keel"],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(!data_dir.exists());
    assert!(!priv_dir.exists());
}

#[test]
fn i6_failed_update_rolls_back_both_container_and_volume_data() {
    let h = Harness::new();
    h.seed_instance("keel", true);

    let data_dir = h.vol_dir("hornhoof-keel-data");
    let priv_dir = h.vol_dir("hornhoof-keel-data-private");
    std::fs::create_dir_all(data_dir.join("state")).unwrap();
    std::fs::write(
        data_dir.join("state/project.json"),
        r#"{"ship":"Keel","rev":9}"#,
    )
    .unwrap();
    std::fs::write(priv_dir.join("vault.key"), "vault-secret-9").unwrap();

    // Update whose candidate corrupts state/project.json and exits immediately.
    let out = h.run(&["resources", "75", "75", "30"], "keel", true, None);
    assert!(
        !out.status.success(),
        "expected update failure: {}",
        text(&out)
    );
    assert!(
        text(&out).contains("Restored the previous container and data"),
        "{}",
        text(&out)
    );

    // Previous container is back under hornhoof-keel and running, and corrupted data is rolled back!
    let meta = std::fs::read_to_string(h.state.join("containers/hornhoof-keel.meta")).unwrap();
    assert_eq!(
        meta.lines().nth(1),
        Some("true"),
        "previous container must be running again"
    );
    assert_eq!(
        std::fs::read_to_string(data_dir.join("state/project.json")).unwrap(),
        r#"{"ship":"Keel","rev":9}"#
    );
    assert_eq!(
        std::fs::read_to_string(priv_dir.join("vault.key")).unwrap(),
        "vault-secret-9"
    );
}

#[test]
fn i6_tampered_backup_and_foreign_resources_are_rejected_without_mutation() {
    let h = Harness::new();
    h.seed_instance("keel", false);

    let backup_dir = h.root.join("tampered-backup");
    let out = h.run(
        &["backup", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));

    // Tamper 1 byte in data.tar -> restore must abort before touching Docker.
    let mut bytes = std::fs::read(backup_dir.join("data.tar")).unwrap();
    bytes[0] ^= 0xff;
    std::fs::write(backup_dir.join("data.tar"), bytes).unwrap();
    let before = h.calls().len();
    let out = h.run(
        &["restore", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(text(&out).contains("checksum mismatch"), "{}", text(&out));
    assert!(!h.calls()[before..].contains("stop hornhoof-keel"));

    // Foreign volume blocks remove --delete-data without touching anything.
    std::fs::write(
        h.state.join("volumes/hornhoof-keel-data.lbl"),
        "other-app\n",
    )
    .unwrap();
    let out = h.run(
        &["remove", "--delete-data", "--confirm", "keel"],
        "keel",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(text(&out).contains("does not belong"), "{}", text(&out));
    assert!(h.state.join("containers/hornhoof-keel.meta").is_file());
    assert!(h.vol_dir("hornhoof-keel-data").is_dir());
}

#[test]
fn audit1_restore_failure_halts_start_and_tampered_kit_is_not_bypassed() {
    let h = Harness::new();
    // Create a valid backup while stopped (fast, no health-check wait), then mark running.
    h.seed_instance("keel", false);
    let data_file = h.vol_dir("hornhoof-keel-data").join("state/project.json");
    std::fs::create_dir_all(data_file.parent().unwrap()).unwrap();
    std::fs::write(&data_file, r#"{"v":1}"#).unwrap();

    let backup_dir = h.root.join("good-backup");
    let out = h.run(
        &["backup", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));
    // Mark container as running before testing failed restore + rollback.
    let meta_path = h.state.join("containers/hornhoof-keel.meta");
    let running_meta =
        std::fs::read_to_string(&meta_path)
            .unwrap()
            .replacen("\nfalse\n", "\ntrue\n", 1);
    std::fs::write(&meta_path, running_meta).unwrap();

    // P1-1: Fail private volume import during both restore and rollback -> container must stay
    // stopped and error must disclose the pre-restore safety snapshot path.
    let mut cmd = Command::new(&h.launcher);
    let out = cmd
        .args(["restore", backup_dir.to_str().unwrap()])
        .current_dir(&h.root)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", h.root.display()))
        .env("HOME", &h.root)
        .env("HORNHOOF_NO_OPEN", "1")
        .env("HORNHOOF_INSTANCE", "keel")
        .env("DOCKER_HOST", "unix:///nonexistent/hornhoof-i6.sock")
        .env("STUB_LOG", &h.log)
        .env("STUB_STATE", &h.state)
        .env("STUB_IMAGE_ID", &h.image_id)
        .env("STUB_HEALTH_PORT", "49153")
        .env("STUB_FAIL_PRIVATE_RESTORE", "1")
        .output()
        .unwrap();
    assert!(!out.status.success());
    let msg = text(&out);
    assert!(
        msg.contains("pre-restore-"),
        "expected safety path in error: {msg}"
    );
    assert!(
        msg.contains("left stopped"),
        "expected container-stopped note: {msg}"
    );
    // Confirm the seeded container is stopped (line 2 of meta == "false").
    let meta = std::fs::read_to_string(h.state.join("containers/hornhoof-keel.meta")).unwrap();
    assert_eq!(meta.lines().nth(1), Some("false"));

    // P2-4: Tamper kit manifest -> backup must fail instead of falling back to container image.
    std::fs::write(h.root.join("kit/manifest.json"), "{broken json").unwrap();
    let out = h.run(&["backup"], "keel", false, None);
    assert!(!out.status.success());
    assert!(
        text(&out).contains("manifest") || text(&out).contains("JSON"),
        "{}",
        text(&out)
    );
}

#[test]
fn round4_pre_update_backup_bounds_peak_snapshots_before_allocating() {
    let h = Harness::new();
    h.seed_instance("keel", false);
    let backups_root = h
        .root
        .join("Library/Application Support/Hornhoof Trading/backups/hornhoof-keel");
    std::fs::create_dir_all(&backups_root).unwrap();
    for name in [
        "pre-update-100-0",
        "pre-update-200-0",
        "pre-update-300-0",
        "pre-update-manual-note",
    ] {
        std::fs::create_dir_all(backups_root.join(name)).unwrap();
    }

    let out = h.run(&["resources", "50", "50", "30"], "keel", true, None);
    assert!(!out.status.success());

    // Peak auto pre-update snapshots must never exceed KEEP_AUTO_BACKUPS (3): oldest (100) pruned
    // BEFORE creating the new snapshot, while newer ones (200, 300) and manual folder survive.
    assert!(!backups_root.join("pre-update-100-0").exists());
    assert!(backups_root.join("pre-update-200-0").exists());
    assert!(backups_root.join("pre-update-300-0").exists());
    assert!(backups_root.join("pre-update-manual-note").exists());
    let auto_count = std::fs::read_dir(&backups_root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            let s = e.file_name().to_string_lossy().to_string();
            s.starts_with("pre-update-") && s != "pre-update-manual-note"
        })
        .count();
    assert_eq!(auto_count, 3);

    // Negative (R4-2): if backups/<instance> is a symlink to an external folder with 3 pre-update-*
    // directories, create_auto_pre_update must reject BEFORE pruning, keeping all 3 external dirs.
    let ext = h.root.join("external-backups-target");
    for name in ["pre-update-100-0", "pre-update-200-0", "pre-update-300-0"] {
        std::fs::create_dir_all(ext.join(name)).unwrap();
    }
    std::fs::remove_dir_all(&backups_root).unwrap();
    std::os::unix::fs::symlink(&ext, &backups_root).unwrap();

    let out_sym = h.run(&["resources", "50", "50", "30"], "keel", true, None);
    assert!(!out_sym.status.success());
    assert!(text(&out_sym).contains("symlink"), "{}", text(&out_sym));
    for name in ["pre-update-100-0", "pre-update-200-0", "pre-update-300-0"] {
        assert!(
            ext.join(name).is_dir(),
            "external folder {name} was deleted through symlink"
        );
    }
}

#[test]
fn i6_1_docker_host_precedence_context_validation_and_tls_env_strip() {
    let h = Harness::new();
    let path = format!("{}:/usr/bin:/bin", h.root.display());

    // 1. DOCKER_HOST takes precedence over DOCKER_CONTEXT=default -> rejected as non-local.
    let before = h.calls().len();
    let out = Command::new(&h.launcher)
        .args(["status"])
        .current_dir(&h.root)
        .env_clear()
        .env("PATH", &path)
        .env("HOME", &h.root)
        .env("DOCKER_HOST", "tcp://evil.invalid:2375")
        .env("DOCKER_CONTEXT", "default")
        .env("STUB_LOG", &h.log)
        .env("STUB_STATE", &h.state)
        .env("STUB_IMAGE_ID", &h.image_id)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("local Unix socket"), "{}", text(&out));
    assert_eq!(h.calls().len(), before, "docker must not be called");

    // 2. Malicious DOCKER_CONTEXT flag is rejected before invoking docker.
    let out = Command::new(&h.launcher)
        .args(["status"])
        .current_dir(&h.root)
        .env_clear()
        .env("PATH", &path)
        .env("HOME", &h.root)
        .env("DOCKER_CONTEXT", "--help")
        .env("STUB_LOG", &h.log)
        .env("STUB_STATE", &h.state)
        .env("STUB_IMAGE_ID", &h.image_id)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("Invalid DOCKER_CONTEXT"),
        "{}",
        text(&out)
    );
    assert_eq!(h.calls().len(), before, "docker must not be called");

    // 3. RealDocker strips DOCKER_TLS_VERIFY and DOCKER_CERT_PATH from subprocess env.
    let env_check_stub = h.root.join("env-docker");
    let env_dump = h.root.join("env-dump.txt");
    std::fs::write(
        &env_check_stub,
        format!(
            "#!/bin/sh\necho \"TLS=${{DOCKER_TLS_VERIFY-UNSET}}\" > \"{}\"\necho \"CERT=${{DOCKER_CERT_PATH-UNSET}}\" >> \"{}\"\necho \"unix:///nonexistent/local.sock\"\n",
            env_dump.display(),
            env_dump.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&env_check_stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = Command::new(&h.launcher)
        .args(["status"])
        .current_dir(&h.root)
        .env_clear()
        .env("PATH", &path)
        .env("HOME", &h.root)
        .env("HORNHOOF_DOCKER_BIN", &env_check_stub)
        .env("DOCKER_TLS_VERIFY", "1")
        .env("DOCKER_CERT_PATH", "/tmp/evil-certs")
        .output()
        .unwrap();
    let dumped = std::fs::read_to_string(&env_dump).unwrap();
    assert!(dumped.contains("TLS=UNSET"), "{dumped}");
    assert!(dumped.contains("CERT=UNSET"), "{dumped}");
}

#[test]
fn i6_2_pre_restore_bounds_peak_and_rejects_app_data_symlink() {
    let h = Harness::new();
    h.seed_instance("keel", false);
    let data_dir = h.vol_dir("hornhoof-keel-data");
    std::fs::create_dir_all(data_dir.join("state")).unwrap();
    std::fs::write(data_dir.join("state/project.json"), r#"{"v":1}"#).unwrap();

    let backup_dir = h.root.join("valid-backup");
    let out = h.run(
        &["backup", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));

    let app_data = h.root.join("Library/Application Support/Hornhoof Trading");
    let backups_root = app_data.join("backups/hornhoof-keel");
    std::fs::create_dir_all(&backups_root).unwrap();
    for name in [
        "pre-restore-100-0",
        "pre-restore-200-0",
        "pre-restore-300-0",
        "pre-restore-manual-keep",
    ] {
        std::fs::create_dir_all(backups_root.join(name)).unwrap();
    }

    let out = h.run(
        &["restore", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(!backups_root.join("pre-restore-100-0").exists());
    assert!(backups_root.join("pre-restore-200-0").exists());
    assert!(backups_root.join("pre-restore-300-0").exists());
    assert!(backups_root.join("pre-restore-manual-keep").exists());
    let auto_count = std::fs::read_dir(&backups_root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            let s = e.file_name().to_string_lossy().to_string();
            s.starts_with("pre-restore-") && s != "pre-restore-manual-keep"
        })
        .count();
    assert_eq!(auto_count, 3);

    // Replace app_data_dir itself with a symlink -> restore must refuse before pruning external dirs.
    let ext = h.root.join("external-app-data");
    let ext_backups = ext.join("backups/hornhoof-keel");
    for name in [
        "pre-restore-100-0",
        "pre-restore-200-0",
        "pre-restore-300-0",
    ] {
        std::fs::create_dir_all(ext_backups.join(name)).unwrap();
    }
    std::fs::remove_dir_all(&app_data).unwrap();
    std::os::unix::fs::symlink(&ext, &app_data).unwrap();

    let out_sym = h.run(
        &["restore", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(!out_sym.status.success());
    assert!(text(&out_sym).contains("symlink"), "{}", text(&out_sym));
    for name in [
        "pre-restore-100-0",
        "pre-restore-200-0",
        "pre-restore-300-0",
    ] {
        assert!(ext_backups.join(name).is_dir());
    }
}

#[test]
fn i6_3_ownership_before_stop_private_only_safety_and_status_volumes() {
    let h = Harness::new();
    h.seed_instance("keel", false);
    let data_dir = h.vol_dir("hornhoof-keel-data");
    let priv_dir = h.vol_dir("hornhoof-keel-data-private");
    std::fs::write(data_dir.join("data.txt"), "d1").unwrap();
    std::fs::write(priv_dir.join("secret.key"), "original-secret").unwrap();

    let backup_dir = h.root.join("good-backup");
    let out = h.run(
        &["backup", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(out.status.success(), "{}", text(&out));

    // Mark container running.
    let meta_path = h.state.join("containers/hornhoof-keel.meta");
    let running_meta =
        std::fs::read_to_string(&meta_path)
            .unwrap()
            .replacen("\nfalse\n", "\ntrue\n", 1);
    std::fs::write(&meta_path, running_meta).unwrap();

    // 1. backup_instance rejects existing dest (backup.json) BEFORE stopping container.
    let before = h.calls().len();
    let out = h.run(
        &["backup", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(text(&out).contains("already contains"), "{}", text(&out));
    assert!(!h.calls()[before..].contains("stop hornhoof-keel"));

    // 2. backup_instance and restore_instance reject foreign private volume BEFORE stopping container.
    std::fs::write(
        h.state.join("volumes/hornhoof-keel-data-private.lbl"),
        "foreign-owner\n",
    )
    .unwrap();
    let fresh_dest = h.root.join("fresh-backup");
    let before = h.calls().len();
    let out = h.run(
        &["backup", fresh_dest.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(text(&out).contains("does not belong"), "{}", text(&out));
    assert!(!h.calls()[before..].contains("stop hornhoof-keel"));

    let before = h.calls().len();
    let out = h.run(
        &["restore", backup_dir.to_str().unwrap()],
        "keel",
        false,
        None,
    );
    assert!(!out.status.success());
    assert!(text(&out).contains("does not belong"), "{}", text(&out));
    assert!(!h.calls()[before..].contains("stop hornhoof-keel"));

    // Restore ownership label.
    std::fs::write(
        h.state.join("volumes/hornhoof-keel-data-private.lbl"),
        "hornhoof-trading\n",
    )
    .unwrap();

    // 3. Post-restore start failure discloses pre-restore safety snapshot path.
    let out = Command::new(&h.launcher)
        .args(["restore", backup_dir.to_str().unwrap()])
        .current_dir(&h.root)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", h.root.display()))
        .env("HOME", &h.root)
        .env("HORNHOOF_NO_OPEN", "1")
        .env("HORNHOOF_INSTANCE", "keel")
        .env("DOCKER_HOST", "unix:///nonexistent/hornhoof-i6.sock")
        .env("STUB_LOG", &h.log)
        .env("STUB_STATE", &h.state)
        .env("STUB_IMAGE_ID", &h.image_id)
        .env("STUB_FAIL_START", "1")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        text(&out).contains("pre-restore-"),
        "expected safety snapshot path on start failure: {}",
        text(&out)
    );

    // 4. Only private volume exists (container & data volume removed):
    //    - status must report preserved private volume (not "Not installed.")
    //    - failed restore must snapshot and roll back private volume intact!
    std::fs::remove_file(&meta_path).unwrap();
    std::fs::remove_file(h.state.join("volumes/hornhoof-keel-data.lbl")).unwrap();
    std::fs::remove_dir_all(&data_dir).unwrap();
    std::fs::write(priv_dir.join("secret.key"), "only-private-remains").unwrap();

    let out = h.run(&["status"], "keel", false, None);
    let st = text(&out);
    assert!(
        out.status.success()
            && st.contains("hornhoof-keel-data-private")
            && st.contains("preserved"),
        "{st}"
    );

    let out = Command::new(&h.launcher)
        .args(["restore", backup_dir.to_str().unwrap()])
        .current_dir(&h.root)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", h.root.display()))
        .env("HOME", &h.root)
        .env("HORNHOOF_NO_OPEN", "1")
        .env("HORNHOOF_INSTANCE", "keel")
        .env("DOCKER_HOST", "unix:///nonexistent/hornhoof-i6.sock")
        .env("STUB_LOG", &h.log)
        .env("STUB_STATE", &h.state)
        .env("STUB_IMAGE_ID", &h.image_id)
        .env("STUB_FAIL_PRIVATE_RESTORE", "1")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        text(&out).contains("pre-restore-"),
        "expected private-only safety snapshot path: {}",
        text(&out)
    );
    assert!(
        text(&out).contains("left stopped"),
        "expected rollback failure note: {}",
        text(&out)
    );
    // And verify the private-only safety snapshot actually exists with private.tar.
    let backups_root = h
        .root
        .join("Library/Application Support/Hornhoof Trading/backups/hornhoof-keel");
    let has_private_safety = std::fs::read_dir(&backups_root)
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| {
            let p = e.path();
            p.join("private-safety.json").is_file() && p.join("private.tar").is_file()
        });
    assert!(has_private_safety, "missing private-only safety snapshot");
}
