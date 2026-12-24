//! What this slice tells the platform: private record, owner-only and local-only API.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Prefix(""), Methods::Any)
        .who(Who::Owner)
        .closed()],
    ..Facts::NONE
};
