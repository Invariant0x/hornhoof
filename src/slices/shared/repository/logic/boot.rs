//! At the start of the server the account of the repository's key is asked for, if it was never told.

use app_platform::work::Dispatch;

pub(super) fn start(_worker: Dispatch) {
    tokio::spawn(super::api::learn_account());
}
