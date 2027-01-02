use super::fake_core::{Stand, alone, signins};
use super::*;
use axum::body::to_bytes;
use tower::ServiceExt;

async fn call(app: &Router, method: &str, path: &str, body: &str, signed: bool) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-hornhoof", "bridge")
        .header("host", "localhost");
    if signed {
        request = request.extension(app_core::access::Delegated);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), MAX_BODY).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn the_routes_answer_from_the_core() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    let app = routes(signins(&stand));
    let add = r#"{"action":"add","kind":"plan","name":"Work"}"#;
    let (status, added) = call(&app, "POST", "/profiles", add, false).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    let id = added["active"].as_str().unwrap().to_owned();
    stand.set().status = json!({"status":"waiting",
        "url":"https://auth.openai.com/codex/device","code":"AB12-CD34"});
    let ticket = json!({"expectedProfile":id,"attempt":"0123456789abcdef"}).to_string();
    let (status, page) = call(&app, "POST", "/login", &ticket, false).await;
    assert_eq!((status, page["code"].as_str()), (StatusCode::OK, Some("AB12-CD34")), "{page}");
    let (status, _) = call(&app, "POST", "/login", "{}", false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = call(&app, "POST", "/cancel", &ticket, false).await;
    assert_eq!((status, &body["status"]), (StatusCode::OK, &json!("offline")));
}

#[tokio::test]
async fn the_list_says_the_mail_the_plan_and_whose_account_a_sign_in_is() {
    if !alone() {
        return;
    }
    let stand = Stand::default();
    stand.set().profiles.insert("main".into(), true);
    let whose = json!({"account":"d1","mail":"a@example.test","plan":"pro"});
    stand.set().whose.insert("main".into(), whose);
    let app = routes(signins(&stand));
    let (status, listed) = call(&app, "GET", "/profiles", "", false).await;
    assert_eq!(status, StatusCode::OK);
    let main = json!({"id":"main","kind":"plan","name":"Main profile",
        "account":"d1","mail":"a@example.test","plan":"pro"});
    assert_eq!(listed, json!({"active":"main","profiles":[main]}));
    assert_eq!(stand.bodies("profiles.list"), [json!({})]);
}

async fn spent(app: &Router, since: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri("/tokens")
        .header("x-hornhoof", "bridge")
        .header("host", "localhost")
        .header("x-hornhoof-profile", "main")
        .header("x-hornhoof-since", since);
    let response = app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), MAX_BODY).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn what_a_subscription_spent_is_the_cores_count() {
    let stand = Stand::default();
    let count = json!({"input":5,"output":2,"cacheRead":null,"cacheWrite":1});
    let told = json!({"available":true,"today":count,"week":count,"month":count,"all":count});
    stand.set().tokens = told.clone();
    let app = routes(signins(&stand));
    assert_eq!(spent(&app, "1798502400").await, (StatusCode::OK, told));
    assert_eq!(
        stand.bodies("subscription.tokens"),
        [json!({"subscription_ref":"main","since":1798502400_u64})]
    );
    assert_eq!(spent(&app, "noon").await.0, StatusCode::BAD_REQUEST);
    // Sums the core could not read are not nothing spent.
    stand.set().refuse = Some(("subscription.tokens", "not_found"));
    let unread = json!({"available":false,"unread":true});
    assert_eq!(spent(&app, "1798502400").await, (StatusCode::OK, unread));
}
