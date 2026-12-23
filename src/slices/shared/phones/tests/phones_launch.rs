//! The two other things an agent may ask of a phone: to open a web address in the phone's browser and to start an app
//! by its package. The address and the component go to the phone on stdin and never into the command line; what
//! `am start` prints is read, since it returns 0 even when it started nothing; the panel of a person takes neither.
//! The answers of the phone here are made up in the shape V1 reads them (no capture of them is kept in the repository).
use super::agent;
use super::launch::{component, started};
use super::phones_agent::*;
use super::phones_rig::*;
use super::registry::CHROME;
use super::*;
use serde_json::Value;

/// The commands as they go to the phone: constant, with what varies on stdin.
const OPEN_URL: &str = r#"body=$(cat) || exit 1; am start -a android.intent.action.VIEW -d "$body" -p com.android.chrome"#;
const RESOLVE: &str = r#"pkg=$(cat) || exit 1; cmd package resolve-activity --brief -c android.intent.category.LAUNCHER "$pkg""#;
const START: &str = r#"body=$(cat) || exit 1; am start -n "$body""#;
pub(super) const NOTES: &str = "com.example.notes";
const COMPONENT: &str = "com.example.notes/com.example.notes.MainActivity";
pub(super) const RESOLVED: &str = "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=false\ncom.example.notes/com.example.notes.MainActivity\n";
pub(super) const STARTING: &str = "Starting: Intent { act=android.intent.action.MAIN cat=[android.intent.category.LAUNCHER] cmp=com.example.notes/.MainActivity }\n";
const NOT_STARTED: &str = "Error: Activity not started, unable to resolve Intent { act=android.intent.action.VIEW dat=https://example.test/... pkg=com.android.chrome }\n";

pub(super) fn open_url(id: &str, url: &str) -> String {
    envelope(id, "url", json!({ "url": url }))
}
pub(super) fn start_app(id: &str, package: &str) -> String {
    envelope(id, "app", json!({ "package": package }))
}
pub(super) fn told(outcome: Option<agent::Outcome>) -> Value {
    serde_json::to_value(outcome.unwrap()).unwrap()
}

impl Way {
    /// The person of the phone allows these apps (the browser is `com.android.chrome`) on `phone`.
    pub(super) fn allow_on(&self, phone: &str, apps: &[&str]) {
        let apps: Vec<String> = apps.iter().map(|app| (*app).to_owned()).collect();
        let person = principal("captain", true);
        self.l
            .queue
            .registry
            .set_apps(&person, phone, &apps)
            .unwrap();
    }
    pub(super) fn allow(&self, apps: &[&str]) {
        self.allow_on(&self.l.phone, apps);
    }
}

#[tokio::test]
async fn an_address_goes_to_the_phone_on_stdin_and_the_command_line_never_holds_it() {
    let p = way();
    p.allow(&[CHROME]);
    let id = p.l.phone.clone();
    p.l.rig.stand.say("am start", STARTING);
    // Allowed by V1 and a shell's worst: quotes, a semicolon, a substitution, a pipe, an ampersand.
    let url = "https://example.test/s?q='x';y=$(id)&z=\"1\"|2#frag";
    let answer = told(p.ask(&p.turn("a1", 1), &open_url(&id, url)).await);
    assert_eq!(answer, json!({"phone": id, "do": "url", "status": "done"}));
    assert_eq!(p.l.rig.stand.fed(), [(OPEN_URL.to_owned(), url.to_owned())]);
    assert_eq!(p.inputs(), 0, "no command of input");
}

#[tokio::test]
async fn an_app_is_resolved_and_then_started_by_its_component_both_on_stdin() {
    let p = way();
    p.allow(&[NOTES]);
    let id = p.l.phone.clone();
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", STARTING);
    let answer = told(p.ask(&p.turn("a1", 1), &start_app(&id, NOTES)).await);
    assert_eq!(answer, json!({"phone": id, "do": "app", "status": "done"}));
    let fed = p.l.rig.stand.fed();
    assert_eq!(
        fed,
        [
            (RESOLVE.to_owned(), NOTES.to_owned()),
            (START.to_owned(), COMPONENT.to_owned())
        ]
    );
}

#[tokio::test]
async fn an_app_the_phone_cannot_resolve_is_refused_and_nothing_is_started() {
    let p = way();
    p.allow(&[NOTES]);
    let id = p.l.phone.clone();
    let cases = [
        "No activity found\n",
        "",
        "evil.example/evil.example.Main\n",
        "com.example.notes\n",
        "com.example.notes/bad class!\n",
    ];
    for (n, said) in (1..).zip(cases) {
        p.l.rig.stand.say("resolve-activity", said);
        let who = p.turn("a1", n);
        let outcome = p.ask(&who, &start_app(&id, NOTES)).await;
        assert_eq!(code(&outcome), Some("phone_app_unavailable"), "{said:?}");
        p.over(&who);
    }
    assert!(
        p.l.rig
            .stand
            .fed()
            .iter()
            .all(|(command, _)| command == RESOLVE)
    );
}

#[tokio::test]
async fn a_start_that_prints_an_error_is_refused_though_the_command_returned() {
    let p = way();
    p.allow(&[NOTES, CHROME]);
    let id = p.l.phone.clone();
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", NOT_STARTED);
    let url = p.turn("a1", 1);
    let outcome = p.ask(&url, &open_url(&id, "https://example.test/")).await;
    assert_eq!(code(&outcome), Some("phone_app_unavailable"));
    p.over(&url);
    let app = p.turn("a1", 2);
    let outcome = p.ask(&app, &start_app(&id, NOTES)).await;
    assert_eq!(code(&outcome), Some("phone_app_unavailable"));
}

#[tokio::test]
async fn a_package_or_an_address_that_fails_the_rules_is_plain_text_and_spends_no_token() {
    let p = way();
    p.allow(&[NOTES, CHROME]);
    let id = p.l.phone.clone();
    let who = p.turn("a1", 1);
    let long_package = format!("com.{}", "a".repeat(200));
    let long_url = format!("https://example.test/{}", "a".repeat(2048));
    let packages = [
        "",
        "single",
        "1abc.def",
        "a..b",
        "a.b-c",
        "a.b c",
        "a.b;id",
        "a.b\n",
        ".a.b",
        "a.b.",
        long_package.as_str(),
    ];
    let addresses = [
        "",
        "example.test",
        "ftp://example.test/",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://",
        "http:///x",
        "https://user@example.test/",
        "https://user:pass@example.test/",
        "https://example.test/a b",
        "https://example.test/a\tb",
        "https://example.test/a\nb",
        "https://example.test/a\u{7f}b",
        // Stricter than V1, which reads a backslash as a slash: nothing here is read two ways.
        "https://example.test\\@evil.test/",
        long_url.as_str(),
    ];
    let mut replies: Vec<String> = packages.iter().map(|name| start_app(&id, name)).collect();
    replies.extend(addresses.iter().map(|a| open_url(&id, a)));
    replies.push(envelope(&id, "app", json!({"package": NOTES, "extra": 1})));
    replies.push(envelope(&id, "app", json!({})));
    replies.push(envelope(&id, "app", json!({"package": 7})));
    replies.push(envelope(
        &id,
        "url",
        json!({"url": "https://example.test/", "x": 1}),
    ));
    replies.push(envelope(&id, "url", json!({})));
    for reply in &replies {
        assert_eq!(p.ask(&who, reply).await, None, "{reply}");
    }
    assert_eq!(
        (p.inputs(), p.l.held(), p.l.rig.stand.reached()),
        (0, false, 0)
    );
    assert!(p.l.rig.stand.fed().is_empty());
    assert_eq!(p.book.last_result("a1", "task-1"), None);
    // The turn still has its one request.
    p.l.rig.stand.say("am start", STARTING);
    assert!(done(
        &p.ask(&who, &open_url(&id, "http://example.test/")).await
    ));
}

#[tokio::test]
async fn an_app_and_an_address_take_no_picture_and_no_size() {
    let p = way();
    p.allow(&[NOTES, CHROME]);
    let id = p.l.phone.clone();
    p.l.rig.stand.say("resolve-activity", RESOLVED);
    p.l.rig.stand.say("am start", STARTING);
    let first = p.turn("a1", 1);
    assert!(done(&p.ask(&first, &start_app(&id, NOTES)).await));
    p.over(&first);
    let second = p.turn("a1", 2);
    assert!(done(
        &p.ask(&second, &open_url(&id, "https://example.test/"))
            .await
    ));
    assert_eq!(p.l.rig.stand.pictures(), 0);
}

#[tokio::test]
async fn the_panel_of_a_person_takes_neither_an_app_nor_an_address() {
    let p = way();
    let usb = listed(&p.bridge, "Usb One").await;
    let session = p.bridge.open("captain", &usb, false).await.unwrap().session;
    let reached = p.l.rig.stand.reached();
    let operations = [
        json!({"kind": "app", "package": NOTES}),
        json!({"kind": "url", "url": "https://example.test/"}),
    ];
    for operation in operations {
        let body = json!({"session": session, "sequence": 1, "operation": operation});
        let (status, _) = call(&p.bridge, captain(), Method::POST, "/action", body).await;
        assert_eq!(status, 400, "{operation}");
    }
    assert!(p.l.rig.stand.fed().is_empty());
    assert_eq!(p.l.rig.stand.reached(), reached);
}

#[test]
fn the_component_is_the_last_line_of_the_answer_and_of_the_package_asked() {
    let ok = |output: &str, package: &str| component(output, package).ok();
    assert_eq!(ok(RESOLVED, NOTES), Some(COMPONENT.to_owned()));
    assert_eq!(
        ok(&RESOLVED.replace('\n', "\r\n"), NOTES),
        Some(COMPONENT.to_owned())
    );
    assert_eq!(
        ok(&format!("{RESOLVED}\n\n"), NOTES),
        Some(COMPONENT.to_owned())
    );
    let short = Some("com.example.notes/.MainActivity".to_owned());
    assert_eq!(
        ok("com.example.notes/.MainActivity", NOTES),
        short,
        "V1 takes the short form too"
    );
    assert_eq!(ok(RESOLVED, "com.example.other"), None, "another package");
    assert_eq!(
        ok(RESOLVED, "com.example.not"),
        None,
        "a prefix is not the package"
    );
    for output in [
        "",
        "No activity found\n",
        "com.example.notes\n",
        "com.example.notes/\n",
        "/Main\n",
        "com.example.notes/a b\n",
    ] {
        assert_eq!(ok(output, NOTES), None, "{output:?}");
    }
}

#[test]
fn a_start_is_not_one_when_a_line_says_error() {
    assert!(started(STARTING).is_ok());
    assert!(started("").is_ok());
    assert!(
        started("Warning: Activity not started, its current task has been brought to the front\n")
            .is_ok()
    );
    assert!(started(NOT_STARTED).is_err());
    assert!(started("Starting: Intent { }\r\nError type 3\r\nError: Activity class {a.b/a.b.C} does not exist.\r\n").is_err());
    assert!(started("  Error: Activity not started\n").is_err());
}
