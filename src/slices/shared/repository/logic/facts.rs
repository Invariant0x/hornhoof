//! One repository per ship; only the owner names it. Its key is an entry of the vault.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    access: &[Route::new(Sub::Slice, Methods::Any).who(Who::Owner)],
    ..Facts::NONE
};
