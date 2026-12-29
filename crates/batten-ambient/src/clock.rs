//! The one clock every timed wait goes through (CLOUD-1177, CLOUD-2692,
//! CLOUD-3135): a pause, and a wait on an event bounded by a duration. Time is
//! ambient authority as the environment and threads are, so every other crate
//! forbids `compio::time`'s and `std::thread::sleep`'s own spellings.
//!
//! [`Clock`] is the seam a run carries (CLOUD-2904 AU30): the host's clock, or
//! in a case a fake the case moves. No ecosystem crate fits: `mock_instant`
//! keeps its fake in a global or thread-local source, and `quanta`'s instance
//! mock answers monotonic reads only, with no wall time and no async waits
//! (searched 21 Dec, recorded on CLOUD-2904). The free functions are the
//! host's clock for readers no run reaches yet.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// A run's clock. Its clones are the same clock: a fake's instant and the
/// holds served are shared by them, never by another run's clock.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    source: Source,
    held: Arc<AtomicU32>,
}

/// A point on a [`Clock`]'s monotonic face ([`Clock::mark`]), carrying the
/// clock it was taken on, so it is measured on that clock and no other: as an
/// `Instant` is, [`Mark::elapsed`] needs nothing beside it.
#[derive(Clone, Debug)]
pub struct Mark(Point);

/// Which clock a [`Mark`] was taken on, and its reading there.
#[derive(Clone, Debug)]
enum Point {
    /// The host's monotonic clock.
    Host(std::time::Instant),
    /// A fake's reading, with the fake it was read on.
    #[cfg(any(test, debug_assertions))]
    Fake(Arc<std::sync::Mutex<fake::Slot>>, SystemTime),
}

impl Mark {
    /// The time its clock has moved since this mark; never negative.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        match &self.0 {
            Point::Host(at) => at.elapsed(),
            #[cfg(any(test, debug_assertions))]
            Point::Fake(slot, at) => fake::lock(slot).now.duration_since(*at).unwrap_or_default(),
        }
    }
}

/// A bound on a wait, taken on a [`Clock`] and measured on it: what an
/// `Instant::now() + budget` is on the host, on the run's clock instead, so a
/// case moves a fake past a bound and never waits for one.
#[derive(Clone, Debug)]
pub struct Deadline {
    from: Mark,
    budget: Duration,
}

impl Deadline {
    /// What is left of the budget; zero once it has passed.
    #[must_use]
    pub fn left(&self) -> Duration {
        self.budget.saturating_sub(self.from.elapsed())
    }

    /// Whether the budget is spent.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.left().is_zero()
    }
}

/// The host's monotonic clock, read in this module alone.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock: every other reader takes a run's `Clock`"
)]
fn host_instant() -> std::time::Instant {
    std::time::Instant::now()
}

/// The host's wall clock, read in this module alone.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock: every other reader takes a run's `Clock`"
)]
fn host_wall() -> SystemTime {
    SystemTime::now()
}

/// The host's clock for a CASE that measures real time or dates a real file.
/// COMPILED INTO DEBUG BUILDS ALONE, so a production reader of it fails the
/// release check rather than slipping past the clippy ban on the std names.
#[cfg(any(test, debug_assertions))]
pub mod real {
    /// The host's monotonic clock.
    #[must_use]
    pub fn instant() -> std::time::Instant {
        super::host_instant()
    }

    /// The host's wall clock.
    #[must_use]
    pub fn wall() -> std::time::SystemTime {
        super::host_wall()
    }
}

/// Where a [`Clock`]'s time comes from.
#[derive(Clone, Debug, Default)]
enum Source {
    /// The host's clock.
    #[default]
    Host,
    /// A fake a case moves; compiled into debug builds alone, as every
    /// stand-in is.
    #[cfg(any(test, debug_assertions))]
    Fake(Arc<std::sync::Mutex<fake::Slot>>),
}

impl Clock {
    /// The host's clock.
    #[must_use]
    pub fn host() -> Self {
        Self::default()
    }

    /// A fake clock reading `at`: a hold or pause moves it by its duration and
    /// returns at once, and a bounded wait resolves on its event or when the
    /// fake passes its bound, whichever comes first.
    #[cfg(any(test, debug_assertions))]
    #[must_use]
    pub fn fake_at(at: SystemTime) -> Self {
        Self {
            source: Source::Fake(Arc::new(std::sync::Mutex::new(fake::Slot::at(at)))),
            held: Arc::default(),
        }
    }

    /// How many [`Clock::hold`]s this clock has served, for a case to assert a
    /// pause went through the clock without reading the clock itself
    /// (CLOUD-2789).
    #[must_use]
    pub fn held(&self) -> u32 {
        self.held.load(Ordering::Relaxed)
    }

    /// The wall clock.
    #[must_use]
    pub fn wall(&self) -> SystemTime {
        match &self.source {
            Source::Host => host_wall(),
            #[cfg(any(test, debug_assertions))]
            Source::Fake(slot) => fake::lock(slot).now,
        }
    }

    /// A point on this clock's monotonic face, measured by [`Mark::elapsed`]:
    /// the host's `Instant`, or a fake's reading. The clock hands out its own
    /// instant type, as `quanta`'s instance clock does, so an elapsed time a
    /// run measures is the run's.
    #[must_use]
    pub fn mark(&self) -> Mark {
        match &self.source {
            Source::Host => Mark(Point::Host(host_instant())),
            #[cfg(any(test, debug_assertions))]
            Source::Fake(slot) => Mark(Point::Fake(Arc::clone(slot), fake::lock(slot).now)),
        }
    }

    /// The wall clock in whole seconds since the epoch; `0` before it, so a
    /// time nobody can produce is recorded as one rather than refused.
    #[must_use]
    pub fn unix_seconds(&self) -> u64 {
        self.wall()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs())
    }

    /// `budget` from now, on this clock.
    #[must_use]
    pub fn deadline(&self, budget: Duration) -> Deadline {
        Deadline {
            from: self.mark(),
            budget,
        }
    }

    /// Wait `duration`.
    pub async fn pause_for(&self, duration: Duration) {
        match &self.source {
            Source::Host => pause_for(duration).await,
            #[cfg(any(test, debug_assertions))]
            Source::Fake(slot) => {
                let start = fake::lock(slot).now;
                fake::until(slot, start + duration).await;
            }
        }
    }

    /// `event`'s output, or `None` when `bound` passes first. The event is
    /// polled first, so one already ended is never reported as timed out.
    pub async fn within<F: std::future::Future>(
        &self,
        bound: Duration,
        event: F,
    ) -> Option<F::Output> {
        match &self.source {
            Source::Host => within(bound, event).await,
            #[cfg(any(test, debug_assertions))]
            Source::Fake(slot) => {
                let start = fake::lock(slot).now;
                fake::within(slot, start + bound, event).await
            }
        }
    }

    /// Wait `duration` on `runtime`, or on the thread where none could be
    /// built; counted in [`Clock::held`].
    pub fn hold(&self, duration: Duration, runtime: Option<&compio::runtime::Runtime>) {
        self.held.fetch_add(1, Ordering::Relaxed);
        match &self.source {
            Source::Host => hold(duration, runtime),
            #[cfg(any(test, debug_assertions))]
            Source::Fake(slot) => {
                let to = fake::lock(slot).now + duration;
                fake::move_to(slot, to);
            }
        }
    }

    /// Move a fake clock forward by `by`, waking every wait it passed.
    /// `false`, moving nothing, on the host's clock.
    #[cfg(any(test, debug_assertions))]
    #[must_use = "`false` means this is the host's clock and nothing moved"]
    pub fn advance(&self, by: Duration) -> bool {
        match &self.source {
            Source::Host => false,
            Source::Fake(slot) => {
                let to = fake::lock(slot).now + by;
                fake::move_to(slot, to);
                true
            }
        }
    }

    /// Set a fake clock to read `at`, waking every wait it reaches; a case
    /// reading a cache at a chosen instant. `false`, moving nothing, on the
    /// host's clock.
    #[cfg(any(test, debug_assertions))]
    #[must_use = "`false` means this is the host's clock and nothing moved"]
    pub fn set(&self, at: SystemTime) -> bool {
        match &self.source {
            Source::Host => false,
            Source::Fake(slot) => {
                fake::move_to(slot, at);
                true
            }
        }
    }
}

/// Wait `duration` on the current compio runtime, on the host's clock.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock's wait, for the caller's `duration`: every other crate forbids its own timer"
)]
pub async fn pause_for(duration: Duration) {
    compio::time::sleep(duration).await;
}

/// `event`'s output, or `None` when `bound` passes first on the host's clock.
/// The event is polled first, so one already ended is never reported as
/// timed out.
#[expect(
    clippy::disallowed_methods,
    reason = "the one bounded wait, at the caller's `bound`: every other crate forbids its own timer"
)]
pub async fn within<F: std::future::Future>(bound: Duration, event: F) -> Option<F::Output> {
    compio::time::timeout(bound, event).await.ok()
}

/// Wait `duration` on `runtime`, or on the thread where none could be built,
/// on the host's clock.
#[expect(
    clippy::disallowed_methods,
    reason = "the one clock's hold, for the caller's `duration`: a thread's sleep only where no runtime could be built"
)]
pub fn hold(duration: Duration, runtime: Option<&compio::runtime::Runtime>) {
    match runtime {
        Some(runtime) => runtime.block_on(pause_for(duration)),
        None => std::thread::sleep(duration),
    }
}

/// THE FAKE CLOCK (AU6, AU30): time a case moves, never waits on, held by the
/// [`Clock`] the case owns. A reader on another thread or a resumed compio task
/// reads the same instant through the clock's clones.
#[cfg(any(test, debug_assertions))]
mod fake {
    use std::time::SystemTime;

    /// The fake's instant and the bounded waits parked on it.
    #[derive(Debug)]
    pub(super) struct Slot {
        pub(super) now: SystemTime,
        parked: Vec<(SystemTime, std::task::Waker)>,
    }

    impl Slot {
        pub(super) const fn at(now: SystemTime) -> Self {
            Self {
                now,
                parked: Vec::new(),
            }
        }

        /// Take every wait due at the instant now read.
        fn due(&mut self) -> Vec<(SystemTime, std::task::Waker)> {
            let now = self.now;
            let (due, waiting): (Vec<_>, Vec<_>) =
                self.parked.drain(..).partition(|(at, _)| *at <= now);
            self.parked = waiting;
            due
        }
    }

    pub(super) fn lock(slot: &std::sync::Mutex<Slot>) -> std::sync::MutexGuard<'_, Slot> {
        slot.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Set the fake to `to`, waking every wait it reached.
    pub(super) fn move_to(slot: &std::sync::Mutex<Slot>, to: SystemTime) {
        let woken = {
            let mut held = lock(slot);
            held.now = to;
            held.due()
        };
        for (_, waker) in woken {
            waker.wake();
        }
    }

    /// Park `waker` until the fake reaches `deadline`, then MOVE THE FAKE TO
    /// THE EARLIEST PARKED DEADLINE, waking only what is due there: a waiting
    /// process has nothing else to do, so time passes to the next timer, and
    /// timers fire in deadline order as the host's do. `true` where `deadline`
    /// has already passed.
    fn park(slot: &std::sync::Mutex<Slot>, deadline: SystemTime, waker: &std::task::Waker) -> bool {
        let woken = {
            let mut held = lock(slot);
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
            held.due()
        };
        for (_, waker) in woken {
            waker.wake();
        }
        false
    }

    /// Wait until the fake reaches `deadline`.
    pub(super) async fn until(slot: &std::sync::Mutex<Slot>, deadline: SystemTime) {
        std::future::poll_fn(|context| {
            if park(slot, deadline, context.waker()) {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        })
        .await;
    }

    /// `event`'s output, or `None` once the fake reaches `deadline` first.
    /// The event is polled first, as the host's bounded wait polls it.
    pub(super) async fn within<F: std::future::Future>(
        slot: &std::sync::Mutex<Slot>,
        deadline: SystemTime,
        event: F,
    ) -> Option<F::Output> {
        let mut event = std::pin::pin!(event);
        std::future::poll_fn(|context| {
            if let std::task::Poll::Ready(out) = event.as_mut().poll(context) {
                return std::task::Poll::Ready(Some(out));
            }
            if park(slot, deadline, context.waker()) {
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
    use super::Clock;
    use std::time::{Duration, SystemTime};

    const STEP: Duration = Duration::from_millis(5);
    /// A bound no scenario reaches, on the host's clock or a fake's.
    const FAR: Duration = Duration::from_secs(3_600);

    /// What each timed wait answers, as a reader of it sees: whether the
    /// clock moved by at least the wait, and which side of a bound won.
    fn scenario(clock: &Clock, runtime: &compio::runtime::Runtime) -> String {
        let before = clock.wall();
        let mark = clock.mark();
        let (near, far) = (clock.deadline(STEP), clock.deadline(FAR));
        clock.hold(STEP, Some(runtime));
        let held = clock.wall().duration_since(before).unwrap_or_default() >= STEP;
        let measured = mark.elapsed() >= STEP;
        let bounded = near.passed() && near.left().is_zero();
        let ahead = !far.passed() && far.left() <= FAR.saturating_sub(STEP);
        let ready = runtime.block_on(clock.within(STEP, async { 1 })) == Some(1);
        let outrun = runtime
            .block_on(clock.within(STEP, clock.pause_for(STEP * 10)))
            .is_none();
        let before = clock.wall();
        runtime.block_on(clock.pause_for(STEP));
        let paused = clock.wall().duration_since(before).unwrap_or_default() >= STEP;
        [
            ("a hold moves the clock by its duration", held),
            ("an event already done wins its bound", ready),
            ("a bound shorter than a pause wins over it", outrun),
            ("a pause moves the clock by its duration", paused),
            ("a mark taken before a hold measures it", measured),
            ("a deadline as long as the hold has passed", bounded),
            ("a longer deadline has not passed", ahead),
        ]
        .map(|(answer, holds)| format!("{answer}: {holds}"))
        .join("\n")
    }

    // CONTRACT: clock_fake
    /// THE FAKE CLOCK ANSWERS AS THE HOST'S DOES (AU6): the same waits, run on
    /// the host's clock and on a fake one, give the same answers: a hold and a
    /// pause move the clock by their duration, an event already done wins its
    /// bound, a bound shorter than a pause wins over it, a mark taken before a
    /// hold measures at least the hold, and a deadline as long as the hold has
    /// passed after it where a longer one has not.
    ///
    /// Fails by: the fake moving time without the wait (a hold that returns
    /// with the clock unmoved), firing timers out of deadline order (the
    /// pause winning over the shorter bound), or a fake mark measured on the
    /// host's monotonic clock.
    #[test]
    fn the_fake_clock_answers_as_the_host_clock_does() {
        let runtime = compio::runtime::Runtime::new().expect("a runtime");
        let real = scenario(&Clock::host(), &runtime);
        let fake = scenario(
            &Clock::fake_at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000)),
            &runtime,
        );
        assert_eq!(fake, real, "the fake clock answers as the host's does");
        // THE RECORDED BASE: what the host's clock answered, committed as
        // `batten_ambient__clock__tests__the_fake_clock_answers_as_the_host_clock_does.snap`.
        insta::assert_snapshot!(real);
    }

    /// A RUN'S CLOCK IS ITS OWN (AU30): moving one fake, or holding on it,
    /// moves and counts nothing on another, while a clone is the same clock.
    ///
    /// Fails by: a fake or a hold count kept for the process, shared by every
    /// clock.
    #[test]
    fn a_runs_clock_is_its_own() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let (mine, other) = (Clock::fake_at(at), Clock::fake_at(at));
        let clone = mine.clone();
        mine.hold(STEP, None);
        assert!(mine.advance(STEP), "a fake moves");
        assert_eq!(clone.wall(), at + STEP * 2, "a clone is the same clock");
        assert_eq!(clone.held(), 1, "a clone counts the same holds");
        assert_eq!(other.wall(), at, "another clock is unmoved");
        assert_eq!(other.held(), 0, "another clock counts none of them");
        assert!(
            !Clock::host().advance(STEP),
            "the host's clock is never moved"
        );
    }
}
