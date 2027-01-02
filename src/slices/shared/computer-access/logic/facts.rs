//! What this slice tells the platform: private record, switches of signed-in people (`Hub::may` says whose),
//! and the command of the launcher.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Prefix(""), Methods::Any).who(Who::Member)],
    owner_command: Some(super::api::OWNER_COMMAND),
    ..Facts::NONE
};
