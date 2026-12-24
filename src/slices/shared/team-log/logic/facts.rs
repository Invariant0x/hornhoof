//! What this slice tells the platform: private record, owner-only API, closed to outsiders.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Prefix(""), Methods::Any)
        .who(Who::Owner)
        .closed()],
    ..Facts::NONE
};
