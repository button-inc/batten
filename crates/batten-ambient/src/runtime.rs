//! The one completion runtime door: every compio runtime in the process is
//! built here, on one shared blocking pool (CLOUD-3135).
//!
//! Built per call, each runtime started a pool whose worker's 24 MB stack was
//! mapped and unmapped again, ten in one journaled case (15 Dec). The pool is
//! ambient authority, an OS thread, so it lives with the other doors, and
//! every crate that waits on a runtime reaches it from below rather than
//! through `batten_fsio`, which `stop` and `lock_wait` here cannot depend on.

use std::io;

// PROCESS-WIDE: the OS threads of the one blocking pool every runtime shares
/// The process's one blocking pool, shared by every [`shared`] runtime.
static POOL: std::sync::OnceLock<compio::driver::AsyncifyPool> = std::sync::OnceLock::new();

/// The process's one blocking pool.
fn pool() -> &'static compio::driver::AsyncifyPool {
    POOL.get_or_init(|| compio::driver::ProactorBuilder::new().create_or_get_thread_pool())
}

/// A completion runtime sized for the sequential waits a caller makes: a
/// small ring and the process's shared pool, never a 1,024-entry ring and a
/// pool of its own per call.
///
/// # Errors
///
/// No runtime can be built here; the caller falls back to blocking.
pub fn shared() -> io::Result<compio::runtime::Runtime> {
    let mut proactor = compio::driver::ProactorBuilder::new();
    proactor.capacity(16);
    proactor.reuse_thread_pool(pool().clone());
    compio::runtime::RuntimeBuilder::new()
        .with_proactor(proactor)
        .build()
}
