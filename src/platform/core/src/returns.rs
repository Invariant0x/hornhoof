//! Computers of the fleet coming back, shared between slices without cross-slice imports: `shared/machines`
//! publishes each return ([`publish`]), `shared/inbox` is told ([`on_return`]).

use std::sync::atomic::{AtomicU64, Ordering};

static RETURNS: AtomicU64 = AtomicU64::new(0);

type Hook = Box<dyn Fn() + Send + Sync>;
static ON_RETURN: std::sync::OnceLock<Hook> = std::sync::OnceLock::new();

/// Who is told of each return.
pub fn on_return(hook: impl Fn() + Send + Sync + 'static) {
    let _ = ON_RETURN.set(Box::new(hook));
}

/// A computer that was not heard from asks for its orders again, also the first time since this server started.
pub fn publish() {
    RETURNS.fetch_add(1, Ordering::SeqCst);
    if let Some(hook) = ON_RETURN.get() {
        hook();
    }
}

/// How many returns there were since this server started.
pub fn count() -> u64 {
    RETURNS.load(Ordering::SeqCst)
}
