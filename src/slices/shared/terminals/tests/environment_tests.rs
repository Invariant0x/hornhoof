//! The variables of a terminal.
use super::*;
use app_platform::access::lines::Lines;

#[tokio::test]
async fn an_agent_is_told_its_repository_and_the_file_of_its_own_token_only() {
    let lines = Lines::temp();
    lines.serve("vault", Default::default());
    let env_of = |agent: &str| {
        let said = json!({ "env": { "GIT_AUTHOR_NAME": "ship" } });
        let kept = || Some(json!({ "url": "/kept.git", "branch": "main" }));
        of(agent, Some(said), kept, lines.open(agent, None))
    };
    let (mira, lev) = (env_of("mira"), env_of("lev"));
    assert_eq!(mira["GIT_AUTHOR_NAME"], "ship");
    assert_eq!(mira["HORNHOOF_REPOSITORY"], "/kept.git");
    assert_eq!(mira["HORNHOOF_REPOSITORY_BRANCH"], "main");
    assert!(mira["HORNHOOF_VAULT"].as_str().unwrap().ends_with("/vault"));
    let file = mira["HORNHOOF_VAULT_LINE_FILE"].as_str().unwrap();
    assert!(file.ends_with("/mira"), "{file}");
    let token = std::fs::read_to_string(file).unwrap();
    assert!(!mira.to_string().contains(&token), "a token is not in the variables");
    assert!(!mira.to_string().contains("/lev\""), "{mira}");
    assert_ne!(mira["HORNHOOF_VAULT_LINE_FILE"], lev["HORNHOOF_VAULT_LINE_FILE"]);
    // A repository with an address is the one told; none is made on the ship.
    let named = json!({ "env": { "HORNHOOF_REPOSITORY": "https://git.example/o/r" } });
    let env = of("mira", Some(named.clone()), || panic!("one was made"), None);
    assert_eq!(env["HORNHOOF_REPOSITORY"], "https://git.example/o/r");
    // One lent to another ship is told of neither; a ship without repositories has none to tell.
    let lent = "peer_0123_mira";
    let env = of(lent, Some(named), || panic!("one was made"), None);
    assert_eq!(env, json!({}));
    assert_eq!(of("mira", None, || panic!("one was made"), None), json!({}));
}
