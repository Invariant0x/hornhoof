//! F07 5: the way a repository's project is checked (checkImage by digest, checkCommand as an argv,
//! checkTimeoutSec), set by the owner on a repository of a department: all three or none, each with its limits,
//! refused whole when any is wrong, and given to `repository_of` only when whole. The code that defines the
//! limits is one function (`clean_check`), shared by the add and the change of a repository.
use super::*;

fn digest() -> String {
    format!("sha256:{}", "ab".repeat(32))
}

fn url() -> &'static str {
    "https://github.com/acme/shop.git"
}

fn with_check(image: Value, command: Value, timeout: Value) -> Value {
    json!({ "url": url(), "checkImage": image, "checkCommand": command, "checkTimeoutSec": timeout })
}

fn good() -> Value {
    with_check(json!(digest()), json!(["sh", "run-tests.sh"]), json!(120))
}

fn read(rig: &Rig) -> DepartmentsStore {
    let store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    load_store(&store).ok().unwrap()
}

async fn put(rig: &Rig, dept: &str, repo: &str, rev: u64, patch: Value) -> (StatusCode, Value) {
    rig.call(
        Method::PUT,
        &format!("/{dept}/repositories/{repo}"),
        Some(owner_access()),
        Some(json!({ "expectedRevision": rev, "patch": patch })),
    )
    .await
}

#[tokio::test]
async fn a_repository_added_with_a_whole_check_carries_it_to_the_operation() {
    let rig = Rig::new("check-add");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (st, added) = add_repo(&rig, &dev, rev, good()).await;
    assert_eq!(st, StatusCode::CREATED, "{added}");
    let repo = &added["repository"];
    assert_eq!(repo["checkImage"], digest().as_str());
    assert_eq!(repo["checkCommand"], json!(["sh", "run-tests.sh"]));
    assert_eq!(repo["checkTimeoutSec"], 120);
    let id = repo["id"].as_str().unwrap();
    let answer = repository_answer(&read(&rig), &dev, id);
    assert_eq!(answer["outcome"], "allowed");
    assert_eq!(answer["repository"]["checkImage"], digest().as_str());
    assert_eq!(
        answer["repository"]["checkCommand"],
        json!(["sh", "run-tests.sh"])
    );
    assert_eq!(answer["repository"]["checkTimeoutSec"], 120);
    // The limits themselves are allowed: 32 arguments of 256 characters (of any script), 900 seconds, 1 second.
    let longest = with_check(
        json!(digest()),
        json!(vec!["я".repeat(256); 32]),
        json!(900),
    );
    let (dev2, rev2) = new_department(&rig, "Тесты", added["revision"].as_u64().unwrap()).await;
    assert_eq!(
        add_repo(&rig, &dev2, rev2, longest).await.0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn a_repository_without_a_check_answers_without_the_three_fields() {
    let rig = Rig::new("check-none");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (_, added) = add_repo(&rig, &dev, rev, json!({ "url": url() })).await;
    for key in ["checkImage", "checkCommand", "checkTimeoutSec"] {
        assert!(added["repository"].get(key).is_none(), "{key}");
    }
    let id = added["repository"]["id"].as_str().unwrap();
    let answer = repository_answer(&read(&rig), &dev, id);
    assert_eq!(
        answer["repository"],
        json!({ "id": id, "name": "shop", "url": url(), "branch": "main", "folder": "shop" })
    );
}

#[tokio::test]
async fn a_part_or_a_bad_value_is_refused_whole_and_nothing_is_stored() {
    let rig = Rig::new("check-bad");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let with = |key: &str, value: Value| {
        let mut repo = good();
        repo[key] = value;
        repo
    };
    let without = |key: &str| {
        let mut repo = good();
        repo.as_object_mut().unwrap().remove(key);
        repo
    };
    let bad = vec![
        // A part of the three.
        without("checkImage"),
        without("checkCommand"),
        without("checkTimeoutSec"),
        // The image: a tag, upper case, short, long, another algorithm, not text, null.
        with("checkImage", json!("shop:latest")),
        with("checkImage", json!(format!("sha256:{}", "AB".repeat(32)))),
        with("checkImage", json!(format!("sha256:{}", "ab".repeat(31)))),
        with("checkImage", json!(format!("sha256:{}", "ab".repeat(33)))),
        with("checkImage", json!(format!("sha512:{}", "ab".repeat(32)))),
        with("checkImage", json!(7)),
        with("checkImage", json!(null)),
        // The command: empty, too many, empty string, too long, NUL, control, not text, not a list.
        with("checkCommand", json!([])),
        with("checkCommand", json!(vec!["a"; 33])),
        with("checkCommand", json!(["x", ""])),
        with("checkCommand", json!(["a".repeat(257)])),
        with("checkCommand", json!(["я".repeat(257)])),
        with("checkCommand", json!(["a\u{0}b"])),
        with("checkCommand", json!(["a\nb"])),
        with("checkCommand", json!(["x", 3])),
        with("checkCommand", json!("sh run-tests.sh")),
        // The timeout: zero, over, negative, fraction, text.
        with("checkTimeoutSec", json!(0)),
        with("checkTimeoutSec", json!(901)),
        with("checkTimeoutSec", json!(-1)),
        with("checkTimeoutSec", json!(1.5)),
        with("checkTimeoutSec", json!("60")),
    ];
    for (n, repo) in bad.iter().enumerate() {
        let (st, res) = add_repo(&rig, &dev, rev, repo.clone()).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "case {n}: {repo}: {res}");
        assert!(
            res.to_string().contains("repo_check_invalid"),
            "case {n}: {res}"
        );
    }
    // None of them moved the revision or stored a repository: the same revision still adds one.
    assert!(read(&rig).departments[0].repositories.is_empty());
    assert_eq!(
        add_repo(&rig, &dev, rev, good()).await.0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn the_check_is_changed_whole_cleared_whole_and_left_alone_by_other_changes() {
    let rig = Rig::new("check-change");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (_, added) = add_repo(&rig, &dev, rev, json!({ "url": url() })).await;
    let (id, rev) = (
        added["repository"]["id"].as_str().unwrap().to_owned(),
        added["revision"].as_u64().unwrap(),
    );
    let whole =
        json!({ "checkImage": digest(), "checkCommand": ["make", "test"], "checkTimeoutSec": 300 });
    let (st, set) = put(&rig, &dev, &id, rev, whole).await;
    assert_eq!(st, StatusCode::OK, "{set}");
    assert_eq!(set["repository"]["checkCommand"], json!(["make", "test"]));
    let rev = set["revision"].as_u64().unwrap();
    // A part is refused and the check stays.
    let (st, res) = put(&rig, &dev, &id, rev, json!({ "checkTimeoutSec": 5 })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{res}");
    assert!(res.to_string().contains("repo_check_invalid"), "{res}");
    // The name changes, the check stays.
    let (st, renamed) = put(&rig, &dev, &id, rev, json!({ "name": "Магазин" })).await;
    assert_eq!(st, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["repository"]["checkTimeoutSec"], 300);
    let rev = renamed["revision"].as_u64().unwrap();
    // The check changes whole.
    let other = json!({ "checkImage": format!("sha256:{}", "cd".repeat(32)), "checkCommand": ["go", "test"], "checkTimeoutSec": 60 });
    let (st, changed) = put(&rig, &dev, &id, rev, other).await;
    assert_eq!(st, StatusCode::OK, "{changed}");
    assert_eq!(changed["repository"]["checkCommand"], json!(["go", "test"]));
    let rev = changed["revision"].as_u64().unwrap();
    // All three null clears it; the answer has none.
    let (st, cleared) = put(
        &rig,
        &dev,
        &id,
        rev,
        json!({ "checkImage": null, "checkCommand": null, "checkTimeoutSec": null }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{cleared}");
    for key in ["checkImage", "checkCommand", "checkTimeoutSec"] {
        assert!(cleared["repository"].get(key).is_none(), "{key}");
    }
    assert!(
        repository_answer(&read(&rig), &dev, &id)["repository"]
            .get("checkImage")
            .is_none()
    );
    // The history says the repository was changed, never the argument list's text.
    let events = cleared["department"]["history"].as_array().unwrap();
    assert!(
        events
            .iter()
            .filter(|e| e["kind"] == "repository_changed")
            .count()
            >= 3
    );
}

#[tokio::test]
async fn only_the_owner_sets_the_check_and_no_other_field_is_taken() {
    let rig = Rig::new("check-rights");
    let (dev, rev) = new_department(&rig, "Разработка", 0).await;
    let (st, denied) = rig
        .call(
            Method::POST,
            &format!("/{dev}/repositories"),
            Some(member_access()),
            Some(json!({ "expectedRevision": rev, "repository": good() })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{denied}");
    let (_, added) = add_repo(&rig, &dev, rev, json!({ "url": url() })).await;
    let (id, rev) = (
        added["repository"]["id"].as_str().unwrap().to_owned(),
        added["revision"].as_u64().unwrap(),
    );
    let (st, denied) = rig
        .call(
            Method::PUT,
            &format!("/{dev}/repositories/{id}"),
            Some(member_access()),
            Some(json!({ "expectedRevision": rev, "patch": { "checkImage": digest(), "checkCommand": ["x"], "checkTimeoutSec": 5 } })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{denied}");
    // A token or an environment is no field: the unknown ones are still refused, and nothing is kept. The status
    // is the one axum answers for a body that names a field the repository does not have (`deny_unknown_fields`
    // of RepositoryDraft, model.rs:187), 422; the contract promises no code for it (operations.json:23-27), and the
    // base accepted 400 or 422 (1bb8d9b9 departments/tests/tests.rs:1224 and :1307).
    let before = read(&rig);
    for extra in ["checkToken", "checkEnv", "checkNetwork"] {
        let mut repo = good();
        repo[extra] = json!("x");
        assert_eq!(
            add_repo(&rig, &dev, rev, repo).await.0,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{extra}"
        );
        assert_eq!(read(&rig), before, "{extra}: a refused repository was kept");
    }
}

#[test]
fn the_limits_are_defined_by_one_function_used_by_the_add_and_the_change() {
    let model = include_str!("../logic/model.rs");
    assert_eq!(model.matches("fn clean_check(").count(), 1);
    let add = &model[model.find("pub(super) fn add_repository(").unwrap()..];
    let add = &add[..add.find("\n}\n").unwrap()];
    let update = &model[model.find("pub(super) fn update_repository(").unwrap()..];
    let update = &update[..update.find("\n}\n").unwrap()];
    assert!(add.contains("clean_check("), "add");
    assert!(update.contains("clean_check("), "change");
}
