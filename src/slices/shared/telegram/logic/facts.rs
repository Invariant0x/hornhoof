//! What this slice tells the platform: its record is private; the bot is the owner's; each signed-in person
//! writes their own nick, the owner anyone's.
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
