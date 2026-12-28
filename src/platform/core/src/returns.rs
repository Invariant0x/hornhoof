//! Computers of the fleet coming back, shared between slices without cross-slice imports: `shared/machines`
//! publishes each return ([`publish`]), `shared/inbox` looks ([`count`]) and then asks once for late answers.

use std::sync::atomic::{AtomicU64, Ordering};

static RETURNS: AtomicU64 = AtomicU64::new(0);

/// A computer that was not heard from asks for its orders again, also the first time since this server started.
pub fn publish() {
    RETURNS.fetch_add(1, Ordering::SeqCst);
}

/// How many returns there were since this server started.
pub fn count() -> u64 {
    RETURNS.load(Ordering::SeqCst)
}
