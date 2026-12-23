//! What this slice tells the platform: its record is private; the bot, links of others and groups are the
//! owner's and only on the local address; each signed-in person manages their own link.
use app_platform::facts::{Facts, Methods, Route, Sub, Who};

pub(super) const FACTS: Facts = Facts {
    private: true,
    access: &[
        Route::new(Sub::Prefix("/bot"), Methods::Any)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Prefix("/links"), Methods::Any)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Prefix("/groups"), Methods::Any)
            .who(Who::Owner)
            .closed(),
        Route::new(Sub::Slice, Methods::Any),
    ],
    ..Facts::NONE
};
