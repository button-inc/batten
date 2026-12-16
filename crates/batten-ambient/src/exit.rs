//! A process's exit, watched ONCE and shared by every consumer (CLOUD-3135).
//!
//! SINGLE PRODUCER, MANY CONSUMERS, LAZY. An exit is one kernel event, so the
//! reactor holds at most one producer per pid, which publishes the exit on a
//! `see::sync` watch channel. A second consumer of the same pid subscribes
//! to that channel and never starts a second wait, so N consumers cost one.
//!
//! NO CONSUMER, NO WATCH. A handle ([`Exit`]) starts nothing: a child handed
//! over by [`spawn`] sits dormant in the registry, and a pid named by
//! [`of`] is not even opened, until the first [`Exit::wait`] or
//! [`Exit::then`] asks.
//!
//! THE PRODUCER IS THE PLATFORM'S NATIVE ASYNC WAIT, with no `unsafe` here:
//! - Linux: a pidfd (`pidfd_open`), awaited for readiness on the runtime's
//!   own driver (`io_uring` or poll). It needs no child, so [`of`] watches any
//!   pid, and a child is reaped once its pidfd turns readable.
//! - macOS and the BSDs: a kqueue of its own with one `EVFILT_PROC`/
//!   `NOTE_EXIT` registration, made through nix's SAFE `Kqueue::kevent`, its
//!   fd awaited on the runtime's driver exactly as Linux's pidfd is. rustix's
//!   `kevent` and `polling`'s `Process::from_pid` are `unsafe` (they accept
//!   fd-bearing filters and pointer `udata`); nix types `udata` as an integer,
//!   and this filter names a pid, not an fd. `unsafe` stays banned here (the
//!   owner's ruling, 16 Dec 2026), and none is needed.
//! - Windows: `compio::process::Child::wait`, an IOCP wait on the process
//!   handle inside compio's driver. [`of`] (a pid this process did not spawn)
//!   is opened and waited through sysinfo's safe `Process::wait`, on compio's
//!   blocking pool.
//!
//! (std's `ChildExt::pidfd` is unstable on the pinned toolchain, so compio's
//! own Linux pidfd path is nightly-only; the `rustix` pidfd here is not.)
//!
//! The registry and the producer live on the reactor's one thread. The
//! channel is `see::sync`, a lock-free watch any runtime can await: a
//! consumer crosses to the reactor ONCE, to subscribe, and then awaits its
//! own receiver on whatever runtime it runs ([`Exit::exited`]), or blocks on
//! it from plain code ([`Exit::wait`]). An exited pid's channel stays in the
//! registry holding `true`, so a consumer that comes late reads the exit at
//! once instead of watching a pid the kernel may since have reused.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;

/// Producers started, counted for the test that proves consumers share one.
#[cfg(test)]
static STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One pid's entry: its child waiting for a first consumer, or its live
/// producer's channel.
enum Slot {
    Dormant(compio::process::Child),
    Live(see::sync::Sender<bool>),
}

thread_local! {
    /// The reactor's watches, by pid: at most one producer each.
    static WATCHED: RefCell<HashMap<i32, Slot>> = RefCell::new(HashMap::new());
}

/// The exit of one process, as a handle any thread may hold. Holding it
/// watches nothing: the watch starts when a consumer asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit(i32);

/// Spawn `command` ON THE REACTOR, which owns and reaps the child, and answer
/// its pid and its exit. A compio child's pipes are the reactor's
/// (`Rc`-shared, never `Send`), so it is born where it is awaited; wire its
/// stdio beforehand from pipes the caller keeps. The watch stays dormant
/// until a consumer asks.
///
/// # Errors
///
/// When no reactor runs, or the spawn fails.
pub fn spawn(command: compio::process::Command) -> io::Result<(u32, Exit)> {
    let (born, heard) = std::sync::mpsc::channel();
    let mut command = command;
    let sent = crate::reactor::spawn(move || async move {
        let spawned = command.spawn().and_then(|child| {
            let pid = i32::try_from(child.id())
                .ok()
                .filter(|&pid| pid > 0)
                .ok_or_else(|| io::Error::other("a pid no process can hold"))?;
            WATCHED.with(|watched| {
                watched
                    .borrow_mut()
                    .entry(pid)
                    .or_insert(Slot::Dormant(child));
            });
            Ok(pid)
        });
        let _ = born.send(spawned);
    });
    if !sent {
        return Err(io::Error::other("no reactor runs to spawn the child"));
    }
    let pid = heard
        .recv()
        .map_err(|_| io::Error::other("the reactor dropped the spawn"))??;
    Ok((pid.unsigned_abs(), Exit(pid)))
}

/// The exit of process `pid`, which this process need not have spawned:
/// a pidfd on Linux, a kqueue `EVFILT_PROC` on macOS and the BSDs, sysinfo's
/// safe handle wait on Windows. `None` for a pid no process can hold.
#[must_use]
pub fn of(pid: u32) -> Option<Exit> {
    i32::try_from(pid).ok().filter(|&pid| pid > 0).map(Exit)
}

/// A subscription's answer crossing back from the reactor: empty until the
/// reactor has subscribed, then the receiver or why there is none.
type Reply = Option<Result<see::sync::Receiver<bool>, String>>;

impl Exit {
    /// Await the exit on the CALLER's runtime, whichever it is: one hop to the
    /// reactor to subscribe, then this task awaits the shared channel itself.
    ///
    /// # Errors
    ///
    /// When no reactor runs or the process cannot be watched.
    pub async fn exited(self) -> io::Result<()> {
        Watching(self.subscribe().await?).exited().await
    }

    /// Block the calling thread until the process has exited: for plain
    /// code with no runtime of its own. The wait itself is the reactor's.
    ///
    /// # Errors
    ///
    /// When no reactor runs or the process cannot be watched.
    pub fn wait(self) -> io::Result<()> {
        let (done, heard) = std::sync::mpsc::channel();
        if !crate::reactor::spawn(move || async move {
            let _ = done.send(self.exited().await);
        }) {
            return Err(io::Error::other("no reactor runs to watch the exit"));
        }
        heard
            .recv()
            .map_err(|_| io::Error::other("the reactor dropped the watch"))?
    }

    /// Run `after` on the reactor once the process has exited, detached: the
    /// caller does not wait. `after` must not block; it runs on the reactor's
    /// thread. `false` when no reactor runs, so `after` never will.
    pub fn then(self, after: impl FnOnce() + Send + 'static) -> bool {
        crate::reactor::spawn(move || async move {
            if self.exited().await.is_ok() {
                after();
            }
        })
    }

    /// Subscribe NOW, blocking until the reactor has: the producer runs from
    /// this moment, so its pidfd or kqueue registration pins the process's
    /// identity before the caller acts on it (a kill, a release). Await the
    /// answer later with [`Watching::wait`] or [`Watching::exited`]; a pid
    /// the kernel reuses meanwhile is never the one watched.
    ///
    /// # Errors
    ///
    /// When no reactor runs or the process cannot be watched.
    pub fn watch(self) -> io::Result<Watching> {
        let (done, heard) = std::sync::mpsc::channel();
        if !crate::reactor::spawn(move || async move {
            let _ = done.send(subscribe(self.0));
        }) {
            return Err(io::Error::other("no reactor runs to watch the exit"));
        }
        heard
            .recv()
            .map_err(|_| io::Error::other("the reactor dropped the watch"))?
            .map(Watching)
    }

    /// The one crossing: the reactor subscribes this consumer to the pid's
    /// producer, starting it if this is the first, and hands the receiver
    /// back on a watch channel the caller's runtime can await.
    async fn subscribe(self) -> io::Result<see::sync::Receiver<bool>> {
        let pid = self.0;
        let (reply, mut replied) = see::sync::channel::<Reply>(None);
        if !crate::reactor::spawn(move || async move {
            let _ = reply.send(Some(subscribe(pid).map_err(|err| err.to_string())));
        }) {
            return Err(io::Error::other("no reactor runs to watch the exit"));
        }
        // A REPLY SENT JUST BEFORE ITS SENDER DROPS IS STILL THE REPLY: `see`
        // can report the channel closed to a waiter woken by that send
        // (measured: "reply sent: true", then `ChannelClosed`), so the closed
        // case reads the stored value before calling the watch lost.
        let waited = replied
            .wait_for(Option::is_some)
            .await
            .map(|answer| answer.clone());
        let answered = match waited {
            Ok(answer) => answer,
            Err(_) => replied.borrow().clone(),
        }
        .ok_or_else(|| io::Error::other("the reactor dropped the watch"))
        .map(Some)?;
        answered
            .unwrap_or_else(|| Err(String::from("the reactor answered nothing")))
            .map_err(io::Error::other)
    }
}

/// A consumer already subscribed ([`Exit::watch`]): its producer is running.
/// Cloning it adds a consumer of the same producer, never a second wait.
#[derive(Debug, Clone)]
pub struct Watching(see::sync::Receiver<bool>);

impl Watching {
    /// Await the exit on the caller's runtime.
    ///
    /// # Errors
    ///
    /// When the producer ended without seeing the exit.
    pub async fn exited(mut self) -> io::Result<()> {
        self.0
            .wait_for(|&gone| gone)
            .await
            .map(drop)
            .map_err(|_| io::Error::other("the watch ended before the exit"))
    }

    /// Block the calling thread until the exit: the wait is the reactor's.
    ///
    /// # Errors
    ///
    /// When no reactor runs, or the producer ended without seeing the exit.
    pub fn wait(&self) -> io::Result<()> {
        let watching = self.clone();
        let (done, heard) = std::sync::mpsc::channel();
        if !crate::reactor::spawn(move || async move {
            let _ = done.send(watching.exited().await);
        }) {
            return Err(io::Error::other("no reactor runs to watch the exit"));
        }
        heard
            .recv()
            .map_err(|_| io::Error::other("the reactor dropped the watch"))?
    }
}

/// `pid`'s producer's receiver, starting the producer if this is its first
/// consumer. Runs on the reactor's thread.
fn subscribe(pid: i32) -> io::Result<see::sync::Receiver<bool>> {
    let found = WATCHED.with(|watched| watched.borrow_mut().remove(&pid));
    match found {
        Some(Slot::Live(sender)) => {
            let watch = sender.subscribe();
            WATCHED.with(|watched| watched.borrow_mut().insert(pid, Slot::Live(sender)));
            Ok(watch)
        }
        Some(Slot::Dormant(child)) => start(pid, Some(child)),
        None => start(pid, None),
    }
}

/// Register `pid`'s producer and spawn it: one channel, one task, joined by
/// every later consumer. The channel outlives the exit in the registry.
fn start(pid: i32, child: Option<compio::process::Child>) -> io::Result<see::sync::Receiver<bool>> {
    let produced = produce(pid, child)?;
    let (sender, receiver) = see::sync::channel(false);
    WATCHED.with(|watched| watched.borrow_mut().insert(pid, Slot::Live(sender.clone())));
    #[cfg(test)]
    STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    compio::runtime::spawn(async move {
        if produced.await.is_ok() {
            let _ = sender.send(true);
        }
    })
    .detach();
    Ok(receiver)
}

/// An fd that turns readable when `pid` exits, opened now so a failure is the
/// consumer's error; `None` when the pid is already gone. Linux: a pidfd.
#[cfg(target_os = "linux")]
fn readiness(pid: i32) -> io::Result<Option<std::os::fd::OwnedFd>> {
    let raw = rustix::process::Pid::from_raw(pid).ok_or_else(|| io::Error::other("pid 0"))?;
    match rustix::process::pidfd_open(raw, rustix::process::PidfdFlags::empty()) {
        Ok(fd) => Ok(Some(fd)),
        Err(rustix::io::Errno::SRCH) => Ok(None),
        Err(errno) => Err(errno.into()),
    }
}

/// [`readiness`] on macOS and the BSDs: a kqueue of its own holding one
/// `EVFILT_PROC`/`NOTE_EXIT` registration, readable once the exit is queued.
/// nix's `Kqueue::kevent` is a safe call: its `udata` is an integer never
/// dereferenced, and this filter names a pid, not an fd, so none of the
/// I/O-safety hazards that make rustix's `kevent` `unsafe` apply. A zombie
/// also answers `ESRCH` on macOS: gone, and the child's wait reaps it.
#[cfg(any(
    target_os = "macos",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
fn readiness(pid: i32) -> io::Result<Option<std::os::fd::OwnedFd>> {
    use nix::sys::event::{EvFlags, EventFilter, FilterFlag, KEvent, Kqueue};
    let queue = Kqueue::new()?;
    let ident = usize::try_from(pid).map_err(|_| io::Error::other("a negative pid"))?;
    let exit = KEvent::new(
        ident,
        EventFilter::EVFILT_PROC,
        EvFlags::EV_ADD | EvFlags::EV_ONESHOT,
        FilterFlag::NOTE_EXIT,
        0,
        0,
    );
    match queue.kevent(&[exit], &mut [], None) {
        Ok(_) => Ok(Some(queue.into())),
        Err(nix::errno::Errno::ESRCH) => Ok(None),
        Err(errno) => Err(errno.into()),
    }
}

/// Linux, macOS and the BSDs: the [`readiness`] fd awaited on the runtime's
/// own driver (`io_uring`, epoll or kqueue), no thread parked; a child is then
/// reaped.
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
fn produce(
    pid: i32,
    child: Option<compio::process::Child>,
) -> io::Result<impl std::future::Future<Output = io::Result<()>>> {
    let opened = match readiness(pid)? {
        Some(fd) => Some(compio::runtime::fd::PollFd::new(fd)?),
        None => None,
    };
    Ok(async move {
        if let Some(ready) = opened {
            std::future::poll_fn(|cx| ready.poll_read_ready(cx)).await?;
        }
        if let Some(child) = child {
            // Exited, so this returns at once: it only reaps.
            child.wait().await?;
        }
        Ok(())
    })
}

/// Windows: compio's own IOCP wait on the child's process handle. A pid with
/// no child behind it is opened and waited through sysinfo's SAFE
/// `Process::wait` (its handle stays open, so a reused pid is never mistaken
/// for it); that wait blocks, so it runs on compio's blocking pool — still the
/// one producer for the pid, since the registry starts at most one.
#[cfg(windows)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "one signature with the unix producers, whose open can fail"
)]
fn produce(
    pid: i32,
    child: Option<compio::process::Child>,
) -> io::Result<impl std::future::Future<Output = io::Result<()>>> {
    Ok(async move {
        if let Some(child) = child {
            return child.wait().await.map(drop);
        }
        let pid = sysinfo::Pid::from_u32(u32::try_from(pid).map_err(io::Error::other)?);
        compio::runtime::spawn_blocking(move || {
            let mut system =
                sysinfo::System::new().map_err(|error| io::Error::other(error.to_string()))?;
            let _ = system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
            // No such process: it has already exited.
            if let Some(process) = system.process(pid) {
                let _ = process.wait();
            }
            Ok(())
        })
        .await
        .map_err(|_| io::Error::other("the exit wait panicked"))?
    })
}

#[cfg(test)]
mod tests {
    use super::{STARTED, spawn};
    use std::sync::atomic::Ordering;

    /// The child the cases watch: this test binary, blocked on a stdin the
    /// case holds, so only the case's close ends it.
    #[test]
    #[ignore = "a helper child, run only as a re-executed process"]
    #[expect(
        clippy::disallowed_methods,
        reason = "PROCESS-BOUNDARY: a re-executed helper child blocked on a stdin only its parent's close ends"
    )]
    fn an_idle_child_reads_stdin_to_its_end() {
        let _ = std::io::read_to_string(std::io::stdin());
    }

    /// The idle child's command, through the door, reading the pipe whose
    /// writing end the case keeps.
    fn idle() -> (compio::process::Command, std::io::PipeWriter) {
        let Ok((reads, writes)) = std::io::pipe() else {
            panic!("a pipe the case holds");
        };
        let Ok(exe) = std::env::current_exe() else {
            panic!("this test binary");
        };
        let mut command = crate::process::compio_command(&crate::process::Program::Engine(exe));
        let _ = command.args([
            "exit::tests::an_idle_child_reads_stdin_to_its_end",
            "--exact",
            "--ignored",
            "--quiet",
        ]);
        let _ = command.stdin(reads);
        let _ = command.stdout(std::process::Stdio::null());
        (command, writes)
    }

    #[test]
    fn three_consumers_share_one_producer_started_only_when_asked() {
        let (command, stdin) = idle();
        let before = STARTED.load(Ordering::Relaxed);
        let Ok((_pid, exit)) = spawn(command) else {
            panic!("the idle child runs on the reactor");
        };
        // NO CONSUMER, NO WATCH: spawning the child starts no producer.
        assert_eq!(STARTED.load(Ordering::Relaxed), before);
        let (told, heard) = std::sync::mpsc::channel();
        for n in 0..2 {
            let told = told.clone();
            assert!(exit.then(move || {
                let _ = told.send(n);
            }));
        }
        let (waited, ()) = crate::thread::both(|| exit.wait(), || drop(stdin));
        assert!(waited.is_ok(), "the exit was watched: {waited:?}");
        let mut ran = [heard.recv().ok(), heard.recv().ok()];
        ran.sort_unstable();
        assert_eq!(
            ran,
            [Some(0), Some(1)],
            "both detached consumers ran after the exit"
        );
        // ONE PRODUCER for three consumers.
        assert_eq!(STARTED.load(Ordering::Relaxed) - before, 1);
    }

    /// A PID THIS PROCESS DID NOT HAND TO `spawn` IS WATCHED TOO, on every
    /// platform (Windows included, through sysinfo's safe wait). Fails by: `of`
    /// refusing the pid, or its wait returning before the close ends the child.
    #[test]
    fn a_pid_not_spawned_here_is_watched_to_its_exit() {
        let (mut command, stdin) = idle();
        let Ok(child) = compio::runtime::Runtime::new()
            .and_then(|runtime| runtime.block_on(async { command.spawn() }))
        else {
            panic!("the idle child runs");
        };
        let Some(exit) = super::of(child.id()) else {
            panic!("a live pid is watchable");
        };
        let (waited, ()) = crate::thread::both(|| exit.wait(), || drop(stdin));
        assert!(waited.is_ok(), "the exit was watched: {waited:?}");
    }
}
