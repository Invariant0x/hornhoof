//! The conformance cases of the AICore rules of a turn, over the real mailbox and its store.

use super::off_tab_tests::TestFixture;
use super::*;
use app_platform::turn_rules::{Error, Fact, Next, Record, Refusal};
use serde::Deserialize;
use tokio::runtime::Runtime;

const AGENT: &str = "mira";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cases {
    version: u32,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    name: String,
    tries: u32,
    steps: Vec<Step>,
}

/// One thing that happens, and what has to hold afterwards.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Step {
    give: Option<Fact>,
    race: Option<[Fact; 2]>,
    restart: bool,
    ask: Option<String>,

    asked: Option<Asked>,
    /// Of a race exactly one is refused, with this.
    refused: Option<Refusal>,
    next: Option<Next>,
    surplus: Option<Vec<u32>>,
    may_go: Option<bool>,
    may_have_begun: Option<bool>,
    tells: Vec<Telling>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Asked {
    New,
    Same,
    Another,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Telling {
    floors: Option<Value>,
    told: Option<u32>,
    untold: Option<Value>,
}

struct Mail {
    fx: TestFixture,
    run: Runtime,
}

/// One fact as the server writes one: under the agent's lock, over the box just read.
async fn give(state: &InboxState, id: &str, fact: Fact) -> Result<(), Error> {
    let _guard = state.locks.lock(AGENT).await.unwrap();
    let mut doc = state.load_doc(AGENT).await.unwrap();
    doc.fact(id, fact)?;
    state.save_doc(AGENT, doc).await.unwrap();
    Ok(())
}

impl Mail {
    fn ask(&mut self, id: &str, content: &str, tries: u32) -> Asked {
        let state = &self.fx.state;
        self.run.block_on(async {
            let _guard = state.locks.lock(AGENT).await.unwrap();
            let mut doc = state.load_doc(AGENT).await.unwrap();
            let kept = doc.record_of(id, content, tries).unwrap();
            state.save_doc(AGENT, doc).await.unwrap();
            match kept {
                None => Asked::New,
                Some(true) => Asked::Same,
                Some(false) => Asked::Another,
            }
        })
    }

    fn record(&mut self, id: &str) -> Record {
        let state = &self.fx.state;
        let doc = self.run.block_on(state.load_doc(AGENT)).unwrap();
        doc.records[id].clone()
    }

    fn happen(&mut self, case: &Case, step: &Step, place: &str) {
        if step.restart {
            self.fx.restart();
            // Nothing read before is kept: the box comes from the disk.
            self.fx.state.boxes = Default::default();
        }
        if let Some(content) = &step.ask {
            let asked = self.ask(&case.id, content, case.tries);
            assert_eq!(Some(&asked), step.asked.as_ref(), "{place}: asked again");
        }
        let expected = step.refused.map_or(Ok(()), |why| Err(Error::Refused(why)));
        let state = &self.fx.state;
        if let Some(fact) = &step.give {
            let given = self.run.block_on(give(state, &case.id, fact.clone()));
            assert_eq!(given, expected, "{place}: {fact:?}");
        }
        if let Some([a, b]) = step.race.clone() {
            let given = self.run.block_on(async {
                tokio::join!(give(state, &case.id, a), give(state, &case.id, b))
            });
            let mut given = [given.0, given.1];
            given.sort_by_key(Result::is_err);
            assert_eq!(given, [Ok(()), expected], "{place}: {:?}", step.race);
        }
    }
}

fn holds(step: &Step, record: &Record, place: &str) {
    if let Some(next) = step.next {
        assert_eq!(record.next(), next, "{place}: what is next");
    }
    if let Some(surplus) = &step.surplus {
        let found: Vec<u32> = record.surplus().into_iter().collect();
        assert_eq!(&found, surplus, "{place}: what is to be stopped");
    }
    if let Some(may_go) = step.may_go {
        assert_eq!(record.may_go(), may_go, "{place}: may be forgotten");
    }
    if let Some(begun) = step.may_have_begun {
        assert_eq!(record.may_have_begun(), begun, "{place}: may have begun");
    }
    for telling in &step.tells {
        let expected = match (telling.told, &telling.untold) {
            (Some(number), None) => Ok(number),
            (None, Some(why)) => Err(why.clone()),
            _ => panic!("{place}: told or untold"),
        };
        let told = record.tell(telling.floors.clone()).unwrap();
        assert_eq!(told, expected, "{place}: {:?}", telling.floors);
    }
}

#[test]
fn the_cases_of_a_turn_hold_on_the_mailbox() {
    let file = include_str!("turn.json");
    let file: Cases = serde_json::from_str(file).unwrap();
    assert_eq!(file.version, 1);
    let mut mail = Mail {
        fx: TestFixture::new("conduct-cases"),
        run: Runtime::new().unwrap(),
    };
    let mut steps = 0;
    for case in &file.cases {
        let content = format!("content of {}", case.id);
        let asked = mail.ask(&case.id, &content, case.tries);
        assert_eq!(asked, Asked::New, "{}: the first request", case.name);
        for (at, step) in (1..).zip(&case.steps) {
            let place = format!("{}, step {at}", case.name);
            mail.happen(case, step, &place);
            holds(step, &mail.record(&case.id), &place);
            steps += 1;
        }
    }
    assert_eq!((file.cases.len(), steps), (21, 136));
}

/// A box with one record, its file rewritten by `damage`, is not read and not written.
fn is_left_alone(tag: &str, damage: impl Fn(&mut Value)) {
    let mut mail = Mail {
        fx: TestFixture::new(tag),
        run: Runtime::new().unwrap(),
    };
    mail.ask("action", "content", 1);
    let state = &mail.fx.state;
    let rel = storage_path(AGENT);
    let mut file: Value = state.store.read_json(&rel).unwrap().unwrap();
    damage(&mut file["records"]["action"]);
    state.store.write_json(&rel, &file).unwrap();
    mail.fx.state.boxes = Default::default();
    let state = &mail.fx.state;
    assert!(mail.run.block_on(state.load_doc(AGENT)).is_err());
    let after: Value = state.store.read_json(&rel).unwrap().unwrap();
    assert_eq!(after, file);
}

#[test]
fn a_record_of_another_version_is_left_alone() {
    is_left_alone("conduct-version", |record| record["version"] = json!(999));
}

#[test]
fn a_record_the_module_cannot_use_is_left_alone() {
    is_left_alone("conduct-damaged", |record| {
        *record = json!({ "version": 1 })
    });
}
