//! The one clock every timed wait goes through (CLOUD-1177, CLOUD-2692,
//! CLOUD-3135): a pause, and a wait on an event bounded by a duration. Time is
//! ambient authority as the environment and threads are, so every other crate
//! forbids `compio::time`'s and `std::thread::sleep`'s own spellings.

/// How many [`hold`]s this process has served, for a case to assert a pause
/// went through the clock without reading the clock itself (CLOUD-2789).
/// The process's, never a thread's: nextest runs one case to a process.
static HELD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How many [`hold`]s this process has served.
#[must_use]
pub fn held() -> u32 {
    HELD.load(std::sync::atomic::Ordering::Relaxed)
}

/// Wait `duration` on the current compio runtime.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock: every other crate forbids its own timer"
)]
pub async fn pause_for(duration: std::time::Duration) {
    compio::time::sleep(duration).await;
}

/// `event`'s output, or `None` when `bound` passes first: the one bounded
/// wait on an event. The event is polled first, so one already ended is
/// never reported as timed out.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock: every other crate forbids its own timer"
)]
pub async fn within<F: std::future::Future>(
    bound: std::time::Duration,
    event: F,
) -> Option<F::Output> {
    compio::time::timeout(bound, event).await.ok()
}

/// Wait `duration` on `runtime`, or on the thread where none could be built.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock: a thread's sleep only where no runtime could be built"
)]
pub fn hold(duration: std::time::Duration, runtime: Option<&compio::runtime::Runtime>) {
    HELD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    match runtime {
        Some(runtime) => runtime.block_on(pause_for(duration)),
        None => std::thread::sleep(duration),
    }
}
