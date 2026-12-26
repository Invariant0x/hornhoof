//! The server's stop: what runs programs of its own ends them before the process goes. Nothing else would:
//! statics hold the router to the end, so what is behind it is never dropped.

use std::sync::LazyLock;
use tokio::sync::watch;

static STOPPING: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(false).0);

/// For what has something to end: wait until it says `true`, end it, then drop this.
pub fn watch() -> watch::Receiver<bool> {
    STOPPING.subscribe()
}

/// Tells that the server stops, and waits until each holder of a [`watch()`] has let go.
pub async fn stop() {
    STOPPING.send_replace(true);
    STOPPING.closed().await;
}
