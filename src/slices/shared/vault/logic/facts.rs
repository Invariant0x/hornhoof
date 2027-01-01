//! What this slice tells the platform: its record is private and only the owner keeps the vault.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[Route::new(Sub::Slice, Methods::Any).who(Who::Owner)],
    ..Facts::NONE
};
