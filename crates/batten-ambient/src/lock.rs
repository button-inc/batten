//! The one blocking file lock, and only ever raced (CLOUD-2789, CLOUD-3135).
//!
//! A blocking `flock` with nothing to stop it is a hang: the holder may never
//! release. So the lock call is reachable only through [`raced`], which takes
//! the event that abandons it. Every other crate forbids `File::lock` and
//! `File::lock_shared` outright.

use std::fs::File;

/// Which lock to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The writer's: no other holder.
    Exclusive,
    /// A reader's: shared with other readers.
    Shared,
}

/// The abandoning event came first; the lock was not taken.
#[derive(Debug, PartialEq, Eq)]
pub struct Abandoned;

/// `file` locked in `mode`, or [`Abandoned`] once `abandon` completes first.
/// The lock blocks on `runtime`'s pool while `abandon` is polled beside it.
///
/// # Errors
///
/// [`Abandoned`] when `abandon` completes before the lock is taken. The inner
/// result is the lock call's own.
#[expect(
    clippy::disallowed_methods,
    reason = "the one blocking lock, always raced against its abandoning event"
)]
pub fn raced(
    file: File,
    mode: Mode,
    runtime: &compio::runtime::Runtime,
    abandon: impl std::future::Future<Output = ()>,
) -> Result<std::io::Result<()>, Abandoned> {
    let lock = move || match mode {
        Mode::Exclusive => file.lock(),
        Mode::Shared => file.lock_shared(),
    };
    runtime.block_on(async move {
        let mut locking = std::pin::pin!(compio::runtime::spawn_blocking(lock));
        let mut abandon = std::pin::pin!(abandon);
        std::future::poll_fn(|cx| {
            if let std::task::Poll::Ready(locked) = std::future::Future::poll(locking.as_mut(), cx)
            {
                return std::task::Poll::Ready(Ok(
                    locked.unwrap_or_else(|_| Err(std::io::Error::other("the lock call panicked")))
                ));
            }
            std::future::Future::poll(abandon.as_mut(), cx).map(|()| Err(Abandoned))
        })
        .await
    })
}
