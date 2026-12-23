//! What this slice tells the platform: private record, local only.
use app_platform::facts::{Facts, Methods, Route, Sub};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Prefix(""), Methods::Any).closed()],
    ..Facts::NONE
};
