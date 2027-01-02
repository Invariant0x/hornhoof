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
  "info "*) echo "8 8000000000 linux @ARCH@"; exit 0 ;;
  "ps "*) exit 0 ;;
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

/// The architecture the Docker stubs report in `docker info`. The launcher accepts only an engine of
/// its own architecture (`ContainerArch::current()`), so the fixture follows the build target:
/// a hard-coded "aarch64" broke these tests on every amd64 host.
/// `HORNHOOF_TEST_FIXTURE_ARCH` forces a value, so one host can show what a foreign engine does.
fn fixture_docker_arch() -> String {
    if let Ok(forced) = std::env::var("HORNHOOF_TEST_FIXTURE_ARCH") {
        return forced;
    }
    match std::env::consts::ARCH {
        "aarch64" => "aarch64".to_string(),
        "x86_64" => "x86_64".to_string(),
        other => panic!("launcher supports only aarch64 and x86_64 hosts, not {other}"),
    }
}

/// Write a Docker stub with the fixture architecture filled in.
fn write_stub(path: &std::path::Path, template: &str) {
    assert!(
        template.contains("@ARCH@"),
        "Docker stub must report the fixture architecture"
    );
    std::fs::write(path, template.replace("@ARCH@", &fixture_docker_arch()))
        .expect("write Docker stub");
}

/// The launcher's per-user app data folder under a test HOME (the env is cleared, so no XDG_DATA_HOME):
/// macOS keeps the historical "Library/Application Support/Hornhoof Trading", Linux uses
/// ".local/share/hornhoof-trading" (see `host_os::app_data_dir_for`).
fn app_data_under(home: &std::path::Path) -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Hornhoof Trading")
    } else {
        home.join(".local/share/hornhoof-trading")
    }
}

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
    write_stub(&stub, STUB);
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
fn full_access_is_not_allowed_for_a_ship_that_is_not_here() {
    let (out, calls) = run(&["access", "allow"], "none", "none", "false");
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        !text(&out).contains("This computer is ready"),
        "{}",
        text(&out)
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
        format!("http://127.0.0.1:49153/#login={reply}\n")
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

next_dynamic_port() {
  _pf="$STATE/next-dynamic-port"
  if [ -f "$_pf" ]; then
    _p="$(cat "$_pf")"
  else
    _p="${STUB_DYNAMIC_PORT_START:-49154}"
  fi
  printf '%s\n' "$((_p + 1))" > "$_pf"
  printf '%s' "$_p"
}

is_busy_port() {
  _p="$1"
  [ -n "$_p" ] || return 1
  case ",${STUB_BUSY_PORTS:-}," in
    *",$_p,"*) return 0 ;;
    *) return 1 ;;
  esac
}

case "$1" in
  context|version)
    echo default
    exit 0
    ;;
  info)
    case "$3" in
      *ServerVersion*) echo "24.0.7" ;;
      *OperatingSystem*) echo "${STUB_OS:-Ubuntu 24.04 LTS}" ;;
      *) echo "8 17179869184 linux @ARCH@" ;;
    esac
    exit 0
    ;;
  exec)
    [ "$2" != -i ] || cat >/dev/null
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
    names_only=0
    for arg in "$@"; do
      if [ "$arg" = "{{.Names}}" ]; then
        names_only=1
      fi
    done
    for f in "$STATE/containers"/*.meta; do
      [ -f "$f" ] || continue
      name="$(basename "$f" .meta)"
      lbl="$(sed -n '1p' "$f")"
      running="$(sed -n '2p' "$f")"
      if [ "$lbl" = "hornhoof-trading" ]; then
        if [ "$names_only" = "1" ]; then
          printf '%s\n' "$name"
        else
          if [ "$running" = "true" ]; then st="running"; else st="exited"; fi
          printf '%s|%s\n' "$name" "$st"
        fi
      fi
    done
    exit 0
    ;;
  port)
    name="$2"
    f="$STATE/containers/$name.meta"
    if [ -f "$f" ]; then
      running="$(sed -n '2p' "$f")"
      if [ "$running" != "true" ]; then
        exit 0
      fi
      hip="$(sed -n '8p' "$f")"
      lport="$(sed -n '10p' "$f")"
      [ -n "$hip" ] || hip="127.0.0.1"
      [ -n "$lport" ] || lport="${STUB_HEALTH_PORT:-49153}"
      # The one port of a test that answers, whatever the launcher picked.
      [ -z "${STUB_ANSWERING_PORT:-}" ] || lport="$STUB_ANSWERING_PORT"
      printf '%s:%s\n' "$hip" "$lport"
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
      f="$STATE/containers/$name.meta"
      if [ ! -f "$f" ]; then
        for g in "$STATE/containers"/*.meta; do
          if [ -f "$g" ] && [ "$(sed -n '7p' "$g")" = "$name" ]; then f="$g"; fi
        done
      fi
      if [ ! -f "$f" ]; then
        echo "Error: No such container: $name" >&2
        exit 1
      fi
      lbl="$(sed -n '1p' "$f")"
      img="$(sed -n '3p' "$f")"
      cpu_share="$(sed -n '4p' "$f")"
      ram_share="$(sed -n '5p' "$f")"
      quota="$(sed -n '6p' "$f")"
      cid="$(sed -n '7p' "$f")"
      hip="$(sed -n '8p' "$f")"
      hport="$(sed -n '9p' "$f")"
      [ -n "$hip" ] || hip="127.0.0.1"
      case "$fmt" in
        *'app.hornhoof.version'*)
          cat "$STATE/versions/$img" 2>/dev/null || true
          ;;
        *'PortBindings'*)
          printf '{"8080/tcp":[{"HostIp":"%s","HostPort":"%s"}]}\n' "$hip" "$hport"
          ;;
        *'{"name":'*)
          printf '{"name":"/%s","labels":{"app.hornhoof.kit":"%s"}}\n' "$name" "$lbl"
          ;;
        *'{{.Id}}|'*)
          printf '%s|%s\n' "$cid" "$lbl"
          ;;
        '{{.Image}}')
          printf '%s\n' "$img"
          ;;
        *'"HORNHOOF_CPU_PERCENT"'*)
          [ -z "$cpu_share" ] || printf 'HORNHOOF_CPU_PERCENT=%s\n' "$cpu_share"
          ;;
        *'"HORNHOOF_RAM_PERCENT"'*)
          [ -z "$ram_share" ] || printf 'HORNHOOF_RAM_PERCENT=%s\n' "$ram_share"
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
        hport="$(sed -n '9p' "$f")"
        if [ -n "$hport" ]; then
          if is_busy_port "$hport"; then
            echo "Error response from daemon: ports are not available: exposing port TCP 127.0.0.1:$hport -> 0.0.0.0:0: listen tcp 127.0.0.1:$hport: bind: address already in use" >&2
            exit 125
          fi
          lport="$hport"
        else
          lport="$(next_dynamic_port)"
        fi
        awk -v lp="$lport" 'NR==2{$0="true"} NR==10{$0=lp} {print} END{if(NR<10) print lp}' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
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
    cpu_share=""
    ram_share=""
    port_spec=""
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --entrypoint) entrypoint="$2"; shift 2 ;;
        -v) vol_mount="$2"; shift 2 ;;
        --name) cname="$2"; shift 2 ;;
        -p) port_spec="$2"; shift 2 ;;
        -e)
          case "$2" in
            APP_DATA_QUOTA_BYTES=*) quota="${2#APP_DATA_QUOTA_BYTES=}" ;;
            HORNHOOF_CPU_PERCENT=*) cpu_share="${2#HORNHOOF_CPU_PERCENT=}" ;;
            HORNHOOF_RAM_PERCENT=*) ram_share="${2#HORNHOOF_RAM_PERCENT=}" ;;
          esac
          shift 2 ;;
        --user|--pull|--network|--tmpfs|--cap-drop|--security-opt|--stop-timeout|--pids-limit|--log-opt|--label|--restart|--cpus|--memory|--memory-swap|--add-host)
          shift 2 ;;
        -d|--rm|-i|--read-only|--init) shift ;;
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
      # "$3" is the script after the image and -c: the check before a restore leaves the volume alone.
      case "$3" in *"tar -xf"*) ;; *) exit 0 ;; esac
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
    hip="127.0.0.1"
    hport=""
    if [ -n "$port_spec" ]; then
      hip="${port_spec%%:*}"
      rest="${port_spec#*:}"
      hport="${rest%%:*}"
    fi
    cid="cid-${cname}-${hport:-dyn}-$$"
    if [ -n "${STUB_RUN_ERROR:-}" ]; then
      printf 'hornhoof-trading\nfalse\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n\n' \
        "$img" "$cpu_share" "$ram_share" "$quota" "$cid" "$hip" "$hport" > "$STATE/containers/$cname.meta"
      echo "$STUB_RUN_ERROR" >&2
      exit 125
    fi
    if [ -n "$hport" ] && is_busy_port "$hport"; then
      # Real Docker Desktop leaves a Created container on port-binding failure.
      printf 'hornhoof-trading\nfalse\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n\n' \
        "$img" "$cpu_share" "$ram_share" "$quota" "$cid" "$hip" "$hport" > "$STATE/containers/$cname.meta"
      echo "Error response from daemon: ports are not available: exposing port TCP 127.0.0.1:$hport -> 0.0.0.0:0: listen tcp 127.0.0.1:$hport: bind: address already in use" >&2
      exit 125
    fi
    if [ "${STUB_FAIL_CANDIDATE:-0}" = "1" ]; then
      vol="${cname}-data"
      mkdir -p "$STATE/volumes/$vol.dir/state" "$STATE/volumes/${vol}-private.dir"
      printf '{"corrupted":true}\n' > "$STATE/volumes/$vol.dir/state/project.json"
      printf 'corrupted-private-key\n' > "$STATE/volumes/${vol}-private.dir/vault.key"
      printf 'hornhoof-trading\nfalse\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n' \
        "$img" "$cpu_share" "$ram_share" "$quota" "$cid" "$hip" "$hport" "$hport" > "$STATE/containers/$cname.meta"
      exit 0
    fi
    lport="$hport"
    [ -n "$lport" ] || lport="$(next_dynamic_port)"
    printf 'hornhoof-trading\ntrue\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n%s\n' \
      "$img" "$cpu_share" "$ram_share" "$quota" "$cid" "$hip" "$hport" "$lport" > "$STATE/containers/$cname.meta"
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
        std::fs::write(
            img_dir.join(concat!(
                "hornhoof-trading-",
                env!("CARGO_PKG_VERSION"),
                ".tar.gz"
            )),
            image_bytes,
        )
        .unwrap();
        let image_id = format!("sha256:{}", "cd".repeat(32));
        let manifest = format!(
            "{{\"image_id\":\"{image_id}\",\"image_sha256\":\"{}\",\"launcher_sha256\":\"{}\"}}",
            sha256_hex(image_bytes),
            sha256_hex(&launcher_bytes)
        );
        std::fs::write(kit.join("manifest.json"), manifest).unwrap();
        std::fs::write(state.join("images").join(&image_id), "hornhoof-trading\n").unwrap();

        let stub = root.join("docker");
        write_stub(&stub, STATEFUL_STUB);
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
        self.seed_instance_binding(short, is_running, "127.0.0.1", "49153", "49153");
    }

    fn seed_instance_binding(
        &self,
        short: &str,
        is_running: bool,
        host_ip: &str,
        host_port: &str,
        live_port: &str,
    ) {
        let cname = format!("hornhoof-{short}");
        let meta = format!(
            "hornhoof-trading\n{}\n{}\n50\n50\n21474836480\ncid-{cname}-seed\n{host_ip}\n{host_port}\n{live_port}\n",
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
        self.run_with_env(args, instance, fail_candidate, stdin_text, &[])
    }

    fn run_with_env(
        &self,
        args: &[&str],
        instance: &str,
        fail_candidate: bool,
        stdin_text: Option<&str>,
        extra_env: &[(&str, &str)],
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
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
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
            "hornhoof-trading\nfalse\n{}\n50\n50\n21474836480\ncid-bak\n",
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

    // Each volume is written where the image has a folder of the server's user.
    for volume in ["hornhoof-keel-data", "hornhoof-keel-data-private"] {
        let mounted = format!("-v {volume}:/data --entrypoint /bin/sh");
        assert!(h.calls().contains(&mounted), "{}", h.calls());
    }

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

/// The seeded container is one an earlier version made: its update is where it gets the name of this machine.
/// Docker Desktop knows the name itself.
#[test]
fn an_update_names_this_machine_to_the_container_on_linux() {
    for (system, named) in [
        ("Ubuntu 24.04 LTS", cfg!(target_os = "linux")),
        ("Docker Desktop", false),
    ] {
        let h = Harness::new();
        let port = a_node_of_another_kit(&h, None);
        let env = [("STUB_HEALTH_PORT", port.as_str()), ("STUB_OS", system)];
        let out = h.run_with_env(&["resources", "50", "50", "40"], "keel", false, None, &env);
        assert!(out.status.success(), "{}", text(&out));
        assert_eq!(
            h.calls()
                .contains("--add-host host.docker.internal:host-gateway"),
            named,
            "{system}: {}",
            h.calls()
        );
    }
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
    let args = ["restore", backup_dir.to_str().unwrap()];
    let out = h.run_with_env(
        &args,
        "keel",
        false,
        None,
        &[("STUB_FAIL_PRIVATE_RESTORE", "1")],
    );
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
    let backups_root = app_data_under(&h.root).join("backups/hornhoof-keel");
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
    // directories, the pre-update snapshot must be refused BEFORE pruning, keeping all 3 external dirs.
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

    let app_data = app_data_under(&h.root);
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
fn a_restore_from_the_oldest_safety_snapshot_keeps_it() {
    let h = Harness::new();
    h.seed_instance("keel", false);
    let data = h.vol_dir("hornhoof-keel-data").join("project.json");
    std::fs::write(&data, "chosen").unwrap();
    let backups = app_data_under(&h.root).join("backups/hornhoof-keel");
    let oldest = backups.join("pre-restore-100-0");
    // The person names it as it stands from the folder they are in.
    let named = oldest.strip_prefix(&h.root).unwrap().to_str().unwrap();
    let out = h.run(&["backup", named], "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    for name in ["pre-restore-200-0", "pre-restore-300-0"] {
        std::fs::create_dir_all(backups.join(name)).unwrap();
    }
    std::fs::write(&data, "later").unwrap();

    let out = h.run(&["restore", named], "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(std::fs::read_to_string(&data).unwrap(), "chosen");
    assert!(oldest.join("backup.json").is_file());
}

#[test]
fn a_ship_that_does_not_start_again_is_said_to_be_stopped() {
    let h = Harness::new();
    h.seed_instance("keel", true);
    let refused = [("STUB_FAIL_START", "1")];
    let said = |out: &Output| {
        assert!(!out.status.success(), "{}", text(out));
        for part in ["Hornhoof is stopped", "simulated start failure"] {
            assert!(text(out).contains(part), "{}", text(out));
        }
    };

    // The copy is made and stays; the command still fails.
    let copy = h.root.join("copy");
    let args = ["backup", copy.to_str().unwrap()];
    let out = h.run_with_env(&args, "keel", false, None, &refused);
    said(&out);
    assert!(text(&out).contains("Backup created at"), "{}", text(&out));
    assert!(copy.join("backup.json").is_file());

    // A restore that put the data back and could not start.
    h.seed_instance("keel", true);
    let args = ["restore", copy.to_str().unwrap()];
    said(&h.run_with_env(&args, "keel", false, None, &refused));

    // An update given up before the replacement: the copy before it cannot be made.
    h.seed_instance("keel", true);
    let backups = app_data_under(&h.root).join("backups");
    std::fs::remove_dir_all(&backups).unwrap();
    std::fs::write(&backups, "in the way").unwrap();
    let args = ["resources", "50", "50", "30"];
    let out = h.run_with_env(&args, "keel", false, None, &refused);
    said(&out);
    assert!(text(&out).contains("update aborted"), "{}", text(&out));
}

/// The rollback has given the previous container its own name back before it fails to start it.
#[test]
fn a_recovery_that_fails_does_not_call_the_previous_container_set_aside() {
    let h = Harness::new();
    h.seed_instance("keel", true);
    let args = ["resources", "50", "50", "30"];
    let out = h.run_with_env(&args, "keel", true, None, &[("STUB_FAIL_START", "1")]);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("is kept"), "{}", text(&out));
    assert!(!text(&out).contains("set aside as"), "{}", text(&out));
    assert!(h.state.join("containers/hornhoof-keel.meta").is_file());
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
    let args = ["restore", backup_dir.to_str().unwrap()];
    let out = h.run_with_env(&args, "keel", false, None, &[("STUB_FAIL_START", "1")]);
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

    let args = ["restore", backup_dir.to_str().unwrap()];
    let out = h.run_with_env(
        &args,
        "keel",
        false,
        None,
        &[("STUB_FAIL_PRIVATE_RESTORE", "1")],
    );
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
    let backups_root = app_data_under(&h.root).join("backups/hornhoof-keel");
    let has_private_safety = std::fs::read_dir(&backups_root)
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| {
            let p = e.path();
            p.join("private-safety.json").is_file() && p.join("private.tar").is_file()
        });
    assert!(has_private_safety, "missing private-only safety snapshot");
}

fn expected_base_port(container: &str) -> u16 {
    let hash = Sha256::digest(container.as_bytes());
    let seed = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    20_000 + (seed % 12_000) as u16
}

fn meta_line(h: &Harness, container: &str, line_1based: usize) -> String {
    let meta =
        std::fs::read_to_string(h.state.join("containers").join(format!("{container}.meta")))
            .unwrap();
    meta.lines().nth(line_1based - 1).unwrap_or("").to_string()
}

fn extract_app_run_ports(calls: &str) -> Vec<String> {
    calls
        .lines()
        .filter(|l| l.starts_with("run ") && l.contains("--name hornhoof-"))
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            while let Some(tok) = it.next() {
                if tok == "-p" {
                    return it.next().map(str::to_string);
                }
            }
            None
        })
        .collect()
}

#[test]
fn i6_port_new_install_retries_busy_port_cleans_created_and_never_binds_dynamic() {
    let h = Harness::new();
    let alpha_base = expected_base_port("hornhoof-alpha");
    let busy = alpha_base.to_string();
    let env = [("STUB_BUSY_PORTS", busy.as_str())];

    // Candidate fails health immediately (running=false) after the first busy port is retried.
    // Verifies explicit 127.0.0.1:<PORT>:8080 binding, cleanup of the Created container,
    // retry onto the next port in 20000..=31999, and NO further port retry after health failure.
    let out = h.run_with_env(&["install", "50", "50", "20"], "alpha", true, None, &env);
    assert!(!out.status.success(), "{}", text(&out));
    let calls = h.calls();
    assert!(
        !calls.contains("127.0.0.1::8080"),
        "must never bind dynamic port:\n{calls}"
    );
    let ports = extract_app_run_ports(&calls);
    assert_eq!(
        ports.len(),
        2,
        "expected 1 busy retry + 1 health-fail attempt:\n{calls}"
    );
    assert_eq!(ports[0], format!("127.0.0.1:{alpha_base}:8080"));
    assert!(
        calls.contains(&format!("rm -f cid-hornhoof-alpha-{alpha_base}-")),
        "Created candidate must be cleaned up on port bind failure:\n{calls}"
    );
    let second_port: u16 = ports[1]
        .strip_prefix("127.0.0.1:")
        .and_then(|s| s.strip_suffix(":8080"))
        .and_then(|s| s.parse().ok())
        .expect("explicit numeric second port");
    assert!((20_000..=31_999).contains(&second_port), "{second_port}");
    assert_ne!(second_port, alpha_base);
    assert!(
        calls.contains(&format!("rm -f cid-hornhoof-alpha-{second_port}-")),
        "Failed candidate must be cleaned up without further port retry:\n{calls}"
    );
    assert!(!h.state.join("containers/hornhoof-alpha.meta").exists());

    // Non-port-conflict docker run error must NOT retry ports.
    let h2 = Harness::new();
    let out = h2.run_with_env(
        &["install", "50", "50", "20"],
        "alpha",
        false,
        None,
        &[(
            "STUB_RUN_ERROR",
            "Error response from daemon: No such image: x",
        )],
    );
    assert!(!out.status.success(), "{}", text(&out));
    let ports2 = extract_app_run_ports(&h2.calls());
    assert_eq!(
        ports2.len(),
        1,
        "must not retry ports on non-conflict error:\n{}",
        h2.calls()
    );
    assert!(!h2.state.join("containers/hornhoof-alpha.meta").exists());
}

#[test]
fn i6_port_new_install_skips_stopped_neighbors_pinned_port() {
    let h = Harness::new();
    let beta_base = expected_base_port("hornhoof-beta");
    let beta_base_s = beta_base.to_string();
    h.seed_instance_binding("gamma", false, "127.0.0.1", &beta_base_s, &beta_base_s);

    let out = h.run(&["install", "50", "50", "20"], "beta", true, None);
    assert!(!out.status.success(), "{}", text(&out));
    let ports = extract_app_run_ports(&h.calls());
    assert_eq!(ports.len(), 1, "{}", h.calls());
    let picked: u16 = ports[0]
        .strip_prefix("127.0.0.1:")
        .and_then(|s| s.strip_suffix(":8080"))
        .and_then(|s| s.parse().ok())
        .expect("explicit numeric port");
    assert!((20_000..=31_999).contains(&picked), "{picked}");
    assert_ne!(
        picked, beta_base,
        "must skip stopped neighbor's pinned port"
    );
}

#[test]
fn i6_port_failed_update_preserves_pinned_port_and_both_volumes() {
    let h = Harness::new();
    h.seed_instance_binding("keel", true, "127.0.0.1", "24567", "24567");
    let data_dir = h.vol_dir("hornhoof-keel-data");
    let priv_dir = h.vol_dir("hornhoof-keel-data-private");
    std::fs::create_dir_all(data_dir.join("state")).unwrap();
    std::fs::write(
        data_dir.join("state/project.json"),
        r#"{"ship":"Keel","rev":42}"#,
    )
    .unwrap();
    std::fs::write(priv_dir.join("vault.key"), "vault-secret-42").unwrap();

    let out = h.run(&["resources", "75", "75", "30"], "keel", true, None);
    assert!(!out.status.success(), "{}", text(&out));
    let msg = text(&out);
    assert!(
        msg.contains("Restored the previous container and data"),
        "{msg}"
    );
    assert!(
        msg.contains("http://127.0.0.1:24567/"),
        "rollback must report preserved address:\n{msg}"
    );
    assert_eq!(meta_line(&h, "hornhoof-keel", 2), "true");
    assert_eq!(meta_line(&h, "hornhoof-keel", 9), "24567");
    assert_eq!(meta_line(&h, "hornhoof-keel", 10), "24567");
    assert_eq!(
        std::fs::read_to_string(data_dir.join("state/project.json")).unwrap(),
        r#"{"ship":"Keel","rev":42}"#
    );
    assert_eq!(
        std::fs::read_to_string(priv_dir.join("vault.key")).unwrap(),
        "vault-secret-42"
    );

    let st = h.run(&["status"], "keel", false, None);
    assert!(
        st.status.success() && text(&st).contains("Running at http://127.0.0.1:24567/"),
        "{}",
        text(&st)
    );
}

#[test]
fn i6_port_legacy_dynamic_rollback_discloses_new_address_without_migration() {
    let h = Harness::new();
    h.seed_instance_binding("legacy", true, "127.0.0.1", "", "49201");
    let data_dir = h.vol_dir("hornhoof-legacy-data");
    let priv_dir = h.vol_dir("hornhoof-legacy-data-private");
    std::fs::create_dir_all(data_dir.join("state")).unwrap();
    std::fs::write(
        data_dir.join("state/project.json"),
        r#"{"ship":"Legacy","rev":1}"#,
    )
    .unwrap();
    std::fs::write(priv_dir.join("vault.key"), "legacy-secret-1").unwrap();

    let env = [("STUB_DYNAMIC_PORT_START", "49210")];
    let out = h.run_with_env(&["resources", "75", "75", "30"], "legacy", true, None, &env);
    assert!(!out.status.success(), "{}", text(&out));
    let msg = text(&out);
    assert!(msg.contains("legacy dynamic port binding"), "{msg}");
    assert!(msg.contains("49201"), "{msg}");
    assert!(msg.contains("http://127.0.0.1:49210/"), "{msg}");
    // No hidden migration: HostPort remains empty and both volumes are restored.
    assert_eq!(meta_line(&h, "hornhoof-legacy", 9), "");
    assert_eq!(meta_line(&h, "hornhoof-legacy", 10), "49210");
    assert_eq!(
        std::fs::read_to_string(data_dir.join("state/project.json")).unwrap(),
        r#"{"ship":"Legacy","rev":1}"#
    );
    assert_eq!(
        std::fs::read_to_string(priv_dir.join("vault.key")).unwrap(),
        "legacy-secret-1"
    );

    let st = h.run_with_env(&["status"], "legacy", false, None, &env);
    assert!(
        st.status.success() && text(&st).contains("Running at http://127.0.0.1:49210/"),
        "{}",
        text(&st)
    );
}

#[test]
fn i6_port_stopped_pinned_update_and_non_loopback_rejection() {
    let h = Harness::new();
    h.seed_instance_binding("pin-stop", false, "127.0.0.1", "24789", "24789");
    let out = h.run(&["resources", "60", "60", "25"], "pin-stop", true, None);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        extract_app_run_ports(&h.calls()) == ["127.0.0.1:24789:8080"],
        "stopped pinned update must reuse its pinned port:\n{}",
        h.calls()
    );
    assert_eq!(meta_line(&h, "hornhoof-pin-stop", 2), "false");
    assert_eq!(meta_line(&h, "hornhoof-pin-stop", 9), "24789");

    // Non-loopback HostIp in PortBindings fails closed before stopping or touching anything.
    h.seed_instance_binding("exposed", true, "0.0.0.0", "24800", "24800");
    let before = h.calls().len();
    let out = h.run(&["resources", "60", "60", "25"], "exposed", false, None);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("127.0.0.1"), "{}", text(&out));
    assert_eq!(meta_line(&h, "hornhoof-exposed", 2), "true");
    assert!(!h.calls()[before..].contains("stop hornhoof-exposed"));
}

#[test]
fn fixture_docker_arch_follows_the_build_target() {
    if std::env::var_os("HORNHOOF_TEST_FIXTURE_ARCH").is_some() {
        return;
    }
    let expected = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    assert_eq!(fixture_docker_arch(), expected);
    assert!(!STUB.contains("linux aarch64") && !STUB.contains("linux x86_64"));
    assert!(!STATEFUL_STUB.contains("linux aarch64") && !STATEFUL_STUB.contains("linux x86_64"));
}

/// A node of keel made from another image (`ee…`, of `version` when it says one), with 40 GiB of disk. The
/// health probe of the launcher is answered. Returns the port the node is published on.
fn a_node_of_another_kit(h: &Harness, version: Option<&str>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = std::io::Read::read(&mut stream, &mut [0; 256]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    h.seed_instance_binding("keel", true, "127.0.0.1", &port, &port);
    let meta = h.state.join("containers/hornhoof-keel.meta");
    let old = format!("sha256:{}", "ee".repeat(32));
    std::fs::write(h.state.join("images").join(&old), "hornhoof-trading\n").unwrap();
    if let Some(version) = version {
        std::fs::create_dir_all(h.state.join("versions")).unwrap();
        std::fs::write(h.state.join("versions").join(&old), version).unwrap();
    }
    let seeded = std::fs::read_to_string(&meta)
        .unwrap()
        .replace(&h.image_id, &old)
        .replace("21474836480", "42949672960");
    std::fs::write(&meta, seeded).unwrap();
    port
}

/// The join line with this share of the computer; the node's own share is 50 and 50.
fn join(h: &Harness, port: &str, share: &str) -> String {
    let (server, code) = ("ab".repeat(32), "c".repeat(43));
    let line = [
        "join",
        "http://10.0.0.5:47100",
        &server,
        &code,
        share,
        share,
    ];
    let env = [("STUB_HEALTH_PORT", port)];
    let out = h.run_with_env(&line, "keel", false, None, &env);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

/// The node is made from the image of the kit and has the port, the disk and the volumes it had.
fn replaced_as_it_was(h: &Harness, port: &str) {
    let now = std::fs::read_to_string(h.state.join("containers/hornhoof-keel.meta")).unwrap();
    assert!(now.contains(&h.image_id), "the old image still runs: {now}");
    assert!(now.contains("42949672960"), "the disk size is lost: {now}");
    assert!(
        now.contains(&format!("127.0.0.1\n{port}\n")),
        "the port is lost: {now}"
    );
    let calls = h.calls();
    assert!(calls.contains("-v hornhoof-keel-data:/data"), "{calls}");
    assert!(
        calls.contains("-v hornhoof-keel-data-private:/var/lib/hornhoof-private"),
        "{calls}"
    );
    assert_eq!(
        std::fs::read_dir(h.state.join("containers"))
            .unwrap()
            .count(),
        1,
        "the previous container is left behind"
    );
}

#[test]
fn the_line_of_an_older_kit_leaves_a_newer_node_and_says_so() {
    for share in ["50", "60"] {
        let h = Harness::new();
        let port = a_node_of_another_kit(&h, Some("999.0.0"));
        let said = join(&h, &port, share);
        assert!(said.contains("is already here: it stays"), "{said}");
        let calls = h.calls();
        assert!(!calls.contains("rename "), "{calls}");
    }
}

#[test]
fn another_image_of_the_same_version_replaces_the_node() {
    let h = Harness::new();
    let port = a_node_of_another_kit(&h, Some(env!("CARGO_PKG_VERSION")));
    join(&h, &port, "50");
    replaced_as_it_was(&h, &port);

    // The same kit again only starts what is there.
    std::fs::remove_file(&h.log).unwrap();
    join(&h, &port, "50");
    assert!(!h.calls().contains("rename "), "{}", h.calls());
}

#[test]
fn a_replacement_cut_off_in_the_middle_is_gone_on_with_by_the_same_line() {
    // Cut off after the old container was stopped, and after it was also renamed.
    for renamed in [false, true] {
        let h = Harness::new();
        let port = a_node_of_another_kit(&h, None);
        let meta = h.state.join("containers/hornhoof-keel.meta");
        let stopped = std::fs::read_to_string(&meta)
            .unwrap()
            .replacen("true", "false", 1);
        std::fs::write(&meta, stopped).unwrap();
        if renamed {
            std::fs::rename(
                &meta,
                h.state.join("containers/hornhoof-keel-backup-100-0.meta"),
            )
            .unwrap();
        }
        join(&h, &port, "50");
        replaced_as_it_was(&h, &port);
    }
}

#[test]
fn every_line_that_needs_the_ship_takes_back_a_replacement_cut_off_after_the_rename() {
    // `install` with no numbers and `resources` with two read the rest from the container taken back.
    for line in [
        &["install", "50", "50", "40"][..],
        &["install"],
        &["resources", "50", "50"],
        &["restart"],
        &["start"],
        &["open"],
    ] {
        let h = Harness::new();
        let port = a_node_of_another_kit(&h, None);
        let meta = h.state.join("containers/hornhoof-keel.meta");
        let stopped = std::fs::read_to_string(&meta)
            .unwrap()
            .replacen("true", "false", 1);
        let aside = h.state.join("containers/hornhoof-keel-backup-100-0.meta");
        std::fs::write(&aside, stopped).unwrap();
        std::fs::remove_file(&meta).unwrap();

        let env = [("STUB_HEALTH_PORT", port.as_str())];
        let out = h.run_with_env(line, "keel", false, None, &env);
        assert!(out.status.success(), "{line:?}: {}", text(&out));
        if ["install", "resources"].contains(&line[0]) {
            replaced_as_it_was(&h, &port);
        } else {
            assert!(meta.is_file() && !aside.exists(), "{line:?}");
        }
    }
}

#[test]
fn remove_takes_the_containers_set_aside_and_those_of_no_other_installation() {
    let h = Harness::new();
    h.seed_instance("keel", false);
    // Another installation whose name begins as a container set aside does, with one of its own.
    h.seed_instance("keel-backup-old", false);
    let meta = |name: &str| h.state.join(format!("containers/{name}.meta"));
    let other = meta("hornhoof-keel-backup-old");
    let others_aside = meta("hornhoof-keel-backup-old-backup-100-0");
    std::fs::copy(&other, &others_aside).unwrap();
    let aside = meta("hornhoof-keel-backup-100-0");
    std::fs::copy(meta("hornhoof-keel"), &aside).unwrap();

    let out = h.run(&["remove"], "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!aside.exists(), "{}", h.calls());
    assert!(other.is_file() && others_aside.is_file(), "{}", h.calls());

    let out = h.run(&["start"], "keel", false, None);
    assert!(!out.status.success());
    assert!(text(&out).contains("not installed"), "{}", text(&out));

    // Only the one set aside is left beside the volumes: it goes before them.
    std::fs::copy(&other, &aside).unwrap();
    let line = ["remove", "--delete-data", "--confirm", "keel"];
    let out = h.run(&line, "keel", false, None);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!aside.exists() && !h.vol_dir("hornhoof-keel-data").exists());
    let calls = h.calls();
    let gone = calls.rfind("rm -f hornhoof-keel-backup-100-0").unwrap();
    assert!(gone < calls.find("volume rm").unwrap(), "{calls}");
    assert!(other.is_file() && others_aside.is_file(), "{calls}");
}

#[test]
fn an_older_kit_never_replaces_a_newer_server() {
    let h = Harness::new();
    let port = a_node_of_another_kit(&h, Some("999.0.0"));
    let env = [("STUB_HEALTH_PORT", port.as_str())];
    for line in [&["install"][..], &["resources", "60", "60", "40"]] {
        let out = h.run_with_env(line, "keel", false, None, &env);
        assert!(!out.status.success(), "{line:?}: {}", text(&out));
        assert!(
            text(&out).contains("A newer version of Hornhoof (999.0.0) is already here: it stays."),
            "{line:?}: {}",
            text(&out)
        );
    }
    // Enter in the menu opens it instead of offering an update.
    let out = h.run_with_env(&[], "keel", false, Some("\n"), &env);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("Enter  Open Hornhoof"),
        "{}",
        text(&out)
    );
    let calls = h.calls();
    assert!(
        !calls.contains("rename ") && !calls.contains("stop "),
        "{calls}"
    );
}

/// A port that answers the launcher's health probe.
fn an_answering_port() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = std::io::Read::read(&mut stream, &mut [0; 256]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        }
    });
    port
}

#[test]
fn a_taken_pinned_port_gives_way_to_another_one() {
    for line in [
        &["open"][..],
        &["start"],
        &["restart"],
        &["resources", "60", "60", "25"],
    ] {
        let h = Harness::new();
        h.seed_instance_binding("keel", false, "127.0.0.1", "24567", "24567");
        let answering = an_answering_port();
        let env = [
            ("STUB_BUSY_PORTS", "24567"),
            ("STUB_ANSWERING_PORT", answering.as_str()),
        ];
        let out = h.run_with_env(line, "keel", false, None, &env);
        assert!(out.status.success(), "{line:?}: {}", text(&out));
        let now = meta_line(&h, "hornhoof-keel", 9);
        assert_ne!(now, "24567", "{line:?}");
        assert_eq!(meta_line(&h, "hornhoof-keel", 2), "true", "{line:?}");
        let notice = format!(
            "Port 24567 is taken by another program. The new working address is http://127.0.0.1:{now}/."
        );
        assert!(text(&out).contains(&notice), "{line:?}: {}", text(&out));
    }
}

#[test]
fn a_join_moves_a_stopped_node_off_a_taken_pinned_port() {
    let h = Harness::new();
    h.seed_instance_binding("keel", false, "127.0.0.1", "24567", "24567");
    let answering = an_answering_port();
    let (server, code) = ("ab".repeat(32), "c".repeat(43));
    let line = ["join", "http://10.0.0.5:47100", &server, &code, "50", "50"];
    let env = [
        ("STUB_BUSY_PORTS", "24567"),
        ("STUB_ANSWERING_PORT", answering.as_str()),
    ];
    let out = h.run_with_env(&line, "keel", false, None, &env);
    assert!(out.status.success(), "{}", text(&out));
    let now = meta_line(&h, "hornhoof-keel", 9);
    assert_ne!(now, "24567");
    assert_eq!(meta_line(&h, "hornhoof-keel", 2), "true");
    let notice = format!(
        "Port 24567 is taken by another program. The new working address is http://127.0.0.1:{now}/."
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(&notice), "{stdout}");
}

#[test]
fn resources_and_menu_change_limits_refuse_before_starting_the_wizard() {
    // 1. `resources` without an installed container refuses before the wizard.
    let h = Harness::new();
    let out = h.run(&["resources"], "keel", false, None);
    assert!(!out.status.success(), "{}", text(&out));
    let msg = text(&out);
    assert!(
        msg.contains("Hornhoof is not installed. Run install first."),
        "{msg}"
    );
    assert!(!msg.contains("Choose how much of Docker to use"), "{msg}");
    assert!(!msg.contains("Setup cancelled"), "{msg}");

    // 2. `resources` against a newer container refuses before the wizard.
    let h = Harness::new();
    let port = a_node_of_another_kit(&h, Some("999.0.0"));
    let env = [("STUB_HEALTH_PORT", port.as_str())];
    let stays = "A newer version of Hornhoof (999.0.0) is already here: it stays.";

    let out = h.run_with_env(&["resources"], "keel", false, None, &env);
    assert!(!out.status.success(), "{}", text(&out));
    let msg = text(&out);
    assert!(msg.contains(stays), "{msg}");
    assert!(!msg.contains("Choose how much of Docker to use"), "{msg}");

    // 3. Interactive menu option 3 against a newer container refuses before the wizard.
    let out = h.run_with_env(&[], "keel", false, Some("3\n"), &env);
    assert!(!out.status.success(), "{}", text(&out));
    let msg = text(&out);
    assert!(msg.contains(stays), "{msg}");
    assert!(!msg.contains("Choose how much of Docker to use"), "{msg}");

    // 4. `install` against a newer container with unreadable CPU/RAM limits refuses before the wizard.
    let meta = h.state.join("containers/hornhoof-keel.meta");
    let blanked: Vec<String> = std::fs::read_to_string(&meta)
        .unwrap()
        .lines()
        .enumerate()
        .map(|(i, line)| {
            if i == 3 || i == 4 {
                String::new()
            } else {
                line.to_owned()
            }
        })
        .collect();
    std::fs::write(&meta, format!("{}\n", blanked.join("\n"))).unwrap();

    let out = h.run_with_env(&["install"], "keel", false, None, &env);
    assert!(!out.status.success(), "{}", text(&out));
    let msg = text(&out);
    assert!(msg.contains(stays), "{msg}");
    assert!(!msg.contains("Choose how much of Docker to use"), "{msg}");
    assert!(!msg.contains("Cannot read the current limits"), "{msg}");
}
