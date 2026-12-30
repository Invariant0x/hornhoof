//! What this slice tells the platform: private record, closed to outsiders.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    // The terminals are the captain's alone: a talk with an agent is shown to nobody else.
    access: &[Route::new(Sub::Prefix(""), Methods::Any)
        .who(Who::Owner)
        .closed()],
    ..Facts::NONE
};
