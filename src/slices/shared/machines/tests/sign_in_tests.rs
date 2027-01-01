// F98: the ship carries a sign-in from one computer to another and keeps nothing of it.

fn wanted(work: &Work) -> Value {
    json!({"from":work.id,"to":work.other.identity.id,"profileId":"p1","last":true})
}

#[tokio::test]
async fn a_sign_in_goes_from_the_answer_of_one_computer_into_the_order_to_another() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let work = work().await;
    // Both are at hand.
    ask(&work.server, &work.machine, poll(None)).await;
    ask(&work.server, &work.other, poll(None)).await;
    let answered = |body: Value| json!({"status":200,"body":body});
    let computers = async {
        let take = next_order(&work.server, &work.machine).await;
        assert_eq!(take["body"], json!({"action":"take","id":"p1","last":true}), "{take}");
        let given = json!({"name":"Team","kind":"claude","package":{"secret":"PACKAGE-SECRET"}});
        let order = take["order"].as_str().unwrap();
        reply_to(&work.server, &work.machine, order, "ok", answered(given)).await;
        let put = next_order(&work.server, &work.other).await;
        assert_eq!(put["body"]["action"], "put", "{put}");
        assert_eq!(put["body"]["package"]["secret"], "PACKAGE-SECRET");
        let order = put["order"].as_str().unwrap();
        reply_to(&work.server, &work.other, order, "ok", answered(json!({}))).await;
    };
    let wanted = wanted(&work);
    let asked = send(&work.app, person_access("alice", false), "/sign-in", Some(wanted));
    let ((status, told), ()) = tokio::join!(asked, computers);
    assert_eq!((status, told), (StatusCode::OK, json!({"profileId":"p1"})));
    assert_eq!(held(&work.server), (0, 0, 0));
    let kept = work.server.read(|book| serde_json::to_string(book).unwrap()).unwrap();
    assert!(!kept.contains("PACKAGE-SECRET"));
}

#[tokio::test]
async fn a_sign_in_is_carried_for_its_own_person_alone() {
    let work = work().await;
    for who in [person_access("bob", false), access(true, false)] {
        let (status, _) = send(&work.app, who, "/sign-in", Some(wanted(&work))).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    assert_eq!(held(&work.server), (0, 0, 0));
}
