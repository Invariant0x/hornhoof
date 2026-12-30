use super::super::{fake_core::{Stand, alone}, looks::Looks};
use super::*;

fn known(stand: &Stand, id: &str, kind: &str, connected: bool) {
    let row = profiles::Profile {
        id: id.into(),
        name: id.into(),
        kind: kind.into(),
    };
    profiles::update(|m| m.profiles.push(row)).unwrap();
    stand.set().profiles.insert(id.into(), connected);
}

fn asked(profile: &str, model: &str, effort: &str, leads: bool) -> Value {
    json!({"agent":"mira","profile":profile,"model":model,"effort":effort,"leads":leads})
}

fn works(program: &str, profile: &str, model: &str, effort: &str) -> Value {
    json!({"program":program,"subscription":profile,"model":model,"effort":effort})
}

#[tokio::test]
async fn an_agent_is_placed_only_on_a_signed_in_subscription() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    known(&stand, "pa1", "claude", false);
    for profile in ["pa1", "pa2"] {
        let answer = place(&Looks::new(stand.core()), &asked(profile, "auto", "auto", false)).await;
        assert_eq!(answer["refused"]["code"], "sign_in", "{profile}");
    }
    stand.set().refuse = Some(("profiles.list", "away"));
    let answer = place(&Looks::new(stand.core()), &asked("pa1", "auto", "auto", false)).await;
    assert_eq!(answer["refused"]["code"], "no_client");
}

#[tokio::test]
async fn the_model_and_the_effort_follow_the_record_and_what_the_core_lists() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let core = Looks::new(stand.core());
    known(&stand, "pa1", "claude", true);
    known(&stand, "pa2", "plan", true);
    known(&stand, "pa3", "kimi", true);
    known(&stand, "pa4", "glm", true);
    // Nothing chosen: the client chooses, and nothing is looked up.
    let answer = place(&core, &asked("pa1", "auto", "", false)).await;
    assert_eq!(answer, works("claude", "pa1", "default", "auto"));
    assert!(stand.bodies("subscription.models").is_empty());

    stand.set().models = json!({"status":"unknown","models":[],"aliases":["opus","sonnet"]});
    let answer = place(&core, &asked("pa1", "claude-opus", "auto", true)).await;
    assert_eq!(answer, works("claude", "pa1", "opus", app_core::OFFICER_EFFORT));
    let answer = place(&core, &asked("pa1", "claude-opus", "ultra", false)).await;
    assert_eq!(answer["effort"], "xhigh");

    stand.set().models = json!({"status":"available","models":[
        {"id":"deep","efforts":["low","medium","high"],"default":true}]});
    // An effort the model does not take goes down to one it does; one the program does not take is auto.
    let answer = place(&core, &asked("pa2", "deep", "max", false)).await;
    assert_eq!(answer, works("codex", "pa2", "deep", "high"));
    // The list of pa2 is kept for the hour, so another subscription is asked.
    known(&stand, "pa5", "plan", true);
    stand.set().models = json!({"status":"unknown","models":[]});
    let answer = place(&core, &asked("pa5", "deep", "none", false)).await;
    assert_eq!(answer["effort"], "auto");
    stand.set().models = json!({"status":"available","models":[
        {"id":"deep","efforts":["low","medium","high"],"default":true}]});
    // Kimi and OpenCode take no effort; OpenCode works on the model it was connected with.
    let answer = place(&core, &asked("pa3", "k2", "high", true)).await;
    assert_eq!(answer, works("kimi", "pa3", "k2", "auto"));
    let answer = place(&core, &asked("pa4", "other", "high", false)).await;
    assert_eq!(answer, works("opencode", "pa4", "deep", "auto"));
}

#[tokio::test]
async fn nothing_new_begins_on_a_subscription_used_up_to_the_projects_threshold() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let looks = Looks::new(stand.core());
    known(&stand, "pa1", "claude", true);
    let reset = app_core::clock::now_secs() + 600;
    stand.set().limits = json!({"status":"available","windows":[
        {"used_percent":60,"minutes":300,"reset_at":reset}]});
    looks.limits("pa1").await;
    let mut asked = asked("pa1", "auto", "auto", false);
    assert_eq!(place(&looks, &asked).await["program"], "claude");
    asked["cap"] = json!(50);
    let refused = place(&looks, &asked).await["refused"].take();
    assert_eq!(
        (&refused["code"], &refused["until"]),
        (&json!("limit"), &json!(reset * 1000))
    );
}

#[tokio::test]
async fn figures_older_than_the_refusal_of_a_client_are_asked_anew() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let looks = Looks::new(stand.core());
    known(&stand, "pa1", "claude", true);
    let reset = app_core::clock::now_secs() + 600;
    let windows = |used: u64| json!({"status":"available","windows":[
        {"used_percent":used,"minutes":300,"reset_at":reset}]});
    stand.set().limits = windows(60);
    looks.limits("pa1").await;
    stand.set().limits = windows(100);
    let mut asked = asked("pa1", "auto", "auto", false);
    // Refused before the figures were asked: they stand.
    asked["refusedAt"] = json!(app_core::clock::now_secs() - 60);
    assert_eq!(place(&looks, &asked).await["program"], "claude");
    asked["refusedAt"] = json!(app_core::clock::now_secs() + 1);
    assert_eq!(place(&looks, &asked).await["refused"]["code"], "limit");
}

#[tokio::test]
async fn an_agent_on_codex_with_a_key_is_placed_as_on_codex() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    known(&stand, "pa1", "codex_api", true);
    stand.set().models = json!({"status":"available","models":[
        {"id":"deep","efforts":["low","medium","high"],"default":true}]});
    // The core has no limits of a key.
    stand.set().limits = json!({"status":"unavailable"});
    let looks = Looks::new(stand.core());
    looks.limits("pa1").await;
    let answer = place(&looks, &asked("pa1", "deep", "max", false)).await;
    assert_eq!(answer, works("codex", "pa1", "deep", "high"));
}
