use super::*;
use std::io::Cursor;

const NO_COLOR: Style = Style { color: false };

fn test_host() -> HostInfo {
    HostInfo {
        cpus: 8,
        memory: 16 * 1_073_741_824,
    }
}

fn run_wizard(input: &str) -> (Result<Limits>, String) {
    let host = test_host();
    let mut reader = Cursor::new(input.as_bytes().to_vec());
    let mut out: Vec<u8> = Vec::new();
    let result = run(&host, &mut reader, &mut out, NO_COLOR);
    (
        result,
        String::from_utf8(out).expect("expected UTF-8 output"),
    )
}

fn expect_limits(input: &str) -> (u8, u8, u32) {
    let (result, _) = run_wizard(input);
    match result {
        Ok(l) => (l.cpu_pct, l.ram_pct, l.disk_gib),
        Err(e) => panic!("Expected success, got {e}"),
    }
}

fn expect_error(input: &str) -> String {
    let (result, _) = run_wizard(input);
    match result.err() {
        Some(e) => e,
        None => panic!("The wizard should have failed."),
    }
}

#[test]
fn fresh_inputs_use_defaults() {
    assert_eq!(expect_limits("\n\n\n"), (50, 50, 20));
}

#[test]
fn fresh_run_prints_header_and_summary() {
    let (result, out) = run_wizard("\n\n\n");
    assert!(result.is_ok());
    assert!(out.is_ascii());
    assert!(out.contains("HORNHOOF"));
    assert!(out.contains("Review your limits"));
    assert!(out.contains("20 GiB"));
    assert!(!out.contains('\x1b'));
}

#[test]
fn disk_step_prints_heading_and_quota_scope() {
    let (result, out) = run_wizard("\n\n\n");
    assert!(result.is_ok());
    assert!(out.contains("Disk quota"));
    assert!(out.contains("Managed app quota covers data and private volumes"));
}

#[test]
fn direct_75_percent_profile() {
    assert_eq!(expect_limits("75\n\n\n"), (75, 75, 20));
    assert_eq!(expect_limits("75%\n\n\n"), (75, 75, 20));
    assert_eq!(expect_limits("2\n\n\n"), (75, 75, 20));
}

#[test]
fn manual_profile_30_75_with_disk_1() {
    assert_eq!(expect_limits("4\n30\n75\n1\n\n"), (30, 75, 1));
}

#[test]
fn invalid_limits_are_retried() {
    let input = "4\n5\nabc\n30\n101\n75\n0\n1\n\n";
    let (result, out) = run_wizard(input);
    match result {
        Ok(l) => {
            assert_eq!(l.cpu_pct, 30);
            assert_eq!(l.ram_pct, 75);
            assert_eq!(l.disk_gib, 1);
        }
        Err(e) => panic!("Expected success, got {e}"),
    }
    assert!(out.matches("Invalid value").count() >= 4);
}

#[test]
fn invalid_profile_is_retried() {
    let (result, out) = run_wizard("zzz\n3\n\n\n");
    match result {
        Ok(l) => assert_eq!((l.cpu_pct, l.ram_pct, l.disk_gib), (100, 100, 20)),
        Err(e) => panic!("Expected success, got {e}"),
    }
    assert!(out.contains("Invalid choice"));
}

#[test]
fn cancel_with_n_in_confirmation() {
    let e = expect_error("\n\nn\n");
    assert!(e.contains("Setup cancelled"), "Error: {e}");
}

#[test]
fn cancel_with_no_in_confirmation() {
    let e = expect_error("\n\nNo\n");
    assert!(e.contains("Setup cancelled"), "Error: {e}");
}

#[test]
fn unknown_confirmation_answer_reprompts() {
    let (result, out) = run_wizard("\n\nmaybe\n\n");
    assert!(result.is_ok());
    assert!(out.contains("Press Enter to install"));
}

#[test]
fn eof_at_start_does_not_hang() {
    let e = expect_error("");
    assert!(e.contains("Input closed"), "Error: {e}");
}

#[test]
fn eof_in_manual_profile_does_not_hang() {
    let e = expect_error("4\n30\n");
    assert!(e.contains("Input closed"), "Error: {e}");
}

#[test]
fn eof_at_confirmation_does_not_hang() {
    let e = expect_error("\n\n");
    assert!(e.contains("Input closed"), "Error: {e}");
}

#[test]
fn eof_during_invalid_retry_does_not_hang() {
    let e = expect_error("4\nabc\n");
    assert!(e.contains("Input closed"), "Error: {e}");
}

#[test]
fn fractional_values_use_ascii_decimal_points() {
    assert_eq!(fmt_cpu_amount(1.0), "1 core");
    assert_eq!(fmt_cpu_amount(1.25), "1.25 cores");
    assert_eq!(fmt_gib(GIB * 0.5), "0.5");
}
