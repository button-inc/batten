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
    #[cfg(any(test, debug_assertions))]
    if let Some(start) = fake::now() {
        fake::until(start + duration).await;
        return;
    }
    compio::time::sleep(duration).await;
}

/// The wall clock: the [`fake`] while a case holds one, else the host's.
#[must_use]
pub fn wall() -> std::time::SystemTime {
    #[cfg(any(test, debug_assertions))]
    if let Some(now) = fake::now() {
        return now;
    }
    std::time::SystemTime::now()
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
    #[cfg(any(test, debug_assertions))]
    if let Some(start) = fake::now() {
        return fake::within(start + bound, event).await;
    }
    compio::time::timeout(bound, event).await.ok()
}

/// Wait `duration` on `runtime`, or on the thread where none could be built.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock: a thread's sleep only where no runtime could be built"
)]
pub fn hold(duration: std::time::Duration, runtime: Option<&compio::runtime::Runtime>) {
    HELD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(any(test, debug_assertions))]
    if fake::advance(duration) {
        return;
    }
    match runtime {
        Some(runtime) => runtime.block_on(pause_for(duration)),
        None => std::thread::sleep(duration),
    }
}

/// THE FAKE CLOCK (18 Dec, AU6): time a case moves, never waits on.
///
/// While [`fake::Fake`] is held, [`wall`] reads the fake's instant, a
/// [`hold`] or [`pause_for`] moves it forward by its duration and returns at
/// once, and [`within`] resolves on its event or when the fake passes its
/// bound, whichever comes first. One slot for the process, never a
/// per-thread one: a reader on another thread or a resumed compio
/// task reads the same instant. nextest gives each case its own process.
/// Compiled into debug builds alone, as every stand-in is.
#[cfg(any(test, debug_assertions))]
pub mod fake {
    use std::time::{Duration, SystemTime};

    /// The fake's instant and the bounded waits parked on it.
    struct Slot {
        now: SystemTime,
        parked: Vec<(SystemTime, std::task::Waker)>,
    }

    static SLOT: std::sync::Mutex<Option<Slot>> = std::sync::Mutex::new(None);

    fn slot() -> std::sync::MutexGuard<'static, Option<Slot>> {
        SLOT.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The fake in force; dropped, the host's clock answers again.
    #[derive(Debug)]
    #[must_use = "the fake answers only while it is held"]
    pub struct Fake(());

    impl Fake {
        /// Hold the fake clock at `at`.
        pub fn at(at: SystemTime) -> Self {
            *slot() = Some(Slot {
                now: at,
                parked: Vec::new(),
            });
            Self(())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            if let Some(ended) = slot().take() {
                for (_, waker) in ended.parked {
                    waker.wake();
                }
            }
        }
    }

    /// The fake's instant, while one is held.
    #[must_use]
    pub fn now() -> Option<SystemTime> {
        slot().as_ref().map(|held| held.now)
    }

    /// Move the fake forward by `by`, waking every wait it passed. `false`,
    /// moving nothing, where no fake is held.
    #[must_use = "`false` means no fake was held and nothing moved"]
    pub fn advance(by: Duration) -> bool {
        let woken = {
            let mut held = slot();
            let Some(held) = held.as_mut() else {
                return false;
            };
            held.now += by;
            let now = held.now;
            let (due, waiting): (Vec<_>, Vec<_>) =
                held.parked.drain(..).partition(|(at, _)| *at <= now);
            held.parked = waiting;
            due
        };
        for (_, waker) in woken {
            waker.wake();
        }
        true
    }

    /// Park `waker` until the fake reaches `deadline`, then MOVE THE FAKE TO
    /// THE EARLIEST PARKED DEADLINE, waking only what is due there: a waiting
    /// process has nothing else to do, so time passes to the next timer, and
    /// timers fire in deadline order as the host's do. `true` where `deadline`
    /// has already passed, or no fake is held.
    fn park(deadline: SystemTime, waker: &std::task::Waker) -> bool {
        let woken = {
            let mut held = slot();
            let Some(held) = held.as_mut() else {
                return true;
            };
            if held.now >= deadline {
                return true;
            }
            held.parked.push((deadline, waker.clone()));
            let next = held
                .parked
                .iter()
                .map(|(at, _)| *at)
                .min()
                .unwrap_or(deadline);
            held.now = held.now.max(next);
            let now = held.now;
            let (due, waiting): (Vec<_>, Vec<_>) =
                held.parked.drain(..).partition(|(at, _)| *at <= now);
            held.parked = waiting;
            due
        };
        for (_, waker) in woken {
            waker.wake();
        }
        false
    }

    /// Wait until the fake reaches `deadline`.
    pub async fn until(deadline: SystemTime) {
        std::future::poll_fn(|context| {
            if park(deadline, context.waker()) {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        })
        .await;
    }

    /// `event`'s output, or `None` once the fake reaches `deadline` first.
    /// The event is polled first, as the host's bounded wait polls it.
    pub async fn within<F: std::future::Future>(
        deadline: SystemTime,
        event: F,
    ) -> Option<F::Output> {
        let mut event = std::pin::pin!(event);
        std::future::poll_fn(|context| {
            if let std::task::Poll::Ready(out) = event.as_mut().poll(context) {
                return std::task::Poll::Ready(Some(out));
            }
            if park(deadline, context.waker()) {
                std::task::Poll::Ready(None)
            } else {
                std::task::Poll::Pending
            }
        })
        .await
    }
}

#[cfg(test)]
#[expect(clippy::expect_used, reason = "a case's setup fails loudly")]
mod tests {
    use super::{fake, hold, pause_for, wall, within};
    use std::time::{Duration, SystemTime};

    const STEP: Duration = Duration::from_millis(5);

    /// What each timed wait answers, as a reader of it sees: whether the
    /// clock moved by at least the wait, and which side of a bound won.
    fn scenario(runtime: &compio::runtime::Runtime) -> [bool; 4] {
        let before = wall();
        hold(STEP, Some(runtime));
        let held = wall().duration_since(before).unwrap_or_default() >= STEP;
        let ready = runtime.block_on(within(STEP, async { 1 })) == Some(1);
        let outrun = runtime
            .block_on(within(STEP, pause_for(STEP * 10)))
            .is_none();
        let before = wall();
        runtime.block_on(pause_for(STEP));
        let paused = wall().duration_since(before).unwrap_or_default() >= STEP;
        [held, ready, outrun, paused]
    }

    // CONTRACT: clock_fake
    /// THE FAKE CLOCK ANSWERS AS THE HOST'S DOES (AU6): the same waits, run on
    /// the host's clock and under `fake::Fake`, give the same answers: a hold
    /// and a pause move the clock by their duration, an event already done
    /// wins its bound, and a bound shorter than a pause wins over it.
    ///
    /// Fails by: the fake moving time without the wait (a hold that returns
    /// with the clock unmoved), or firing timers out of deadline order (the
    /// pause winning over the shorter bound).
    #[test]
    fn the_fake_clock_answers_as_the_host_clock_does() {
        let runtime = compio::runtime::Runtime::new().expect("a runtime");
        let on_host_clock = scenario(&runtime);
        let real = on_host_clock;
        let fake = {
            let _held = fake::Fake::at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000));
            scenario(&runtime)
        };
        assert_eq!(fake, real, "the fake clock answers as the host's does");
        assert_eq!(real, [true; 4], "the host clock itself answers each wait");
    }
}
