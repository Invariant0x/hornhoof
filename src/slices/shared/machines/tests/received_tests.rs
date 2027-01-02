// ---- F91: the copy of a task on a connected computer: brought for the letter, taken at "done" ----

static RECEIVED: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();

fn received_scene() -> &'static Fixture {
    RECEIVED.get_or_init(Fixture::new)
}

struct FakeBundle(Vec<u8>);
impl copies::BundleFile for FakeBundle {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&self, offset: u64, want: usize) -> std::io::Result<Vec<u8>> {
        let from = (offset as usize).min(self.0.len());
        Ok(self.0[from..(from + want).min(self.0.len())].to_vec())
    }
}
/// task-copies of the ship: what goes down to the computer, and the work it takes back.
struct TakingSlot;
impl package::Slot for TakingSlot {
    fn write(&self, _: u64, _: &[u8]) -> std::io::Result<()> {
        Ok(())
    }
}
struct TakingKeeper;
impl package::Keeper for TakingKeeper {
    fn open(
        &self,
        _: &Principal,
        _: &str,
        _: &str,
    ) -> std::result::Result<Arc<dyn package::Slot>, copies::CopiesError> {
        Ok(Arc::new(TakingSlot))
    }
    fn accept(
        &self,
        _: &Principal,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> std::result::Result<package::Outcome, copies::CopiesError> {
        Ok(package::Outcome::Taken)
    }
}

#[tokio::test]
async fn a_task_is_brought_to_the_agents_computer_and_its_work_is_taken_back() {
    let _pause_guard = app_platform::work::pause_test_guard().await;
    let af = afleet(None).await;
    af.server.set_keeper(Arc::new(TakingKeeper));
    af.server
        .set_bundles(copies::BundleSource(Arc::new(|_, _, _, _| {
            Ok(Arc::new(FakeBundle(b"package".to_vec())) as Arc<dyn copies::BundleFile>)
        })));
    af.server.set_tasks(received::Tasks {
        ready: |_, _| Ok(()),
        ..Default::default()
    });
    for part in ["copy", "mail"] {
        received_scene().0.sub_create(part, 0o700).unwrap();
    }
    af.machine.set_tasks(received::Tasks {
        folder: |_, part| {
            let scene = &received_scene().0;
            scene
                .lend(part)
                .map_err(|_| app_platform::operations::OperationError::Internal)
        },
        // What providers does: the package goes into the copy, or the work of the copy into `mail`.
        pass: |_, give| {
            let mail = received_scene().0.lend("mail").unwrap();
            if give {
                mail.write("bundle", b"work", 0o600).unwrap();
                mail.write("head", "cd".repeat(20).as_bytes(), 0o600)
                    .unwrap();
            } else {
                assert_eq!(mail.read("package").unwrap(), b"package");
            }
            Ok("/the/copy".into())
        },
        ..Default::default()
    });
    let _rounds = up(&af).await;
    let crew = app_platform::documents::CrewSnapshot {
        members: vec![json!({"id":"a1","kind":"agent","subscriptionId":"sub"})],
        subscriptions: vec![json!({"id":"sub","machineId":af.id,"enabled":true})],
        locale: None,
    };
    let asked = |take: bool| {
        let (server, crew) = (af.server.clone(), crew.clone());
        let input = json!({"agent": "a1", "taskId": "t-1"});
        tokio::task::spawn_blocking(move || task_files_in(Some(server), &crew, &input, take))
    };
    let brought = asked(false).await.unwrap().unwrap();
    assert_eq!(brought, json!({"folder": "/the/copy"}));
    let taken = asked(true).await.unwrap().unwrap();
    assert_eq!(taken, json!({"handIn": {"outcome": "taken"}}));
}

/// F101: the computer is put out: each copy sends its work and goes.
#[tokio::test]
async fn a_computer_put_out_sends_the_work_of_the_ships_agents_back() {
    static SCENE: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();
    static STEPS: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
    let scene = &SCENE.get_or_init(Fixture::new).0;
    scene.sub_create("mail", 0o700).unwrap();
    let af = afleet(None).await;
    af.server.set_keeper(Arc::new(TakingKeeper));
    af.machine.set_tasks(received::Tasks {
        held: || Ok(vec!["t-1".into()]),
        leave: |_| {
            STEPS.lock().unwrap().push("leave");
            let mail = SCENE.get().unwrap().0.lend("mail").unwrap();
            mail.write("bundle", b"work", 0o600).unwrap();
            mail.write("head", "cd".repeat(20).as_bytes(), 0o600)
                .unwrap();
            mail.write("clean", b"", 0o600).unwrap();
            true
        },
        folder: |_, part| {
            let scene = &SCENE.get().unwrap().0;
            scene
                .lend(part)
                .map_err(|_| app_platform::operations::OperationError::Internal)
        },
        drop: |_| STEPS.lock().unwrap().push("drop"),
        captain: || false,
        clear: |_| true,
        ..Default::default()
    });
    let _rounds = up(&af).await;
    let id = af.id.clone();
    af.server.update(|book| book.fleet.revoke(&id)).unwrap();
    for _ in 0..200 {
        if matches!(af.machine.client(), Ok(None)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(matches!(af.machine.client(), Ok(None)));
    assert_eq!(STEPS.lock().unwrap()[..2], ["leave", "drop"]);
    assert_eq!(sent_with(&af, "farewell").len(), 1);
}

/// F101: a computer the ship put out empties what the ship put there, and on the ship's signed word alone: a
/// lost link gives no answer at all, and no other refusal does it. One with a captain of its own stays whole.
#[tokio::test]
async fn only_the_ships_word_that_the_computer_is_put_out_empties_it() {
    static CLEARED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let cleared = || CLEARED.load(std::sync::atomic::Ordering::SeqCst);
    let af = afleet(None).await;
    let own = |captain: fn() -> bool| {
        af.machine.set_tasks(received::Tasks {
            captain,
            held: || Ok(Vec::new()),
            clear: |copies| {
                assert!(copies, "no work was left");
                CLEARED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                DONE.load(std::sync::atomic::Ordering::SeqCst)
            },
            ..Default::default()
        });
    };
    own(|| false);
    let client = af.machine.client().unwrap().unwrap();
    let told = |status, data| Receipt {
        to: String::new(),
        nonce: String::new(),
        status,
        data,
    };
    for other in [
        told(200, json!({"orders": []})),
        told(403, json!({"error": "denied"})),
        told(429, json!({"error": "limit"})),
        told(500, json!({"error": "storage"})),
    ] {
        af.machine.ended_by_server(&client, &other).await;
    }
    assert_eq!(cleared(), 0);
    let revoked = told(403, json!({"error": "revoked"}));
    let joined = || matches!(af.machine.client(), Ok(Some(_)));
    let _ = up(&af).await;
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(cleared(), 1);
    assert!(joined(), "not all is gone: it is asked again");
    DONE.store(true, std::sync::atomic::Ordering::SeqCst);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(cleared(), 2);
    assert!(!joined());
    own(|| true);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(cleared(), 2);
}

/// F101: work that cannot be sent keeps its copy, never the ship's sign-ins; a computer with a captain of its own
/// lets go of the ship all the same, the copy stays on its disk.
#[tokio::test]
async fn work_that_stays_keeps_no_sign_in_and_binds_no_captain() {
    static KEPT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let kept = || KEPT.load(std::sync::atomic::Ordering::SeqCst);
    let af = afleet(None).await;
    let own = |captain: fn() -> bool| {
        af.machine.set_tasks(received::Tasks {
            captain,
            held: || Ok(vec!["t-1".into()]),
            leave: |_| false,
            drop: |_| panic!("the copy holds unsent work"),
            clear: |copies| {
                assert!(!copies, "a copy with unsent work stays");
                KEPT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                true
            },
            ..Default::default()
        });
    };
    let _ = up(&af).await;
    let client = af.machine.client().unwrap().unwrap();
    let revoked = Receipt {
        to: String::new(),
        nonce: String::new(),
        status: 403,
        data: json!({"error": "revoked"}),
    };
    own(|| false);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(kept(), 1);
    assert!(matches!(af.machine.client(), Ok(Some(_))), "asked again");
    own(|| true);
    af.machine.ended_by_server(&client, &revoked).await;
    assert_eq!(kept(), 1);
    assert!(matches!(af.machine.client(), Ok(None)));
}

/// A computer the ship put out is told so to computer-access, which ends what runs there and turns the switch off;
/// also one that cannot forget the ship yet, and once more when it has.
#[tokio::test]
async fn a_computer_put_out_ends_full_access_on_itself() {
    static TOLD: std::sync::Mutex<Vec<(serde_json::Value, bool)>> = std::sync::Mutex::new(Vec::new());
    let af = afleet(None).await;
    let machine = af.machine.clone();
    let _ = up(&af).await;
    let client = af.machine.client().unwrap().unwrap();
    af.machine.set_carry(std::sync::Arc::new(move |input| {
        // The rounds of the helper go on beside this and are not what is asked here.
        if input["ended"] == true {
            let joined = matches!(machine.client(), Ok(Some(_)));
            TOLD.lock().unwrap().push((input, joined));
        }
        Some(json!({}))
    }));
    af.machine.set_tasks(received::Tasks {
        captain: || true,
        held: || Ok(Vec::new()),
        ..Default::default()
    });
    let revoked = Receipt {
        to: String::new(),
        nonce: String::new(),
        status: 403,
        data: json!({"error": "revoked"}),
    };
    af.machine.ended_by_server(&client, &revoked).await;
    let ended = json!({"ended": true});
    assert_eq!(
        *TOLD.lock().unwrap(),
        [(ended.clone(), true), (ended, false)]
    );
}

/// Whose a computer is decides who turns on full access to it: the ship says it, at its start already, and what the
/// computer itself writes there is dropped.
#[tokio::test]
async fn whose_a_computer_is_only_the_ship_tells_computer_access() {
    let af = afleet(None).await;
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = told.clone();
    af.server.set_carry(std::sync::Arc::new(move |input| {
        seen.lock().unwrap().push(input);
        Some(json!({}))
    }));
    af.server.access_known().await;
    let first = told.lock().unwrap().remove(0);
    assert_eq!(first["machine"], af.id.as_str());
    let owner = af.server.read(|book| book.fleet.machines[&af.id].owner_id.clone());
    assert_eq!(first["owner"], owner.unwrap());

    told.lock().unwrap().clear();
    let channel = json!({ "owner": "eve", "name": "x", "ended": true, "got": 0, "lines": [] });
    let (status, _) = ask(&af.server, &af.machine, Command::Access { channel }).await;
    assert_eq!(status, 200);
    let passed = json!({ "machine": af.id, "got": 0, "lines": [] });
    assert_eq!(*told.lock().unwrap(), [passed]);
}

/// What a lent agent asks of the vault is logged against the task it was last given on that computer, not against
/// an earlier one; a task whose work is back is no one's turn.
#[tokio::test]
async fn the_log_of_the_vault_names_the_task_of_the_turn() {
    let af = afleet(None).await;
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    af.server.set_vault(fleet::ShipVault(std::sync::Arc::new(move |input| {
        seen.lock().unwrap().push(input["task"].clone());
        json!({"status": 200, "body": {}})
    })));
    let question = || Command::Vault {
        agent: "a1".into(),
        name: None,
        reason: None,
        tool: None,
    };
    for task in ["t-1", "t-2"] {
        open_turn(&af.server, &af.id, task, "a1", true).unwrap();
    }
    assert_eq!(ask(&af.server, &af.machine, question()).await.0, 200);
    open_turn(&af.server, &af.id, "t-1", "a1", true).unwrap();
    assert_eq!(ask(&af.server, &af.machine, question()).await.0, 200);
    assert_eq!(*asked.lock().unwrap(), [json!("t-2"), json!("t-1")]);
}

/// F64: a key an agent of a joined computer saves comes to the ship as it was said; the ship's tools take it
/// from there as they take one of their own.
#[tokio::test]
async fn a_tool_asked_from_a_joined_computer_reaches_the_ship_as_it_was_said() {
    let af = afleet(None).await;
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = asked.clone();
    af.server
        .set_vault(fleet::ShipVault(std::sync::Arc::new(move |input| {
            seen.lock().unwrap().push(input["tool"].clone());
            json!({"status": 200, "body": {}})
        })));
    let key = ["ghp", "_", &"A1b2".repeat(9)].concat();
    let tool = json!({"name": "save_key", "arguments": {"name": "Deploy", "secret": key}});
    let question = Command::Vault {
        agent: "a1".into(),
        name: None,
        reason: None,
        tool: Some(tool.clone()),
    };
    assert_eq!(ask(&af.server, &af.machine, question).await.0, 200);
    assert_eq!(*asked.lock().unwrap(), [tool]);
    let book = af
        .server
        .read(|book| serde_json::to_string(book).unwrap())
        .unwrap();
    assert!(!book.contains(&key));
}

/// The export is held while its pieces go and no longer.
#[tokio::test]
async fn an_export_is_let_go_with_its_last_piece() {
    let af = afleet(None).await;
    af.server
        .set_bundles(copies::BundleSource(Arc::new(|_, _, _, _| {
            Ok(Arc::new(FakeBundle(b"package".to_vec())) as Arc<dyn copies::BundleFile>)
        })));
    open_turn(&af.server, &af.id, "t-1", "a1", true).unwrap();
    let piece = package::TurnPiece::Package { have: "" };
    let told = af.server.turn_piece(&af.id, "t-1", 0, piece).await.unwrap();
    assert_eq!(told["done"], true);
    assert!(af.server.exports.lock().unwrap().is_empty());
}
