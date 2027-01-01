use super::super::fake_core::{Stand, alone, signins};
use super::*;

const CLAUDE: &str = "https://claude.ai/oauth/authorize?";

fn link() -> String {
    format!("{CLAUDE}{}", "x".repeat(45))
}

fn waiting(url: &str) -> Value {
    json!({"status":"waiting","url":url,"accepts_input":true,"submitted":false})
}

fn ticket(profile: &str, n: u8) -> Ticket {
    let body = json!({"expectedProfile":profile,"attempt":format!("attempt-0123456789-{n}")});
    Ticket::parse(body).unwrap()
}

async fn add(signins: &SignIns, kind: &str) -> String {
    let body = json!({"action":"add","kind":kind,"name":"Team"});
    let listed = signins.change(&body, false).await.unwrap();
    listed["active"].as_str().unwrap().to_owned()
}

fn ids(listed: &Value) -> Vec<&str> {
    let rows = listed["profiles"].as_array().unwrap().iter();
    rows.map(|p| p["id"].as_str().unwrap()).collect()
}

/// A Claude subscription signed in.
async fn connected(signins: &SignIns, stand: &Stand, n: u8) -> String {
    let id = add(signins, "claude").await;
    stand.set().status = waiting(&link());
    signins.start(ticket(&id, n), false).await.unwrap();
    stand.set().status = json!({"status":"connected"});
    signins.check(ticket(&id, n)).await.unwrap();
    id
}

#[tokio::test]
async fn a_claude_sign_in_gets_its_place_when_the_core_has_saved_it() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let id = add(&signins, "claude").await;
    assert!(stand.ops().iter().all(|op| *op == "profiles.list"));

    stand.set().status = waiting(&link());
    let page = signins.start(ticket(&id, 1), false).await.unwrap();
    assert_eq!(
        page,
        json!({"status":"waiting","url":link(),"method":"claude","submitted":false})
    );
    assert_eq!(
        stand.bodies("profiles.add"),
        [json!({"subscription_ref":id,"program":"claude","bypass_permissions":true,"trust_workspace":true})]
    );
    assert_eq!(stand.bodies("subscription.login"), [json!({"subscription_ref":id})]);
    // Asked again by the same attempt: no second sign-in.
    signins.start(ticket(&id, 1), false).await.unwrap();
    assert_eq!(stand.bodies("subscription.login").len(), 1);
    assert!(!ids(&signins.list().await.unwrap()).contains(&id.as_str()));

    let sent = signins.code(ticket(&id, 1), "secret#state").await.unwrap();
    assert!(!sent.to_string().contains("secret"));
    assert_eq!(stand.bodies("subscription.input")[0]["code"], "secret#state");

    stand.set().status = json!({"status":"connected"});
    assert_eq!(signins.check(ticket(&id, 1)).await.unwrap()["status"], "connected");
    let listed = signins.list().await.unwrap();
    assert_eq!(listed["active"], id.as_str());
    assert_eq!(ids(&listed), [id.as_str()]);
    // The answer may be lost on the way: it is the same when asked again.
    assert_eq!(signins.check(ticket(&id, 1)).await.unwrap()["status"], "connected");
}

#[tokio::test]
async fn a_failed_or_cancelled_sign_in_leaves_the_working_one_alone() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let working = connected(&signins, &stand, 1).await;
    for (n, end, told) in [
        (2, json!({"status":"refused"}), json!({"status":"failed","reason":"refused"})),
        (3, json!({"status":"expired"}), json!({"status":"failed","reason":"expired"})),
        (4, json!({"status":"failed"}), json!({"status":"failed"})),
    ] {
        let id = add(&signins, "claude").await;
        stand.set().status = waiting(&link());
        signins.start(ticket(&id, n), false).await.unwrap();
        stand.set().status = end;
        assert_eq!(signins.check(ticket(&id, n)).await.unwrap(), told);
        assert_eq!(signins.check(ticket(&id, n)).await.unwrap(), told);
        assert!(!stand.set().profiles.contains_key(&id));
    }
    let id = add(&signins, "claude").await;
    stand.set().status = waiting(&link());
    signins.start(ticket(&id, 5), false).await.unwrap();
    // Another attempt's cancel ends nothing.
    signins.cancel(ticket(&id, 6)).await.unwrap();
    assert!(stand.bodies("subscription.cancel").is_empty());
    signins.cancel(ticket(&id, 5)).await.unwrap();
    assert_eq!(stand.bodies("subscription.cancel").len(), 1);
    assert!(!stand.set().profiles.contains_key(&id));

    let listed = signins.list().await.unwrap();
    assert_eq!(listed["active"], working.as_str());
    assert_eq!(ids(&listed), [working.as_str()]);
}

#[tokio::test]
async fn a_link_that_is_not_the_providers_is_never_shown() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let id = add(&signins, "claude").await;
    stand.set().status = waiting("https://claude.ai.example.test/oauth/authorize?x");
    let page = signins.start(ticket(&id, 1), false).await.unwrap();
    assert_eq!(page, json!({"status":"failed"}));
    assert_eq!(stand.bodies("subscription.cancel").len(), 1);
}

#[tokio::test]
async fn delete_and_sign_out_stop_the_terminals_of_the_subscription_first() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let first = connected(&signins, &stand, 1).await;
    let second = connected(&signins, &stand, 2).await;
    stand.set().agents = vec![("mira", first.clone()), ("nils", second.clone())];

    stand.set().asked.clear();
    let out = signins
        .change(&json!({"action":"sign-out","id":first}), false)
        .await
        .unwrap();
    assert_eq!(stand.bodies("terminal.stop"), [json!({"agent_id":"mira"})]);
    let ops = stand.ops();
    let at = |op| ops.iter().position(|o| *o == op).unwrap();
    assert!(at("terminal.stop") < at("subscription.logout"));
    assert_eq!(ids(&out), [second.as_str()]);
    // Signed out, it keeps its row for another sign-in.
    assert!(profiles::load().unwrap().profiles.iter().any(|p| p.id == first));

    stand.set().asked.clear();
    signins
        .change(&json!({"action":"delete","id":second}), false)
        .await
        .unwrap();
    assert_eq!(stand.bodies("terminal.stop"), [json!({"agent_id":"nils"})]);
    assert_eq!(stand.bodies("profiles.remove").len(), 1);
    assert!(!profiles::load().unwrap().profiles.iter().any(|p| p.id == second));
}

#[tokio::test]
async fn another_computers_call_keeps_the_owners_chosen_subscription() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let mine = connected(&signins, &stand, 1).await;
    let body = json!({"action":"add","kind":"kimi","name":"Theirs"});
    let added = signins.change(&body, true).await.unwrap();
    let theirs = added["active"].as_str().unwrap().to_owned();
    stand.set().status = json!({"status":"waiting","url":"https://www.kimi.com/device","code":"AB12-CD34"});
    let page = signins.start(ticket(&theirs, 2), true).await.unwrap();
    assert_eq!(page["code"], "AB12-CD34");
    stand.set().status = json!({"status":"connected"});
    signins.check(ticket(&theirs, 2)).await.unwrap();
    assert_eq!(signins.list().await.unwrap()["active"], mine.as_str());
    // This computer's own screen signs into the chosen one only.
    let other = signins.start(ticket(&theirs, 3), false).await.unwrap_err();
    assert_eq!(other.code, Some("profile_changed"));
}

#[tokio::test]
async fn codex_with_a_key_is_a_codex_profile_that_gets_the_key() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let body = json!({"action":"add","kind":"codex_api","name":"K","key":"sk-secret"});
    let listed = signins.change(&body, false).await.unwrap();
    let id = listed["active"].as_str().unwrap().to_owned();
    assert_eq!(
        stand.bodies("profiles.add"),
        [json!({"subscription_ref":id,"program":"codex","bypass_permissions":true,"trust_workspace":true})]
    );
    assert_eq!(
        stand.bodies("subscription.api"),
        [json!({"subscription_ref":id,"provider":"openai","api_key":"sk-secret"})]
    );
    assert!(!listed.to_string().contains("sk-secret"));
    assert_eq!(ids(&signins.list().await.unwrap()), [id.as_str()]);

    // Signed out, it is not signed in at the provider's page: the key is typed anew.
    signins.change(&json!({"action":"sign-out","id":id}), false).await.unwrap();
    signins.change(&json!({"action":"select","id":id}), false).await.unwrap();
    let no = signins.start(ticket(&id, 1), false).await.unwrap_err();
    assert_eq!(no.why, "Choose a new API profile");
    assert!(stand.bodies("subscription.login").is_empty());

    stand.set().refuse = Some(("subscription.api", "invalid_request"));
    let no = signins.change(&body, false).await.unwrap_err();
    assert_eq!(no.status, StatusCode::BAD_REQUEST);
    assert!(!no.why.contains("sk-secret"));
    assert_eq!(stand.bodies("profiles.remove").len(), 1);
}

#[tokio::test]
async fn the_cores_words_do_not_reach_the_page() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    stand.set().refuse = Some(("profiles.list", "unavailable"));
    let no = signins.list().await.unwrap_err();
    assert_eq!(no.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!no.why.contains("core's words"));
}

#[tokio::test]
async fn a_key_goes_to_the_core_and_nowhere_else() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let body = json!({"action":"add","kind":"glm","name":"G","key":"sk-secret-1"});
    let listed = signins.change(&body, false).await.unwrap();
    let id = listed["active"].as_str().unwrap().to_owned();
    assert_eq!(
        stand.bodies("subscription.api"),
        [json!({"subscription_ref":id,"provider":"glm","model":"glm-5.3-flash","api_key":"sk-secret-1"})]
    );
    assert_eq!(ids(&signins.list().await.unwrap()), [id.as_str()]);
    let data = super::super::super::resources().dir("data").unwrap();
    for entry in data.list("").unwrap() {
        let bytes = data.read(&entry.name).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("sk-secret"), "{:?}", entry.name);
    }
    assert!(!listed.to_string().contains("sk-secret"));

    stand.set().refuse = Some(("subscription.api", "authentication_failed"));
    let body = json!({"action":"add","kind":"api","name":"O","key":"sk-secret-2"});
    let no = signins.change(&body, false).await.unwrap_err();
    assert_eq!(no.status, StatusCode::UNAUTHORIZED);
    assert!(!no.why.contains("sk-secret"));
    assert_eq!(stand.bodies("subscription.api").len(), 2);
    assert_eq!(stand.bodies("profiles.remove").len(), 1);
    assert_eq!(signins.list().await.unwrap()["active"], id.as_str());
}

#[tokio::test]
async fn the_window_of_a_model_is_said_when_the_core_says_it() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let signins = signins(&stand);
    let body = json!({"action":"add","kind":"local_model","name":"L","protocol":"openai",
        "baseUrl":"http://localhost:11434/v1","model":"llama"});
    let listed = signins.change(&body, false).await.unwrap();
    assert!(listed.get("window").is_none());
    stand.set().window = Some(4096);
    assert_eq!(signins.change(&body, false).await.unwrap()["window"], 4096);
}
