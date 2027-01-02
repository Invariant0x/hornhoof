//! The chat runs as long as the ship does. What a letter may wait for rings it; it has no clock of its own.

use super::api::{
    CHAT,
    deliver::{Ring, run},
};
use app_core::pause;
use app_platform::{aicore, ports::askers, ports::crew::on_saved};

pub(super) fn start(_: app_platform::work::Dispatch) {
    askers::give(|agent| CHAT.askers(agent).ok());
    on_saved("shared/crew", |_, _| CHAT.ring(Ring::Seats));
    on_saved("shared/providers", |_, _| CHAT.ring(Ring::All));
    pause::on_set(|| {
        if !pause::is_paused() {
            CHAT.ring(Ring::All);
        }
    });
    aicore::on_up(|| CHAT.ring(Ring::Up));
    aicore::on_standing(|agent| {
        CHAT.tell();
        CHAT.ring(Ring::Agent(agent.to_owned()));
    });
    aicore::on_event("delivery.written", |said| {
        let (agent, id) = (said["agent_id"].as_str(), said["delivery_id"].as_str());
        if let (Some(agent), Some(id)) = (agent, id) {
            CHAT.ring(Ring::Written(agent.to_owned(), id.to_owned()));
        }
    });
    aicore::on_event("agent.said", |said| CHAT.said(said));
    tokio::spawn(run(CHAT.clone()));
}
