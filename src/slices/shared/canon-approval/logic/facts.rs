//! What this slice tells the platform: it is not served on the published address (the owner of the system decides at
//! the machine, in the local interface). Who may decide is the slice's own proof: the binding of `owner.json`.
use app_platform::facts::{Facts, Methods, Route, Sub};

pub(super) const FACTS: Facts = Facts {
    access: &[Route::new(Sub::Prefix(""), Methods::Any).closed()],
    ..Facts::NONE
};
