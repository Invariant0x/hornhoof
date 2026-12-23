use super::*;
use app_core::access::Principal;
use serde_json::{Value, json};

fn rule(_: &Principal, _: &Value, next: Value) -> Result<crate::documents::Change, &'static str> {
    Ok(crate::documents::Change::set(next))
}
fn first(_: &Value, _: &str) -> Result<String, &'static str> {
    Ok("first".into())
}
fn second(_: &Value, _: &str) -> Result<String, &'static str> {
    Ok("second".into())
}
fn echo(_: &Principal, op: &str, input: Value) -> Result<Value, crate::operations::OperationError> {
    Ok(json!({ "op": op, "input": input }))
}

#[test]
fn answers_by_public_id_and_keeps_discovery_order() {
    let catalog = Catalog::new(
        vec![("shared/a", rule)],
        vec![("shared/a", first), ("directions/ship/b", second)],
        vec![(
            "shared/a",
            Service::new(echo, r#"{"show":{"callers":["shared/b"]}}"#),
        )],
    );
    assert_eq!(catalog.document_rule("shared/a").unwrap().0, "shared/a");
    assert!(catalog.document_rule("shared/missing").is_none());
    assert!(catalog.instruction_compiler("directions/ship/b").is_some());
    let order: Vec<_> = catalog
        .instruction_compilers()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(order, ["shared/a", "directions/ship/b"]);
    assert!(catalog.operation_service("shared/a").is_some());
    assert!(catalog.operation_service("shared/b").is_none());
}

/// A reader that answers from its own slice's store only: `state/b.ran.json` there, by task.
fn ran_reader(
    store: &crate::storage::SliceStore,
    query: &crate::facts::RanQuery,
) -> Option<crate::facts::RanModel> {
    let kept: Value = store.read_json("state/b.ran.json").ok()??;
    let fact = &kept[query.task_id.as_str()];
    Some(crate::facts::RanModel {
        provider: fact["provider"].as_str()?.into(),
        model: fact["model"].as_str()?.into(),
        source: fact["source"].as_str()?.into(),
        at: fact["at"].as_u64()?,
    })
}

#[test]
fn the_model_that_ran_a_turn_is_read_through_the_declaring_slices_own_store() {
    let dir = std::env::temp_dir().join(format!(
        "hornhoof-catalog-ran-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let store = crate::storage::Store::new(dir.clone(), 1 << 20);
    let fact = json!({
        "t1": {"provider": "Claude", "model": "claude-opus-4", "source": "journal", "at": 5}
    });
    store
        .for_slice("shared/b")
        .unwrap()
        .write_json("state/b.ran.json", &fact)
        .unwrap();
    let query = |task: &str| crate::facts::RanQuery {
        agent_id: "mira".into(),
        subscription_id: "s1".into(),
        task_id: task.into(),
        since: 0,
    };
    let declared = Catalog::new(vec![], vec![], vec![]).with_facts(vec![
        ("shared/a", Facts::NONE),
        (
            "shared/b",
            Facts {
                ran_model: Some(ran_reader),
                ..Facts::NONE
            },
        ),
    ]);
    assert_eq!(
        declared.ran_model(&store, &query("t1")),
        Some(crate::facts::RanModel {
            provider: "Claude".into(),
            model: "claude-opus-4".into(),
            source: "journal".into(),
            at: 5,
        })
    );
    assert_eq!(declared.ran_model(&store, &query("t2")), None);
    // Nobody declares a reader: nothing is answered, and no other slice's store is read.
    let silent = Catalog::new(vec![], vec![], vec![]).with_facts(vec![("shared/b", Facts::NONE)]);
    assert_eq!(silent.ran_model(&store, &query("t1")), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reader that answers from its own slice's store only: `state/b.packet.json` there, by task.
fn packet_reader(
    store: &crate::storage::SliceStore,
    query: &crate::facts::PacketQuery,
) -> Option<crate::facts::ReviewedPacket> {
    let kept: Value = store.read_json("state/b.packet.json").ok()??;
    let fact = &kept[query.task_id.as_str()];
    Some(crate::facts::ReviewedPacket {
        commit: fact["commit"].as_str()?.into(),
        merge_base: fact["merge_base"].as_str()?.into(),
        packet_sha256: fact["packet_sha256"].as_str()?.into(),
        redacted: u32::try_from(fact["redacted"].as_u64()?).ok()?,
        at: fact["at"].as_u64()?,
    })
}

fn packet_query(task: &str) -> crate::facts::PacketQuery {
    crate::facts::PacketQuery {
        agent_id: "mira".into(),
        subscription_id: "s1".into(),
        task_id: task.into(),
        since: 0,
    }
}

fn packet_store(name: &str) -> (crate::storage::Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "hornhoof-catalog-packet-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    (crate::storage::Store::new(dir.clone(), 1 << 20), dir)
}

#[test]
fn the_packet_of_a_reviewer_turn_is_read_through_the_declaring_slices_own_store() {
    let (store, dir) = packet_store("read");
    let fact = json!({
        "t1": {
            "commit": "c0ffee", "merge_base": "ba5e", "packet_sha256": "ab12", "redacted": 2, "at": 7
        }
    });
    store
        .for_slice("shared/b")
        .unwrap()
        .write_json("state/b.packet.json", &fact)
        .unwrap();
    let declared = Catalog::new(vec![], vec![], vec![]).with_facts(vec![
        ("shared/a", Facts::NONE),
        (
            "shared/b",
            Facts {
                reviewed_packet: Some(packet_reader),
                ..Facts::NONE
            },
        ),
    ]);
    assert_eq!(
        declared.reviewed_packet(&store, &packet_query("t1")),
        Some(crate::facts::ReviewedPacket {
            commit: "c0ffee".into(),
            merge_base: "ba5e".into(),
            packet_sha256: "ab12".into(),
            redacted: 2,
            at: 7,
        })
    );
    assert_eq!(declared.reviewed_packet(&store, &packet_query("t2")), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nobody_declaring_the_packet_answers_nothing_and_no_slices_store_is_read() {
    let (store, dir) = packet_store("silent");
    let fact = json!({
        "t1": {
            "commit": "c0ffee", "merge_base": "ba5e", "packet_sha256": "ab12", "redacted": 0, "at": 7
        }
    });
    store
        .for_slice("shared/b")
        .unwrap()
        .write_json("state/b.packet.json", &fact)
        .unwrap();
    let silent = Catalog::new(vec![], vec![], vec![]).with_facts(vec![("shared/b", Facts::NONE)]);
    assert_eq!(silent.reviewed_packet(&store, &packet_query("t1")), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_store_that_cannot_be_had_answers_nothing() {
    let (store, dir) = packet_store("refused");
    // The declaring slice's id is not one a store can be bound to: nothing is read, nothing is answered.
    let declared = Catalog::new(vec![], vec![], vec![]).with_facts(vec![(
        "not a slice id",
        Facts {
            reviewed_packet: Some(packet_reader),
            ..Facts::NONE
        },
    )]);
    assert_eq!(declared.reviewed_packet(&store, &packet_query("t1")), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reader that goes the dispatcher's own way again from inside: the catalog of the process, the public
/// fact and the store now in force. A lock the dispatcher kept while calling a reader would stop it here.
fn reentrant_reader(
    _own: &crate::storage::SliceStore,
    query: &crate::facts::PacketQuery,
) -> Option<crate::facts::ReviewedPacket> {
    let _ = crate::catalog::get().instruction_compilers();
    let _ = crate::facts::reviewed_packet(query);
    let again = crate::storage::Store::current()
        .for_slice("shared/b")
        .ok()?;
    packet_reader(&again, query)
}

#[test]
fn the_dispatcher_holds_no_lock_of_its_own_while_a_reader_runs() {
    let (store, dir) = packet_store("reentrant");
    let fact = json!({
        "t1": {
            "commit": "c0ffee", "merge_base": "ba5e", "packet_sha256": "ab12", "redacted": 1, "at": 9
        }
    });
    store
        .for_slice("shared/b")
        .unwrap()
        .write_json("state/b.packet.json", &fact)
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let held = store.clone();
    std::thread::spawn(move || {
        let declared = Catalog::new(vec![], vec![], vec![]).with_facts(vec![(
            "shared/b",
            Facts {
                reviewed_packet: Some(reentrant_reader),
                ..Facts::NONE
            },
        )]);
        let answer = held.scoped(|| declared.reviewed_packet(&held, &packet_query("t1")));
        let _ = tx.send(answer);
    });
    // A lock somewhere would fail this test by the clock instead of hanging it.
    let answer = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the dispatcher held a lock while the reader ran: no answer in 5 s");
    assert_eq!(
        answer,
        Some(crate::facts::ReviewedPacket {
            commit: "c0ffee".into(),
            merge_base: "ba5e".into(),
            packet_sha256: "ab12".into(),
            redacted: 1,
            at: 9,
        })
    );
    let _ = std::fs::remove_dir_all(&dir);
}
