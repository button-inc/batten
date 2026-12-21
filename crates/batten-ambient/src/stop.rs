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
        "receipt-close",
        "a step's run, after its receipt is durable and before its record closes",
    ),
    (
        "U1",
        "the `n`th receipt a drain pushed, across a run's processes, after it is marked exported",
    ),
];

/// The point at which [`fail`] returns an error, one of [`POINTS`].
pub const FAIL: &str = "BATTEN_CONFORMANCE_FAIL";

/// The file [`nth`] counts a run's calls in, one byte appended per call.
pub const COUNT: &str = "BATTEN_CONFORMANCE_COUNT";

/// The call [`nth`] holds at, counted from 1 (conformance X14's `n`).
pub const NTH: &str = "BATTEN_CONFORMANCE_N";

/// Count one call of `point` and hold, as [`at`] does, at the [`NTH`] one.
///
/// THE COUNT SPANS THE RUN'S PROCESSES: each call appends a byte to the
/// [`COUNT`] file with `O_APPEND`, so the file's length after the append is
/// this call's number, whatever process made it. Debug builds only.
///
/// # Panics
///
/// In a debug build, on a `point` missing from [`POINTS`].
#[inline]
pub fn nth(point: &str) {
    #[cfg(debug_assertions)]
    {
        let stop = ARMED_NTH.lock().ok().and_then(|mut armed| {
            let (named, target, seen) = armed.as_mut()?;
            (named == point).then(|| {
                *seen += 1;
                *seen == *target
            })
        });
        if let Some(stop) = stop {
            if stop {
                std::panic::panic_any(Stopped(point.to_owned()));
            }
            return;
        }
        if crate::host::var_os(STOP).is_none_or(|named| named != point) {
            return;
        }
        let (Some(count), Some(target)) = (crate::host::var_os(COUNT), crate::host::var(NTH))
        else {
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
        if appended.is_err() {
            return;
        }
        if std::fs::metadata(count).is_ok_and(|meta| meta.len() == target) {
            held_by_env(point);
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = point;
    }
}

/// The counted point a library caller armed in this process ([`arm_nth`]):
/// the point, the call to stop at, and the calls seen so far.
#[cfg(debug_assertions)]
static ARMED_NTH: std::sync::Mutex<Option<(String, u64, u64)>> = std::sync::Mutex::new(None);

/// Arm [`nth`]`(point)` in this process to unwind with [`Stopped`] at its
/// `target`th call (conformance X14, in process): the counted twin of [`arm`].
/// A `target` no run reaches counts without stopping, and [`seen`] answers
/// how many calls were made. `None` disarms.
#[cfg(debug_assertions)]
pub fn arm_nth(armed: Option<(&str, u64)>) {
    watch();
    clear();
    if let Ok(mut held) = ARMED_NTH.lock() {
        *held = armed.map(|(point, target)| (point.to_owned(), target, 0));
    }
}

/// How many calls the point [`arm_nth`] armed has seen; 0 when none is armed.
#[cfg(debug_assertions)]
#[must_use]
pub fn seen() -> u64 {
    ARMED_NTH
        .lock()
        .ok()
        .and_then(|held| held.as_ref().map(|(_, _, seen)| *seen))
        .unwrap_or(0)
}

/// The point a library caller armed in this process ([`arm`]), if any.
#[cfg(debug_assertions)]
static ARMED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// What [`at`] unwinds with at the point a library caller [`arm`]ed: the
/// in-process stop, caught where the caller ran the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped(pub String);

/// Arm `point` in this process: the next [`at`] there unwinds with
/// [`Stopped`], leaving exactly what a kill there would (CLOUD-2904, the
/// testing trophy). A case reaches its point by a library call and catches
/// the unwind, where a spawned lap was killed by signal. The process's, never
/// a thread's (CLOUD-3135); nextest runs one case to a process. `None`
/// disarms.
#[cfg(debug_assertions)]
pub fn arm(point: Option<&str>) {
    watch();
    clear();
    if let Ok(mut armed) = ARMED.lock() {
        *armed = point.map(str::to_owned);
    }
}

// PROCESS-WIDE: filled by the panic hook, which `std::panic::set_hook` makes the process's
/// A stop raised on ANY thread of this process that its caller has not
/// re-raised yet (CLOUD-2904, the trophy): a kill ends every thread at once,
/// so an in-process stop on a worker the caller never joins (a publish drain,
/// a reactor task) must still end the caller. Filled by the panic hook
/// [`watch`] installs, read by [`pending`], taken by [`reraise`].
#[cfg(debug_assertions)]
static RAISED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Install, once, a panic hook that records every [`Stopped`] unwind in
/// [`RAISED`] before the previous hook runs. Every arming calls it, so a
/// process that arms nothing keeps its own hook untouched.
#[cfg(debug_assertions)]
fn watch() {
    // PROCESS-WIDE: installs the panic hook once, and the panic hook is the process's
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let Some(Stopped(point)) = info.payload().downcast_ref::<Stopped>() {
                if let Ok(mut raised) = RAISED.lock() {
                    *raised = Some(point.clone());
                }
                return;
            }
            previous(info);
        }));
    });
}

/// Stop the calling run here as a kill would (a fake's own stop, such as an
/// in-memory host's held reply): recorded for [`reraise`], then unwound.
///
/// # Panics
///
/// Always: the unwind is the stop.
#[cfg(debug_assertions)]
pub fn raise(point: &str) -> ! {
    watch();
    std::panic::panic_any(Stopped(point.to_owned()))
}

/// Whether a stop was raised on some thread and not yet re-raised.
#[cfg(debug_assertions)]
#[must_use]
pub fn pending() -> bool {
    RAISED.lock().is_ok_and(|raised| raised.is_some())
}

/// Forget a raised stop: its unwind already reached the caller directly, so
/// it must not be raised a second time on the next run.
#[cfg(debug_assertions)]
pub fn clear() {
    if let Ok(mut raised) = RAISED.lock() {
        *raised = None;
    }
}

/// Unwind with the stop some thread raised, if one is pending: the caller
/// that ran the work ends as the killed process did.
#[cfg(debug_assertions)]
pub fn reraise() {
    let point = RAISED.lock().ok().and_then(|mut raised| raised.take());
    if let Some(point) = point {
        std::panic::panic_any(Stopped(point));
    }
}

/// A point a library caller armed to HOLD at ([`arm_hold`]): the point, whether
/// a run reached it, and whether the caller released it.
#[cfg(debug_assertions)]
static HOLD: std::sync::Mutex<Option<(String, bool, bool)>> = std::sync::Mutex::new(None);

/// Wakes [`await_held`] when the run reaches the point, and the run when the
/// caller [`release`]s it.
#[cfg(debug_assertions)]
static HOLD_MOVED: std::sync::Condvar = std::sync::Condvar::new();

/// Arm `point` in this process to HOLD the first run that reaches it until
/// [`release`] (CLOUD-2904, the testing trophy): the in-process twin of the
/// fifo hold a spawned run took under [`STOP`], for a case whose subject is
/// what happens WHILE a run waits there (X6's drain publishing beside a held
/// unit), not what a kill there leaves. `None` disarms.
#[cfg(debug_assertions)]
pub fn arm_hold(point: Option<&str>) {
    watch();
    if let Ok(mut held) = HOLD.lock() {
        *held = point.map(|point| (point.to_owned(), false, false));
    }
    HOLD_MOVED.notify_all();
}

/// Block until the run reaches the point [`arm_hold`] armed.
#[cfg(debug_assertions)]
pub fn await_held() {
    let Ok(mut held) = HOLD.lock() else {
        return;
    };
    while held.as_ref().is_some_and(|(_, reached, _)| !reached) {
        let Ok(next) = HOLD_MOVED.wait(held) else {
            return;
        };
        held = next;
    }
}

/// Let the run held at the armed point go on, and disarm it.
#[cfg(debug_assertions)]
pub fn release() {
    if let Ok(mut held) = HOLD.lock()
        && let Some((_, _, released)) = held.as_mut()
    {
        *released = true;
    }
    HOLD_MOVED.notify_all();
}

/// Hold the calling run at `point` while [`arm_hold`] names it, until
/// [`release`]; a point armed elsewhere, or none, returns at once.
#[cfg(debug_assertions)]
fn hold_if_armed(point: &str) {
    let Ok(mut held) = HOLD.lock() else {
        return;
    };
    match held.as_mut() {
        Some((named, reached, _)) if named == point && !*reached => *reached = true,
        _ => return,
    }
    HOLD_MOVED.notify_all();
    while held.as_ref().is_some_and(|(_, _, released)| !released) {
        let Ok(next) = HOLD_MOVED.wait(held) else {
            return;
        };
        held = next;
    }
    *held = None;
}

/// Hold here when [`STOP`] names `point` in a debug build; return at once
/// otherwise. Where a library caller [`arm`]ed `point`, unwind with
/// [`Stopped`] instead.
///
/// A fifo that does not open releases the hold rather than hanging a process
/// no case is watching: the seam is an instrument, never a gate.
///
/// # Panics
///
/// In a debug build, on a `point` missing from [`POINTS`], or with
/// [`Stopped`] at the point [`arm`] named.
#[inline]
pub fn at(point: &str) {
    #[cfg(debug_assertions)]
    {
        assert!(
            POINTS.iter().any(|(id, _)| *id == point) || point.starts_with("stage "),
            "stop point {point} is not in crate::stop::POINTS"
        );
        let armed = ARMED
            .lock()
            .is_ok_and(|armed| armed.as_deref() == Some(point));
        if armed {
            arm(None);
            std::panic::panic_any(Stopped(point.to_owned()));
        }
        hold_if_armed(point);
        // A COUNTED STOP OWNS ITS POINT (17 Dec, the lap contract at the
        // second K18): with [`NTH`] set, only [`nth`]'s count holds, so a site
        // calling both never holds at the first visit too.
        if crate::host::var_os(NTH).is_some() {
            return;
        }
        held_by_env(point);
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = point;
    }
}

/// Hold at `point` when [`STOP`] names it: report this pid on [`REPORT`],
/// then wait for a byte on [`GO`].
#[cfg(debug_assertions)]
fn held_by_env(point: &str) {
    {
        if crate::host::var_os(STOP).is_none_or(|named| named != point) {
            return;
        }
        let (Some(report), Some(go)) = (crate::host::var_os(REPORT), crate::host::var_os(GO))
        else {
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
pub fn fail(point: &str) -> std::io::Result<()> {
    #[cfg(debug_assertions)]
    {
        assert!(
            POINTS.iter().any(|(id, _)| *id == point),
            "stop point {point} is not in crate::stop::POINTS"
        );
        if crate::host::var_os(FAIL).is_some_and(|named| named == point) {
            return Err(std::io::Error::other(format!(
                "conformance fail at {point}"
            )));
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = point;
    }
    Ok(())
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
    #[should_panic(expected = "is not in crate::stop::POINTS")]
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

    /// With nothing named, a fail point answers `Ok`.
    #[test]
    fn an_unnamed_fail_point_is_ok() {
        assert!(fail("K3").is_ok());
    }

    /// A RELEASE BUILD NEVER FAILS: a fail point outside the table answers
    /// `Ok`, where a debug build would panic, because a release `fail` reads
    /// nothing.
    #[cfg(not(debug_assertions))]
    #[test]
    fn a_release_build_never_fails() {
        assert!(fail("not-a-point").is_ok());
    }
}
