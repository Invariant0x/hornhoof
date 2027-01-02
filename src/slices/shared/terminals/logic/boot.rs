//! What this slice gives the platform at the start.
use app_platform::{
    aicore,
    ports::{agent_files, crew, far_agent},
};
use std::{
    sync::PoisonError,
    time::{Duration, Instant},
};

use super::api::{declare, files, view, ways};

pub(super) fn start(_: app_platform::work::Dispatch) {
    far_agent::give(|asked| declare::here(ways::ours(), asked));
    agent_files::give(
        |agent, name, bytes| files::lay(ways::ours(), agent, name, bytes),
        |agent, path| files::fetch(ways::ours(), agent, path),
    );
    crew::on_saved("shared/crew", |was, is| {
        let (was, is) = (was.clone(), is.clone());
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn_blocking(move || declare::redeclare(ways::ours(), &was, &is));
        }
    });
    aicore::on_standing(|agent| {
        let agent = agent.to_owned();
        tokio::task::spawn_blocking(move || declare::stopped(ways::ours(), &agent));
    });
    // The core that came up has none of the tools told before.
    aicore::on_up(|| {
        let published = ways::ours().published.lock();
        published.unwrap_or_else(PoisonError::into_inner).clear();
        ways::ours().lookers.clear();
    });
    aicore::on_event("terminal.update", |frame| {
        if let Some(mirror) = ways::ours().lookers.update(frame) {
            let agent = frame["agent_id"].as_str().unwrap_or_default().to_owned();
            tokio::task::spawn_blocking(move || view::unwatch(ways::ours(), &agent, &mirror));
        }
    });
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(Duration::from_secs(10));
        loop {
            ticker.tick().await;
            let sweep = tokio::task::spawn_blocking(|| view::sweep(ways::ours(), Instant::now()));
            let _ = sweep.await;
        }
    });
}
