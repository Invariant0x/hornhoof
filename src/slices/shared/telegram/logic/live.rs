//! The production side of the worker: files on disk. Nothing here is used by tests of the rules.

use super::engine::Keep;
use super::model::State;
use app_platform::storage::{SliceStore, Store};

pub(crate) const SLICE_ID: &str = "shared/telegram";
const STATE: &str = "state/telegram.json";
pub(super) const MEMBERSHIP: &str = "shared/membership";

pub(crate) struct Files {
    pub state: SliceStore,
}

impl Files {
    pub fn configured() -> Result<Self, ()> {
        let state = Store::configured().for_slice(SLICE_ID).map_err(|_| ())?;
        Ok(Self { state })
    }
}

impl Keep for Files {
    fn load(&self) -> Result<State, ()> {
        self.state
            .read_json::<State>(STATE)
            .map(Option::unwrap_or_default)
            .map_err(|_| ())
    }

    fn save(&self, state: &State) -> Result<(), ()> {
        self.state.write_json(STATE, state).map_err(|_| ())
    }
}
