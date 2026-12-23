//! Атакующие тесты ведущей F65 (Opus) для границы автономии F07/F45/F66, логика решения.
//! Подключение в `src/slices/shared/providers/logic/autonomy.rs`:
//! `#[cfg(test)] #[path = "../tests/autonomy_attack_tests.rs"] mod attack;`
//! Без настоящего CLI, подписки и секретов: метки вместо них.
use super::*;

fn landlock_at(copy: &Path, home: &Path) -> Boundary {
    Boundary {
        kind: Kind::Landlock {
            exe: PathBuf::from("/srv/app-server"),
            read_only: vec![PathBuf::from("/usr")],
        },
        copy: copy.to_path_buf(),
        home: home.to_path_buf(),
    }
}

/// A CLI on its own may write its home. The profile's home (`<private>/provider/<kind>/<profile>`) is
/// read by every lane of that profile and by every run of the CLI outside the boundary: `plan` lanes of
/// other agents, the sign-in check. Settings or hooks a confined CLI leaves there would run outside the
/// boundary. So the home of a lane on its own is its lane's own folder: inside `<lane dir>`, never the
/// lane folder itself (the server keeps the socket and the `autonomy` note there), never anything else.
#[test]
fn opus_a_lane_on_its_own_never_writes_a_home_other_runs_read() {
    let copy = PathBuf::from("/lanes/abc/work");
    for home in [
        "/private/provider/claude/p1",
        "/private/provider/claude",
        "/lanes/other/home",
        "/lanes/abc",
        "/lanes",
        "/",
    ] {
        let got = decide(
            Cli::Claude,
            true,
            Ok(copy.clone()),
            Ok(landlock_at(&copy, Path::new(home))),
        );
        assert!(got.is_err(), "a lane on its own got the home {home}");
    }
    let own = PathBuf::from("/lanes/abc/home");
    assert!(
        decide(
            Cli::Claude,
            true,
            Ok(copy.clone()),
            Ok(landlock_at(&copy, &own))
        )
        .is_ok(),
        "the lane's own home stays possible"
    );
}

/// The same for every CLI the lane can run on its own: the rule is the boundary's, not Claude's.
#[test]
fn opus_no_cli_on_its_own_shares_the_profile_home() {
    let copy = PathBuf::from("/lanes/abc/work");
    let shared = PathBuf::from("/private/provider/plan/p1");
    for cli in [Cli::Claude, Cli::Antigravity, Cli::Kimi] {
        let got = decide(cli, true, Ok(copy.clone()), Ok(landlock_at(&copy, &shared)));
        assert!(got.is_err(), "{cli:?} on its own got the shared home");
    }
}

/// Without a boundary the grant changes nothing: the refusal says `landlock` and no flag of working on
/// its own is returned, whatever the CLI.
#[test]
fn opus_without_landlock_a_granted_lane_gets_no_flag_of_its_own() {
    let copy = PathBuf::from("/lanes/abc/work");
    for cli in [Cli::Claude, Cli::Antigravity, Cli::Kimi] {
        let got = decide(cli, true, Ok(copy.clone()), Err("landlock"));
        assert_eq!(got.err(), Some(Refusal::IsolationUnavailable("landlock")));
        assert_eq!(
            Refusal::IsolationUnavailable("landlock").code(),
            "boundary_unavailable: landlock"
        );
    }
}
