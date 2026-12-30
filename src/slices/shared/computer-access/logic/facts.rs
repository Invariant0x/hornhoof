//! What this slice tells the platform: private record, switches any member may flip (the yes is given on the
//! computer itself), and the command of the launcher.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Prefix(""), Methods::Any).who(Who::Member)],
    owner_command: Some(super::api::OWNER_COMMAND),
    ..Facts::NONE
};
