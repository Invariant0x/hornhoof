//! A made-up home folder, a made-up adb and a launchctl that only writes down what it is asked.

use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

struct Fake {
    root: PathBuf,
    adb: String,
    /// The checksum expected of `tools.zip`, which is not there until a test makes it.
    sum: String,
}

impl Fake {
    /// `refuses`: the launchctl verb that fails.
    fn new(name: &str, refuses: &str) -> Self {
        let root = std::env::temp_dir().join(format!("hornhoof-adb-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("home")).unwrap();
        let adb = root.join("adb").to_string_lossy().into_owned();
        fs::write(&adb, "").unwrap();
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> '{}/calls'\n[ \"$1\" != '{refuses}' ]\n",
            root.display()
        );
        fs::write(root.join("launchctl"), script).unwrap();
        fs::set_permissions(root.join("launchctl"), fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            root,
            adb,
            sum: String::new(),
        }
    }

    /// An archive shaped as Google's, and the checksum of it.
    #[cfg(target_os = "macos")]
    fn with_archive(mut self) -> Self {
        let source = self.root.join("source/platform-tools");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("adb"), "made-up adb").unwrap();
        let zipped = Command::new("/usr/bin/zip")
            .current_dir(self.root.join("source"))
            .args(["-q", "-r", "../tools.zip", "platform-tools"])
            .status()
            .unwrap();
        assert!(zipped.success());
        self.sum = Sha256::digest(fs::read(self.root.join("tools.zip")).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self
    }

    #[cfg(target_os = "macos")]
    fn own(&self) -> PathBuf {
        self.root
            .join("home/Library/Application Support/Hornhoof Trading/adb-one")
    }

    fn run<T>(&self, adb: &[&str], f: impl FnOnce(&Computer) -> T) -> T {
        f(&Computer {
            home: &self.root.join("home"),
            launchctl: &self.root.join("launchctl"),
            adb,
            tools: (
                &format!("file://{}/tools.zip", self.root.display()),
                &self.sum,
            ),
        })
    }

    fn install(&self) -> String {
        self.run(&["/nonexistent/adb", &self.adb], |c| install(c, "one"))
    }

    fn agent(&self) -> PathBuf {
        self.root
            .join("home/Library/LaunchAgents/app.hornhoof.one.adb.plist")
    }

    /// The verbs asked since the last look.
    fn verbs(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.root.join("calls")).unwrap_or_default();
        let _ = fs::remove_file(self.root.join("calls"));
        calls
            .lines()
            .map(|line| line.split(' ').next().unwrap().to_owned())
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn install_keeps_the_found_adb_running_and_remove_takes_it_away() {
    let fake = Fake::new("round", "none");
    assert_eq!(
        fake.install(),
        "Phones: ADB starts when you log in and again if it stops."
    );
    let text = fs::read_to_string(fake.agent()).unwrap();
    assert!(text.contains(&format!(
        "<string>/bin/sh</string>\n    <string>-c</string>\n    <string>{WHEN_NONE_LISTENS}</string>\n    <string>{}</string>\n  </array>",
        fake.adb
    )));
    assert!(text.contains("<key>RunAtLoad</key>"));
    // A server that fell is looked for again within half a minute, and adb is not asked while the port is taken.
    assert!(text.contains("<key>StartInterval</key>\n  <integer>30</integer>"));
    assert!(WHEN_NONE_LISTENS.starts_with("/usr/bin/nc -z 127.0.0.1 5037 || "));
    // The server `start-server` leaves behind outlives the job, and a taken port is not tried again.
    assert!(text.contains("<key>AbandonProcessGroup</key>") && !text.contains("KeepAlive"));
    // Only this computer: no `-a`, nothing told to listen elsewhere.
    assert!(!text.contains(">-a<") && !text.contains(">-L<"));
    assert_eq!(fake.verbs(), ["bootout", "bootstrap"]);

    // A second installation loads the agent afresh.
    fake.install();
    assert_eq!(fake.verbs(), ["bootout", "bootstrap"]);

    fake.run(&[], |c| remove(c, "one")).unwrap();
    assert!(!fake.agent().exists());
    assert_eq!(fake.verbs(), ["bootout"]);
    fake.run(&[], |c| remove(c, "one")).unwrap();
    assert!(fake.verbs().is_empty());
}

#[test]
fn a_computer_without_adb_gets_one_line_and_no_agent() {
    let fake = Fake::new("none", "none");
    let said = fake.run(&["/nonexistent/adb"], |c| install(c, "one"));
    assert!(said.starts_with("Phones are not available on this computer"));
    assert_eq!(said.lines().count(), 1);
    assert!(!fake.agent().exists());
    assert!(fake.verbs().is_empty());
}

#[test]
fn a_refusing_launchd_leaves_the_agent_for_the_next_login() {
    let fake = Fake::new("refused", "bootstrap");
    assert!(fake.install().contains("at your next login"));
    assert!(fake.agent().exists());
}

#[cfg(target_os = "macos")]
#[test]
fn a_computer_without_adb_gets_the_checked_platform_tools_and_remove_takes_them() {
    let fake = Fake::new("tools", "none").with_archive();
    let said = fake.run(&["/nonexistent/adb"], |c| install(c, "one"));
    assert_eq!(
        said,
        "Phones: ADB starts when you log in and again if it stops."
    );
    let adb = fake.own().join("platform-tools/adb");
    assert_eq!(fs::read_to_string(&adb).unwrap(), "made-up adb");
    assert!(
        fs::read_to_string(fake.agent())
            .unwrap()
            .contains(&format!("<string>{}</string>", adb.display()))
    );
    assert!(!fake.own().join("part").exists());

    // Once there, it is not fetched again.
    fs::remove_file(fake.root.join("tools.zip")).unwrap();
    assert_eq!(
        fake.run(&["/nonexistent/adb"], |c| install(c, "one")),
        "Phones: ADB starts when you log in and again if it stops."
    );

    fake.run(&[], |c| remove(c, "one")).unwrap();
    assert!(!fake.own().exists() && !fake.agent().exists());
}

#[cfg(target_os = "macos")]
#[test]
fn an_adb_that_is_there_is_preferred_and_nothing_is_downloaded() {
    let fake = Fake::new("preferred", "none").with_archive();
    fake.install();
    assert!(!fake.own().exists());
}

#[cfg(target_os = "macos")]
#[test]
fn an_archive_with_another_checksum_leaves_nothing() {
    let mut fake = Fake::new("false", "none").with_archive();
    fake.sum = "0".repeat(64);
    let said = fake.run(&["/nonexistent/adb"], |c| install(c, "one"));
    assert!(said.starts_with("Phones are not available on this computer"));
    assert!(!fake.own().exists() && !fake.agent().exists());
}
