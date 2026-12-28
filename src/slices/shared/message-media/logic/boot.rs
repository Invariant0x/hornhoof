//! At start and then every few minutes: files a letter took but never confirmed are drafts again
//! after ten minutes, and drafts nobody sent are removed after a day (see `store::sweep_now`).
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(5 * 60);

pub(super) fn start(_worker: app_platform::work::Dispatch) {
    match app_platform::storage::Store::try_configured()
        .map(|s| s.for_slice("shared/message-media"))
    {
        Ok(Ok(slice)) => super::api::speech::start(slice),
        _ => eprintln!("[message-media] voice messages will not be recognized"),
    }
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(EVERY);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let swept = tokio::task::spawn_blocking(|| {
                let store = app_platform::storage::Store::try_configured().ok()?;
                let slice = store.for_slice("shared/message-media").ok()?;
                Some(super::api::store::sweep_now(&slice, super::api::now_ms()))
            })
            .await;
            if !matches!(swept, Ok(Some(_))) {
                eprintln!("[message-media] the sweep did not run");
            }
        }
    });
}
