//! The lowest free space a run's disk watchers have read (CLOUD-2789).
//!
//! A leaf, so a reader of the mark (`land`, judging a gate that may have died
//! of a full disk) does not depend on the watcher that writes it, and through
//! it on the collector and the forge.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The lowest free space, in MiB, any watcher of ONE RUN has read since the
/// last [`LowWater::reset`]. A value the run carries (CLOUD-2904 AU30), so two
/// runs in one process never judge a gate by each other's volume; a clone is
/// the same run's mark.
///
/// MEASURED, NEVER INFERRED FROM TEXT (#1276). A gate's failure was classified
/// disk-full by matching `No space left on device` in its log, and on #1276 that
/// phrase sat inside a mutant's diff while this watcher had read gigabytes free.
/// Whether the volume filled is what this reading answers; the log is not asked.
#[derive(Debug, Clone)]
pub struct LowWater(Arc<AtomicU64>);

/// The mark of a window nothing was read in.
const UNREAD: u64 = u64::MAX;

impl Default for LowWater {
    fn default() -> Self {
        Self(Arc::new(AtomicU64::new(UNREAD)))
    }
}

impl LowWater {
    /// Start a new measurement window: the gate about to run is judged by what
    /// is read from here on.
    pub fn reset(&self) {
        self.0.store(UNREAD, Ordering::Release);
    }

    /// The lowest free space read since [`LowWater::reset`], or `None` where no
    /// watcher read the volume in the window, which decides nothing about it.
    #[must_use]
    pub fn read(&self) -> Option<u64> {
        Some(self.0.load(Ordering::Acquire)).filter(|low| *low != UNREAD)
    }

    /// Record one reading against the window.
    pub fn observe(&self, free_mb: u64) {
        self.0.fetch_min(free_mb, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::LowWater;

    #[test]
    fn a_mark_is_the_lowest_reading_of_its_own_window() {
        let mark = LowWater::default();
        assert_eq!(mark.read(), None, "nothing was read");
        mark.observe(7);
        mark.observe(9);
        assert_eq!(mark.read(), Some(7));
        mark.reset();
        assert_eq!(mark.read(), None, "a reset opens an empty window");
    }

    #[test]
    fn two_runs_keep_two_marks_and_a_clone_is_the_same_runs() {
        let (one, other) = (LowWater::default(), LowWater::default());
        one.clone().observe(3);
        assert_eq!((one.read(), other.read()), (Some(3), None));
    }
}
