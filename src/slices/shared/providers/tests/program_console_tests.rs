//! What the core's program is told to start for each console.

use super::*;

fn profile(kind: &str) -> profiles::Target {
    // A line asks the catalog for its addresses: every test of one begins here.
    super::super::super::ensure_catalog();
    profiles::Target {
        id: "p1".into(),
        kind: kind.into(),
        home: PathBuf::from("/data/profiles/p1"),
    }
}

#[test]
fn a_codex_line_has_its_home_its_settings_and_what_was_chosen() {
    let declared = codex_of_program(
        &profile("plan"),
        "/clients/codex".into(),
        "mira",
        None,
        "/work".into(),
        "You are Mira".into(),
        (Some("gpt-5"), Some("high")),
    );
    assert_eq!(declared["console"], "codex");
    assert_eq!(declared["apart"], true);
    assert_eq!(declared["program"], "/clients/codex");
    assert_eq!(declared["home"], "/data/profiles/p1");
    // A request that names what the program sets from `home` is refused whole.
    assert!(declared["env"]["HOME"].is_null());
    assert!(declared["env"]["CODEX_HOME"].is_null());
    assert_eq!(declared["work"], "/work");
    assert_eq!(declared["system"]["extend"], "You are Mira");
    assert_eq!(declared["model"], "gpt-5");
    let settings = &declared["settings"];
    assert_eq!(settings["model_reasoning_effort"], "high");
    assert_eq!(settings["approval_policy"], "never");
    assert_eq!(settings["sandbox_mode"], "danger-full-access");
    assert_eq!(settings["notify"], json!([]));
    assert_eq!(settings["otel.log_user_prompt"], false);
    assert_eq!(settings.as_object().unwrap().len(), 8);
}

#[test]
fn what_is_not_chosen_is_left_to_the_client() {
    let request = json!({ "model": "auto", "effort": "" });
    assert_eq!(
        (chosen(&request, "model"), chosen(&request, "effort")),
        (None, None)
    );
    let declared = codex_of_program(
        &profile("plan"),
        "/clients/codex".into(),
        "mira",
        None,
        "/work".into(),
        String::new(),
        (None, None),
    );
    assert!(declared["model"].is_null());
    assert!(declared["settings"]["model_reasoning_effort"].is_null());
}

#[test]
fn a_codex_line_of_an_address_takes_its_key_from_a_secret() {
    let mut declared = codex_of_program(
        &profile("codex_api"),
        "/clients/codex".into(),
        "mira",
        None,
        "/work".into(),
        String::new(),
        (None, None),
    );
    let key = PathBuf::from("/private/model-key");
    let base = "https://api.example/v1".to_owned();
    at_endpoint(&mut declared, ("gpt-5".to_owned(), base, key));
    assert_eq!(declared["model"], "gpt-5");
    assert_eq!(
        declared["secrets"]["HORNHOOF_LINE_KEY"],
        "/private/model-key"
    );
    let settings = &declared["settings"];
    assert_eq!(settings["model_provider"], "hornhoof");
    assert_eq!(
        settings["model_providers.hornhoof.base_url"],
        "https://api.example/v1"
    );
    assert_eq!(
        settings["model_providers.hornhoof.env_key"],
        "HORNHOOF_LINE_KEY"
    );
}

#[test]
fn a_kimi_line_keeps_its_prompt_and_takes_the_ships_text_in_the_letters() {
    let declared = kimi_of_program(
        &profile("kimi"),
        "/clients/kimi".into(),
        "mira",
        None,
        "/work".into(),
        Some("k3"),
    );
    assert_eq!(declared["console"], "kimi");
    assert_eq!(declared["program"], "/clients/kimi");
    assert_eq!(declared["home"], "/data/profiles/p1");
    assert!(declared["env"]["HOME"].is_null());
    assert!(declared["env"]["KIMI_CODE_HOME"].is_null());
    assert_eq!(declared["system"], "keep");
    assert_eq!(declared["model"], "k3");
    assert!(declared["apart"].is_null() && declared["settings"].is_null());
}

#[test]
fn an_antigravity_line_keeps_its_own_prompt_and_names_nothing_the_program_sets() {
    let declared = antigravity_of_program(
        &profile("antigravity"),
        "/clients/antigravity".into(),
        "mira",
        None,
        "/work".into(),
        (Some("flash"), Some("high")),
    );
    assert_eq!(declared["console"], "antigravity");
    assert_eq!(declared["program"], "/clients/antigravity");
    assert_eq!(declared["home"], "/data/profiles/p1");
    assert_eq!(declared["system"], "keep");
    assert_eq!(declared["model"], "flash");
    assert_eq!(declared["settings"]["effort"], "high");
    assert!(declared["apart"].is_null());
    for name in ["HOME", "AGY_CLI_DISABLE_AUTO_UPDATE"] {
        assert!(declared["env"][name].is_null());
    }
}

#[test]
fn an_opencode_line_asks_the_provider_of_its_profile_with_the_key_from_a_file() {
    let provider = super::super::runtime::Direct {
        endpoint: serde_json::from_value(json!({
            "model": "vendor/model", "protocol": "openai",
            "baseUrl": "https://openrouter.ai/api/v1", "key": "sk-secret",
        }))
        .unwrap(),
        limits: super::super::runtime::gateway::Limits {
            context: 128_000,
            output: 8_000,
        },
        key: Some("/data/profiles/p1/key".into()),
    };
    let declared = opencode_of_program(
        &profile("custom_api"),
        "/clients/opencode".into(),
        "mira",
        None,
        "/work".into(),
        "You are Mira".into(),
        &provider,
    );
    assert_eq!(declared["console"], "opencode");
    assert_eq!(declared["apart"], true);
    assert_eq!(declared["model"], "project/vendor/model");
    assert!(declared["secrets"]["HORNHOOF_MODEL_KEY"].is_null());
    let options = &declared["settings"]["provider"]["project"]["options"];
    assert_eq!(options["baseURL"], "https://openrouter.ai/api/v1");
    assert_eq!(options["apiKey"], "{file:/data/profiles/p1/key}");
    assert!(!declared.to_string().contains("sk-secret"));
    for name in ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "TMPDIR"] {
        assert!(declared["env"][name].is_null(), "{name}");
    }
}

#[test]
fn an_opencode_line_of_a_provider_without_a_key_still_names_one() {
    let provider = super::super::runtime::Direct {
        endpoint: serde_json::from_value(json!({
            "model": "local-model", "protocol": "anthropic",
            "baseUrl": "http://localhost:8080", "key": "",
        }))
        .unwrap(),
        limits: super::super::runtime::gateway::Limits {
            context: 128_000,
            output: 8_000,
        },
        key: None,
    };
    let declared = opencode_of_program(
        &profile("local_model"),
        "/clients/opencode".into(),
        "mira",
        None,
        "/work".into(),
        "You are Mira".into(),
        &provider,
    );
    let options = &declared["settings"]["provider"]["project"]["options"];
    assert_eq!(options["apiKey"], "none");
}

#[test]
fn git_at_a_tasks_work_stops_at_the_copy() {
    let declared = |task| {
        let (program, work) = ("/clients/kimi".into(), "/copies/t-1/work".into());
        kimi_of_program(&profile("kimi"), program, "mira", task, work, None)
    };
    let ceiling = |task| declared(task)["env"]["GIT_CEILING_DIRECTORIES"].clone();
    assert_eq!(ceiling(Some("t-1")), "/copies/t-1");
    assert!(ceiling(None).is_null());
}

#[test]
fn a_key_of_no_known_shape_is_on_no_screen_of_its_agent() {
    let file = std::env::temp_dir().join(format!("hornhoof-secret-{}", std::process::id()));
    std::fs::write(&file, "q7Lm2Zp9Xc4Vb8Nn\n").unwrap();
    let agent = "secret-holder";
    book(|book| {
        let record = book.agents.entry(agent.to_owned()).or_default();
        record.secrets.insert(file.to_string_lossy().into_owned());
    });
    let work = super::super::core_view::Work {
        profile: "p1",
        kind: "custom_api",
        agent,
        home: std::path::Path::new("/data/profiles/p1"),
    };
    let shown = work
        .redactor()
        .scrub_screen("env: KEY=q7Lm2Zp9Xc4Vb8Nn done");
    assert!(!shown.contains("q7Lm2Zp9Xc4Vb8Nn"), "{shown}");
    std::fs::remove_file(file).unwrap();
}

#[test]
fn a_claude_talk_stays_apart_with_or_without_a_token() {
    let (target, work) = (profile("claude"), "/work".into());
    let declared = claude_of_program(&target, "mira", None, work, String::new(), (None, None));
    assert_eq!(declared["apart"], true);
    assert!(declared["secrets"]["CLAUDE_CODE_OAUTH_TOKEN"].is_null());
}

#[test]
fn a_book_written_without_a_field_is_read() {
    let kept = r#"{"agents":{"mira":{"lives":1}},"turns":{"t1":{"agent":"mira"}}}"#;
    let book: Book = serde_json::from_str(kept).unwrap();
    assert_eq!(book.agents["mira"].life(), 2);
    assert_eq!(book.turns["t1"].agent, "mira");
}

#[test]
fn instructions_other_than_those_heard_last_go_with_the_letter() {
    let said = |heard, standing| with_instructions("Letter".into(), heard, standing);
    assert_eq!(said("Cook", "Cook"), "Letter");
    assert_eq!(said("Cook", ""), "Letter");
    assert_eq!(said("Cook", "Sailor"), "Sailor\n\nLetter");
    // Changed back: the text of the talk has them, and the agent heard others since.
    assert_eq!(said("Sailor", "Cook"), "Cook\n\nLetter");
}

/// The core says `starting` until a client has drawn its input, and keys pressed before that are lost. The page hears
/// that as it is, also in the answer to a resize, and takes no keys meanwhile.
#[tokio::test]
async fn a_console_that_is_starting_is_not_told_as_live() {
    use super::super::{Bridge, core_view};
    let now = std::sync::Arc::new(std::sync::Mutex::new("starting"));
    let says = now.clone();
    let answer = move |asked: Value| {
        let looked = asked["method"] == "POST";
        let body = match looked {
            true => json!({ "view": "v1", "n": 0 }),
            false => json!({ "state": *says.lock().unwrap(), "n": 1 }),
        };
        Some(json!({ "status": 200, "body": body }))
    };
    let mut bridge = Bridge::default();
    let program = app_platform::aicore::Aicore::elsewhere(std::sync::Arc::new(answer)).unwrap();
    bridge.views.program = Some(std::sync::Arc::new(program));
    let state = std::sync::Arc::new(bridge);
    let work = core_view::Work {
        profile: "p1",
        kind: "antigravity",
        agent: "mira",
        home: std::path::Path::new("/data/profiles/p1"),
    };

    let opened = core_view::attach(&state, &work, (80, 24), true).await;
    assert_eq!(opened.unwrap()["state"], "starting");
    for said in ["starting", "live"] {
        *now.lock().unwrap() = said;
        let read = core_view::read(&state, &work, "v1", 0).await.unwrap();
        assert_eq!(read["state"], said);
        let sized = core_view::resize(&state, &work, "v1", (90, 30)).await;
        assert_eq!(sized.unwrap()["state"], said);
    }
}
