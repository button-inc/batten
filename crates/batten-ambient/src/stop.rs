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

use crate::host::HostEnv;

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
    (
        "K2",
        "a step's start record, its base found and the record not yet written",
    ),
    (
        "K6",
        "a step's run, its start record written owed and its unit not yet run",
    ),
    (
        "K3",
        "a unit store `put`, its row written and its transaction not yet committed",
    ),
    (
        "K13",
        "a unit store `put_many`, its rows written and its transaction not yet committed",
    ),
    ("K14", "a retention pass, between the groups it removes"),
    (
        "K18",
        "a step's unit running, its child spawned and its exit not yet read",
    ),
    (
        "K15",
        "a slot publish, its pack built and its compare-and-swap not yet sent",
    ),
    (
        "F1",
        "a journaled step's fold of its passed cases, after its `wait fold` entry is recorded",
    ),
    (
        "WT1",
        "a lap's worktree provisioning, after its `wait worktree` entry is recorded",
    ),
    (
        "K17",
        "a worktree removal, its checkout removed and its admin entry not yet",
    ),
    (
        "P1",
        "a tee write whose stream would not take bytes, after its `wait output` entry is recorded",
    ),
    (
        "N1",
        "the `n`th unit store write of a run, across its processes, not yet committed",
    ),
    (
        "G1",
        "the `n`th repository open of a run, after `gix` answers and before its caller reads",
    ),
    (
        "receipt-close",
        "a step's run, after its receipt is durable and before its record closes",
    ),
    (
        "U1",
        "the `n`th receipt a drain pushed, across a run's processes, after it is marked exported",
    ),
    (
        "J1",
        "the `n`th pass a journaled run read from its suite's output, its pending file named",
    ),
];

/// The point at which [`fail`] returns an error, one of [`POINTS`].
pub const FAIL: &str = "BATTEN_CONFORMANCE_FAIL";

/// The file [`nth`] counts a run's calls in, one byte appended per call.
pub const COUNT: &str = "BATTEN_CONFORMANCE_COUNT";

/// The call [`nth`] holds at, counted from 1 (conformance X14's `n`).
pub const NTH: &str = "BATTEN_CONFORMANCE_N";

/// Stop or hold here when `env`'s run is armed at `point`, or its environment
/// names it in [`STOP`]; return at once otherwise.
///
/// A fifo that does not open releases the hold rather than hanging a process
/// no case is watching: the seam is an instrument, never a gate.
///
/// # Panics
///
/// In a debug build, on a `point` missing from [`POINTS`], or with
/// [`crate::stops::Stopped`] at the armed point.
#[inline]
pub fn at(env: &HostEnv, point: &str) {
    #[cfg(debug_assertions)]
    {
        assert!(
            POINTS.iter().any(|(id, _)| *id == point) || point.starts_with("stage "),
            "stop point {point} is not in crate::stop::POINTS"
        );
        env.stops().reached(point);
        // A COUNTED STOP OWNS ITS POINT (17 Dec, the lap contract at the
        // second K18): with [`NTH`] set, only [`nth`]'s count holds, so a site
        // calling both never holds at the first visit too.
        if env.var_os(NTH).is_none() {
            held_by_env(env, point);
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (env, point);
}

/// Count one call of `point` and stop, as [`at`] does, at the chosen one.
///
/// THE COUNT SPANS A SPAWNED RUN'S PROCESSES: each call appends a byte to the
/// [`COUNT`] file with `O_APPEND`, so the file's length after the append is
/// this call's number, whatever process made it. Debug builds only.
///
/// # Panics
///
/// In a debug build, with [`crate::stops::Stopped`] at the armed call.
#[inline]
pub fn nth(env: &HostEnv, point: &str) {
    #[cfg(debug_assertions)]
    {
        if env.stops().counted(point) || env.var_os(STOP).is_none_or(|named| named != point) {
            return;
        }
        let (Some(count), Some(target)) = (env.var_os(COUNT), env.var(NTH)) else {
            return;
        };
        let Ok(target) = target.parse::<u64>() else {
            return;
        };
        // One byte a visit, one `O_APPEND` write synced, so a held run's count
        // is never torn. Here, not through `batten_fsio`, which depends on
        // this crate.
        let count = std::path::Path::new(&count);
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(count)
            .and_then(|mut file| {
                std::io::Write::write_all(&mut file, b"\n")?;
                file.sync_all()
            });
        if appended.is_ok() && std::fs::metadata(count).is_ok_and(|meta| meta.len() == target) {
            held_by_env(env, point);
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (env, point);
}

/// Hold at `point` when [`STOP`] names it: report this pid on [`REPORT`],
/// then wait for a byte on [`GO`].
#[cfg(debug_assertions)]
fn held_by_env(env: &HostEnv, point: &str) {
    if env.var_os(STOP).is_none_or(|named| named != point) {
        return;
    }
    let (Some(report), Some(go)) = (env.var_os(REPORT), env.var_os(GO)) else {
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

/// Fail here when [`FAIL`] names `point` in a debug build: an I/O error the
/// caller propagates as its own (conformance X15's local I/O error, which no
/// fixture can make). `Ok(())` otherwise, and always in a release build.
/// A hold stays a hold: [`at`] never fails, and this never blocks.
///
/// # Errors
///
/// `conformance fail at <point>`, when [`FAIL`] names `point` in a debug build.
///
/// # Panics
///
/// In a debug build, on a `point` missing from [`POINTS`].
#[inline]
pub fn fail(env: &HostEnv, point: &str) -> std::io::Result<()> {
    #[cfg(debug_assertions)]
    {
        assert!(
            POINTS.iter().any(|(id, _)| *id == point),
            "stop point {point} is not in crate::stop::POINTS"
        );
        if env.var_os(FAIL).is_some_and(|named| named == point) {
            return Err(std::io::Error::other(format!(
                "conformance fail at {point}"
            )));
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (env, point);
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::stops::{Stopped, Stops};

    /// A sealed environment armed with `stops`: no variable of the host's
    /// names a stop.
    fn armed(stops: &Stops) -> HostEnv {
        HostEnv::default().sealed().with_stops(stops.clone())
    }

    /// The point `body` stopped at, if it did.
    fn stopped(body: impl FnOnce()) -> Option<String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(body))
            .err()
            .map(|why| why.downcast::<Stopped>().expect("a stop").0)
    }

    /// Every point is named once.
    #[test]
    fn every_point_is_named_once() {
        let mut ids: Vec<&str> = POINTS.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before);
    }

    /// Fails by: an armed stop reaching a run it was not handed to, passed at
    /// its own point, or taken at another; or a run's recovery stopped again.
    #[test]
    fn a_stop_ends_only_the_run_it_was_handed_to() {
        let stops = Stops::at("K2");
        let (run, beside) = (armed(&stops), armed(&Stops::default()));
        at(&beside, "K2");
        at(&run, "K6");
        assert_eq!(stopped(|| at(&run.clone(), "K2")).as_deref(), Some("K2"));
        assert!(stops.pending(), "recorded for the caller's own thread");
        at(&run, "K2");
        for thread in ["the gate's", "the lap's"] {
            assert_eq!(
                stopped(|| stops.reraise()).as_deref(),
                Some("K2"),
                "{thread} thread ends with it"
            );
        }
        stops.clear();
        assert!(!stops.pending(), "the caller took it");
        stops.reraise();
        at(&run, "K2");
    }

    /// Fails by: a counted stop taken at another call, by another point's
    /// calls, or by an uncounted visit; or its count lost.
    #[test]
    fn a_counted_stop_is_taken_at_its_call() {
        let stops = Stops::at_nth("N1", 2);
        let run = armed(&stops);
        nth(&run, "N1");
        nth(&run, "K18");
        at(&run, "N1");
        assert_eq!(stops.seen(), 1);
        assert_eq!(stopped(|| nth(&run, "N1")).as_deref(), Some("N1"));
        assert_eq!(stops.seen(), 2);
    }

    /// Fails by: a held run going on before its release, or a second run held
    /// at a point the first already took.
    #[test]
    fn a_held_run_waits_for_its_release() {
        let stops = Stops::holding("K6");
        let run = armed(&stops);
        let passed = std::sync::atomic::AtomicBool::new(false);
        let ((), before) = crate::thread::both(
            || {
                at(&run, "K6");
                passed.store(true, std::sync::atomic::Ordering::SeqCst);
            },
            || {
                stops.await_held();
                let before = passed.load(std::sync::atomic::Ordering::SeqCst);
                stops.release();
                before
            },
        );
        assert!(!before, "held until released");
        assert!(passed.load(std::sync::atomic::Ordering::SeqCst));
        at(&run, "K6");
    }

    /// Fails by: the environment's failure returned at another point, or not
    /// at its own.
    #[test]
    fn a_named_point_fails_alone() {
        let env = HostEnv::default().sealed().set(FAIL, "K3");
        fail(&env, "K13").expect("another point passes");
        assert_eq!(
            fail(&env, "K3")
                .expect_err("the named point fails")
                .to_string(),
            "conformance fail at K3"
        );
    }
}
