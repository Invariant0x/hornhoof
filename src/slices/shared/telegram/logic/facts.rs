//! What this slice tells the platform: its record is private; the bot is the owner's and only on the local
//! address; each signed-in person writes their own nick from either address, but the owner their own and
//! others' only on the local address.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Prefix("/bot"), Methods::Any)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::Any),
    ],
    ..Facts::NONE
};
