//! Which ADB server the slice borrows, by environment: macOS and native Linux
//! use the owner's loopback server, Linux in Docker uses the host's. The
//! environment flags are passed in by the test; nothing here reads the machine.
use super::*;
use adb::Adb;
use server::{Platform, resolve_program};
use std::sync::{Arc, Mutex};

#[test]
fn environment_flags_select_macos_docker_or_native_linux() {
    // (macos, linux, /.dockerenv)
    assert_eq!(Platform::detect(true, false, false), Some(Platform::MacOs));
    assert_eq!(Platform::detect(true, false, true), Some(Platform::MacOs));
    assert_eq!(
        Platform::detect(false, true, true),
        Some(Platform::LinuxDocker)
    );
    assert_eq!(
        Platform::detect(false, true, false),
        Some(Platform::LinuxNative)
    );
    assert_eq!(Platform::detect(false, false, false), None);
    assert_eq!(Platform::detect(false, false, true), None);
}

#[test]
fn each_environment_has_its_own_adb_server_address() {
    let loopback = ["-H", "127.0.0.1", "-P", "5037"];
    assert_eq!(Platform::MacOs.host_args(), loopback);
    assert_eq!(Platform::LinuxNative.host_args(), loopback);
    assert_eq!(
        Platform::LinuxDocker.host_args(),
        ["-H", "host.docker.internal", "-P", "5037"]
    );
}

#[test]
fn each_environment_trusts_its_own_adb_programs_and_takes_the_first_there_is() {
    let brew = "/opt/homebrew/bin/adb";
    let local = "/usr/local/bin/adb";
    let system = "/usr/bin/adb";
    let of = |platform, there: &[&str]| resolve_program(platform, |p| there.contains(&p));
    assert_eq!(of(Platform::MacOs, &[brew]), Some(brew));
    assert_eq!(of(Platform::MacOs, &[local]), Some(local));
    assert_eq!(of(Platform::MacOs, &[local, brew]), Some(brew));
    assert_eq!(of(Platform::MacOs, &[system]), None);
    for linux in [Platform::LinuxDocker, Platform::LinuxNative] {
        assert_eq!(of(linux, &[system]), Some(system));
        assert_eq!(of(linux, &[brew]), None);
    }
}

#[test]
fn a_loopback_server_is_only_borrowed_when_it_already_listens() {
    // adb would otherwise start its own server on 127.0.0.1.
    assert!(Platform::MacOs.needs_loopback_probe());
    assert!(Platform::LinuxNative.needs_loopback_probe());
    assert!(!Platform::LinuxDocker.needs_loopback_probe());
}

#[tokio::test]
async fn native_linux_lists_through_loopback_and_never_publishes_adb() {
    let seen = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let log = seen.clone();
    let client = Adb {
        mock: Some(Arc::new(move |args, _| {
            log.lock()
                .unwrap()
                .push(args.iter().map(|s| (*s).to_owned()).collect());
            Ok(b"List of devices attached\n\n".to_vec())
        })),
        platform: Some(Platform::LinuxNative),
        ..Adb::default()
    };
    assert!(client.list(&[0_u8; 32]).await.unwrap().is_empty());
    let args = seen.lock().unwrap().pop().unwrap();
    // Exactly one read-only command to the loopback server: no -a (listen on
    // all interfaces), no start-server, no connect, tcpip, forward or reverse.
    assert_eq!(args, vec!["-H", "127.0.0.1", "-P", "5037", "devices", "-l"]);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_container_flag_given_to_adb_picks_the_server_address() {
    for (in_container, host) in [(true, "host.docker.internal"), (false, "127.0.0.1")] {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = seen.clone();
        let client = Adb {
            in_container,
            mock: Some(Arc::new(move |args, _| {
                log.lock().unwrap().push(args[1].to_owned());
                Ok(b"List of devices attached\n\n".to_vec())
            })),
            platform: None,
            ..Adb::default()
        };
        assert!(client.list(&[0_u8; 32]).await.unwrap().is_empty());
        assert_eq!(*seen.lock().unwrap(), [host]);
    }
}
