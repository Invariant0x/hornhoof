// F46 v2: the assignment by the rules of V1 (`effortFor`, `effortsOf`): nothing invented.
use super::*;
use serde_json::json;

fn levels(l: &[&str]) -> Vec<String> {
    l.iter().map(|x| (*x).to_owned()).collect()
}

/// A Codex or Antigravity catalog: one model up to xhigh, one up to high, one without levels.
fn catalog() -> Vec<Value> {
    vec![
        json!({"id": "deep", "efforts": ["low", "medium", "high", "xhigh"]}),
        json!({"id": "plain", "efforts": ["low", "medium", "high"]}),
        json!({"id": "bare", "efforts": []}),
    ]
}

#[test]
fn effort_for_keeps_a_supported_pick_and_fits_the_role_down() {
    let three = levels(&["low", "medium", "high"]);
    // A person's pick stays while the model takes it, and when its levels are unknown.
    assert_eq!(
        effort_for(Some("medium"), &three, None).as_deref(),
        Some("medium")
    );
    assert_eq!(
        effort_for(Some("xhigh"), &[], None).as_deref(),
        Some("xhigh")
    );
    // A pick the model does not take: the role fitted down, or with no role the program chooses.
    assert_eq!(
        effort_for(Some("xhigh"), &three, Some("xhigh")).as_deref(),
        Some("high")
    );
    assert_eq!(effort_for(Some("xhigh"), &three, None), None);
    // The orchestrator's level on a model without xhigh is the highest level below it.
    assert_eq!(
        effort_for(None, &three, Some(ORCHESTRATOR_EFFORT)).as_deref(),
        Some("high")
    );
    assert_eq!(
        effort_for(None, &levels(&["low", "xhigh"]), Some(ORCHESTRATOR_EFFORT)).as_deref(),
        Some("xhigh")
    );
    // Nothing at or below the role: the lowest level the model takes.
    assert_eq!(
        effort_for(None, &levels(&["max"]), Some("low")).as_deref(),
        Some("max")
    );
    // No role, or no known levels: nothing is named.
    assert_eq!(effort_for(None, &three, None), None);
    assert_eq!(effort_for(None, &[], Some(ORCHESTRATOR_EFFORT)), None);
}

#[test]
fn efforts_of_a_model_or_of_the_programs_default() {
    let c = catalog();
    assert_eq!(
        efforts_of(&c, Some("plain")),
        levels(&["low", "medium", "high"])
    );
    // The default model: only the levels every model that names some takes.
    assert_eq!(efforts_of(&c, None), levels(&["low", "medium", "high"]));
    assert_eq!(
        efforts_of(&c, Some("unknown")),
        levels(&["low", "medium", "high"])
    );
    assert!(efforts_of(&[], None).is_empty());
}

#[test]
fn the_orchestrators_xhigh_is_lowered_on_a_model_without_it() {
    let c = catalog();
    let role = Some(ORCHESTRATOR_EFFORT);
    assert_eq!(
        assigned("plan", Some("plain"), None, &c, role),
        (Some("plain".into()), Some("high".into()))
    );
    assert_eq!(
        assigned("plan", Some("deep"), None, &c, role),
        (Some("deep".into()), Some("xhigh".into()))
    );
    // A model without levels takes none: the field stays empty.
    assert_eq!(
        assigned("plan", Some("bare"), None, &c, role),
        (Some("bare".into()), None)
    );
    // Claude's models take every level of `--effort` (V1 `CLAUDE_ALIASES`).
    assert_eq!(
        assigned("claude", Some("claude-haiku"), None, &[], role),
        (Some("claude-haiku".into()), Some("xhigh".into()))
    );
}

#[test]
fn a_member_left_on_auto_is_given_no_model_and_nothing_is_invented() {
    for kind in ["plan", "claude", "antigravity", "kimi", "opencode"] {
        let member = json!({"id": "m", "model": "auto", "effort": "auto"});
        let (model, effort) = choice(&member);
        assert_eq!((model.clone(), effort.clone()), (None, None), "{kind}");
        let got = assigned(kind, model.as_deref(), effort.as_deref(), &catalog(), None);
        assert_eq!(got, (None, None), "{kind}");
        let empty = json!({"id": "m", "model": "", "effort": ""});
        assert_eq!(choice(&empty), (None, None));
    }
}

#[test]
fn a_chat_never_takes_xhigh_to_a_model_without_it() {
    remember_catalog("p-fit", &json!({"models": catalog()}));
    // Chosen xhigh on a model up to high: not sent; fitted to the role's level, or left to the
    // program ("auto") when no role applies.
    let asked = json!({"model": "plain", "effort": "xhigh"});
    let fitted = fit_request("plan", "p-fit", asked.clone(), Some(ORCHESTRATOR_EFFORT));
    assert_eq!(fitted["effort"], "high");
    assert_eq!(fit_request("plan", "p-fit", asked, None)["effort"], "auto");
    // A supported pick and "auto" go as asked; the rest of the request is untouched.
    let ok = json!({"model": "deep", "effort": "xhigh", "agentId": "mira"});
    assert_eq!(fit_request("plan", "p-fit", ok.clone(), None), ok);
    let auto = json!({"model": "plain", "effort": "auto"});
    assert_eq!(fit_request("plan", "p-fit", auto.clone(), None), auto);
    // The orchestrator on "auto": its level, fitted down.
    assert_eq!(
        fit_request(
            "plan",
            "p-fit",
            json!({"model": "plain"}),
            Some(ORCHESTRATOR_EFFORT)
        )["effort"],
        "high"
    );
    // A profile whose levels are not known yet: the pick stays.
    let unknown = json!({"model": "plain", "effort": "xhigh"});
    assert_eq!(
        fit_request("plan", "p-none", unknown.clone(), None),
        unknown
    );
}

#[test]
fn the_orchestrator_is_the_crews_officer_and_kimi_is_given_no_effort() {
    // Whom crew names; a human with that id is no orchestrator.
    let by = Some("mira");
    let mira = json!({"id": "mira", "kind": "agent"});
    assert_eq!(role_effort(&mira, by), Some(ORCHESTRATOR_EFFORT));
    assert_eq!(
        role_effort(&json!({"id": "mira", "kind": "human"}), by),
        None
    );
    assert_eq!(
        role_effort(&json!({"id": "hugo", "kind": "agent"}), by),
        None
    );
    assert_eq!(role_of("mira", by), Some("xhigh"));
    assert_eq!(role_of("hugo", by), None);
    // Kimi's CLI takes no effort: a chosen one is neither sent nor shown.
    assert_eq!(
        assigned(
            "kimi",
            Some("k2"),
            Some("high"),
            &catalog(),
            Some(ORCHESTRATOR_EFFORT)
        ),
        (Some("k2".into()), None)
    );
    // Antigravity with no model chosen: the levels every listed model takes, the officer's fitted.
    let agy = vec![json!({"id": "gemini-4-neon", "efforts": ["low", "medium", "high", "xhigh"]})];
    assert_eq!(
        assigned("antigravity", None, None, &agy, role_effort(&mira, by)),
        (None, Some("xhigh".into()))
    );
}

#[test]
fn claude_runs_sonnet_opus_and_haiku_each_with_every_level_and_nothing_else() {
    let models = claude_models();
    let ids: Vec<&str> = models.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["sonnet", "opus", "haiku"],
        "no model beyond the criterion's three"
    );
    for model in &models {
        // One list of levels for all: the CLI lowers a level a model does not take (F46 v2).
        assert_eq!(
            model["efforts"],
            json!(["low", "medium", "high", "xhigh", "max"]),
            "{}",
            model["id"]
        );
    }
    // The levels the assignment offers for each of them are those, and the default model's are the same.
    for id in ids {
        assert_eq!(
            efforts_of(&models, Some(id)),
            levels(&["low", "medium", "high", "xhigh", "max"])
        );
    }
    assert_eq!(
        efforts_of(&models, None),
        levels(&["low", "medium", "high", "xhigh", "max"])
    );
}

/// The web asks providers for the levels: a Claude profile lists every model with the levels a chat accepts.
#[test]
fn the_list_of_a_claude_profile_names_the_levels_a_chat_accepts() {
    let listed = claude_listed();
    assert_eq!(listed[1]["id"], "claude-opus");
    assert_eq!(listed[1]["name"], "Claude Opus");
    assert_eq!(listed[1]["default"], true);
    assert_eq!(
        listed[0]["efforts"],
        serde_json::json!(["low", "medium", "high", "xhigh"])
    );
}

#[test]
fn the_card_of_the_crew_names_the_officers_level_of_the_platform() {
    let table = include_str!("../../crew/contract/efforts.json");
    let table: Value = serde_json::from_str(table).unwrap();
    assert_eq!(table["officer"], ORCHESTRATOR_EFFORT);
}
