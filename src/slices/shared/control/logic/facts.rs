//! What this slice tells the platform: private record; reading is for members, changing is for the owner,
//! closed to outsiders, and a change moves the pause state the platform watches.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Slice, Methods::NotGet)
        .who(Who::Owner)
        .closed()
        .sets_pause()],
    elapsed_ms: Some(super::api::read_elapsed_ms),
    ..Facts::NONE
};
