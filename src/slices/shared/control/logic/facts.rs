//! What this slice tells the platform: private record; reading is for members, changing is for the owner,
//! closed to outsiders.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Slice, Methods::NotGet)
        .who(Who::Owner)
        .closed()],
    elapsed_ms: Some(super::api::read_elapsed_ms),
    ..Facts::NONE
};
