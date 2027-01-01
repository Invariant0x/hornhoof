//! F54: the letters of the board go by themselves (`boot.rs`); this slice has no addresses.

pub(super) fn router() -> axum::Router {
    axum::Router::new()
}
