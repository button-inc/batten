//! The one background reactor (CLOUD-3135): a single OS thread, owned here,
//! driving one compio runtime that every process-lifetime wait runs on as a
//! task — a signal listener, a child's lifeline, a coalesced background pass.
//!
//! A wait is a task, never a thread of its own. Before this, each long-lived
//! listener spawned its own thread to block on its own kernel wait; now each
//! is a future on one runtime, and the process holds one thread for all of
//! them however many listeners it installs.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

/// A job: built on the reactor's thread, so its future need not be `Send`.
type Job = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()>>> + Send>;

// PROCESS-WIDE: the inbox of the process's one reactor thread
/// The reactor's inbox, started on first use.
static INBOX: OnceLock<Option<Sender<Job>>> = OnceLock::new();

/// Run the future `make` builds as a task on the reactor, detached: it lives
/// until it ends or the process does. `false` when no reactor could be
/// started, so nothing runs.
pub fn spawn<F>(make: impl FnOnce() -> F + Send + 'static) -> bool
where
    F: Future<Output = ()> + 'static,
{
    let Some(inbox) = INBOX.get_or_init(start) else {
        return false;
    };
    let job: Job = Box::new(move || Box::pin(make()));
    inbox.send(job).is_ok()
}

/// Run blocking `work` that no caller waits on (a reap of finished scratch, a
/// pipe drained to its end) on the reactor runtime's blocking pool, detached.
/// Never on the reactor's own thread, whose every wait it would stall; never a
/// thread of its own. `false` when no reactor could be started, so nothing
/// runs.
pub fn off_clock(work: impl FnOnce() + Send + 'static) -> bool {
    spawn(move || async move {
        let _ = compio::runtime::spawn_blocking(work).await;
    })
}

/// Start the reactor's thread: a compio runtime that takes each job off the
/// inbox on its blocking pool and spawns the job's future as a local task.
#[expect(
    clippy::disallowed_methods,
    reason = "the one owner of OS threads: the reactor is the one long-lived thread, ended with its `inbox`"
)]
fn start() -> Option<Sender<Job>> {
    let (inbox, jobs) = channel::<Job>();
    let (ready, started) = channel::<bool>();
    std::thread::Builder::new()
        .name("batten-reactor".to_owned())
        .spawn(move || {
            let Ok(runtime) = compio::runtime::Runtime::new() else {
                let _ = ready.send(false);
                return;
            };
            let _ = ready.send(true);
            let jobs = std::sync::Arc::new(std::sync::Mutex::new(jobs));
            runtime.block_on(async move {
                loop {
                    let next = std::sync::Arc::clone(&jobs);
                    let job = compio::runtime::spawn_blocking(move || {
                        next.lock().ok().and_then(|jobs| jobs.recv().ok())
                    })
                    .await;
                    let Ok(Some(job)) = job else {
                        return;
                    };
                    compio::runtime::spawn(job()).detach();
                }
            });
        })
        .ok()?;
    started.recv().ok().filter(|up| *up).map(|_| inbox)
}
