//! Where one run stops: the value a conformance case arms and hands its run
//! (CLOUD-2904 AU30), and what the run's threads record on it. The points, and
//! the calls that visit them, are [`crate::stop`]'s.

use std::sync::{Arc, Condvar, Mutex};

/// Where one run stops, carried by its
/// [`HostEnv`](crate::host::HostEnv) and shared by every clone of
/// it, so whichever of the run's threads reaches the point stops that run and no
/// other (CLOUD-2904 AU30). The default stops nowhere.
#[derive(Clone, Default)]
pub struct Stops(Option<Arc<Armed>>);

/// One armed stop: what it does, and how far the run has come to it.
struct Armed {
    plan: Plan,
    progress: Mutex<Progress>,
    /// Wakes [`Stops::await_held`] when the run reaches a held point, and the
    /// run when the caller [`Stops::release`]s it.
    moved: Condvar,
}

/// What an armed stop does.
enum Plan {
    /// Unwind at the first visit to the point.
    At(String),
    /// Unwind at the `u64`th counted visit to the point.
    Nth(String, u64),
    /// Hold the first run to reach the point until it is released.
    Hold(String),
    /// Stop only where the caller says ([`Stops::raise`]).
    Raised,
}

/// How far a run has come to its stop.
#[derive(Default)]
struct Progress {
    /// Calls of a counted point.
    seen: u64,
    /// Whether an uncounted point was reached: it stops or holds once.
    reached: bool,
    released: bool,
    /// The stop reached and not yet cleared by the run's caller.
    raised: Option<String>,
}

/// What a run unwinds with at its armed point: the in-process stop, caught
/// where the caller ran the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped(pub String);

impl std::fmt::Debug for Stops {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let armed = self.0.as_deref().map(|armed| match &armed.plan {
            Plan::At(point) => format!("at {point}"),
            Plan::Nth(point, visit) => format!("at {point}, visit {visit}"),
            Plan::Hold(point) => format!("hold at {point}"),
            Plan::Raised => String::from("raised"),
        });
        f.debug_tuple("Stops").field(&armed).finish()
    }
}

/// Two environments stop alike when they share one armed stop, or neither has
/// one.
impl PartialEq for Stops {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(one), Some(two)) => Arc::ptr_eq(one, two),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        }
    }
}

impl Eq for Stops {}

impl Stops {
    /// Stops nowhere, in a `const` context.
    #[must_use]
    pub const fn none() -> Self {
        Self(None)
    }

    fn armed(plan: Plan) -> Self {
        quiet();
        Self(Some(Arc::new(Armed {
            plan,
            progress: Mutex::default(),
            moved: Condvar::new(),
        })))
    }

    /// Unwind with [`Stopped`] at the run's first visit to `point`, leaving
    /// exactly what a kill there would (CLOUD-2904, the testing trophy).
    #[must_use]
    pub fn at(point: &str) -> Self {
        Self::armed(Plan::At(point.to_owned()))
    }

    /// Unwind at the `target`th counted visit to `point` (conformance X14). A `target`
    /// no run reaches counts without stopping, and [`Stops::seen`] answers.
    #[must_use]
    pub fn at_nth(point: &str, target: u64) -> Self {
        Self::armed(Plan::Nth(point.to_owned(), target))
    }

    /// Hold the first run to reach `point` until [`Stops::release`]: the
    /// in-process twin of the fifo hold a spawned run takes under
    /// [`crate::stop::STOP`], for
    /// a case whose subject is what happens WHILE a run waits there (X6).
    #[must_use]
    pub fn holding(point: &str) -> Self {
        Self::armed(Plan::Hold(point.to_owned()))
    }

    /// Stop only where the caller [`Stops::raise`]s: a fake's own stop, such as
    /// an in-memory host's held reply.
    #[must_use]
    pub fn raised_by_a_fake() -> Self {
        Self::armed(Plan::Raised)
    }

    /// How many counted visits the run has made.
    #[must_use]
    pub fn seen(&self) -> u64 {
        self.progress().map_or(0, |progress| progress.seen)
    }

    /// Whether some thread of the run stopped and its caller has not
    /// [`Stops::clear`]ed it.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.progress()
            .is_some_and(|progress| progress.raised.is_some())
    }

    /// Stop the run here as a kill would: recorded for [`Stops::reraise`], then
    /// unwound.
    ///
    /// # Panics
    ///
    /// Always: the unwind is the stop.
    pub fn raise(&self, point: &str) -> ! {
        if let Some(mut progress) = self.progress() {
            progress.raised = Some(point.to_owned());
        }
        std::panic::panic_any(Stopped(point.to_owned()))
    }

    /// Unwind with the stop some thread of the run raised, if one is pending: a
    /// kill ends every thread at once, so a stop on a worker the caller never
    /// joins (a publish drain, a reactor task) still ends the caller.
    ///
    /// IT STAYS RAISED until the run's own caller [`Stops::clear`]s it: a graph
    /// re-raises on its lap's gate thread, and the lap must still find the stop
    /// when that thread ends without an answer.
    ///
    /// # Panics
    ///
    /// When a stop is pending.
    pub fn reraise(&self) {
        let point = self.progress().and_then(|progress| progress.raised.clone());
        if let Some(point) = point {
            std::panic::panic_any(Stopped(point));
        }
    }

    /// Forget a raised stop: its unwind already reached the caller, so it must
    /// not end that caller's next run too.
    pub fn clear(&self) {
        if let Some(mut progress) = self.progress() {
            progress.raised = None;
        }
    }

    /// Block until the run reaches the point [`Stops::holding`] named.
    pub fn await_held(&self) {
        self.wait_until(|progress| progress.reached);
    }

    /// Let the run held at its point go on.
    pub fn release(&self) {
        if let Some(mut progress) = self.progress() {
            progress.released = true;
        }
        self.wake();
    }

    fn progress(&self) -> Option<std::sync::MutexGuard<'_, Progress>> {
        self.0.as_ref()?.progress.lock().ok()
    }

    fn wake(&self) {
        if let Some(armed) = &self.0 {
            armed.moved.notify_all();
        }
    }

    fn wait_until(&self, reached: impl Fn(&Progress) -> bool) {
        if let Some(armed) = &self.0
            && let Ok(progress) = armed.progress.lock()
        {
            drop(
                armed
                    .moved
                    .wait_while(progress, |progress| !reached(progress)),
            );
        }
    }

    /// The run visited `point`.
    #[cfg(debug_assertions)]
    pub(crate) fn reached(&self, point: &str) {
        match self.0.as_deref().map(|armed| &armed.plan) {
            Some(Plan::At(named)) if named == point && self.first() => self.raise(point),
            Some(Plan::Hold(named)) if named == point && self.first() => {
                self.wake();
                self.wait_until(|progress| progress.released);
            }
            Some(Plan::At(_) | Plan::Hold(_) | Plan::Nth(..) | Plan::Raised) | None => {}
        }
    }

    /// Whether this is the first visit to the armed point: a point stops or
    /// holds one visit, and a later one goes on.
    #[cfg(debug_assertions)]
    fn first(&self) -> bool {
        self.progress()
            .is_some_and(|mut progress| !std::mem::replace(&mut progress.reached, true))
    }

    /// The run visited `point`, counted: whether this value counts it.
    #[cfg(debug_assertions)]
    pub(crate) fn counted(&self, point: &str) -> bool {
        let Some(Plan::Nth(named, target)) = self.0.as_deref().map(|armed| &armed.plan) else {
            return false;
        };
        if named != point {
            return false;
        }
        let call = self.progress().map_or(0, |mut progress| {
            progress.seen += 1;
            progress.seen
        });
        if call == *target {
            self.raise(point);
        }
        true
    }
}

/// Say nothing for a [`Stopped`] unwind, which is an answer and not a failure;
/// every other panic keeps the hook it had. Installed by the first armed stop,
/// so a process that arms none keeps its own hook untouched.
fn quiet() {
    // PROCESS-WIDE: installs the panic hook once, and the panic hook is the process's
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !info.payload().is::<Stopped>() {
                previous(info);
            }
        }));
    });
}
