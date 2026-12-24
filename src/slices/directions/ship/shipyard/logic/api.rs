use app_core::access::Principal;
use app_platform::documents::{self, Change};
use axum::{Json, Router, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::LazyLock,
    time::{SystemTime, UNIX_EPOCH},
};

const RECORD: &str = "directions/ship/shipyard";
const CLOCK_SLACK_MS: u64 = 1_000;
const INVALID: &str = "Check the ship's modules and the order.";
const SOCKET: &str = "Check the passage length and the free ports.";

#[derive(Deserialize)]
struct Rules {
    duration: u64,
    prices: Vec<u32>,
    milestones: Vec<usize>,
}
static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let rules: Rules =
        serde_json::from_str(include_str!("../contract/rules.json")).expect("shipyard rules");
    assert_eq!(rules.prices.len(), rules.milestones.len(), "shipyard rules");
    rules
});

pub(super) fn router() -> Router {
    Router::new()
        .route("/", get(capabilities))
        .merge(documents::resource(RECORD, rule))
}

async fn capabilities() -> Json<Value> {
    Json(json!({
        "unit":"materials","canQueue":false,"requiresDock":true,"selection":"single",
        "duration": RULES.duration,"ownerOnly":true
    }))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ship {
    ids: Vec<u8>,
    #[serde(default)]
    joints: Vec<Joint>,
    #[serde(default)]
    credits: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    job: Option<Order>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Order {
    id: u8,
    elapsed: f64,
    duration: u64,
    joint: Joint,
    #[serde(default)]
    started_at: u64,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Joint {
    id: u8,
    parent: String,
    entry: String,
    gap: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    connections: Vec<Connection>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Connection {
    parent: String,
    entry: String,
}

fn cost(id: u8) -> Result<u32, &'static str> {
    let index = id.checked_sub(1).ok_or(INVALID)?;
    RULES.prices.get(usize::from(index)).copied().ok_or(INVALID)
}

fn milestones(id: u8) -> Result<usize, &'static str> {
    let index = id.checked_sub(1).ok_or(INVALID)?;
    RULES
        .milestones
        .get(usize::from(index))
        .copied()
        .ok_or(INVALID)
}

// Port keys encode module.slot. Placement, face orientation and intersections
// remain the responsibility of the 3D editor.
fn port(key: &str) -> Result<(u8, u8), &'static str> {
    let (part, slot) = key.split_once('.').ok_or(SOCKET)?;
    let number = |s: &str| {
        if s.len() > 2
            || !s.bytes().all(|c| c.is_ascii_digit())
            || (s.len() > 1 && s.starts_with('0'))
        {
            return Err(SOCKET);
        }
        s.parse::<u8>().map_err(|_| SOCKET)
    };
    Ok((number(part)?, number(slot)?))
}

impl Ship {
    fn validate(&self) -> Result<(), &'static str> {
        if self.ids.first() != Some(&1)
            || self.ids.len() > RULES.prices.len()
            || self.ids.len() != self.joints.len() + 1
        {
            return Err(INVALID);
        }
        if self.job.as_ref().is_some_and(|job| {
            job.duration != RULES.duration || !(0.0..=RULES.duration as f64).contains(&job.elapsed)
        }) {
            return Err(INVALID);
        }
        let modules = self
            .ids
            .iter()
            .skip(1)
            .copied()
            .zip(&self.joints)
            .chain(self.job.iter().map(|j| (j.id, &j.joint)));
        let mut built = HashSet::from([1u8]);
        let mut taken = HashSet::new();
        for (id, joint) in modules {
            cost(id)?;
            if joint.id != id || built.contains(&id) {
                return Err(INVALID);
            }
            let precision = joint.gap * 10_000.;
            if joint.connections.len() > 3
                || !(0.0..=5.0).contains(&joint.gap)
                || (precision - precision.round()).abs() > 1e-8
            {
                return Err(SOCKET);
            }
            let ports = std::iter::once((&joint.parent, &joint.entry))
                .chain(joint.connections.iter().map(|c| (&c.parent, &c.entry)));
            for (parent, entry) in ports {
                let parent = port(parent)?;
                let entry = port(entry)?;
                if !built.contains(&parent.0)
                    || entry.0 != id
                    || !taken.insert(parent)
                    || !taken.insert(entry)
                {
                    return Err(SOCKET);
                }
            }
            built.insert(id);
        }
        Ok(())
    }
}

fn rule(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Could not check the assembly time.")?
        .as_millis() as u64;
    update(user, old, value, now)
}

fn update(user: &Principal, old: &Value, value: Value, now: u64) -> Result<Change, &'static str> {
    if !user.owner {
        return Err("Only the project owner can run the shipyard.");
    }
    let mut previous: Ship = if old.is_null() {
        Ship {
            ids: vec![1],
            joints: vec![],
            credits: 0,
            job: None,
        }
    } else {
        serde_json::from_value(old.clone()).map_err(|_| INVALID)?
    };
    let mut next: Ship = serde_json::from_value(value).map_err(|_| INVALID)?;
    next.validate()?;
    // The shared ledger is authoritative. Never persist a browser-supplied balance.
    next.credits = 0;
    let mut change = Change::default();
    match (previous.job, next.job.as_mut()) {
        (None, Some(order)) => {
            if order.elapsed != 0.0 {
                return Err("A new order must start from zero.");
            }
            order.started_at = now;
            change.cost = cost(order.id)?;
            change.min_milestones = milestones(order.id)?;
        }
        (Some(order), pending) => {
            // Bound elapsed by the original server clock. Applying a fresh
            // allowance to each progress packet would let repeated writes skip time.
            let limit = now
                .saturating_sub(order.started_at)
                .saturating_add(CLOCK_SLACK_MS);
            if let Some(job) = pending {
                if order.id != job.id || order.joint != job.joint || order.duration != job.duration
                {
                    return Err("The current order cannot be changed.");
                }
                if job.elapsed + 1e-6 < order.elapsed || job.elapsed > limit as f64 {
                    return Err("Wrong assembly time.");
                }
                job.started_at = order.started_at;
                job.elapsed = job.elapsed.max(order.elapsed);
            } else {
                if limit < RULES.duration {
                    return Err("The assembly is not finished yet.");
                }
                previous.ids.push(order.id);
                previous.joints.push(order.joint);
            }
        }
        (None, None) => {}
    }
    if previous.ids != next.ids || previous.joints != next.joints {
        return Err("The ship's modules change only when the current order is finished.");
    }
    change.value = serde_json::to_value(next).map_err(|_| INVALID)?;
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(owner: bool) -> Principal {
        Principal {
            id: "pilot".into(),
            name: "Test".into(),
            email: "".into(),
            owner,
        }
    }
    fn order() -> Value {
        json!({"ids":[1],"joints":[],"credits":999,"job":{
            "id":10,"elapsed":0,"duration":RULES.duration,"startedAt":1,
            "joint":{"id":10,"parent":"1.0","entry":"10.0","gap":1.375,"connections":[]}
        }})
    }
    fn completed() -> Value {
        json!({"ids":[1,10],"joints":[order()["job"]["joint"].clone()]})
    }
    fn save(old: &Value, value: Value, time: u64) -> Result<Change, &'static str> {
        update(&user(true), old, value, 1_000_000 + time)
    }

    #[test]
    fn registering_and_replaying_a_job_charges_once() {
        assert!(update(&user(false), &Value::Null, order(), 1_000_000).is_err());
        let start = save(&Value::Null, order(), 0).unwrap();
        assert_eq!(start.cost, cost(10).unwrap());
        assert_eq!(start.value["credits"], 0);
        assert_eq!(start.value["job"]["startedAt"], 1_000_000);
        assert!(start.grants.is_empty());
        let repeated = save(&start.value, order(), 50).unwrap();
        assert_eq!(repeated.cost, 0);
        assert_eq!(repeated.value, start.value);

        let mut progress = order();
        progress["job"]["elapsed"] = json!(2_008.125);
        let partial = save(&repeated.value, progress.clone(), 2_000).unwrap();
        assert_eq!(partial.cost, 0);
        let paused = save(&partial.value, progress, 8_000).unwrap();
        assert_eq!(paused.value, partial.value);
        assert!(save(&paused.value, order(), 10_000).is_err());
        assert!(save(&paused.value, completed(), 10_000).is_err());
        let installed = save(&paused.value, completed(), RULES.duration + 6_000).unwrap();
        assert_eq!(installed.cost, 0);
        assert_eq!(
            save(&installed.value, completed(), RULES.duration + 7_000)
                .unwrap()
                .cost,
            0
        );
        assert!(save(&installed.value, order(), RULES.duration + 8_000).is_err());
    }

    #[test]
    fn server_time_cannot_be_accelerated_by_many_writes_or_forged_start() {
        let start = save(&Value::Null, order(), 0).unwrap();
        let mut fast = order();
        fast["job"]["elapsed"] = json!(CLOCK_SLACK_MS);
        let allowed = save(&start.value, fast.clone(), 0).unwrap();
        fast["job"]["elapsed"] = json!(2 * CLOCK_SLACK_MS);
        assert!(save(&allowed.value, fast, 0).is_err());
        assert!(
            save(
                &allowed.value,
                completed(),
                RULES.duration - CLOCK_SLACK_MS - 1
            )
            .is_err()
        );
        assert!(save(&allowed.value, completed(), RULES.duration).is_ok());
        let mut moved = order();
        moved["job"]["joint"]["gap"] = json!(0);
        assert!(save(&start.value, moved, 500).is_err());
        assert!(save(&start.value, json!({"ids":[1]}), RULES.duration).is_err());
    }

    #[test]
    fn no_free_rooms_or_invalid_attachments() {
        assert!(save(&Value::Null, completed(), 0).is_err());
        assert!(save(&Value::Null, json!({"ids":[1,10,2]}), 0).is_err());
        assert!(save(&Value::Null, json!({"ids":[2]}), 0).is_err());
        for (path, value) in [
            ("/job/id", json!(27)),
            ("/job/elapsed", json!(1)),
            ("/job/duration", json!(1)),
            ("/job/joint/gap", json!(5.01)),
            ("/job/joint/gap", json!(-1)),
            ("/job/joint/gap", json!(0.00001)),
            ("/job/joint/parent", json!("02.1")),
            ("/job/joint/entry", json!("9.2")),
            ("/job/joint/parent", json!("20.0")),
            ("/job/joint/entry", json!("10.0000")),
            (
                "/job/joint/connections",
                json!([{"parent":"1.0","entry":"10.1"}]),
            ),
        ] {
            let mut invalid = order();
            *invalid.pointer_mut(path).unwrap() = value;
            assert!(save(&Value::Null, invalid, 0).is_err(), "{path}");
        }
    }

    #[test]
    fn additional_passages_preserve_the_committed_port_pairs() {
        let mut request = completed();
        request["job"] = json!({"id":3,"elapsed":0,"duration":RULES.duration,
          "joint":{"id":3,"parent":"1.1","entry":"3.17","gap":0,
          "connections":[{"parent":"10.1","entry":"3.18"}]}});
        let order = save(&completed(), request.clone(), 0).unwrap();
        assert_eq!(order.cost, cost(3).unwrap());
        assert_eq!(order.min_milestones, milestones(3).unwrap());
        let mut wrong = request;
        wrong["job"]["joint"]["connections"] = json!([]);
        assert!(save(&order.value, wrong, 100).is_err());
        let next =
            json!({"ids":[1,10,3],"joints":[completed()["joints"][0],order.value["job"]["joint"]]});
        let done = save(&order.value, next, RULES.duration).unwrap();
        assert_eq!(done.cost, 0);
        assert_eq!(done.min_milestones, 0);
    }

    #[test]
    fn economy_rules_gate_only_new_orders_not_existing_progress_or_owned_modules() {
        assert_eq!(
            (RULES.prices.len(), cost(1).unwrap(), milestones(1).unwrap()),
            (26, 0, 0)
        );
        assert!((3..=6).contains(&cost(10).unwrap()) && milestones(10).unwrap() == 0);
        for a in 2u8..=26 {
            assert!(cost(a).unwrap() >= 3);
            for b in 2u8..=26 {
                if milestones(a).unwrap() < milestones(b).unwrap() {
                    assert!(cost(a).unwrap() < cost(b).unwrap());
                }
            }
        }
        let mut gated = order();
        gated["job"]["id"] = json!(26);
        gated["job"]["joint"]["id"] = json!(26);
        gated["job"]["joint"]["entry"] = json!("26.0");
        let started = save(&Value::Null, gated.clone(), 0).unwrap();
        assert_eq!(
            (started.cost, started.min_milestones),
            (cost(26).unwrap(), milestones(26).unwrap())
        );
        gated["job"]["elapsed"] = json!(1_500);
        let progress = save(&started.value, gated, 2_000).unwrap();
        let owned = json!({"ids":[1,26],"joints":[started.value["job"]["joint"]]});
        let installed = save(&progress.value, owned.clone(), RULES.duration).unwrap();
        let resaved = save(&installed.value, owned, RULES.duration + 1_000).unwrap();
        for change in [progress, installed, resaved] {
            assert_eq!((change.cost, change.min_milestones), (0, 0));
        }
    }
}
