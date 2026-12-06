//! The engine's one stop seam: named stop points, held on demand by a
//! conformance case (CLOUD-3043).
//!
//! A case stops the engine at a named point the way the fixture's unit program
//! stops a lap at a unit: the process that reaches the point named by [`STOP`]
//! writes its pid to the [`REPORT`] fifo and blocks reading the [`GO`] fifo
//! until the case releases or kills it.
//!
//! DEBUG BUILDS ONLY, as `BATTEN_SCHEME_RAISE` is: a release build compiles
//! [`at`] to nothing, so no shipped binary reads the variables or can be held.
//! A point missing from [`POINTS`] panics a debug build, so the table stays the
//! one list of where the engine can stop.

/// The point to hold at, one of [`POINTS`].
pub const STOP: &str = "BATTEN_CONFORMANCE_STOP";

/// The fifo the holding process writes its pid to.
pub const REPORT: &str = "BATTEN_CONFORMANCE_REPORT";

/// The fifo the holding process blocks on until a case releases it.
pub const GO: &str = "BATTEN_CONFORMANCE_GO";

/// Every point the engine can stop at, with where it sits.
pub const POINTS: &[(&str, &str)] = &[
    (
        "W1",
        "a lock-wait helper, after the waiter spawned it and before it opens the lock",
    ),
    (
        "R1",
        "the lap entry's retention pass, after its `wait retention` entry is recorded",
    ),
];

/// Hold here when [`STOP`] names `point` in a debug build; return at once
/// otherwise.
///
/// A fifo that does not open releases the hold rather than hanging a process
/// no case is watching: the seam is an instrument, never a gate.
///
/// # Panics
///
/// In a debug build, on a `point` missing from [`POINTS`].
#[inline]
pub fn at(point: &str) {
    #[cfg(debug_assertions)]
    {
        assert!(
            POINTS.iter().any(|(id, _)| *id == point),
            "stop point {point} is not in batten_facts::stop::POINTS"
        );
        if std::env::var_os(STOP).is_none_or(|named| named != point) {
            return;
        }
        let (Some(report), Some(go)) = (std::env::var_os(REPORT), std::env::var_os(GO)) else {
            return;
        };
        if let Ok(mut fifo) = std::fs::OpenOptions::new().write(true).open(&report) {
            use std::io::Write as _;
            let _ = writeln!(fifo, "{}", std::process::id());
        }
        if let Ok(mut fifo) = std::fs::File::open(&go) {
            use std::io::Read as _;
            let mut released = [0_u8; 1];
            let _ = fifo.read(&mut released);
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = point;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every point is named once.
    #[test]
    fn every_point_is_named_once() {
        let mut ids: Vec<&str> = POINTS.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before);
    }

    /// With nothing named, a point returns at once.
    #[test]
    fn an_unnamed_point_returns() {
        at("W1");
    }

    /// A point outside the table is refused in a debug build.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "is not in batten_facts::stop::POINTS")]
    fn a_point_outside_the_table_panics_a_debug_build() {
        at("not-a-point");
    }

    /// A RELEASE BUILD IGNORES THE SEAM: a point outside the table returns,
    /// where a debug build would panic, because a release `at` reads nothing.
    #[cfg(not(debug_assertions))]
    #[test]
    fn a_release_build_ignores_the_seam() {
        at("not-a-point");
    }
}
