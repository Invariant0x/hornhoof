//! The character goes with a turn taken from the tab as it does with a server turn.
use app_platform::facts::Facts;

pub(super) const FACTS: Facts = Facts {
    tab_instructions: true,
    ..Facts::NONE
};
