//! What a slice tells a neighbour that it may not call (the slices form no ring): the bell is rung, and who waits
//! looks at once.

use std::sync::LazyLock;
use tokio::sync::watch;

/// An order was put up for a phone of another machine: shared/phones rings, shared/machines listens.
pub static PHONE_ORDER: LazyLock<watch::Sender<()>> = LazyLock::new(watch::Sender::default);
