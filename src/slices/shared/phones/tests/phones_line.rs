//! Support of the lending tests: one phone of the owner and the agents that want it, and two phones on two machines.
//! Every serial and name here is made up.
use super::lending::{Lending, Machine};
use super::phones_rig::*;
use super::registry::{self, Phone};
use super::*;

pub(super) struct Line {
    pub(super) rig: Rig,
    pub(super) lending: Lending,
    pub(super) phone: String,
}
/// One phone of the owner, on this computer, lent.
pub(super) fn line() -> Line {
    let rig = rig();
    let lending = rig.lending(registry::LOCAL);
    let phone = lending
        .registry
        .register(
            &principal("captain", true),
            found_first("USBPHONE01"),
            "Kitchen phone",
        )
        .unwrap()
        .id;
    Line {
        rig,
        lending,
        phone,
    }
}
impl Line {
    pub(super) fn take(&self, agent: &str) -> Result<Phone> {
        self.lending.take(agent, &self.phone)
    }
    pub(super) fn held(&self) -> bool {
        self.lending.registry.holds.held(&self.phone)
    }
}

/// Two phones of the project, each on a machine of its own.
pub(super) fn on_machines() -> (Line, String) {
    let rig = rig();
    rig.facts.machine("m1", Machine::Online);
    rig.facts.machine("m2", Machine::Online);
    let lending = rig.lending(registry::LOCAL);
    let owner = principal("captain", true);
    let first = lending
        .registry
        .register(&owner, found_on("m1", "USBPHONE01"), "First")
        .unwrap()
        .id;
    let second = lending
        .registry
        .register(&owner, found_second("m2", "192.0.2.7:5555"), "Second")
        .unwrap()
        .id;
    (
        Line {
            rig,
            lending,
            phone: first,
        },
        second,
    )
}
