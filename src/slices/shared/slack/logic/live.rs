//! The production side of the worker: files on disk. Nothing here is used by tests of the rules.

use super::super::Dir;
use super::engine::Keep;
use super::model::State;
pub(crate) use app_platform::ports::secret::{read_secret, write_secret};
use app_platform::storage::{SliceStore, Store};

pub(crate) const SLICE_ID: &str = "shared/slack";
const STATE: &str = "state/slack.json";
pub(super) const MEMBERSHIP: &str = "shared/membership";

pub(crate) struct Files {
    pub state: SliceStore,
    /// The private folder of the slice (0700), absent when the installation has none.
    pub secret: Option<Dir>,
}

impl Files {
    pub fn configured() -> Result<Self, ()> {
        let state = Store::configured().for_slice(SLICE_ID).map_err(|_| ())?;
        // The platform decides where the private folder is; the slice never sees the key or the path. Not
        // configured or not granted means no private storage: the token simply cannot be stored.
        let secret = super::super::resources().dir("secret").ok();
        Ok(Self { state, secret })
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

    fn can_hold_secret(&self) -> bool {
        self.secret.is_some()
    }

    fn token(&self) -> Option<String> {
        read_secret(self.secret.as_ref()?)
    }

    fn set_token(&self, token: Option<&str>) -> Result<(), ()> {
        write_secret(self.secret.as_ref().ok_or(())?, token).map_err(|_| ())
    }
}
