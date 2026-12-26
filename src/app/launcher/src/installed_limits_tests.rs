//! F69, 135, part A: the share of the computer an installation has is the one its owner chose, as the container
//! was told it (`HORNHOOF_CPU_PERCENT`, `HORNHOOF_RAM_PERCENT`), not one worked back from the container's limits:
//! those are of the Docker of the day the container was made. A stand-in Docker that reports a container; no
//! sockets.
use super::*;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use std::sync::Mutex;

/// A secret of the container's environment: it is never asked for.
const SECRET: &str = "APP_INSTANCE_SECRET=do-not-print";
const DISK: u64 = 20 << 30;

/// The container Docker reports and the size Docker has now.
struct Stand {
    host: (u32, u64),
    env: Vec<String>,
    /// `HostConfig.NanoCpus` and `HostConfig.Memory`.
    limits: (u64, u64),
}

struct Fake {
    stand: Mutex<Stand>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl Fake {
    fn new(host: (u32, u64), env: &[&str], limits: (u64, u64)) -> Self {
        let mut env: Vec<String> = env.iter().map(|line| (*line).to_owned()).collect();
        env.push(format!("APP_DATA_QUOTA_BYTES={DISK}"));
        env.push(SECRET.to_owned());
        Self {
            stand: Mutex::new(Stand { host, env, limits }),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }

    /// What `docker run` with these arguments makes of the container: its variables and its limits, the
    /// processor in billionths and the memory in bytes.
    fn made_by(&self, run: &[String]) {
        let after = |flag: &str| {
            run.windows(2)
                .filter(|pair| pair[0] == flag)
                .map(|pair| pair[1].clone())
                .collect::<Vec<_>>()
        };
        let cpus = after("--cpus")[0].replace('.', "");
        let memory = after("--memory")[0].parse().unwrap();
        let mut stand = self.stand.lock().unwrap();
        stand.env = after("-e");
        stand.limits = (cpus.parse::<u64>().unwrap() * 10_000_000, memory);
    }
}

impl Docker for Fake {
    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push(args.iter().map(|a| (*a).to_owned()).collect());
        let stand = self.stand.lock().unwrap();
        let said = match args {
            ["info", ..] => format!(
                "{} {} linux {}\n",
                stand.host.0,
                stand.host.1,
                std::env::consts::ARCH
            ),
            ["container", "inspect", "--format", format, _] if format.contains(".Config.Env") => {
                // As Docker would with a template that picks variables by name: only the ones named.
                stand
                    .env
                    .iter()
                    .filter(|line| {
                        line.split_once('=')
                            .is_some_and(|(name, _)| format.contains(&format!("\"{name}\"")))
                    })
                    .map(|line| format!("{line}\n"))
                    .collect()
            }
            ["container", "inspect", "--format", format, name]
                if format.contains(".Config.Labels") =>
            {
                format!(
                    "{{\"name\":\"/{name}\",\"labels\":{{\"{}\":\"{}\"}}}}",
                    docker::LABEL_KEY,
                    docker::LABEL_VALUE
                )
            }
            ["container", "inspect", "--format", format, _] if format.contains("NanoCpus") => {
                format!("{}\n{}\n", stand.limits.0, stand.limits.1)
            }
            other => panic!("an unexpected docker call: {other:?}"),
        };
        Ok(Output {
            status: ExitStatus::from_raw(0),
            stdout: said.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

fn shares(d: &Fake) -> Option<(u8, u8, u32)> {
    installed_limits(d).map(|l| (l.cpu_pct, l.ram_pct, l.disk_gib))
}

const BIG: (u32, u64) = (8, 16 << 30);
const SMALL: (u32, u64) = (4, 8 << 30);

/// Half of `BIG`, as a container made there was given it.
const HALF_OF_BIG: (u64, u64) = (4_000_000_000, 8 << 30);

fn half(cpu: &str, ram: &str) -> [String; 2] {
    [
        format!("HORNHOOF_CPU_PERCENT={cpu}"),
        format!("HORNHOOF_RAM_PERCENT={ram}"),
    ]
}

fn stand(host: (u32, u64), env: &[String], limits: (u64, u64)) -> Fake {
    let env: Vec<&str> = env.iter().map(String::as_str).collect();
    Fake::new(host, &env, limits)
}

#[test]
fn the_share_is_the_one_told_to_the_container_not_the_one_of_its_limits() {
    // The container has less than its share of the Docker of today says.
    let d = stand(BIG, &half("75", "60"), (1_000_000_000, 1 << 30));
    assert_eq!(shares(&d), Some((75, 60, 20)));
    // Docker has been made smaller since the container was made: the share stays.
    let d = stand(SMALL, &half("50", "50"), HALF_OF_BIG);
    assert_eq!(shares(&d), Some((50, 50, 20)));
}

#[test]
fn only_the_named_variables_are_asked_for_and_docker_info_is_not() {
    let d = stand(BIG, &half("50", "50"), HALF_OF_BIG);
    assert_eq!(shares(&d), Some((50, 50, 20)));
    for call in d.calls() {
        assert_eq!(call[..3], ["container", "inspect", "--format"], "{call:?}");
        let format = &call[3];
        assert!(
            format.contains(r#"index (split . "=") 0"#),
            "variables are picked by name: {format}"
        );
        assert!(!format.contains("NanoCpus"), "{format}");
    }
}

#[test]
fn two_makings_again_keep_the_share_although_docker_has_shrunk() {
    let d = stand(SMALL, &half("50", "50"), HALF_OF_BIG);
    for _ in 0..2 {
        let limits = installed_limits(&d).unwrap();
        assert_eq!((limits.cpu_pct, limits.ram_pct), (50, 50));
        let host = docker::host(&d).unwrap();
        let flags = limits.docker_args(&host).unwrap();
        d.made_by(&lifecycle::run_args(&limits, &flags, "sha256:image", 49153));
    }
    assert_eq!(shares(&d), Some((50, 50, 20)));
    assert_eq!(d.stand.lock().unwrap().limits, (2_000_000_000, 4 << 30));
}

#[test]
fn a_share_that_is_missing_or_spoiled_is_none() {
    for env in [
        vec!["HORNHOOF_CPU_PERCENT=50"],
        vec!["HORNHOOF_RAM_PERCENT=50"],
        vec![],
    ] {
        let d = Fake::new(BIG, &env, HALF_OF_BIG);
        assert_eq!(shares(&d), None, "{env:?}");
    }
    for bad in ["", "abc", "50%", "9", "101", "-50", "256", "50.5"] {
        for env in [half(bad, "50"), half("50", bad)] {
            let d = stand(BIG, &env, HALF_OF_BIG);
            assert_eq!(shares(&d), None, "{env:?}");
        }
    }
    for edge in ["10", "100"] {
        let d = stand(BIG, &half(edge, edge), HALF_OF_BIG);
        assert!(shares(&d).is_some(), "{edge}");
    }
}

#[test]
fn install_over_a_ship_keeps_what_it_has_and_takes_what_is_given() {
    let d = stand(BIG, &half("75", "60"), HALF_OF_BIG);
    let got = |rest: &[&str]| {
        let limits = install_limits(&d, rest).unwrap();
        (limits.cpu_pct, limits.ram_pct, limits.disk_gib)
    };
    // Nothing is asked: the stand has no host to choose from and no one to answer.
    assert_eq!(got(&[]), (75, 60, 20));
    assert_eq!(got(&["30", "40"]), (30, 40, 20));
    assert_eq!(got(&["30", "40", "25"]), (30, 40, 25));
}
