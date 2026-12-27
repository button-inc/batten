//! `batten exec -- <cmd> …`: run a command and get out of the way (CLOUD-285).
//!
//! House style §2 has listed this verb since the surface was designed, and two
//! Phase 2 issues are built on it — [`crate::hook`]'s siblings CLOUD-162 (capture
//! its output) and CLOUD-117 (promote a lying exit `0` to a violation). Neither
//! could be built, because the verb did not exist.
//!
//! ## Transparent, which is a stronger claim than "thin"
//!
//! Three things pass through untouched, and each is load-bearing for a consumer:
//!
//! * **The child's argv.** Declared as [`crate::surface_table::ValueDecl::Trailing`],
//!   which sets `trailing_var_arg(true)` and `allow_hyphen_values(true)`. The
//!   second is not defensive tidying: without
//!   it a wrapped command's own `-v` is parsed as Batten's §3 verbosity rung, so
//!   `batten exec -- cargo test -v` would raise Batten's log level and drop the
//!   flag the caller meant for `cargo`.
//! * **The child's streams**, on request. Each stream is drained to the store
//!   always (CLOUD-162) and copied to Batten's corresponding stream **under
//!   `--tee`** (CLOUD-429), where the copy is byte-for-byte what the child wrote.
//!   The default is a record instead, for the reason the next section gives; what
//!   did not change is that asking for the bytes gets exactly the bytes, which is
//!   why `exec_inherits_both_child_streams_unchanged` was re-pointed at the flag
//!   rather than deleted. It is still the test that governs this design.
//!
//!   **The cost, stated rather than discovered:** stdout and stderr are separate
//!   pipes, so their *relative* interleaving is no longer guaranteed to match what
//!   a terminal would have shown. Each stream's own order is preserved. That is
//!   inherent to reading two pipes, and it is why a capture is keyed by stream
//!   rather than stored as one merged log.
//!
//!   Each pipe is drained on its own thread. Reading them in sequence would
//!   deadlock the moment a child filled the other pipe's buffer — a wrapped
//!   command that writes a lot to stderr before finishing stdout would hang
//!   forever, and it would hang only for large outputs, which is the worst
//!   possible way to find out.
//! * **The child's exit code.**
//!
//! ## The exit code is the child's, and that is an exception with a record
//!
//! Non-negotiable rule 5 and §7 declare the `0/1/2/3` table with no per-verb
//! exception, and [`crate::exit`] states that `1` and `3` are the only codes a
//! Batten *failure* produces. A passthrough cannot honour that, because the code
//! is not Batten's to choose: a child exiting `7` must be reported as `7` or the
//! wrapper has lied about what happened.
//!
//! What survives — and it is the property fail-open actually rests on — is that
//! **Batten never *invents* a `2` on this path.** A mediated call is adjudicated
//! by [`crate::hook`], never here, so nothing reads an `exec` code as a policy
//! verdict. A `2` from this verb is the child's `2`, and
//! `exec_passes_through_a_code_outside_the_table` pins the whole reading.
//!
//! Mechanically the code travels as [`Passthrough`] on the error channel, the same
//! route [`crate::Denial`] takes for the same reason — the library never exits a
//! process. That keeps [`ExitCode`] total over the four codes Batten *chooses*
//! rather than widening the table to hold one it does not.
//!
//! ## What the caller is charged for (CLOUD-429)
//!
//! The tee above and the store below are the two facts this verb sits between,
//! and for a while it did both unconditionally: the bytes were written to
//! Batten's streams *and* stored, content-addressed, so a caller paid twice —
//! once in tokens for output it did not ask for, once in ceremony for the
//! redirection that avoids them. The tell that the cost was Batten's rather than
//! the caller's is that `AGENTS.md` had to carry a redirect-to-a-file rule and a
//! guard had to enforce it. A wrapper that is token-kind foregrounded needs no
//! redirection backgrounded.
//!
//! **So the default answer is a [`Record`], and `--tee` restores the bytes.**
//! The record is pointer-only by the shape of the type rather than by a filter:
//! an exit code and one [`capture::Capture`] per stream, each a handle, a count
//! and a digest. There is no field a wrapped command's secret can travel in.
//!
//! Two axes, both **adopted** from tools this repo already pins rather than
//! invented here — [`OutputFormat`] is hk's and [`OutputStyle`] is mise's, down
//! to `style_only()`'s separation of the stream style from the suppression of
//! the tool's own metadata. A caller who knows either tool needs no second
//! vocabulary, and a name that means one thing in a pinned tool must not mean
//! another here. Crossing two axes is a product, which house-style §8 exists to
//! resist; taken deliberately because they are genuinely orthogonal, with the
//! fallback recorded on CLOUD-429 (hk's format axis alone, style fixed).
//!
//! **What this change does NOT do:** loosen `run-shape-guard`'s redirect rule.
//! That guard covers every verdict-bearing command, not `exec`, and relaxing it
//! as a side effect of making one wrapper token-kind is how a rule stops meaning
//! what it says. It gets its own change or it stays as it is.
//!
//! ## One call, N commands, and a capture you can read while it is still open
//! (CLOUD-430)
//!
//! Two requirements that turn out to be one mechanism.
//!
//! **Bundling adopts mise's `:::`** ([`BUNDLE_SEPARATOR`]) rather than inventing
//! a separator, and it needed no parser change at all: the tail is already every
//! token after `--`, so a bundle is a property of the tokens. `--jobs` is the
//! width and `--continue-on-error` the failure policy, both mise's names for
//! mise's meanings. **The bundle's code is the FIRST non-zero in declaration
//! order** — never whichever child finished last, which `--jobs` would otherwise
//! make a property of the scheduler rather than of the bundle.
//!
//! **A live capture is a spool with a committed-length watermark**
//! ([`capture::Spool`]), and that shape is forced rather than chosen: the digest
//! hashes the *complete* output, so it cannot be the key while the stream is
//! open. Readers read only as far as the watermark; the spool seals into the
//! ordinary content-addressed record at exit, byte-identical to what the same
//! command run on its own would have stored. Bundling must not change a
//! capture's identity, or every receipt keyed to one breaks.
//!
//! The lock is the std file lock rather than an in-process primitive, and the reason is the
//! failure this substrate has to survive: an OS advisory lock is released by the
//! kernel when its holder dies, so a supervisor `SIGKILL`ed mid-write (the case
//! the section below is about) leaves a reader a defined prefix instead of a lock
//! nobody can release. [`capture::Spool`] carries the full argument; the crate's
//! concurrency posture is `rules/rust.md`'s, and this line reads it
//! rather than re-deriving it (CLOUD-747).
//!
//! NO THREAD PER PIPE OR PER COMMAND (CLOUD-2692): a dispatch runs on one
//! current-thread completion runtime. Every command is spawned in it, both of
//! its tees are tasks of it beside the wait, and a `--jobs` wave's commands are
//! its futures, polled together on this thread. A step's progress watch rides
//! the same runtime ([`Beside`]). The signal forwarder's worker is the one
//! thread left here.
//!
//! ## Whose tree is it, and who is already managing it (CLOUD-427)
//!
//! A dispatched tree outlives the dispatcher by default: a `SIGTERM` to Batten
//! kills Batten, the child is reparented to init, and nothing holds the pids.
//! Owning it means a process group — and a process group is exactly the thing a
//! *nested* manager must not make twice, because the outer `killpg` then reaches
//! the inner manager and not the leaves.
//!
//! mise already defines that protocol, and Batten interoperates with it rather
//! than reproducing it. mise's `should_use_pgroup()` declines on two observations
//! —  [`TASK_PGID_MANAGED_ENV`] present, or the process is its own session leader
//! — and Batten honours both, adding a third of its own: the
//! `[exec] manage_process_group` key, **default `false`**. The third is not
//! redundant: the first two are necessary and provably not sufficient. Measured
//! on a live session, a `mise run land` under the harness's Bash tool made its
//! own group (rule 2 asks whether *mise* leads the session, and there the Bash
//! did), so an orchestrator's intent to `kill(-pgid)` a grandchild is simply not
//! observable from the process table. What cannot be decided must be declared,
//! and it must default to today's behaviour.
//!
//! Two consequences, each load-bearing:
//!
//! * **The predicate is computed once**, at spawn, and the same value is read at
//!   teardown. mise's own cache comment names the failure when the two disagree:
//!   only the direct pid gets the signal, and the grandchildren leak.
//! * **Grouping obliges forwarding.** A new group is no longer the terminal's
//!   foreground group, so `^C` stops reaching the child — grouping without
//!   forwarding would take a signal path away and give nothing back. HUP, INT,
//!   QUIT and TERM are forwarded to the group, escalating to `SIGKILL` after
//!   [`GROUP_GRACE`] — or immediately on a **second** signal, which is what
//!   every supervisor in this class does and what Batten swallowed until
//!   CLOUD-746. The record reports `128 + the signal Batten received`, never the
//!   signal the child died of: a child that ignored TERM and fell to the
//!   escalated KILL must not read as `137` to a caller that sent `15`.
//! * **And then Batten dies of that signal** (CLOUD-746). The number in the
//!   record is a description of what happened; Batten's own death is a fact
//!   about Batten, and reporting it as an exit CODE is the wrapper describing
//!   itself with a convention meant for describing a child. A shell sets `$?`
//!   the same either way, so nothing is lost and a `waitpid` caller gains
//!   `WIFSIGNALED` — which is the difference between `for f in …; do batten
//!   exec -- …; done` being interruptible and not.
//!
//! When Batten groups it sets [`TASK_PGID_MANAGED_ENV`] on the child's
//! environment, so a nested mise stands down and the leaves stay in Batten's
//! group. Without that propagation grouping is a regression, not a feature.
//!
//! ## The drain has a deadline, because EOF is not guaranteed
//!
//! The tee threads read until EOF, and EOF arrives when the last holder of the
//! write end closes it — which is *not* the moment the child is reaped. A
//! surviving grandchild that inherited stdout holds it open forever, so the
//! joins after `child.wait()` never return: `exec` hangs with the child already
//! dead. That is a live hang today rather than a prediction, and it is why the
//! drain is bounded by [`PIPE_DRAIN_TIMEOUT`] and reports through a channel
//! rather than a bare `join()`, which has no timed form.
//!
//! Bounded, not abandoned: each tee appends into a shared buffer as it goes, so
//! a drain that times out still stores the bytes that did arrive and says how
//! many — a count, never the bytes (non-negotiable rule 4). A capture that
//! quietly did not happen is indistinguishable from a command nobody checked.
//!
//! ## What is still Batten's answer
//!
//! Exactly one thing: whether the command could be *started*. An absent program
//! is a [`UsageError`] (exit `1`), the same reading
//! [`crate::rules`]'s configured-command runner gives it — the caller named
//! something that is not there, which is a statement about the invocation.
//! Reporting that as the child's code would be worse than useless, because there
//! is no child.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::capture::{self, Stream};
use crate::config_model::OutputPattern;
use crate::error::{Passthrough, UsageError};
use crate::exit::ExitCode;
use crate::outputs;
use crate::outputs::Hit;
use crate::task;

/// The exit code a POSIX shell reports for a process killed by a signal.
///
/// A child that died on `SIGTERM` has no exit status of its own, and
/// [`std::process::ExitStatus::code`] returns `None`. Inventing `0` there would
/// report a killed build as a success — the exact false-green this engine exists
/// to prevent — so the shell's own convention is used instead: `128 + signal`.
/// Unavailable signal numbers fall back to `128`, which is still non-zero.
#[cfg(unix)]
fn signal_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.signal().map_or(128, |signal| 128 + signal)
}

#[cfg(not(unix))]
fn signal_code(_status: std::process::ExitStatus) -> i32 {
    128
}

/// mise's marker that an ancestor is already managing this task's process group.
///
/// Read, and — when Batten is the one managing — written onto the child's
/// environment. The name is mise's `TASK_PGID_MANAGED_ENV` verbatim: it is a
/// protocol token shared with another tool, so spelling it differently would not
/// be a rename but a silent opt-out of the protocol.
pub const TASK_PGID_MANAGED_ENV: &str = "MISE_TASK_PGID_MANAGED";

/// The variable naming the lap's base: a full 40-hex commit id, set by `land`,
/// CI and the pre-push hook, and otherwise by the task runner's environment
/// through `step lap-base`. Here, beside the other variables a child is
/// published, so a publisher needs no edge to the step engine that reads it.
pub const LAP_BASE: &str = "BATTEN_LAP_BASE";

/// Variables a git hook publishes to the `batten` argv it runs IN THIS PROCESS
/// (5 Dec): the hook used to spawn that argv as a second engine, 2 of an
/// all-hit pre-push's processes. The same pairs [`run_in_env`] hands a child,
/// held for the process because the hook process IS that run and ends with
/// it; [`run_in_env`]'s case against process-wide state is a long-lived
/// process outliving the fact, which a hook process cannot. Read by
/// [`crate::step::env_var`] and handed to the graph's children.
static PUBLISHED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Publish `pairs` for the rest of this process ([`PUBLISHED`]).
pub(crate) fn publish(pairs: Vec<(String, String)>) {
    if let Ok(mut held) = PUBLISHED.lock() {
        *held = pairs;
    }
}

/// What [`publish`] holds, in order.
#[must_use]
pub(crate) fn published() -> Vec<(String, String)> {
    PUBLISHED.lock().ok().map_or_default(|held| held.clone())
}

/// The published value of `name`, if any.
#[must_use]
pub(crate) fn published_var(name: &str) -> Option<String> {
    PUBLISHED.lock().ok().and_then(|held| {
        held.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    })
}

/// `program` as the spawn ladder would launch it ([`crate::rules::spawn_resolving`])
/// from `root`: the resolved executable and any operands it prepends, such as
/// a runner's, asked without spawning. A program the ladder cannot resolve
/// stays as written.
pub(crate) fn resolved_argv(
    cache: &crate::config::ParseCache,
    root: Option<&Path>,
    program: &str,
) -> (String, Vec<String>) {
    crate::rules::spawn_resolving(cache, root, program, |resolved, extra| {
        Ok((
            resolved.to_owned(),
            extra
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>(),
        ))
    })
    .unwrap_or_else(|_| (program.to_owned(), Vec::new()))
}

/// How long a managed group has to die on the forwarded signal before `SIGKILL`.
///
/// A grace period rather than an immediate kill, because the forwarded signal is
/// the one a well-behaved child cleans up on; escalating instantly would throw
/// away the orderly shutdown that forwarding exists to deliver.
pub(crate) const GROUP_GRACE: Duration = Duration::from_secs(5);

/// How long the pipes have to reach EOF once the child has been reaped.
///
/// See the module docs: a surviving grandchild holding the write end means EOF
/// never arrives, so this is a deadline on a wait that otherwise has no end.
pub(crate) const PIPE_DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

impl Default for ExecConfig {
    /// [`ExecConfig::DEFAULT`], and derived from it rather than derived by the
    /// compiler.
    ///
    /// `#[derive(Default)]` reads each field's *type* default, so `jobs` would be
    /// `0` — a width nobody can mean, and one `serde`'s own `#[serde(default)]`
    /// already disagrees with. Two defaults for one key is the drift this closes.
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Whether Batten manages this invocation's process group — computed **once**.
///
/// The type exists to make "once" structural rather than a comment. The spawn and
/// the teardown must read the *same* answer; two call sites to a predicate over
/// the environment could disagree (a child's own `MISE_TASK_PGID_MANAGED`, a
/// `setsid` in between) and the failure mode is silent — only the direct pid gets
/// the signal, and the grandchildren leak, which is the bug this whole issue is
/// about. So the observation happens in one constructor and travels as a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GroupDecision(bool);

impl GroupDecision {
    /// Batten owns the group outright: the decision of a caller that always leads
    /// one, such as `mutate`'s suites ([`lead_group`]), rather than one that
    /// negotiates with an ancestor through the environment.
    pub(crate) const OWNED: Self = Self::decide(true, false, false);

    /// The predicate itself, over facts a caller supplies.
    ///
    /// Separated from the observation so both branches of each rule are
    /// exercisable without a `setsid` or an environment mutation, which are
    /// process-global and therefore untestable in a threaded test harness.
    const fn decide(opt_in: bool, marker_present: bool, session_leader: bool) -> Self {
        Self(opt_in && !marker_present && !session_leader)
    }

    /// [`Self::decide`] over the live process and the run's environment
    /// `env` (CLOUD-2904 AU30): the marker an ancestor publishes is read
    /// where the run states it, never the process slot.
    #[cfg(unix)]
    fn observe(env: &batten_ambient::host::HostEnv, opt_in: bool) -> Self {
        Self::decide(
            opt_in,
            env.var(TASK_PGID_MANAGED_ENV).is_some(),
            is_session_leader(),
        )
    }

    /// [`Self::observe`] where there are no process groups to manage.
    ///
    /// Windows has no `setpgid`, no `killpg` and none of the four forwarded
    /// signals, so there is nothing to opt into. Answering `false` unconditionally
    /// keeps the config key readable everywhere and inert where it cannot mean
    /// anything — the alternative, a parse-time refusal, would make one
    /// `batten.toml` unusable across a consumer's own matrix.
    ///
    /// Routed through [`Self::decide`] rather than constructing the answer, so
    /// that one predicate is the only thing that ever says yes or no: a second
    /// constructor here would be a second place for the two platforms to
    /// disagree, and `cross-check` would only notice the day it did.
    #[cfg(not(unix))]
    fn observe(_env: &batten_ambient::host::HostEnv, opt_in: bool) -> Self {
        Self::decide(opt_in, true, true)
    }

    /// Whether Batten groups and therefore owns the teardown.
    const fn groups(self) -> bool {
        self.0
    }
}

/// Whether this process leads its own session.
///
/// mise's second decline rule. A session leader is the top of a job-control
/// hierarchy, so making a group under it manages nothing an ancestor was not
/// already positioned to manage. A `getsid` that fails answers "could not look",
/// and could-not-look declines — the fail-closed direction here is *not* to
/// grab ownership on a fact nobody established.
#[cfg(unix)]
fn is_session_leader() -> bool {
    rustix::process::getsid(None).is_ok_and(|sid| sid == rustix::process::getpid())
}

/// Whether the process group led by `pgid` has no members left.
///
/// `kill(-pgid, 0)`: the standard existence probe, which reports `ESRCH` when
/// there is nothing to signal. An error other than "no such group" is answered as
/// *not empty*, because the escalation that follows a `false` is the safe
/// direction — a redundant `SIGKILL` to a group that has already gone costs
/// nothing, while skipping one over an unreadable answer leaks the tree.
#[cfg(unix)]
fn group_is_empty(pgid: rustix::process::Pid) -> bool {
    rustix::process::test_kill_process_group(pgid)
        .is_err_and(|errno| errno == rustix::io::Errno::SRCH)
}

/// Make this process the subreaper of its descendants, so an owned tree's
/// orphan is reparented here rather than to PID 1 (Linux only; best effort).
#[cfg(unix)]
fn become_subreaper() {
    #[cfg(target_os = "linux")]
    {
        let _ = rustix::process::set_child_subreaper(Some(rustix::process::getpid()));
    }
}

/// Reap every dead member of `pgid` this process has adopted, once its leader
/// is reaped (CLOUD-2904).
///
/// THE LEADER IS NEVER TAKEN HERE: it is Batten's direct child, and the main
/// thread's `child.wait()` owns its reap. Its pid is the pgid, so `/proc/<pgid>`
/// gone means it is reaped and every zombie left in the group is an orphan
/// [`become_subreaper`] adopted. A reused pid only defers the reap to a later
/// poll; it never takes a process that is not the group's.
#[cfg(unix)]
fn reap_orphans(pgid: rustix::process::Pid) {
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new(&format!("/proc/{}", pgid.as_raw_nonzero())).exists() {
            return;
        }
        // BY PID, NEVER BY GROUP (F5, 17 Dec): `waitpgid` reaps whichever member
        // is waitable, and with pids wrapping at `pid_max` (32768 here) a group
        // id is soon another child's — a process that is some other waiter's
        // direct child, which then read `No child processes`. Only an adopted
        // zombie of this group that is not its leader is taken.
        for orphan in adopted_zombies(pgid) {
            let _ = rustix::process::waitpid(Some(orphan), rustix::process::WaitOptions::NOHANG);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = pgid;
}

/// The zombies in group `pgid` whose parent is this process, its leader
/// excluded: the orphans [`become_subreaper`] adopted from that group, read
/// from `/proc/<pid>/stat` (`pid (comm) state ppid pgrp ...`).
#[cfg(target_os = "linux")]
fn adopted_zombies(pgid: rustix::process::Pid) -> Vec<rustix::process::Pid> {
    let me = rustix::process::getpid().as_raw_nonzero().get();
    let group = pgid.as_raw_nonzero().get();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| *pid != group)
        .filter(|pid| {
            crate::fsio::stream::whole_text(Path::new(&format!("/proc/{pid}/stat")))
                .ok()
                .and_then(|stat| {
                    // THE NAME MAY HOLD SPACES AND PARENS: fields follow the last `)`.
                    let (_, rest) = stat.rsplit_once(')')?;
                    let mut fields = rest.split_whitespace();
                    let state = fields.next()?;
                    let parent = fields.next()?.parse::<i32>().ok()?;
                    let member_of = fields.next()?.parse::<i32>().ok()?;
                    Some(state == "Z" && parent == me && member_of == group)
                })
                .unwrap_or(false)
        })
        .filter_map(rustix::process::Pid::from_raw)
        .collect()
}

/// What the grace loop parks on: a self-pipe written by `SIGCHLD` and by every
/// [`FORWARDED`] signal, so a group dying or a second signal arriving ends the
/// wait at once, and nothing else does before the deadline (CLOUD-2904).
///
/// ON LINUX the last member's death always signals Batten, because Batten is
/// its subreaper ([`become_subreaper`]), so a wait parks until the deadline.
/// Elsewhere an orphan's death signals no one, so each wait is bounded by
/// [`UNWATCHED_WAIT`] and the loop rechecks the group. A pipe that cannot be
/// armed at all ends the grace as an expired one does.
#[cfg(unix)]
struct Wake {
    reader: std::os::unix::net::UnixStream,
    ids: Vec<signal_hook::SigId>,
}

/// The longest one [`Wake::wait`] parks where a death need not wake it: off
/// Linux an orphan's death signals no subreaper, so the wait is bounded and
/// the loop rechecks the group (CLOUD-2904).
#[cfg(unix)]
const UNWATCHED_WAIT: Duration = Duration::from_millis(20);

#[cfg(unix)]
impl Wake {
    /// The pipe a [`Wake`] reads and its write end, made before the worker
    /// starts so the main thread can keep a write end to poke.
    fn pair() -> Option<(
        std::os::unix::net::UnixStream,
        std::os::unix::net::UnixStream,
    )> {
        let (reader, writer) = std::os::unix::net::UnixStream::pair().ok()?;
        reader.set_nonblocking(true).ok()?;
        Some((reader, writer))
    }

    /// Register `writer` for `SIGCHLD` and the forwarded signals; `None` where
    /// it cannot be armed in full, so the caller polls rather than parks.
    fn arm(
        reader: std::os::unix::net::UnixStream,
        writer: &std::os::unix::net::UnixStream,
    ) -> Option<Self> {
        let mut wake = Self {
            reader,
            ids: Vec::new(),
        };
        for signal in std::iter::once(signal_hook::consts::SIGCHLD).chain(FORWARDED.iter().copied())
        {
            let id =
                signal_hook::low_level::pipe::register(signal, writer.try_clone().ok()?).ok()?;
            wake.ids.push(id);
        }
        Some(wake)
    }

    /// Park until a registered signal arrives or `deadline` passes, then empty
    /// the pipe so the next wait parks again.
    fn wait(&self, deadline: &batten_ambient::clock::Deadline) {
        use std::io::Read as _;
        let mut left = deadline.left();
        if !cfg!(target_os = "linux") {
            left = left.min(UNWATCHED_WAIT);
        }
        let timeout = rustix::event::Timespec {
            tv_sec: i64::try_from(left.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(left.subsec_nanos()),
        };
        let mut fds = [rustix::event::PollFd::new(
            &self.reader,
            rustix::event::PollFlags::IN,
        )];
        let _ = rustix::event::poll(&mut fds, Some(&timeout));
        let mut sink = [0_u8; 64];
        while matches!((&self.reader).read(&mut sink), Ok(read) if read > 0) {}
    }
}

#[cfg(unix)]
impl Drop for Wake {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

/// Send `signal` to the process group led by `pgid`, best effort.
///
/// Best effort is the honest contract: the group may already be gone, which is
/// the outcome being asked for, and `ESRCH` on the way to exiting is not a
/// failure anyone can act on.
#[cfg(unix)]
pub(crate) fn signal_group(pgid: rustix::process::Pid, signal: rustix::process::Signal) {
    // `let _`, not `drop`: the result is `Copy`, so dropping it is a no-op the
    // compiler warns about rather than the discard it looks like.
    let _ = rustix::process::kill_process_group(pgid, signal);
}

/// Terminate the process group led by `pgid`, reporting whether it was there.
///
/// **The reaper's one primitive, and it belongs here rather than beside the
/// registry that supplies the number** (CLOUD-1148). `task` owns a record store
/// and its declared edges are `error` and `exit`; a `kill` there would make it a
/// second authority over process lifetime. This module already owns the group
/// protocol — [`group_is_empty`] and [`signal_group`] are its own — so the reaper
/// borrows the primitive and the caller composes the two.
///
/// **A GROUP TERM IS A REQUEST, NOT A FACT** — so this verifies and escalates.
///
/// The first version of this function sent TERM and returned, on the reasoning
/// that a `SIGKILL` would deny a cargo or git leaf the chance to remove its
/// lockfile. That reasoning is plausible and it is WRONG, and the correction is
/// recorded rather than quietly applied because it is the second time on this
/// branch that a first-principles argument was made where a measured decision
/// already existed. `land.sh`'s `reap_residue` is the measured one (CLOUD-434):
/// a group TERM *"demonstrably missed grandchildren twice in one loaded gate
/// run, and the survivors held bats' output fd and wedged the whole gate."*
/// A survivor is not a leaf tidying up; it is the leak, and the escalation is
/// what closes it.
///
/// **Verified with `kill -0 -- -pgid` rather than with a `wait`**, and the
/// difference matters here in a way it does not for [`Forwarding`]: that path is
/// waiting on its OWN child and can observe it exit, while this group's leader is
/// already dead and this process was never its parent, so there is nothing to
/// reap and no status to collect. Group emptiness is the only observation
/// available, which is exactly what the shell used.
///
/// **AND NO GRACE PERIOD, BECAUSE THERE IS NOTHING TO BE GRACIOUS TO.** The
/// supervised teardown above polls to a [`GROUP_GRACE`] deadline before
/// escalating, and copying that here was the second wrong turn on this function:
/// it bought the delay with a blocking `std::thread::sleep` behind an
/// `#[expect]`, and a blocking sleep has no sanctioned site in this crate.
///
/// The grace exists there to avoid escalating a group that is *mid-exit* — a
/// child this process just signalled and is actively waiting on. Neither premise
/// holds here. The group's leader is already dead, this process was never its
/// parent, and the members have by definition been running unattended since
/// their parent died. A survivor of that is not tidying up.
///
/// So the verification the shell insisted on is kept and the timer is dropped:
/// [`escalate_group`] is the second half, and the CALLER runs it over the whole
/// set after signalling all of them. That ordering is what gives a group its
/// chance to act on the TERM — the walk itself — without a delay standing in for
/// an exit condition (CLOUD-1177).
///
/// Returns `false` for a group that is already empty, an unparseable pgid, or a
/// platform with no process groups, so a caller counting reaps never counts a
/// no-op. That count is the whole of what a caller may report (non-negotiable
/// rule 4): a number and a pgid are pointers, and the command line of whatever
/// was reaped is not.
#[cfg(unix)]
pub(crate) fn terminate_group(pgid: &str) -> bool {
    let Some(group) = resolve_group(pgid) else {
        return false;
    };
    if group_is_empty(group) {
        return false;
    }
    signal_group(group, rustix::process::Signal::TERM);
    true
}

/// The second half: `SIGKILL` a group that did not act on its `SIGTERM`.
///
/// **A GROUP TERM IS A REQUEST, NOT A FACT** (CLOUD-434, measured in
/// `land.sh`'s `reap_residue`): a group TERM *"demonstrably missed grandchildren
/// twice in one loaded gate run, and the survivors held bats' output fd and
/// wedged the whole gate."* `kill -0 -- -pgid` is the observation that tells a
/// request from a fact, and escalation is what closes the gap.
///
/// Separate from [`terminate_group`] so a caller signals the whole set before
/// re-observing any of it. Reporting `true` means a group was still there AFTER
/// being asked to leave, which is a different fact from the reap itself and is
/// worth a caller counting separately.
#[cfg(unix)]
pub(crate) fn escalate_group(pgid: &str) -> bool {
    let Some(group) = resolve_group(pgid) else {
        return false;
    };
    if group_is_empty(group) {
        return false;
    }
    signal_group(group, rustix::process::Signal::KILL);
    true
}

/// Cancel the group THIS process is currently supervising, if it owns one.
///
/// # Why a caller cannot simply pass a pgid
///
/// The child is behind a blocking [`classify_in_env`], so the thread that wants
/// it stopped is not the thread that spawned it and never saw its pid. What both
/// threads DO share is this process's own pid, and [`GroupRecord::write`] keys the
/// note by exactly that — *"the reader's question is 'which supervisor died', and
/// a second `exec` in the same checkout must not overwrite the first one's note."*
/// The same key answers a second question it was not written for: which group am
/// *I* supervising right now.
///
/// # The pair, not just the TERM
///
/// [`terminate_group`] then [`escalate_group`], because CLOUD-434 measured that a
/// group TERM *"demonstrably missed grandchildren twice in one loaded gate run,
/// and the survivors held bats' output fd and wedged the whole gate."* A gate is
/// precisely that shape — `mise` running `hk` running `cargo` — so the arm that
/// cancels one must not stop at asking.
///
/// **No grace period between them, and that is deliberate.** The caller is a
/// watcher that has already established the gate's verdict is worthless, so there
/// is nothing to wait for a clean exit to produce. `escalate_group` re-observes
/// with `kill -0` before signalling, so a group that did leave on the TERM is not
/// signalled twice.
///
/// Returns whether anything was still there to signal, which is a pointer-only
/// answer (non-negotiable rule 4): a boolean, never what was running.
#[must_use]
pub fn cancel_owned_group(env: &batten_ambient::host::HostEnv, repo_root: &Path) -> bool {
    let Ok(dir) = crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, repo_root))
    else {
        return false;
    };
    let path = dir
        .join("exec")
        .join(format!("group.{}", std::process::id()));
    // ABSENT IS THE COMMON CASE AND IT IS NOT A FAILURE: a gate run without the
    // grouping opt-in records no note, so there is no group to cancel and the
    // watcher simply loses whatever it was racing.
    //
    // A CANCEL THAT BEATS THE SPAWN IS KEPT (CLOUD-2904): an arm that wins
    // before the gate has registered its group would otherwise cancel nothing,
    // and the gate, spawned a moment later, ran to its own end — measured, a
    // twelve-second wedge under a loaded suite. The tombstone is read by the
    // registration ([`GroupRecord::write`]), which reaps its own group at once.
    let Ok(body) = crate::fsio::stream::source_text(&path) else {
        // The `exec` directory exists only once some group was recorded here.
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // ATOMIC, NOT SYNCED, as the record it stands beside: a power loss
        // ends every process the tombstone could reach.
        let _ = crate::durable::replace_as(
            cancelled_marker(&path),
            "",
            crate::durable::Persist::Atomic,
        );
        return false;
    };
    let pgid = body.trim();
    let asked = terminate_group(pgid);
    let survived = escalate_group(pgid);
    asked || survived
}

/// The tombstone beside a group note `record` that a cancel finding no group
/// leaves, for the registration that follows to honour.
fn cancelled_marker(record: &Path) -> std::path::PathBuf {
    let mut name = record.file_name().unwrap_or_default().to_os_string();
    name.push(".cancelled");
    record.with_file_name(name)
}

/// Clear this process's cancel tombstone for `repo_root` (CLOUD-2904): a race
/// over before its gate spawned must not cancel the next gate this process
/// runs. [`cancel_owned_group`] leaves it; a race's start and end clear it.
pub(crate) fn clear_cancel(env: &batten_ambient::host::HostEnv, repo_root: &Path) {
    if let Ok(dir) =
        crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, repo_root))
    {
        let record = dir
            .join("exec")
            .join(format!("group.{}", std::process::id()));
        let _ = std::fs::remove_file(cancelled_marker(&record));
    }
}

/// A recorded `pgid` as a group this process may signal.
///
/// `0` is refused explicitly rather than by accident: `kill(0, …)` addresses the
/// CALLER's own group, so reaping a record that carries it would signal the
/// process doing the reaping.
#[cfg(unix)]
fn resolve_group(pgid: &str) -> Option<rustix::process::Pid> {
    let raw = pgid.parse::<i32>().ok()?;
    if raw <= 0 {
        return None;
    }
    rustix::process::Pid::from_raw(raw)
}

/// Windows has no process groups, so there is nothing to reap and nothing to
/// report — the same stance every other `#[cfg(unix)]` half of this module takes.
#[cfg(not(unix))]
pub(crate) fn terminate_group(_pgid: &str) -> bool {
    false
}

/// As [`terminate_group`]: no process groups, so nothing to escalate.
#[cfg(not(unix))]
pub(crate) fn escalate_group(_pgid: &str) -> bool {
    false
}

/// A tee's end, and where its bytes accumulate meanwhile.
struct Drain {
    /// The tee: a task of the child's completion runtime (CLOUD-2692), never a
    /// thread per pipe; it ends at EOF or on an error.
    task: compio::runtime::JoinHandle<std::io::Result<()>>,
    /// Everything written through so far.
    seen: crate::stream::Shared<Vec<u8>>,
    /// The live capture this stream is spooling into, shared with the pump so a
    /// drain that times out can still be sealed by the caller.
    spool: crate::stream::Shared<capture::Spool>,
}

// THE DRAIN'S TWO DECISIONS, SHOWN RED BY WHAT IT REPORTS RATHER THAN BY A CLOCK
// (CLOUD-2059). One budget across both streams leaves the second exactly what the
// first left — `0ns` once the first waited it out — and a pipe that never closes
// is reported as such.
impl Drain {
    /// Spawn a tee of `pipe` into `sink`, the spool, and the in-memory copy.
    ///
    /// The spool BEFORE the in-memory copy, because the spool is the only one
    /// another process can read (CLOUD-430): a chunk that reached the caller and
    /// not the spool would be output a concurrent reader can never catch up to.
    fn spawn<R, W>(pipe: R, sink: W, spool: capture::Spool) -> Self
    where
        R: compio::io::AsyncRead + 'static,
        W: Write + 'static,
    {
        let seen = crate::stream::Shared::new(Vec::new());
        let spool = crate::stream::Shared::new(spool);
        let task = compio::runtime::spawn(capture::collect(
            pipe,
            vec![
                Box::new(sink),
                Box::new(spool.clone()),
                Box::new(seen.clone()),
            ],
        ));
        Self { task, seen, spool }
    }

    /// Wait for EOF against what is LEFT of one shared `budget` (production's
    /// is [`PIPE_DRAIN_TIMEOUT`]), then take what arrived.
    ///
    /// Returns the bytes and whether the deadline was reached. A timeout is not
    /// an error: the child's exit code is still the caller's answer, and refusing
    /// to report it because bookkeeping ran long would turn a leaked grandchild
    /// into a failed build.
    ///
    /// # Why the budget is shared (CLOUD-1288)
    ///
    /// [`PIPE_DRAIN_TIMEOUT`] reads as "a leaked grandchild costs at most ten
    /// seconds", and `the_drain_deadline_is_long_enough_to_be_about_a_leak`
    /// asserts that floor. It cost TWENTY: the two pipes were collected one after
    /// the other, each with a fresh full deadline, so a grandchild holding both
    /// open spent the constant twice.
    ///
    /// The tee threads were never the problem and are untouched — one per pipe,
    /// started at spawn time, already concurrent, and `rules/rust.md`'s
    /// concurrency table records that row as staying. What was serial is the
    /// DEADLINE ACCOUNTING, and this is where it stops being: `deadline` is taken
    /// once before the first stream, so the second gets whatever the first left.
    async fn collect_remaining(
        self,
        deadline: &batten_ambient::clock::Deadline,
        stream: Stream,
        report: &mut dyn Write,
    ) -> Result<(Vec<u8>, capture::Spool)> {
        self.collect_within(deadline.left(), stream, report).await
    }

    /// [`Self::collect`] with the deadline supplied.
    ///
    /// The deadline is a parameter for one reason: a test of the bound has to
    /// reach it, and reaching a ten-second bound ten times is a suite nobody
    /// runs. Production has exactly one caller, above, and it passes the constant.
    async fn collect_within(
        self,
        deadline: Duration,
        stream: Stream,
        report: &mut dyn Write,
    ) -> Result<(Vec<u8>, capture::Spool)> {
        // A NON-BLOCKING TAKE FIRST, AND IT IS NOT AN OPTIMISATION (CLOUD-1288).
        // Once the budget is shared, `deadline` can legitimately be ZERO — the
        // first stream spent it all — and `recv_timeout(Duration::ZERO)` is
        // permitted to report `Timeout` without ever examining a value that is
        // already sitting in the channel. A stderr whose tee finished cleanly
        // seconds earlier would then be reported as "did not reach EOF", which is
        // a FALSE pointer on a byte-stable channel (house-style §6), fired on
        // exactly the runs this change exists to speed up.
        //
        // So the two questions are asked separately: "has this stream already
        // finished" is `try_recv`, and only when the answer is no does the
        // remaining budget get waited on. The bytes were always safe; this is the
        // output half.
        // FINISHED FIRST, THEN THE BUDGET: a tee that already reached EOF owes
        // no notice even at a zero remaining budget, so its end is read before
        // any wait is raced against it.
        let ended = if self.task.is_finished() {
            Some(self.task.await)
        } else {
            batten_ambient::clock::within(deadline, self.task).await
        };
        let timed_out = match ended {
            Some(Ok(result)) => {
                result.with_context(|| format!("tee the wrapped command's {}", stream.as_str()))?;
                false
            }
            // The tee panicked without reporting. The bytes it did append are
            // still real.
            Some(Err(_)) => false,
            None => true,
        };
        let bytes = self.seen.bytes();
        if timed_out {
            // Pointer-only: the stream and a count, never a byte of what was
            // captured. Said out loud rather than swallowed, because a truncated
            // capture that looks complete is the failure mode a gate reading this
            // store cannot detect for itself.
            writeln!(
                report,
                "exec: {} did not reach EOF within {:?}; captured {} byte(s) \
                 — a process still holds the pipe open",
                stream.as_str(),
                deadline,
                bytes.len()
            )?;
        }
        // The spool comes back with the bytes, because sealing is the caller's:
        // a timed-out drain leaves the tee thread alive and holding its `Arc`,
        // and reclaiming the `Spool` by value would either block on that thread
        // or race it. `try_unwrap` succeeding is the ordinary case (the tee has
        // exited); the fallback reopens the same paths, which is safe because the
        // spool's identity is its handle rather than its file descriptor.
        let spool = match self.spool.into_inner() {
            Ok(Some(held)) => held,
            Ok(None) => return Err(anyhow::anyhow!("exec: the spool was poisoned")),
            Err(shared) => shared
                .with(capture::Spool::reopen)
                .ok_or_else(|| anyhow::anyhow!("exec: the spool was poisoned"))??,
        };
        Ok((bytes, spool))
    }
}

/// Where a teed stream's bytes go, and how they are dressed on the way.
///
/// One type for all four renderings, because the alternative is a `dyn Write`
/// per style and a match at the spawn site that has to stay in step with
/// [`OutputStyle`]. `discard` is a variant rather than an `Option<Sink>` for the
/// same reason: the tee thread still has to run — the bytes are still captured —
/// so "nobody sees this" is a way of writing, not an absence of one.
struct ChildSink {
    /// Which of Batten's own streams this copies to.
    ///
    /// A [`capture::LiveStream`], not a [`Stream`]: a tee copies a child's pipe
    /// to a terminal, and `Stream::Response` names bytes no child wrote. The
    /// narrower type is what keeps the two sinks below a total choice rather
    /// than a match with an unreachable third arm.
    stream: capture::LiveStream,
    /// The per-line prefix, when the style asks for one.
    prefix: Option<String>,
    /// Whether the next byte starts a line, so a prefix lands in the right place
    /// across chunk boundaries — a pipe splits wherever it likes.
    at_line_start: bool,
    /// Whether these bytes reach a stream at all.
    discard: bool,
    /// Whether a discarded stream still echoes its progress lines.
    echo: bool,
    /// The unterminated tail of the last chunk, held for [`Self::echo`] so a
    /// progress line split across reads is matched whole.
    pending: Vec<u8>,
    /// The run's own reader of every chunk ([`OnWrite`]), where it has one.
    hook: Option<OnWrite>,
}

/// A reader every chunk a run's children write is shown to: the run's own,
/// handed down with the run (CLOUD-2904, AU24), never set for the process. It
/// runs on the child's stream, so it must be cheap.
pub(crate) type OnWrite = std::sync::Arc<dyn Fn(&[u8]) + Send + Sync>;

/// What a run hands its children: the names it publishes to them and the
/// reader of what they write, if the run has one.
pub(crate) type Published<'run> = (&'run [(String, String)], Option<&'run OnWrite>);

/// Whether `line` reports progress: a step's `stage <name> ran|hit <seconds>`,
/// a graph node's verdict `step graph: ok|red <group> <id> <exit> <secs>
/// <pointer>` (CLOUD-2838), or a mutant sweep's `mutate sweep: row …` /
/// `mutate schema: …` line. One line each, a pointer-sized summary, never the
/// payload.
#[must_use]
pub fn is_progress_line(line: &str) -> bool {
    if line.contains("mutate sweep: row ") || line.contains("mutate schema: ") {
        return true;
    }
    // A STEP'S COUNTERS LINE (CLOUD-3044): `diff_base` is a word, so only the
    // line carries it; a child step's line dropped here left the lap with no
    // base to read (conformance E2, a miss that ran in a child).
    if line.trim_start().starts_with("step counters ") {
        return true;
    }
    // A graph node's verdict, the moment it ends (CLOUD-2838): exactly
    // `ok|red <group> <id> <exit> <secs> <pointer>`. The `peak` line, the
    // per-group `ran`/`skipped` lines and the end-of-lap red list are other
    // shapes, and stay in the stored log.
    if let Some((_, rest)) = line.split_once("step graph: ") {
        let words: Vec<&str> = rest.split_whitespace().collect();
        // A NAMED WAIT, `wait <kind> <name>`, as it starts (conformance T1):
        // the record's last line when the waited-on thing never returns.
        return matches!(words.as_slice(), ["wait", _, _])
            || matches!(
                words.as_slice(),
                ["ok" | "red", _, _, exit, seconds, _]
                    if exit.parse::<i32>().is_ok() && seconds.parse::<f64>().is_ok()
            );
    }
    line.split_once("stage ").is_some_and(|(_, rest)| {
        let words: Vec<&str> = rest.split_whitespace().collect();
        matches!(words.as_slice(), [_, "ran" | "hit", seconds] if seconds.parse::<f64>().is_ok())
    })
}

impl ChildSink {
    /// The sink `stream` gets under `settings`, for a child named `program`.
    fn of(settings: &ExecConfig, program: &str, stream: capture::LiveStream) -> Self {
        let style = settings.style;
        let showing = settings.tee && !style.suppresses_child();
        let prefix = match style.style_only() {
            // Deferred until after the exit, so nothing is written as it arrives.
            OutputStyle::KeepOrder | OutputStyle::Interleave => None,
            _ => Some(format!("{program}| ")),
        };
        ChildSink {
            stream,
            prefix,
            at_line_start: true,
            discard: !showing || style.style_only() == OutputStyle::KeepOrder,
            echo: settings.progress == Progress::Echo && stream.is_stderr(),
            pending: Vec::new(),
            hook: None,
        }
    }

    /// This sink, its chunks shown to `hook` as well.
    fn with_hook(mut self, hook: Option<&OnWrite>) -> Self {
        self.hook = hook.cloned();
        self
    }

    /// Write `buf` to `target`, inserting the prefix at each line start.
    fn dress<W: Write>(&mut self, target: &mut W, buf: &[u8]) -> std::io::Result<()> {
        let Some(prefix) = self.prefix.as_ref() else {
            return target.write_all(buf);
        };
        for byte in buf {
            if self.at_line_start {
                target.write_all(prefix.as_bytes())?;
                self.at_line_start = false;
            }
            target.write_all(std::slice::from_ref(byte))?;
            self.at_line_start = *byte == b'\n';
        }
        Ok(())
    }
}

// PROCESS-WIDE: a function the binary installs once at startup, the same for every run
/// Where this process's output-stall wait is recorded, installed once by the
/// binary (`install_output_wait`). INJECTED, NEVER IMPORTED (CLOUD-2821), as
/// `step`'s store calls are: naming the lap record's writer from here would
/// widen `exec`'s reach. With nothing installed the stall is held and not
/// recorded.
static OUTPUT_WAIT: std::sync::OnceLock<fn(&Path, &str)> = std::sync::OnceLock::new();

/// Whether this process has recorded its output-stall wait: ONCE A PROCESS,
/// never once a chunk (CLOUD-1544 T9, the case author's ruling).
#[cfg(unix)]
static OUTPUT_STALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Install where this process's recorded waits go (the output stall, a
/// journal fold). A second install is ignored.
pub fn install_output_wait(sink: fn(&Path, &str)) {
    let _ = OUTPUT_WAIT.set(sink);
}

/// Record `line` as a wait entry at `root` through the installed sink, if
/// any: the one door for a wait whose module must not name the recorder.
pub fn note_wait(root: &Path, line: &str) {
    if let Some(sink) = OUTPUT_WAIT.get() {
        sink(root, line);
    }
}

/// A WRITE TO A STALLED OUTPUT PIPE IS A RECORDED WAIT (CLOUD-1544 T9): before
/// a tee write, a zero-timeout poll asks whether the stream would take bytes.
/// The first time it would not, the wait is recorded as `wait output` and the
/// engine's `P1` stop is reached; the write then blocks as it always did.
fn output_stall(stderr: bool) {
    #[cfg(unix)]
    {
        if OUTPUT_STALLED.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let ready = if stderr {
            poll_writable(&crate::exec::stderr())
        } else {
            poll_writable(&crate::exec::stdout())
        };
        if ready || OUTPUT_STALLED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if let Some(sink) = OUTPUT_WAIT.get() {
            sink(Path::new("."), "output");
        }
        batten_ambient::stop::at("P1");
    }
    #[cfg(not(unix))]
    {
        let _ = stderr;
    }
}

/// Whether `stream` would take a write now. A poll that errors reads as
/// ready: the probe is an instrument, never a reason to stop writing.
#[cfg(unix)]
fn poll_writable(stream: &impl std::os::fd::AsFd) -> bool {
    let mut fds = [rustix::event::PollFd::new(
        stream,
        rustix::event::PollFlags::OUT,
    )];
    let zero = rustix::time::Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    match rustix::event::poll(&mut fds, Some(&zero)) {
        Ok(0) => false,
        Ok(_) | Err(_) => true,
    }
}

/// Where a tee'd child's bytes go while an in-process caller collects them
/// ([`collect_child_output`]): `None` is this process's own streams.
static COLLECTED: std::sync::Mutex<Option<Collected>> = std::sync::Mutex::new(None);

/// A tee'd child's bytes as [`collect_child_output`] keeps them: stdout and
/// stderr apart, as a spawned engine's inherited pipes kept them, and both in
/// arrival order for a reader that wants what a terminal showed.
#[derive(Debug, Default, Clone)]
pub struct Collected {
    /// What the children wrote to stdout.
    pub stdout: Vec<u8>,
    /// What the children wrote to stderr.
    pub stderr: Vec<u8>,
    /// Both, in arrival order.
    pub merged: Vec<u8>,
}

/// Run `body` with every tee'd child's output collected rather than written to
/// this process's streams, and hand the bytes back beside its answer (#1276).
///
/// A SPAWNED GRAPH'S CHILDREN WROTE TO ITS STDERR, which its caller captured
/// and stored; run in process, the same children wrote to the CALLER's
/// stream, so an in-process lap stored only the graph's verdict lines and
/// never the gate's own words. The previous collection is restored after.
#[doc(hidden)]
pub fn collect_child_output<T>(body: impl FnOnce() -> T) -> (T, Collected) {
    // THE COLLECTOR IS INSTALLED WHERE A COLLECTION OPENS, so any reader of
    // `batten_ambient::stdio` sees an open one without going through this module.
    batten_ambient::stdio::collect_with(offered);
    let before = COLLECTED
        .lock()
        .ok()
        .and_then(|mut held| held.replace(Collected::default()));
    let answer = body();
    let collected = COLLECTED
        .lock()
        .ok()
        .and_then(|mut held| std::mem::replace(&mut *held, before))
        .unwrap_or_default();
    (answer, collected)
}

/// `buf`, written to `stderr` or stdout, into the collection
/// [`collect_child_output`] holds, when one is open.
fn collected(buf: &[u8], stderr: bool) -> bool {
    COLLECTED.lock().is_ok_and(|mut held| {
        held.as_mut().is_some_and(|bytes| {
            if stderr {
                bytes.stderr.extend_from_slice(buf);
            } else {
                bytes.stdout.extend_from_slice(buf);
            }
            bytes.merged.extend_from_slice(buf);
            true
        })
    })
}

/// THE PROCESS'S STREAMS ARE `batten_ambient::stdio`'s (#1276): this
/// module installs the collector a write is offered to first, so a verb run in
/// process lands in [`collect_child_output`]'s collection exactly as a spawned
/// one's output landed in its caller's pipes.
pub use batten_ambient::stdio::Console;

/// This process's stdout, offered to the in-process collection first.
#[must_use]
pub fn stdout() -> Console {
    batten_ambient::stdio::collect_with(offered);
    batten_ambient::stdio::stdout()
}

/// This process's stderr, offered to the in-process collection first.
#[must_use]
pub fn stderr() -> Console {
    batten_ambient::stdio::collect_with(offered);
    batten_ambient::stdio::stderr()
}

/// The collector [`batten_ambient::stdio`] offers each write to: `Some` bytes
/// are taken when a collection is open; `None` asks whether one is.
fn offered(buf: Option<&[u8]>, stderr: bool) -> bool {
    match buf {
        Some(buf) => collected(buf, stderr),
        None => COLLECTED.lock().is_ok_and(|held| held.is_some()),
    }
}

impl Write for ChildSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(hook) = &self.hook {
            hook(buf);
        }
        if self.discard {
            if self.echo {
                self.pending.extend_from_slice(buf);
                while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = self.pending.drain(..=end).collect();
                    if is_progress_line(&String::from_utf8_lossy(&line)) {
                        output_stall(true);
                        crate::exec::stderr().write_all(&line)?;
                    }
                }
            }
            // Reported as written, because it was: the capture has it. Returning
            // a short count here would make the tee loop spin on bytes it has
            // already accounted for.
            return Ok(buf.len());
        }
        output_stall(self.stream.is_stderr());
        if collected(buf, self.stream.is_stderr()) {
            return Ok(buf.len());
        }
        if self.stream.is_stderr() {
            self.dress(&mut crate::exec::stderr(), buf)?;
        } else {
            self.dress(&mut crate::exec::stdout(), buf)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.discard {
            return Ok(());
        }
        if self.stream.is_stderr() {
            crate::exec::stderr().flush()
        } else {
            crate::exec::stdout().flush()
        }
    }
}

/// One dispatched command's whole result, before anything is reported.
///
/// Carried rather than reported as it happens, for a reason `--jobs` makes
/// unavoidable: with several children in flight, the order things *finish* in is
/// a property of the machine, and Batten's output has to be a property of the
/// bundle. So every command's bytes, captures, code and deferred notices come
/// back here and are rendered in DECLARATION order.
#[derive(Debug)]
struct Outcome {
    /// Position in the bundle, zero-based, as declared.
    index: usize,
    /// The code this command reported.
    exit: i32,
    /// Everything the command wrote to stdout.
    out_bytes: Vec<u8>,
    /// Everything the command wrote to stderr.
    err_bytes: Vec<u8>,
    /// The sealed pointer per stream, stdout first.
    captures: [capture::Capture; 2],
    /// Anything the drain had to say, held back so it lands in bundle order.
    notices: Vec<u8>,
    /// The signal **Batten itself** was sent, if any (CLOUD-746 S2).
    ///
    /// Carried rather than acted on here, because the re-raise must happen after
    /// the record is emitted and every capture is sealed — and in a bundle that
    /// is a decision about the whole bundle rather than about one command.
    ///
    /// Read on every target since CLOUD-2904's group settlement: the `expect`
    /// that declared it dead off unix went red, as it was written to, the day a
    /// Windows path read it (CLOUD-3129), so it is gone.
    received: Option<i32>,
}

/// A command's scripted answer: what a case's runner says the command exited
/// with and wrote, standing in for its spawn (CLOUD-3135, the testing trophy).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answered {
    /// The code the command reports.
    pub exit: i32,
    /// What it wrote to stdout.
    pub stdout: Vec<u8>,
    /// What it wrote to stderr.
    pub stderr: Vec<u8>,
}

/// A case's runner: the answer for an argv it scripts, `None` to spawn it.
type Runner = std::sync::Arc<dyn Fn(&[String]) -> Option<Answered> + Send + Sync>;

/// The runner [`with_runner`] installed in this process, if any.
static RUNNER: std::sync::Mutex<Option<Runner>> = std::sync::Mutex::new(None);

/// Run `body` with `runner` answering each command it scripts, in place of a
/// spawn: THE CHILD-COMMAND SEAM (CLOUD-3135). A case asks the engine what it
/// does with a command's exit and output without building or running the
/// command; one the runner answers `None` for still spawns. The previous runner
/// is restored on the way out, unwinding included.
pub fn with_runner<T>(
    runner: impl Fn(&[String]) -> Option<Answered> + Send + Sync + 'static,
    body: impl FnOnce() -> T,
) -> T {
    /// Puts the runner it replaced back when dropped.
    struct Restore(Option<Runner>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Ok(mut slot) = RUNNER.lock() {
                *slot = self.0.take();
            }
        }
    }
    let _restore = Restore(
        RUNNER
            .lock()
            .ok()
            .and_then(|mut slot| slot.replace(std::sync::Arc::new(runner))),
    );
    body()
}

/// The installed runner's answer for `command`, if it scripts one.
fn answered(command: &[String]) -> Option<Answered> {
    let runner = RUNNER.lock().ok().and_then(|slot| slot.clone())?;
    runner(command)
}

/// One command's line in the record: pointers, and nothing that is not a pointer.
#[derive(Debug, Serialize)]
struct CommandRecord<'a> {
    /// Position in the bundle, zero-based.
    index: usize,
    /// The code this command reported.
    exit: i32,
    /// One pointer per stream, in a fixed order.
    captures: &'a [capture::Capture],
}

/// What `exec` says about a run whose bytes it did not print.
///
/// Every field is a fact **about** the output and none of them is the output: an
/// exit code, and one [`capture::Capture`] per stream — a handle, a byte count
/// and a digest. Pointer-only then holds by the shape of the type rather than by
/// a filter that has to be right every time, which is the stronger claim
/// non-negotiable rule 4 actually wants.
///
/// **No tail, and that is a decision rather than an omission.** CLOUD-429's
/// acceptance offers "a bounded tail", and the same issue's own reading of
/// Sentry's attachment model rejects the trade it implies: pointer-only must
/// stay structural, "not become `pointer-only except when the payload is short
/// enough to be tempting`". `tests/pointer_only.rs` classifies this verb on
/// exactly that question — whether Batten's report adds a copy of the child's
/// bytes — so a preview would be the one thing the census is watching for. The
/// routes to the bytes are `--tee` and the capture the handle addresses.
///
/// **A one-command bundle renders exactly as a bare command always did**
/// (CLOUD-430). Every receipt and every reader keyed to those lines predates
/// bundling, so a per-command index that appeared unconditionally would be a
/// byte-stability break dressed as a feature.
#[derive(Debug, Serialize)]
struct Record<'a> {
    /// The verb, so one line of `jsonl` is self-describing among others.
    verb: &'static str,
    /// The code the caller is about to receive — the bundle's, not a child's.
    exit: i32,
    /// How many commands the bundle DECLARED, which is not how many ran.
    declared: usize,
    /// One entry per command that ran, in declaration order.
    commands: Vec<CommandRecord<'a>>,
}

impl Record<'_> {
    /// Render into `report` in `format`.
    ///
    /// Byte-stable across every format/style pair (§6): nothing here is a clock,
    /// a duration, a path or a map iteration order.
    fn emit(&self, format: OutputFormat, report: &mut dyn Write) -> Result<()> {
        // The index is written only for a real bundle. See the type's docs: a
        // bare command's lines are a published shape.
        let bundled = self.declared > 1;
        match format {
            OutputFormat::Human => {
                for command in &self.commands {
                    let tag = if bundled {
                        format!("[{}] ", command.index)
                    } else {
                        String::new()
                    };
                    if bundled {
                        writeln!(report, "exec: {tag}exit {}", command.exit)?;
                    }
                    for capture in command.captures {
                        writeln!(
                            report,
                            "exec: {tag}{} {} byte(s) {}",
                            capture.stream,
                            capture.bytes,
                            capture.handle()
                        )?;
                    }
                }
                if bundled && self.commands.len() < self.declared {
                    // Said out loud rather than left to be inferred from a short
                    // list: a bundle that stopped early and one that ran clean
                    // must not look alike.
                    writeln!(
                        report,
                        "exec: {} of {} command(s) ran",
                        self.commands.len(),
                        self.declared
                    )?;
                }
                writeln!(report, "exec: exit {}", self.exit)?;
            }
            OutputFormat::Json => {
                writeln!(report, "{}", batten_facts::json::to_string_pretty(self)?)?;
            }
            OutputFormat::Jsonl => {
                // One record per line, hk's shape. The exit first, because a
                // reader tailing the stream wants the verdict before the detail.
                writeln!(
                    report,
                    "{}",
                    batten_facts::json::to_string(&batten_facts::json::json!({
                        "verb": self.verb,
                        "record": "exit",
                        "exit": self.exit,
                        "declared": self.declared,
                        "ran": self.commands.len(),
                    }))?
                )?;
                for command in &self.commands {
                    for capture in command.captures {
                        writeln!(
                            report,
                            "{}",
                            batten_facts::json::to_string(&batten_facts::json::json!({
                                "verb": self.verb,
                                "record": "capture",
                                "index": command.index,
                                "exit": command.exit,
                                "stream": capture.stream,
                                "bytes": capture.bytes,
                                "digest": capture.digest,
                            }))?
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Put `builder`'s child in its own process group, when `decision` says so.
///
/// Two halves, and the second is what makes the first safe to do at all: the
/// group, and the marker that tells a nested mise an ancestor is already managing
/// one. Grouping without propagating would leave mise making a second group under
/// Batten's, so Batten's `killpg` would reach mise and not the leaves — strictly
/// worse than not grouping, which is why they are one function.
///
/// `CommandExt::process_group` rather than mise's `pre_exec(setpgid)`: the
/// workspace forbids `unsafe`, and for this purpose the two are the same call.
///
/// ONE FUNCTION ON EVERY PLATFORM (#1276): it only decides, and [`lead_group`]
/// is the no-op where there are no groups, so a second cfg arm was a second
/// escape in the spawn census for a body that did nothing.
fn group_at_spawn(builder: &mut compio::process::Command, decision: GroupDecision) {
    if decision.groups() {
        lead_group(builder);
    }
}

/// Make the child of `builder` lead a process group of its own, marked so a
/// nested mise knows an ancestor already manages it.
///
/// [`group_at_spawn`]'s two halves without its decision, for a caller that always
/// owns the teardown: `mutate` runs a suite it must be able to end WHOLE, and a
/// suite left in the sweep's own group cannot be signalled apart from the sweep —
/// so killing it reached its direct child only, and every hung suite left its test
/// binary sleeping under init (CLOUD-2059).
///
/// ONE FUNCTION, THE PLATFORM SPLIT INSIDE IT (#1276): where there are no process
/// groups it leaves the builder alone, and a cfg twin carried a second escape in
/// the spawn census for that empty body.
pub(crate) fn lead_group(builder: &mut compio::process::Command) {
    #[cfg(unix)]
    {
        builder.process_group(0).env(TASK_PGID_MANAGED_ENV, "1");
    }
    #[cfg(not(unix))]
    let _ = builder;
}

/// Start a lock-wait helper (CLOUD-2789): this binary re-entered as `batten
/// __lock-wait <mode> <path>` ([`batten_ambient::lock_wait::helped`]), stdin piped so
/// the waiter can end it, both outputs discarded. The spawner the binary
/// installs ([`batten_ambient::lock_wait::install`]), so the one spawn `lock_wait`
/// needs is placed here, at the crate's spawn boundary, and `lock_wait` stays a
/// leaf.
///
/// # Errors
///
/// When this program cannot be named or the helper cannot start.
pub fn spawn_lock_helper(
    path: &Path,
    mode: batten_ambient::lock_wait::Mode,
) -> std::io::Result<std::process::Child> {
    spawn_lock_helper_as(&crate::own_image::running_image()?, path, mode)
}

/// [`spawn_lock_helper`] run as `program`: a suite drives the real binary.
///
/// # Errors
///
/// When the helper cannot start.
pub fn spawn_lock_helper_as(
    program: &Path,
    path: &Path,
    mode: batten_ambient::lock_wait::Mode,
) -> std::io::Result<std::process::Child> {
    batten_ambient::process::declared(program)
        .args(batten_ambient::lock_wait::helper_args(mode))
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
}

/// The on-disk note that a group is currently owned, and by which Batten.
///
/// Written **before** the wait and removed on a clean reap, so its presence means
/// "a Batten died holding a group". That asymmetry is the whole design: `SIGKILL`
/// cannot be caught, so the one case forwarding cannot help with is the one case
/// a record can — this is recordable, never preventable, and a clean run leaves
/// nothing behind to read.
///
/// Out of tree, under [`crate::state::repo_state_dir`], for the reason every
/// other piece of state is: a checkout stays clean and the record survives a
/// reclone. Pointer-only by nature — a pgid and nothing else.
struct GroupRecord {
    /// `None` when Batten is not managing a group, so there is nothing to clear.
    path: Option<std::path::PathBuf>,
}

impl GroupRecord {
    /// Note that `pgid` is owned, if `decision` says Batten owns it.
    ///
    /// # Errors
    ///
    /// Returns an error when the note cannot be written. Not a silent skip: a
    /// caller that asked Batten to own the tree has been told the leak is
    /// recoverable, and an unwritable record makes that untrue without saying so.
    fn write(
        env: &batten_ambient::host::HostEnv,
        repo_root: &Path,
        decision: GroupDecision,
        pgid: u32,
    ) -> Result<Self> {
        if !decision.groups() {
            return Ok(Self { path: None });
        }
        let dir =
            crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, repo_root))?
                .join("exec");
        std::fs::create_dir_all(&dir).context("create the exec group-record directory")?;
        // Keyed by Batten's OWN pid, not the group's: the reader's question is
        // "which supervisor died", and a second `exec` in the same checkout must
        // not overwrite the first one's note.
        let path = dir.join(format!("group.{}", std::process::id()));
        // ATOMIC, NOT SYNCED (CLOUD-2904): the note lets a sweep reclaim a group
        // whose supervisor died, and a power loss leaves no group to reclaim —
        // every process in it died too. Synced, it was a file and a directory
        // fsync before every owned child could start.
        crate::durable::replace_as(&path, format!("{pgid}\n"), crate::durable::Persist::Atomic)
            .context("record the owned process group")?;
        // CANCELLED BEFORE IT WAS REGISTERED: reap the group now, as the cancel
        // would have ([`cancel_owned_group`]).
        if std::fs::remove_file(cancelled_marker(&path)).is_ok() {
            let pgid = pgid.to_string();
            let _ = terminate_group(&pgid);
            let _ = escalate_group(&pgid);
        }
        Ok(Self { path: Some(path) })
    }

    /// Remove the note, because the child was reaped and the group is gone.
    fn clear(self) {
        if let Some(path) = self.path {
            // A record that cannot be removed is stale rather than harmful — it
            // names a pgid that no longer exists, and a reader must tolerate that
            // anyway, since a pid can be reused between the write and the read.
            drop(std::fs::remove_file(path));
        }
    }
}

/// Ends the supervised child on every exit that is not the clean one
/// (CLOUD-2238): an error returned between the spawn and the end of the drain,
/// or an unwind through it.
///
/// **MEASURED, AND IT HELD THE LANDING LOCK FOR 1H47M.** A spool write failed
/// with ENOSPC, the tee thread returned, the direct child died of the pipe it
/// lost, and `exec` returned the tee's error past a group it never signalled:
/// `land lap` and its `mutate sweep` kept building on a full disk until a manual
/// `pkill`. The only reaper ran on `land`'s abandon path.
///
/// Its owned group when Batten leads one, which reaches the grandchildren: TERM,
/// then KILL to whatever is still there, as [`cancel_owned_group`] does. Never
/// the caller's group. Then, unless it was already waited, the direct child:
/// sent KILL, whichever group it is in now, and reaped before `exec` returns.
struct Reaper {
    /// The child's pid, which is also its group's id when Batten owns one.
    child: u32,
    /// Whether Batten owns the child's group.
    grouped: bool,
    /// Whether to act on drop: cleared by [`Reaper::disarm`] on the clean exit.
    armed: bool,
    /// Whether the child was already waited, set by [`Reaper::reaped`]. A
    /// reaped pid is free for reuse, so nothing past that point signals or
    /// waits on it.
    reaped: std::cell::Cell<bool>,
}

impl Reaper {
    /// Armed over a just-spawned `child`.
    const fn arm(child: u32, decision: GroupDecision) -> Self {
        Self {
            child,
            grouped: decision.groups(),
            armed: true,
            reaped: std::cell::Cell::new(false),
        }
    }

    /// The child was waited: its pid is no longer this process's to signal.
    fn reaped(&self) {
        self.reaped.set(true);
    }

    /// End the owned group, when Batten leads one: TERM, then KILL to what is
    /// left. Its pgid stays this tree's while any member lives, so it is safe
    /// after the leader is reaped.
    fn end_group(&self) {
        if self.grouped {
            let pid = self.child.to_string();
            let _ = terminate_group(&pid);
            let _ = escalate_group(&pid);
        }
    }

    /// The clean exit: the child was waited and its output collected.
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.end_group();
        if self.reaped.get() {
            return;
        }
        // The direct child is KILLed whether or not it is still in the group it
        // led, so the wait below is bounded by that KILL. A SIGNAL IS
        // DELIVERED, NOT DONE: `kill` returns before the child is gone, so
        // without the wait `exec` returned its error past a child still exiting.
        end_process(self.child);
        await_reaped(self.child);
    }
}

/// A pipe end's identity — its inode on Linux, where `/proc` names a held pipe
/// `pipe:[<inode>]` — or `None` where it cannot be read.
#[cfg(target_os = "linux")]
fn pipe_identity(pipe: &impl std::os::fd::AsFd) -> Option<u64> {
    rustix::fs::fstat(pipe).ok().map(|stat| stat.st_ino)
}

/// No `/proc` to match a pipe against off Linux.
#[cfg(not(target_os = "linux"))]
fn pipe_identity<T>(_pipe: &T) -> Option<u64> {
    None
}

/// Whether a live member of the group `pgid` holds any of `pipes` open: a
/// process whose `/proc/<pid>/stat` names the group and one of whose
/// descriptors is `pipe:[<inode>]` for one of them. A zombie holds no
/// descriptor, so a member that already exited never counts.
#[cfg(target_os = "linux")]
fn group_holds(pgid: u32, pipes: &[Option<u64>]) -> bool {
    let held: Vec<String> = pipes
        .iter()
        .flatten()
        .map(|inode| format!("pipe:[{inode}]"))
        .collect();
    if held.is_empty() {
        return false;
    }
    // A GROUP WITH NO LIVE MEMBER HOLDS NOTHING, and one signal-0 probe says
    // so (CLOUD-2904): the scan below reads every process's `stat` on the
    // machine, 167M of a 201M-instruction in-process `step run` (callgrind,
    // 12 Dec), to answer a question that is already settled once the group
    // is empty — the common case after a clean exit.
    if let Some(group) = rustix::process::Pid::from_raw(i32::try_from(pgid).unwrap_or(0))
        && group_is_empty(group)
    {
        return false;
    }
    let Ok(table) = std::fs::read_dir("/proc") else {
        return false;
    };
    table.filter_map(Result::ok).any(|entry| {
        let dir = entry.path();
        let in_group = crate::fsio::stream::whole_text(dir.join("stat"))
            .ok()
            .and_then(|stat| stat_group(&stat))
            .is_some_and(|group| group == pgid);
        in_group
            && std::fs::read_dir(dir.join("fd")).is_ok_and(|fds| {
                fds.filter_map(Result::ok).any(|fd| {
                    std::fs::read_link(fd.path()).is_ok_and(|target| {
                        held.iter().any(|pipe| target.as_os_str() == pipe.as_str())
                    })
                })
            })
    })
}

/// Off Linux nothing can be read, so a clean run leaves its group alone, as
/// it always did.
#[cfg(not(target_os = "linux"))]
fn group_holds(_pgid: u32, _pipes: &[Option<u64>]) -> bool {
    false
}

/// The process group in one `/proc/<pid>/stat` line: the third field after
/// the parenthesised command, which may itself hold spaces and parentheses.
#[cfg_attr(
    all(not(target_os = "linux"), not(test)),
    expect(
        dead_code,
        reason = "read only where `/proc` exists; compiled everywhere so its case is"
    )
)]
fn stat_group(stat: &str) -> Option<u32> {
    let (_, after) = stat.rsplit_once(") ")?;
    after.split(' ').nth(2)?.parse().ok()
}

/// Block until the direct child `pid` has exited, and reap it. Only ever
/// called on a child not yet waited, whose pid nothing else can hold.
#[cfg(unix)]
fn await_reaped(pid: u32) {
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return;
    };
    // A forwarded signal can interrupt the wait; any other error (already
    // reaped, not our child) leaves nothing to wait for.
    while let Err(rustix::io::Errno::INTR) = rustix::process::waitid(
        rustix::process::WaitId::Pid(pid),
        rustix::process::WaitIdOptions::EXITED,
    ) {}
}

/// No processes to reap off unix.
#[cfg(not(unix))]
fn await_reaped(_pid: u32) {}

/// `SIGKILL` one process: the direct child of a group Batten does not own.
#[cfg(unix)]
fn end_process(pid: u32) {
    if let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
    }
}

/// No signals off unix; the child dies with its console.
#[cfg(not(unix))]
fn end_process(_pid: u32) {}

/// The signals Batten forwards to a group it owns.
///
/// The four job-control signals a caller sends *on purpose*. Deliberately not
/// `SIGKILL` (uncatchable, so a `kill -9` to Batten is recordable at best and
/// never preventable) and not `SIGUSR1`/`SIGUSR2`, which mean whatever a
/// consumer's own tooling has agreed they mean.
#[cfg(unix)]
pub(crate) const FORWARDED: &[i32] = &[
    signal_hook::consts::SIGHUP,
    signal_hook::consts::SIGINT,
    signal_hook::consts::SIGQUIT,
    signal_hook::consts::SIGTERM,
];

/// Signal forwarding for the lifetime of one managed child.
///
/// Absent — every field `None` — whenever [`GroupDecision::groups`] is false, so
/// an invocation with the opt-in off installs no disposition at all and the
/// process topology is byte-for-byte what it was before CLOUD-427.
#[cfg(unix)]
pub(crate) struct Forwarding {
    /// `None` when Batten is not managing this child's group.
    active: Option<ForwardingThread>,
}

/// The pieces of a live forwarder.
#[cfg(unix)]
struct ForwardingThread {
    /// Ends the `Signals` iterator, which is how the worker is asked to stop.
    handle: signal_hook::iterator::Handle,
    /// The worker itself, answering why it escalated, if it did.
    /// The worker's answer, sent once its task on the reactor ends.
    worker: std::sync::mpsc::Receiver<Option<Escalation>>,
    /// The signal Batten was sent, or `0` for none. Read once, after the join.
    received: std::sync::Arc<std::sync::atomic::AtomicI32>,
    /// The group to forward to, published by [`Forwarding::adopt`] once the
    /// child exists, or abandoned when the forwarder ends without one
    /// ([`Adoption`]).
    ///
    /// This slot is what lets the registry be installed BEFORE the spawn
    /// (CLOUD-746 S3). The worker can be parked on the signal stream while the
    /// group it will forward to does not exist yet, which is the whole point:
    /// the alternative orders the two the other way and leaves a window in
    /// which the child is a group leader and Batten still holds the default
    /// dispositions.
    adoption: AdoptionGuard,
    /// The write end of the worker's [`Wake`] pipe, poked once the main thread
    /// has reaped the leader: that reap raises no signal, and a worker parked
    /// on a group whose only remaining member it was would otherwise sleep
    /// out the grace (CLOUD-2904).
    poke: Option<std::os::unix::net::UnixStream>,
    /// This forwarder's place in [`forwarding`]'s count, released on every path:
    /// with the forwarder on an early `?` (one used to leave the count raised for
    /// the rest of the process), and in [`Forwarding::finish_reporting`] BEFORE
    /// the handle closes, since a closed forwarder answers no signal.
    live: Live,
}

/// One live forwarder in [`FORWARDING`]'s count, for as long as it exists.
#[cfg(unix)]
struct Live;

#[cfg(unix)]
impl Live {
    fn count() -> Self {
        FORWARDING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self
    }
}

#[cfg(unix)]
impl Drop for Live {
    fn drop(&mut self) {
        FORWARDING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Where the armed forwarder learns its group: [`Forwarding::adopt`] publishes
/// it, and the forwarder ending without one abandons it (CLOUD-2789).
///
/// A signal can land between arming and the spawn, which is the case CLOUD-746
/// S3 exists for: the child is about to exist, so the worker waits for it
/// rather than racing past it. It waits on THE EVENT, never a clock. Both ends
/// are in this process: the spawn's `adopt`, or every way the forwarder can end
/// first (an early `?` dropping it, `finish_reporting`), each of which drops
/// the [`AdoptionGuard`] and so abandons it. A grace bound stood here and
/// guarded no hang the guard does not end.
#[cfg_attr(
    all(not(unix), not(test)),
    expect(
        dead_code,
        reason = "the forwarder it serves is unix-only; compiled everywhere so its cases are"
    )
)]
#[derive(Debug, Default)]
struct Adoption {
    state: std::sync::Mutex<Adopted>,
    changed: std::sync::Condvar,
}

/// Where an [`Adoption`] stands.
#[cfg_attr(
    all(not(unix), not(test)),
    expect(
        dead_code,
        reason = "the forwarder it serves is unix-only; compiled everywhere so its cases are"
    )
)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Adopted {
    /// No group yet, and the forwarder still lives.
    #[default]
    Pending,
    /// The group led by this pid.
    Group(i32),
    /// The forwarder ended without one: there is nothing to forward to.
    Abandoned,
}

#[cfg_attr(
    all(not(unix), not(test)),
    expect(
        dead_code,
        reason = "the forwarder it serves is unix-only; compiled everywhere so its cases are"
    )
)]
impl Adoption {
    /// Settle it, once: a later publish or abandonment changes nothing.
    fn settle(&self, to: Adopted) {
        if let Ok(mut state) = self.state.lock()
            && *state == Adopted::Pending
        {
            *state = to;
            self.changed.notify_all();
        }
    }

    /// Block until it is settled: the group's id, or `None` when it was
    /// abandoned.
    fn wait(&self) -> Option<i32> {
        let state = self.state.lock().ok()?;
        let settled = self
            .changed
            .wait_while(state, |state| *state == Adopted::Pending)
            .ok()?;
        match *settled {
            Adopted::Group(raw) => Some(raw),
            Adopted::Pending | Adopted::Abandoned => None,
        }
    }
}

/// The forwarder's hold on its [`Adoption`]: dropping it abandons whatever was
/// never published, so a worker waiting on it always wakes.
#[cfg_attr(
    all(not(unix), not(test)),
    expect(
        dead_code,
        reason = "the forwarder it serves is unix-only; compiled everywhere so its cases are"
    )
)]
#[derive(Debug)]
struct AdoptionGuard(std::sync::Arc<Adoption>);

impl Drop for AdoptionGuard {
    fn drop(&mut self) {
        self.0.settle(Adopted::Abandoned);
    }
}

// PROCESS-WIDE: run before the process re-raises a terminating signal, which ends every run in it
/// What must run before Batten dies of a signal it was sent (CLOUD-1747).
///
/// One slot, because one caller needs it: `land` places a speculative bet that
/// rewrites the branch onto another session's head, and a signal that ends the
/// process mid-lap left the branch carrying those commits — measured on #1178,
/// where `TaskStop` sent SIGTERM and hard-killed inside 3s. Every re-raise path
/// in this module runs it first, and `land`'s own watcher runs it when no child
/// is running. Taken, so it runs at most once whichever path gets there first.
static ON_TERMINATE: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> =
    std::sync::Mutex::new(None);

// PROCESS-WIDE: the live forwarders of the signals the kernel delivers to this process
/// How many forwarders are live: while one is, it owns re-raising a signal after
/// its group's grace, and `land`'s watcher must not cut that short.
#[cfg(unix)]
static FORWARDING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Register the work a terminating signal must do first, replacing any earlier.
pub(crate) fn on_terminate(work: impl FnOnce() + Send + 'static) {
    if let Ok(mut slot) = ON_TERMINATE.lock() {
        *slot = Some(Box::new(work));
    }
}

/// Watch for a terminating signal while a speculative bet is armed: the
/// process's one listener outside a forwarded child (CLOUD-3135), owned here.
///
/// The forwarder also runs the unwind on its own re-raise; this
/// covers every moment it is not running a child (a fetch, a lease read, a wait
/// on CI), and runs the unwind AT the signal rather than after a child's grace.
/// It re-raises only when no forwarder owns the re-raise, so a child group still
/// gets its full grace. The slot is taken once, whichever path reaches it first.
/// Installed once per process; an unarmed signal finds the slot empty and takes
/// the default action. A registration that fails is retried by the next arm
/// rather than remembered as installed.
#[cfg(unix)]
pub(crate) fn unwind_on_terminating_signals() {
    // PROCESS-WIDE: whether this process registered its signal watch
    static WATCHING: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let Ok(mut installed) = WATCHING.lock() else {
        return;
    };
    if *installed {
        return;
    }
    // The forwarder's own set: a signal `exec` would forward is one this
    // process can be stopped by mid-bet.
    let Ok(signals) = signal_hook::iterator::Signals::new(FORWARDED) else {
        return;
    };
    *installed = true;
    // EVERY signal, not the first: a registration outlives its iterator, so a
    // watcher that stopped after one would leave the next SIGTERM ignored.
    // A TASK ON THE ONE REACTOR (CLOUD-3135), not a thread of its own: each
    // signal is awaited on the runtime's blocking pool and the iterator handed
    // back for the next.
    let _ = batten_ambient::reactor::spawn(move || async move {
        let mut signals = signals;
        loop {
            let waited = compio::runtime::spawn_blocking(move || {
                let next = signals.forever().next();
                (signals, next)
            })
            .await;
            let Ok((back, Some(signal))) = waited else {
                return;
            };
            signals = back;
            if forwarding() {
                run_on_terminate();
            } else {
                let _ = terminate(signal);
            }
        }
    });
}

/// Withdraw it: the state it would repair no longer exists.
pub(crate) fn clear_on_terminate() {
    if let Ok(mut slot) = ON_TERMINATE.lock() {
        *slot = None;
    }
}

/// Run it, once, if one is registered.
#[cfg(unix)]
pub(crate) fn run_on_terminate() {
    let work = ON_TERMINATE.lock().ok().and_then(|mut slot| slot.take());
    if let Some(work) = work {
        work();
    }
}

/// Whether a forwarder is live, so a signal's re-raise is already owned.
#[cfg(unix)]
pub(crate) fn forwarding() -> bool {
    FORWARDING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// Die of `signal` as its default disposition would, after the registered
/// work. The one re-raise every terminating path shares, so none skips the work.
///
/// # Errors
///
/// Only when the default disposition cannot be restored; on success it does not
/// return.
#[cfg(unix)]
pub(crate) fn terminate(signal: i32) -> Result<()> {
    run_on_terminate();
    // A LAND SIGNALLED ENDS ITS LAP CGROUP before it dies (9 Dec).
    end_own_lap_cgroup();
    // Restores the default disposition and raises on self, so this does not
    // return.
    signal_hook::low_level::emulate_default_handler(signal)
        .context("re-raise the signal Batten was sent")
}

// A SECOND SIGNAL ESCALATES AT ONCE, AND SAYS SO (CLOUD-746 S1, CLOUD-2059). The
// case reads the recorded reason, so a swallowed second signal shows up as the
// grace expiring rather than as a teardown that took longer.
#[cfg(unix)]
impl Forwarding {
    /// Install the registry **before** the spawn, if `decision` says Batten owns
    /// the group.
    ///
    /// **Before, and that ordering is the fix rather than a detail** (CLOUD-746
    /// S3). Arming after the spawn leaves a window — two `Drain::spawn` calls
    /// and two `Spool::open` calls, so file IO rather than a couple of
    /// instructions — in which the child already exists as a group leader and
    /// Batten still holds the DEFAULT dispositions. A `SIGTERM` landing there
    /// kills Batten instantly and orphans the group, which is the exact leak
    /// CLOUD-427 was filed to close, reachable through a window its own fix
    /// opened.
    ///
    /// **Not by blocking the signals across the spawn instead.** A signal mask
    /// survives `exec`, so the child would inherit blocked HUP/INT/QUIT/TERM and
    /// become unkillable by exactly the signals this forwarder delivers.
    /// Resetting it in the child needs `pre_exec`, which `unsafe_code =
    /// "forbid"` puts out of reach. Install-before-spawn is the only option
    /// rather than the preferred one.
    ///
    /// # Errors
    ///
    /// Returns an error when the signal registry cannot be installed. That is an
    /// internal error rather than a silent downgrade to unmanaged: a caller that
    /// asked Batten to own the tree and got an unowned one would find out by
    /// leaking processes, which is exactly the state this issue exists to end.
    pub(crate) fn arm(decision: GroupDecision, grace: Duration) -> Result<Self> {
        use std::sync::atomic::{AtomicI32, Ordering};

        if !decision.groups() {
            return Ok(Self { active: None });
        }
        // AN OWNED TREE'S ORPHANS ARE BATTEN'S TO REAP (CLOUD-2904). A member
        // whose own parent dies is reparented to the nearest subreaper, else to
        // PID 1; under a lazy init the dead orphan stays a zombie in the group,
        // `kill(-pgid, 0)` keeps finding it, and the forwarder waited out that
        // init's sweep (1.8 s measured) before re-raising. As the subreaper,
        // Batten adopts it and [`reap_orphans`] collects it on the next poll.
        become_subreaper();

        let mut signals = signal_hook::iterator::Signals::new(FORWARDED)
            .context("install the signal forwarder for the wrapped command")?;
        let handle = signals.handle();
        let received = std::sync::Arc::new(AtomicI32::new(0));
        let adoption = std::sync::Arc::new(Adoption::default());

        let seen = std::sync::Arc::clone(&received);
        let group = std::sync::Arc::clone(&adoption);
        let pair = Wake::pair();
        let poke = pair
            .as_ref()
            .and_then(|(_, writer)| writer.try_clone().ok());
        let body = move || {
            let first = {
                let mut stream = signals.forever();
                let Some(signal) = stream.next() else {
                    // The handle was closed: the child was reaped without Batten
                    // being signalled at all, which is every clean run.
                    return None;
                };
                signal
            };
            seen.store(first, Ordering::SeqCst);

            // The signal may have arrived before the spawn published a group.
            // Wait for one rather than dropping the signal on the floor, since
            // that window is precisely what arming early exists to cover.
            let pgid = group.wait().and_then(rustix::process::Pid::from_raw)?;
            // ARMED BEFORE THE GROUP IS SIGNALLED, so a member that dies on the
            // forwarded signal at once still wakes the loop below.
            let wake = pair.and_then(|(reader, writer)| Wake::arm(reader, &writer));
            if let Some(sig) = rustix::process::Signal::from_named_raw(first) {
                signal_group(pgid, sig);
            }
            // Escalate on the GROUP being empty, never on Batten's direct child
            // being reaped. The two come apart routinely and the difference is
            // the whole issue: a non-interactive shell sets a background job's
            // INT and QUIT to ignored, so `sh -c 'sleep 300 & wait'` dies on the
            // forwarded INT while the `sleep` it started does not. Waiting on the
            // child there would report a clean teardown over a live orphan.
            //
            // WOKEN, NOT POLLED (CLOUD-2904): the loop parks on [`Wake`] until a
            // child of Batten changes state or a forwarded signal arrives, so a
            // group that dies promptly — the common case — costs its own death
            // and not a poll interval. The last member of an owned group always
            // signals Batten: its parent is Batten, or a member that is still
            // alive, or — reparented — Batten as the subreaper.
            //
            // THE HOST'S CLOCK, never the run's: the grace bounds a wait on
            // kernel signals from live processes, which a fake cannot hurry.
            let deadline = batten_ambient::clock::Clock::host().deadline(grace);
            while !deadline.passed() {
                reap_orphans(pgid);
                if group_is_empty(pgid) {
                    return None;
                }
                // A SECOND SIGNAL ESCALATES (CLOUD-746 S1), and the stream is
                // read rather than left to queue. `Signals::new` has already
                // replaced the default disposition for all four, so a worker
                // that stops reading does not merely miss the second Ctrl-C —
                // it SWALLOWS it, and for the whole grace the only thing that
                // still gets out is `SIGKILL`. That is a regression against
                // having no handler at all, and it is what trains an operator
                // to reach for `kill -9`.
                //
                // `pending` rather than a second blocking read: this loop also
                // has a deadline and an empty-group exit to honour, and parking
                // on the stream would abandon both.
                if signals.pending().next().is_some() {
                    signal_group(pgid, rustix::process::Signal::KILL);
                    return Some(Escalation::SecondSignal);
                }
                // A WAKE THAT DID NOT ARM IS A GRACE THAT CANNOT BE WATCHED,
                // and it ends the way an expired one does (CLOUD-2904): never
                // a sleep standing in for the pipe.
                let Some(wake) = &wake else {
                    break;
                };
                wake.wait(&deadline);
            }
            signal_group(pgid, rustix::process::Signal::KILL);
            Some(Escalation::GraceExpired)
        };
        // ON THE ONE REACTOR (CLOUD-3135): the worker's blocking body runs on
        // its pool, and its answer comes back on a channel `finish` reads
        // where it used to join a thread of its own.
        let (done, worker) = std::sync::mpsc::channel();
        let _ = batten_ambient::reactor::spawn(move || async move {
            let answer = compio::runtime::spawn_blocking(body).await.ok().flatten();
            let _ = done.send(answer);
        });

        Ok(Self {
            active: Some(ForwardingThread {
                handle,
                worker,
                received,
                adoption: AdoptionGuard(adoption),
                poke,
                live: Live::count(),
            }),
        })
    }

    /// Publish the group the armed forwarder should forward to.
    ///
    /// `child_pid` **is** the group id: `process_group(0)` makes the child a
    /// group leader, so the two are the same number by construction rather than
    /// by a lookup that could race the child's death.
    ///
    /// # Errors
    ///
    /// Returns an error when the child's pid is not a usable group id — the same
    /// refuse-rather-than-downgrade posture arming has, and for the same reason.
    pub(crate) fn adopt(&self, child_pid: u32) -> Result<()> {
        let Some(active) = self.active.as_ref() else {
            return Ok(());
        };
        let Some(pgid) = i32::try_from(child_pid)
            .ok()
            .filter(|pgid| rustix::process::Pid::from_raw(*pgid).is_some())
        else {
            return Err(anyhow::anyhow!(
                "exec: the spawned child reported an unusable pid, so its group cannot be owned"
            ));
        };
        active.adoption.0.settle(Adopted::Group(pgid));
        Ok(())
    }

    /// Stop forwarding and report the signal Batten was sent, if any.
    ///
    /// Called immediately after the child is reaped. Closing the handle is what
    /// ends a worker parked on the signal stream, and the join is what orders the
    /// escalation before Batten's own exit — a supervisor that reported the
    /// teardown and then left it half-done would be the bug wearing the fix's
    /// clothes.
    pub(crate) fn finish(self) -> Option<i32> {
        self.finish_reporting().0
    }

    /// [`Self::finish`], and why the teardown escalated to `SIGKILL`, if it did.
    ///
    /// The reason is RECORDED so a case can tell a second signal that escalated
    /// at once from one that was swallowed until the grace ran out by reading it,
    /// rather than by timing the teardown against [`GROUP_GRACE`] (CLOUD-2059).
    pub(crate) fn finish_reporting(self) -> (Option<i32>, Option<Escalation>) {
        use std::sync::atomic::Ordering;

        let Some(active) = self.active else {
            return (None, None);
        };
        // OUT OF THE COUNT BEFORE THE HANDLE CLOSES. Once it is closed this
        // forwarder answers no signal, so a count still raised through the join
        // below would have the land watcher leave the re-raise to nobody.
        drop(active.live);
        // Abandoned before the join: a worker still waiting for a group that
        // never came wakes on it rather than holding the join.
        drop(active.adoption);
        // The leader is reaped by now; a worker parked on its group rechecks.
        if let Some(poke) = &active.poke {
            use std::io::Write as _;
            let _ = (&*poke).write(&[0]);
        }
        active.handle.close();
        // A worker that panicked has still recorded what it saw before it could,
        // and a panic on the way out is not worth failing a completed command for.
        let escalated = active.worker.recv().ok().flatten();
        let received = match active.received.load(Ordering::SeqCst) {
            0 => None,
            signal => Some(signal),
        };
        (received, escalated)
    }
}

/// Why a forwarder escalated the group it owned to `SIGKILL`.
///
/// Every platform names the type so `run_one` reads one shape; only unix ever
/// produces a value, because only unix forwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    all(not(unix), not(test)),
    expect(
        dead_code,
        reason = "only unix forwards a signal, so only unix and the tests construct an `Escalation`"
    )
)]
pub(crate) enum Escalation {
    /// A second signal arrived inside the grace, and the operator asked twice.
    SecondSignal,
    /// The group outlived [`GROUP_GRACE`] after the forwarded signal.
    GraceExpired,
}

impl Escalation {
    /// The pointer a notice carries.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Escalation::SecondSignal => "second-signal",
            Escalation::GraceExpired => "grace-expired",
        }
    }
}

/// [`Forwarding`] where there are no signals to forward.
#[cfg(not(unix))]
pub(crate) struct Forwarding;

#[cfg(not(unix))]
#[expect(
    clippy::unused_self,
    reason = "one interface across both platforms; the unix half reads its state"
)]
impl Forwarding {
    /// Always inactive: [`GroupDecision::observe`] never groups here.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "one signature across both platforms; the unix half genuinely fails"
    )]
    pub(crate) fn arm(_decision: GroupDecision, _grace: Duration) -> Result<Self> {
        Ok(Self)
    }

    /// Nothing to adopt: there is no group and no registry.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "one signature across both platforms; the unix half genuinely fails"
    )]
    pub(crate) fn adopt(&self, _child_pid: u32) -> Result<()> {
        Ok(())
    }

    /// Nothing was forwarded, so nothing escalated either.
    pub(crate) const fn finish_reporting(self) -> (Option<i32>, Option<Escalation>) {
        (None, None)
    }

    /// Nothing was forwarded, so nothing outranks the child's own status.
    pub(crate) const fn finish(self) -> Option<i32> {
        None
    }
}

/// Run `command`, teeing its streams, and report its exit code unchanged.
///
/// Returns [`ExitCode::Success`] only for a child that exited `0`; every other
/// code travels as a [`Passthrough`] error, which the binary boundary turns into
/// that exact status.
///
/// # Errors
///
/// Returns a [`UsageError`] when `command` is empty or names a program that
/// cannot be started, and a [`Passthrough`] for any non-zero child code. A store
/// that cannot be written is an internal error, never a silent skip: this is the
/// substrate a gate reads, and a capture that quietly did not happen is
/// indistinguishable from a command nobody checked. Nothing here returns
/// [`ExitCode::Violation`] of its own accord; a `2` from this verb came from the
/// child.
pub fn run(cache: &crate::config::ParseCache, command: &[String]) -> Result<ExitCode> {
    run_with(
        cache,
        command,
        &[],
        &ExecConfig::DEFAULT,
        &mut std::io::sink(),
    )
}

/// [`run`], with the output predicates to apply and where to report a hit.
///
/// # Errors
///
/// As [`run`].
pub fn run_with(
    cache: &crate::config::ParseCache,
    command: &[String],
    patterns: &[OutputPattern],
    settings: &ExecConfig,
    report: &mut dyn Write,
) -> Result<ExitCode> {
    // The repository root, not the cwd: `state::derive_repo_name` needs a real
    // final path component, and `.` has none — measured, as
    // `cannot derive a repository name from .`. Resolving through `git::repo_root`
    // also means a capture taken from a subdirectory lands in the same store as one
    // taken from the top, which is what makes a handle portable within a checkout.
    let root = crate::git::repo_root(Path::new("."))?;
    run_in_with(cache, &root, command, patterns, settings, report)
}

/// [`run`], with the repository root the capture is stored under.
///
/// # Errors
///
/// As [`run`].
pub fn run_in(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
) -> Result<ExitCode> {
    run_in_env(cache, repo_root, command, &[])
}

/// [`run_in`], with variables published into the child's environment.
///
/// **A PARAMETER RATHER THAN `std::env::set_var`, and the workspace forbids the
/// alternative outright.** Setting a variable on this process would be `unsafe`,
/// would outlive the call, and would reach every later child whether or not the
/// fact is still true — a bet unwound two laps ago would still be published.
///
/// It is also not an [`ExecConfig`] field: that struct is deserialized from
/// committed configuration, and these pairs are resolved per call from the state
/// of the run. A consumer must not be able to declare one.
///
/// # Errors
///
/// As [`run`].
pub fn run_in_env(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    published: &[(String, String)],
) -> Result<ExitCode> {
    run_in_with_env(
        cache,
        repo_root,
        command,
        &[],
        &ExecConfig::DEFAULT,
        published,
        &mut std::io::sink(),
    )
}

/// [`run_in`], with the output predicates to apply and where to report a hit.
///
/// # Errors
///
/// As [`run`].
pub fn run_in_with(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    patterns: &[OutputPattern],
    settings: &ExecConfig,
    report: &mut dyn Write,
) -> Result<ExitCode> {
    run_in_with_env(cache, repo_root, command, patterns, settings, &[], report)
}

/// [`run_in_with`], with variables published into the child's environment.
///
/// # Errors
///
/// As [`run`].
pub fn run_in_with_env(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    patterns: &[OutputPattern],
    settings: &ExecConfig,
    published: &[(String, String)],
    report: &mut dyn Write,
) -> Result<ExitCode> {
    let bundle = split_bundle(command)?;
    let outcomes = dispatch(cache, repo_root, &bundle, settings, published, next_run())?;
    report_bundle(
        cache, repo_root, &bundle, &outcomes, patterns, settings, report,
    )
}

/// [`run_in_with_env`] on the runtime the caller drives (CLOUD-3135): a step
/// graph's rows each await their command there, side by side.
///
/// # Errors
///
/// As [`run`].
pub(crate) async fn run_in_with_env_on(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    settings: &ExecConfig,
    published: &[(String, String)],
    report: &mut dyn Write,
) -> Result<ExitCode> {
    let bundle = split_bundle(command)?;
    let decided = Decided::observed(&cache.env(), settings, PIPE_DRAIN_TIMEOUT);
    let outcomes = dispatch_on(
        cache,
        repo_root,
        &bundle,
        settings,
        (published, None),
        next_run(),
        decided,
    )
    .await?;
    report_bundle(cache, repo_root, &bundle, &outcomes, &[], settings, report)
}

/// [`run_in_with`] with the pipe-drain budget supplied: the group decision is
/// observed as [`dispatch`] observes it, and the report is the one `exec`
/// writes. A case whose writer outlives the run by construction passes the
/// budget its event needs, so it never waits [`PIPE_DRAIN_TIMEOUT`] out
/// (CLOUD-2789, CLOUD-2904).
///
/// # Errors
///
/// As [`run`].
#[doc(hidden)]
pub fn run_in_within(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    settings: &ExecConfig,
    drain: Duration,
    report: &mut dyn Write,
) -> Result<ExitCode> {
    let bundle = split_bundle(command)?;
    let decided = Decided::observed(&cache.env(), settings, drain);
    let outcomes = dispatch_decided(
        cache,
        repo_root,
        &bundle,
        settings,
        &[],
        (next_run(), None),
        decided,
    )?;
    report_bundle(cache, repo_root, &bundle, &outcomes, &[], settings, report)
}

/// [`run_in_with_env`] with Batten owning the child's process group outright
/// (CLOUD-2955), whatever an ancestor's marker or the session says: a step's
/// body must be endable WHOLE by the next start of its step after this process
/// is killed, and a body left in the caller's group cannot be signalled apart
/// from it. SIGHUP, SIGINT, SIGQUIT and SIGTERM are forwarded to the group, and
/// the group is recorded under this process's pid ([`recorded_group`]) for as
/// long as the child runs.
///
/// # Errors
///
/// As [`run`].
/// Dispatch `command` as an OWNED tree and answer `(exit code, the signal
/// Batten received, the drain's notices)` rather than re-raising that signal,
/// with `grace` bounding how long a signalled group may stand before it is
/// killed (CLOUD-2904). The notices are what the binary prints on stderr after
/// the command's own bytes — a pipe that did not reach EOF among them — which
/// an in-process caller cannot read off a stream it does not own.
///
/// THE SEAM A CASE DRIVES THE FORWARDER THROUGH, IN ITS OWN PROCESS. Every
/// other entry re-raises a received signal with its default action, which is
/// right for the binary and ends a case that called it in-process; and the
/// production grace is [`GROUP_GRACE`], five seconds, which a tree holding a
/// child that ignores every catchable signal waits out in full. A case signals
/// its own process, the forwarder catches it, and the answer is data.
///
/// # Errors
///
/// As [`run_in_with_env`]: a command that cannot be split or spawned.
#[doc(hidden)]
pub fn run_owned_received(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    settings: &ExecConfig,
    grace: Duration,
) -> Result<(i32, Option<i32>, Vec<u8>)> {
    let bundle = split_bundle(command)?;
    let decided = Decided {
        group: GroupDecision::OWNED,
        drain: PIPE_DRAIN_TIMEOUT,
        grace,
    };
    let outcomes = dispatch_decided(
        cache,
        repo_root,
        &bundle,
        settings,
        &[],
        (next_run(), None),
        decided,
    )?;
    let received = outcomes.iter().find_map(|outcome| outcome.received);
    let notices = outcomes
        .iter()
        .flat_map(|outcome| outcome.notices.iter().copied())
        .collect();
    Ok((bundle_code(&outcomes), received, notices))
}

/// One owned command run at `repo_root` with `published` set, its report
/// written, on the runtime the caller is already driving (CLOUD-3135): a step
/// graph's in-process node awaits its child's streams here, one future from
/// its receipt check to the child's exit, never a blocking thread around a
/// nested `block_on`.
///
/// # Errors
///
/// A bundle that does not split, a dispatch that fails, or a report unwritten.
pub(crate) async fn run_owned_on(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    (command, beside): (&[String], Option<Beside>),
    settings: &ExecConfig,
    (published, hook): (&[(String, String)], Option<&OnWrite>),
    report: &mut dyn Write,
) -> Result<ExitCode> {
    let bundle = split_bundle(command)?;
    let decided = Decided {
        group: GroupDecision::OWNED,
        drain: PIPE_DRAIN_TIMEOUT,
        grace: GROUP_GRACE,
    };
    let _beside = beside.map(|start| compio::runtime::spawn(start()));
    let outcomes = dispatch_on(
        cache,
        repo_root,
        &bundle,
        settings,
        (published, hook),
        next_run(),
        decided,
    )
    .await?;
    report_bundle(cache, repo_root, &bundle, &outcomes, &[], settings, report)
}

/// The process group a Batten of pid `supervisor` recorded as owned
/// (`GroupRecord`), with the record's path: a record still present names a
/// Batten that died holding that group, or one still running.
pub(crate) fn recorded_group(
    env: &batten_ambient::host::HostEnv,
    repo_root: &Path,
    supervisor: u32,
) -> Option<(std::path::PathBuf, u32)> {
    let path = crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, repo_root))
        .ok()?
        .join("exec")
        .join(format!("group.{supervisor}"));
    let pgid = crate::fsio::stream::whole_text(&path)
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some((path, pgid))
}

/// Send SIGKILL to the process group led by `pgid`, best effort: the end of a
/// run whose supervisor is already dead (CLOUD-2955). Nothing where there are
/// no process groups.
pub(crate) fn kill_group(pgid: u32) {
    #[cfg(unix)]
    if let Some(group) = i32::try_from(pgid)
        .ok()
        .filter(|raw| *raw > 0)
        .and_then(rustix::process::Pid::from_raw)
    {
        signal_group(group, rustix::process::Signal::KILL);
    }
    #[cfg(not(unix))]
    let _ = pgid;
}

/// The published variable carrying a step's kept patterns (C6b, CLOUD-3044),
/// one per line: a run that publishes none spawns with the whole environment.
const KEEP_ENV_VAR: &str = "BATTEN_STEP_KEEP_ENV";

/// The published entry that spawns a run's children with only the variables
/// `patterns` name (`NAME` or `PREFIX*`), plus what the run publishes. A unit
/// then cannot read a variable its row never declared, so a receipt is never
/// minted over a read its key did not hold (conformance C6, C6b). A VALUE OF
/// THE RUN, NEVER OF THE PROCESS (CLOUD-3135).
pub(crate) fn keep_env_entry(patterns: &[String]) -> (String, String) {
    (KEEP_ENV_VAR.to_owned(), patterns.join("\n"))
}

/// Whether `name` is `pattern`, or begins with what precedes its `*`.
///
/// HERE, NOT IN `mutate::resume` (#1276, 10 Dec): `exec` naming `mutate` for
/// it (b5f330d) put `mutate`, `step`, `land`, `replay` and six more in the
/// closure of every module reaching `exec`, and `startup` reached 96 modules
/// past the recorded worst of 93 (`module_closure`).
#[must_use]
pub fn env_matches(name: &str, pattern: &str) -> bool {
    pattern
        .strip_suffix('*')
        .map_or(name == pattern, |prefix| name.starts_with(prefix))
}

/// Whether a child of the run that `published` describes may see `name`:
/// every name where the run published no [`keep_env_entry`].
fn declared_for(published: &[(String, String)], name: &str) -> bool {
    published
        .iter()
        .find(|(entry, _)| entry == KEEP_ENV_VAR)
        .is_none_or(|(_, patterns)| patterns.lines().any(|pattern| env_matches(name, pattern)))
}

/// [`keep_env_entry`]'s filter on one child's builder; nothing where the run
/// published none.
fn keep_only_declared(
    cache: &crate::config::ParseCache,
    builder: &mut compio::process::Command,
    published: &[(String, String)],
) {
    let Some((_, patterns)) = published.iter().find(|(name, _)| name == KEEP_ENV_VAR) else {
        return;
    };
    builder.env_clear();
    for (name, value) in cache.env().vars_os() {
        if name
            .to_str()
            .is_some_and(|name| patterns.lines().any(|pattern| env_matches(name, pattern)))
        {
            builder.env(name, value);
        }
    }
}

/// The variable a `land` exports its own pid in (`land::LAP_PID`, which
/// `lap_markers` publishes to the gate), so every step under its gate ends with
/// it even where a task runner between them survives (CLOUD-2955). Linux only,
/// as [`end_with_starter`]'s watch is.
#[cfg(target_os = "linux")]
pub(crate) const LAP_PID: &str = "BATTEN_LAND_LAP";

// PROCESS-WIDE: the cgroup leaf this process entered, ended when the process ends
/// END WITH THE LAP'S STARTER (CLOUD-2955): once any process this one runs
/// The lap cgroup leaf THIS process entered ([`enter_lap_cgroup`]), for
/// [`end_own_lap_cgroup`] to end when this process does.
#[cfg(target_os = "linux")]
static OWN_LEAF: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// End every process left in this process's own lap cgroup, then remove it
/// (9 Dec, crash-only).
///
/// A LAND THAT STOPS ENDS ITS TREE NOW, NOT AT THE NEXT START: a lap stopped at
/// its disk floor ended its gate, but the step's `cargo nextest` and the
/// `strace -DD` tracing it lead groups of their own, so they ran on under init
/// for 88 minutes, holding the step lock and writing a 20.5 GB trace the
/// collector could not sweep. Only the next land's start killed the dead
/// leaf. This process leaves the leaf first (its parent's `cgroup.procs`), as
/// a `cgroup.kill` would end it too. Best-effort: no leaf, or a leaf it cannot
/// leave, ends nothing, and the next start's kill stays the recovery.
pub(crate) fn end_own_lap_cgroup() {
    #[cfg(target_os = "linux")]
    {
        let Some(leaf) = OWN_LEAF.get() else {
            return;
        };
        let Some(parent) = leaf.parent() else {
            return;
        };
        // cgroupfs control writes, committed by the kernel on the write: no rename
        // or fsync applies, so each carries the `stream:` mark on its own line.
        let procs = parent.join("cgroup.procs");
        let moved = std::fs::write(&procs, std::process::id().to_string()); // stream: kernel control
        if moved.is_err() {
            return;
        }
        let _ = std::fs::write(leaf.join("cgroup.kill"), "1"); // stream: kernel control
        for _ in 0..10_000 {
            if std::fs::remove_dir(leaf).is_ok() {
                break;
            }
            std::thread::yield_now();
        }
        if let Some(name) = leaf.file_name() {
            // OUT OF THE v1 TWIN FIRST (15 Dec): this process was still its
            // member, so the `rmdir` failed busy on every lap and 2,355 empty
            // twins stood under the memory controller.
            let v1 = Path::new("/sys/fs/cgroup/memory");
            let _ = std::fs::write(v1.join("cgroup.procs"), std::process::id().to_string()); // stream: kernel control
            let _ = std::fs::remove_dir(v1.join(name));
        }
    }
}

/// Remove every v1 memory twin whose lap is dead (15 Dec): the start's sweep
/// reaches only the v2 leaves it can list, so a twin whose leaf was already
/// gone stood forever.
#[cfg(target_os = "linux")]
fn sweep_dead_v1_twins() {
    let Ok(entries) = std::fs::read_dir("/sys/fs/cgroup/memory") else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((_, owner)) = name
            .strip_prefix("batten-lap-")
            .and_then(|rest| rest.rsplit_once('-'))
        else {
            continue;
        };
        if !Path::new(&format!("/proc/{owner}")).exists() {
            let _ = std::fs::remove_dir(entry.path());
        }
    }
}

/// Put this lap in a cgroup v2 child of its own, after killing whatever a lap
/// of the same clone left in one (CLOUD-2970 part 1).
///
/// A PROCESS GROUP CANNOT HOLD A LAP: nextest gives every test its own group
/// and a body may `setsid`, so a `SIGKILLed` lap's [`kill_group`] reaches its
/// direct group only. A cgroup holds every descendant whatever group or
/// session it moves to, and `cgroup.kill` ends them all in one write. The
/// leaf is named by the clone and this process's pid, so a start kills only a
/// leaf whose owner is dead, never a live lap's, and removes it.
///
/// BEST-EFFORT, never a refusal: a host with no writable cgroup2 (no root, no
/// delegation, not Linux) keeps the group kill as its only recovery.
///
/// CALLED ONCE PER PROCESS (CLOUD-2991), and the answer is the [`Boundary`]
/// it armed: a second call cannot answer, since `create_dir` fails on this
/// process's own existing leaf and it would report [`Boundary::Group`].
///
/// [`Boundary`]: Boundary
/// [`Boundary::Group`]: Boundary::Group
#[must_use]
pub fn enter_lap_cgroup(root: &Path) -> Boundary {
    #[cfg(target_os = "linux")]
    {
        let Some(mount) = cgroup2_mount() else {
            return Boundary::Group;
        };
        let canonical = crate::git::canonical(root);
        let clone = blake3::hash(canonical.as_os_str().as_encoded_bytes()).to_hex();
        let prefix = format!("batten-lap-{}-", &clone[..16]);
        sweep_dead_v1_twins();
        if let Ok(entries) = std::fs::read_dir(&mount) {
            for entry in entries.filter_map(Result::ok) {
                // ANY DEAD LAP'S LEAF, NOT ONLY THIS CLONE'S: its owner is gone,
                // so whatever it holds is a leftover, and leaves of clones that
                // never lap again would otherwise stay forever.
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(owner) = name
                    .strip_prefix("batten-lap-")
                    .and_then(|rest| rest.rsplit_once('-'))
                    .map(|(_, owner)| owner)
                else {
                    continue;
                };
                if std::path::Path::new(&format!("/proc/{owner}")).exists() {
                    continue;
                }
                let leaf = entry.path();
                // stream: a cgroupfs control write, committed by the kernel on
                // the write itself; cgroupfs has no temp file to rename.
                let _ = std::fs::write(leaf.join("cgroup.kill"), "1"); // stream: kernel control
                // `rmdir` succeeds once the kernel has reaped every member;
                // bounded, so a member it cannot reap never wedges the start.
                for _ in 0..10_000 {
                    if std::fs::remove_dir(&leaf).is_ok() {
                        break;
                    }
                    std::thread::yield_now();
                }
                // ITS MEMORY CAP'S v1 TWIN (CLOUD-2970), emptied by the kill above.
                let _ = std::fs::remove_dir(Path::new("/sys/fs/cgroup/memory").join(&name));
            }
        }
        let leaf = mount.join(format!("{prefix}{}", std::process::id()));
        // ARMED ONLY ONCE THIS PROCESS IS A MEMBER: a leaf it made but could
        // not join holds nothing, so that is still the group kill alone.
        // stream: a cgroupfs control write, committed by the kernel on the write.
        let join = || std::fs::write(leaf.join("cgroup.procs"), std::process::id().to_string()); // stream: kernel control
        if std::fs::create_dir(&leaf).is_ok() && join().is_ok() {
            let name = format!("{prefix}{}", std::process::id());
            if let Some(total) = mem_total_bytes() {
                let _ = cap_lap_memory(
                    Some(Path::new("/sys/fs/cgroup/memory")),
                    &leaf,
                    &name,
                    std::process::id(),
                    total,
                );
            }
            let _ = OWN_LEAF.set(leaf.clone());
            return Boundary::Cgroup(leaf);
        }
        Boundary::Group
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root;
        Boundary::Group
    }
}

/// What the lap leaves the harness, in bytes (CLOUD-2970). Measured on this
/// container, 4 Dec: the session's own processes (the agent, rust-analyzer,
/// three language servers) held about 1.6 GiB; this keeps more than twice that.
pub const LAP_MEMORY_HEADROOM: u64 = 4 << 30;

/// The machine's memory, in bytes, from `/proc/meminfo`'s `MemTotal`.
#[cfg(target_os = "linux")]
fn mem_total_bytes() -> Option<u64> {
    // FOLDED TO THE ONE LINE IT ASKS FOR (CLOUD-3134), then stopped.
    let total = crate::fsio::stream::fold_lines("/proc/meminfo", None, |_, line| {
        match line.strip_prefix("MemTotal:") {
            Some(rest) => std::ops::ControlFlow::Break(Some(rest.to_owned())),
            None => std::ops::ControlFlow::Continue(None),
        }
    })
    .ok()
    .flatten();
    total
        .as_deref()
        .and_then(|rest| rest.trim().strip_suffix("kB"))
        .and_then(|kb| kb.trim().parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

/// CAP THE LAP BELOW THE MACHINE, so an exhausted lap is what the kernel kills
/// (CLOUD-2970). Measured 3–4 Dec: four container restarts, each the
/// container's OOM killer taking the agent while a lap or a test build held
/// the memory; the boundary leaf could `cgroup.kill` its children but bounded
/// nothing. The cap is `total` less [`LAP_MEMORY_HEADROOM`], written as
/// `memory.max` on the v2 leaf where the controller is enabled there, and, on a
/// hybrid host whose memory controller is v1, as `memory.limit_in_bytes` on a
/// v1 leaf of the same name that `pid` joins. Children inherit both.
///
/// BEST-EFFORT like the boundary itself: a write that fails leaves the lap
/// uncapped, never refused. Answers whether any cap was written.
#[must_use]
pub fn cap_lap_memory(
    v1_root: Option<&Path>,
    v2_leaf: &Path,
    name: &str,
    pid: u32,
    total: u64,
) -> bool {
    let limit = total.saturating_sub(LAP_MEMORY_HEADROOM);
    if limit == 0 {
        return false;
    }
    let mut capped = false;
    let v2_max = v2_leaf.join("memory.max");
    if v2_max.exists() {
        // stream: a cgroupfs control write, committed by the kernel on the write.
        capped |= std::fs::write(&v2_max, limit.to_string()).is_ok(); // stream: kernel control
    }
    if let Some(v1_root) = v1_root.filter(|root| root.join("memory.limit_in_bytes").exists()) {
        let leaf = v1_root.join(name);
        let made = std::fs::create_dir(&leaf).is_ok() || leaf.is_dir();
        // stream: cgroupfs control writes, committed by the kernel on the write.
        let limited =
            made && std::fs::write(leaf.join("memory.limit_in_bytes"), limit.to_string()).is_ok(); // stream: kernel control
        let joined = limited && std::fs::write(leaf.join("cgroup.procs"), pid.to_string()).is_ok(); // stream: kernel control
        capped |= joined;
    }
    capped
}

/// Where a writable cgroup2 hierarchy is mounted: the unified mount of a
/// hybrid host, or the root of a pure-v2 one.
#[cfg(target_os = "linux")]
fn cgroup2_mount() -> Option<std::path::PathBuf> {
    let mounts = crate::fsio::stream::whole_text("/proc/self/mounts").ok()?;
    mounts.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (_, at, kind) = (fields.next()?, fields.next()?, fields.next()?);
        (kind == "cgroup2").then(|| std::path::PathBuf::from(at))
    })
}

/// One background run of `work` at a time beside a synchronous caller: a
/// [`Coalesced::wake`] while one runs is the running pass's to see, through the
/// caller's own dirty flag, and starts nothing (CLOUD-3135). The receipt
/// drainer and the pass promoter are both this; the thread is owned here.
pub(crate) struct Coalesced {
    running: std::sync::Mutex<Option<Run>>,
}

/// One pass in flight on the reactor.
struct Run {
    /// Sent once the pass ends.
    ended: std::sync::mpsc::Receiver<()>,
    /// Set once the pass ends, read without waiting.
    finished: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Run {
    fn finished(&self) -> bool {
        self.finished.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Coalesced {
    /// A worker, idle: its passes are tasks on the one reactor, which names
    /// no thread per worker.
    pub(crate) const fn new() -> Self {
        Self {
            running: std::sync::Mutex::new(None),
        }
    }

    /// Start `work` unless a run is still going; a finished one is dropped.
    /// ON THE ONE REACTOR (CLOUD-3135): the pass runs on its blocking pool,
    /// never a thread of its own.
    pub(crate) fn wake(&self, work: impl FnOnce() + Send + 'static) {
        let Ok(mut running) = self.running.lock() else {
            return;
        };
        if running.as_ref().is_some_and(|run| !run.finished()) {
            return;
        }
        let (done, ended) = std::sync::mpsc::channel();
        let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&finished);
        let started = batten_ambient::reactor::spawn(move || async move {
            let _ = compio::runtime::spawn_blocking(work).await;
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = done.send(());
        });
        *running = started.then_some(Run { ended, finished });
    }

    /// Wait for the run in flight, if any.
    pub(crate) fn join(&self) {
        let run = self
            .running
            .lock()
            .ok()
            .and_then(|mut running| running.take());
        if let Some(run) = run {
            let _ = run.ended.recv();
        }
    }
}

/// Run each registered action once the process its pidfd names has exited:
/// THE PROCESS'S ONE LIFELINE (CLOUD-3135).
///
/// A starter, a parent and a suite owner each end this process when they go.
/// Each was its own thread parked in `poll` on one pidfd; now every pidfd
/// joins one set and one listener, owned here, polls them all with an
/// `eventfd` that wakes it for each registration. An action ends the
/// process or returns; a wait that fails claims no exit and stops listening.
#[cfg(target_os = "linux")]
pub(crate) mod lifeline {
    use rustix::fd::OwnedFd;

    /// What runs once a watched process has exited.
    type Then = Box<dyn FnOnce() + Send>;

    // PROCESS-WIDE: exit watches on this process's own children, for its one listener
    /// Registrations the listener has not yet taken into its set.
    static PENDING: std::sync::Mutex<Vec<(OwnedFd, Then)>> = std::sync::Mutex::new(Vec::new());

    // PROCESS-WIDE: the wake of this process's one child-exit listener
    /// The listener's wake, made with the listener on the first registration.
    static WAKE: std::sync::OnceLock<Option<OwnedFd>> = std::sync::OnceLock::new();

    /// Run `then` once the process `pidfd` names has exited.
    pub(crate) fn when_gone(pidfd: OwnedFd, then: Then) {
        if let Ok(mut pending) = PENDING.lock() {
            pending.push((pidfd, then));
        }
        let wake = WAKE.get_or_init(|| {
            let wake = rustix::event::eventfd(0, rustix::event::EventfdFlags::CLOEXEC).ok()?;
            let listening = wake.try_clone().ok()?;
            // ON THE ONE REACTOR (CLOUD-3135): the listener's poll loop runs on
            // its blocking pool, not a thread of its own.
            batten_ambient::reactor::spawn(move || async move {
                let _ = compio::runtime::spawn_blocking(move || listen(&listening)).await;
            })
            .then_some(wake)
        });
        if let Some(wake) = wake {
            let _ = rustix::io::write(wake, &1_u64.to_ne_bytes());
        }
    }

    /// Poll every taken pidfd and `wake`; run and drop each that reads ready.
    fn listen(wake: &OwnedFd) {
        let mut watched: Vec<(OwnedFd, Then)> = Vec::new();
        loop {
            if let Ok(mut pending) = PENDING.lock() {
                watched.append(&mut pending);
            }
            let ready: Vec<bool> =
                {
                    let mut fds: Vec<rustix::event::PollFd<'_>> = std::iter::once(
                        rustix::event::PollFd::new(wake, rustix::event::PollFlags::IN),
                    )
                    .chain(watched.iter().map(|(fd, _)| {
                        rustix::event::PollFd::new(fd, rustix::event::PollFlags::IN)
                    }))
                    .collect();
                    match rustix::event::poll(&mut fds, None) {
                        Ok(_) => fds.iter().map(|fd| !fd.revents().is_empty()).collect(),
                        Err(rustix::io::Errno::INTR) => continue,
                        Err(_) => return,
                    }
                };
            if ready.first() == Some(&true) {
                let mut count = [0_u8; 8];
                let _ = rustix::io::read(wake, &mut count);
            }
            for at in (0..watched.len()).rev() {
                if ready.get(at + 1) == Some(&true) {
                    let (_, then) = watched.swap_remove(at);
                    then();
                }
            }
        }
    }
}

/// When the starter of the current lap exits, every process this one started
/// is sent SIGKILL and this one exits 3.
///
/// A SIGKILL of `mise run verify` left its whole lap running: mise leads a
/// process group per task, so its `sh -c` child is reparented to init and the
/// `step graph run` under it, its `mise run <gate>` children and their
/// `step run`s go on recording and publishing (CLOUD-2904, "Defect 1"). The
/// direct parent is that surviving `sh`, so what is watched is every ancestor
/// up to init, each by a pidfd that turns readable when it exits — no timer,
/// and nothing the dead starter has to do. `mutate::watch_parent` is the same
/// wait over the parent alone.
///
/// THE CALLER IS A CHILD SUBREAPER, so a descendant whose own parent dies
/// (a body's `&`, a step whose runner was killed) is reparented here, never to
/// init, and is still found when the lap ends. The end stops every descendant
/// first, so none forks or reparents while the set is read, then kills them.
///
/// LINUX ONLY: pidfds and the subreaper bit are Linux's; elsewhere a lap keeps
/// the behaviour it had, and the next start's group kill ([`kill_group`]) stays
/// the only recovery.
pub(crate) fn end_with_starter(cache: &crate::config::ParseCache) {
    #[cfg(target_os = "linux")]
    {
        let me = rustix::process::getpid();
        if rustix::process::set_child_subreaper(Some(me)).is_err() {
            return;
        }
        let open = |pid| rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty());
        let mut watched: Vec<rustix::fd::OwnedFd> = ancestors(me)
            .into_iter()
            .filter_map(|pid| open(pid).ok())
            .collect();
        // THE LAP'S OWNER, when a `land` exported one: watched like an
        // ancestor, and already gone means this process was started by an
        // orphaned fan after the lap died, so it ends before doing anything.
        if let Some(owner) = cache
            .env()
            .var(LAP_PID)
            .and_then(|raw| raw.trim().parse::<i32>().ok())
            .and_then(rustix::process::Pid::from_raw)
        {
            match open(owner) {
                Ok(fd) => watched.push(fd),
                Err(rustix::io::Errno::SRCH) => {
                    std::process::exit(crate::ExitCode::Internal.code())
                }
                Err(_) => {}
            }
        }
        if watched.is_empty() {
            return;
        }
        for fd in watched {
            lifeline::when_gone(
                fd,
                Box::new(move || {
                    end_descendants(me);
                    std::process::exit(crate::ExitCode::Internal.code())
                }),
            );
        }
    }
}

/// The processes `me` runs under, nearest first, init excluded: read off each
/// one's `/proc/<pid>/stat` parent field. Bounded, so a cycle read across a
/// pid's reuse cannot loop.
#[cfg(target_os = "linux")]
fn ancestors(me: rustix::process::Pid) -> Vec<rustix::process::Pid> {
    let mut found = Vec::new();
    let mut at = me;
    while found.len() < 64 {
        let Some(parent) = parent_of(at).filter(|parent| parent.as_raw_nonzero().get() > 1) else {
            break;
        };
        found.push(parent);
        at = parent;
    }
    found
}

/// `pid`'s parent, from the field after the state in `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn parent_of(pid: rustix::process::Pid) -> Option<rustix::process::Pid> {
    let body =
        crate::fsio::stream::whole_text(format!("/proc/{}/stat", pid.as_raw_nonzero())).ok()?;
    let raw: i32 = body
        .get(body.rfind(')')? + 1..)?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    rustix::process::Pid::from_raw(raw)
}

/// Every live process whose parent chain reaches `me`.
#[cfg(target_os = "linux")]
fn descendants(me: rustix::process::Pid) -> std::collections::BTreeSet<i32> {
    let mut parents: Vec<(i32, i32)> = Vec::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            .and_then(rustix::process::Pid::from_raw)
        else {
            continue;
        };
        if let Some(parent) = parent_of(pid) {
            parents.push((pid.as_raw_nonzero().get(), parent.as_raw_nonzero().get()));
        }
    }
    let mut found = std::collections::BTreeSet::new();
    let mut frontier = vec![me.as_raw_nonzero().get()];
    while let Some(parent) = frontier.pop() {
        for (pid, _) in parents.iter().filter(|(_, of)| *of == parent) {
            if found.insert(*pid) {
                frontier.push(*pid);
            }
        }
    }
    found
}

/// Stop, then kill, every descendant of `me`, reaping what is reparented here,
/// until none is left. Stopped first: a stopped process neither forks nor
/// exits, so the set read after the stops is the whole tree.
#[cfg(target_os = "linux")]
fn end_descendants(me: rustix::process::Pid) {
    let send = |pid: i32, signal: rustix::process::Signal| {
        if let Some(pid) = rustix::process::Pid::from_raw(pid) {
            let _ = rustix::process::kill_process(pid, signal);
        }
    };
    for _ in 0..64 {
        let mut seen = descendants(me);
        if seen.is_empty() {
            return;
        }
        loop {
            for pid in &seen {
                send(*pid, rustix::process::Signal::STOP);
            }
            let now = descendants(me);
            if now.is_subset(&seen) {
                break;
            }
            seen.extend(now);
        }
        for pid in &seen {
            send(*pid, rustix::process::Signal::KILL);
        }
        while let Ok(Some(_)) = rustix::process::waitpid(None, rustix::process::WaitOptions::NOHANG)
        {
        }
    }
}

// -- The named lock a child may be held under (CLOUD-1710) -------------------
//
// `mise-tasks/with-lock.sh` is retired onto this. Everything about WHAT a lock
// means stays in `task.rs` — the atomic create-or-fail, the empty pid file that
// reads as held rather than free, the two-sighting dead-holder reclaim — because
// a second implementation of a lock is the two-authorities class CLOUD-857
// measured. What lives here is the WRAPPING the shell also had and
// `task::singleton_acquire` does not: hold it across a child, and drop it on
// every exit path.
//
// The mutations target the two decisions a naive lock loses, which are exactly
// the two `tests/with-lock.bats` asserted and which acquire/release cannot tell
// apart. The third targets the verdict, which is the whole product of a wrapper;
// its row sits on `run_exec` in `lib.rs`, the code that carries the verdict.
//
// REPAIRED, all three having never run (CLOUD-2059): the first's `|` alternation
// split the row into six fields; the second rewrote every `attempts` in the file
// and broke the build, so its suite never ran; and the third named a binding in
// another file — a row only mutates the source that declares it — so it changed
// its own line and nothing else.
//
// AND THEN WITHDRAWN, the first two being unprovable once they ran (CLOUD-2059).
// The first mutated toward the pre-CLOUD-1895 reading (an empty holder is HELD)
// and named a case that no longer exists. Re-aimed at this file's own decision —
// a reclaim acquires — it was equivalent: the refused arm hands a `Reclaimed` to
// `task::report_claim`, which answers it as success, so no exit code here can
// tell the two apart. The second capped the asks at one, and a dead holder is
// reclaimed inside one ask, so it was equivalent too. Both decisions live in
// `task::singleton_acquire_at`, whose own row (`an-empty-pid-file-is-a-live-holder`)
// is red; a row here could only restate it.

/// How long the queue is when the caller does not say — the shell's own default
/// (600s at one ask per 100ms), stated as the count it always was.
pub const LOCK_ATTEMPTS_DEFAULT: usize = 6000;

/// The interval between two asks for a held lock.
///
/// `mise-tasks/with-lock.sh`'s `sleep 0.1`, carried unchanged. Fixed rather than
/// a flag: `--lock-attempts` is the bound a caller has a reason to move, and a
/// second knob over the same wait would let two callers spell one length two
/// ways.
const LOCK_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// Where a lock lives, which decides what it serializes.
///
/// **Two arms because the resource decides, not the caller's taste.** A lock
/// under `$GIT_DIR` serializes one clone's own work, which is
/// `batten singleton`'s "one task per clone" and what `mise run alive` can
/// enumerate. A lock at a path serializes a resource the clone does not own —
/// a mise install tree, a rustup toolchain — where every checkout on the machine
/// has to form one queue or CLOUD-220 returns by another route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockPlace {
    /// Keyed under `$GIT_DIR`, scoped to this clone.
    Key(String),
    /// At an explicit path, scoped to whatever lives there.
    Path(PathBuf),
}

/// What `--lock` asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Lock {
    /// Where the lock lives.
    pub place: LockPlace,
    /// How many times to ask before reporting it held.
    pub attempts: usize,
    /// What the wait is FOR, for the refusal line.
    pub label: String,
}

/// Holds one clone's singleton lock for as long as this value lives.
///
/// **A `Drop` rather than a release at each return**, which is the shell's exit
/// trap expressed in the type system: the caller has several exits and one of
/// them is an error path carrying the child's own code, and a release a reader
/// has to find on all of them is one a later edit drops. The shell names the
/// cost of getting this wrong: *"a failure that leaves the lock held wedges
/// every later caller for the full timeout, turning one red run into a stuck
/// repo."*
///
/// The residual is a `SIGKILL`, where no destructor runs and no trap fired
/// either. That is not a gap this needs to close, and the shell says why: an
/// abandoned lock is reclaimed by the dead-holder sighting in
/// [`task::singleton_queue`], so it costs one ask rather than the whole queue.
#[derive(Debug)]
pub struct HeldLock {
    lock: PathBuf,
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        task::singleton_release_at(&self.lock);
    }
}

/// What asking for a lock produced.
///
/// Three arms rather than an `Option`, because "no lock was asked for" and "the
/// lock was asked for and refused" are opposite answers an `Option` would spell
/// the same way — and the second carries a code the first has no business
/// naming.
#[derive(Debug)]
pub enum LockOutcome {
    /// No lock was asked for; this is an ordinary unlocked run.
    Unlocked,
    /// The lock is this process's until the guard drops.
    ///
    /// The value is never read, and that is the mechanism rather than an
    /// oversight: what it does happens in [`HeldLock::drop`], so the field is
    /// the lock's lifetime expressed as a binding.
    Held(HeldLock),
    /// The lock could not be taken, and this is what to exit.
    Refused(ExitCode),
}

/// Take the lock `want` names, queueing behind a live holder.
///
/// A held lock is a verdict about this clone and reports as
/// [`ExitCode::Violation`]; an unresolvable git dir is could-not-look and
/// reports as [`ExitCode::Internal`] — never "nothing holds it", which is how
/// two of them start. Both readings are [`crate::task::report_claim`]'s rather
/// than restated here, so the lock has one authority on what its answers mean.
///
/// **Ported onto the engine's exit table, not the corpus's.** The retiring shell
/// spelled a held lock `1`; `crate::exit` spells a verdict `2`, and carrying the
/// inversion across would be the defect CLOUD-1718 exists to name.
///
/// # Errors
///
/// Propagates a write failure on the report channel.
pub fn hold(
    clock: &batten_ambient::clock::Clock,
    env: &batten_ambient::host::HostEnv,
    want: Option<&Lock>,
    err: &mut dyn Write,
) -> Result<LockOutcome> {
    let Some(want) = want else {
        return Ok(LockOutcome::Unlocked);
    };
    let pid = std::process::id().to_string();
    let (lock, claim) = match &want.place {
        LockPlace::Key(key) => {
            // **THE KEY MAY NOT LEAVE THE LOCK DIRECTORY** (review of #928).
            // `Path::join` DISCARDS the prefix for an absolute operand and honours
            // `..`, so `--lock /tmp/shared` and `--lock ../../x` each resolved
            // outside `$GIT_DIR` — serialising a resource the caller did not name
            // and erasing the whole distinction from `--lock-path`, which exists
            // precisely to say "outside the repository, deliberately".
            //
            // REFUSED RATHER THAN ENCODED, because the two flags mean different
            // things: silently flattening `/tmp/shared` into a file name would
            // make `--lock` accept a spelling whose meaning it then changes. A
            // caller who wants that path already has the flag for it, and the
            // refusal names it.
            if Path::new(key.as_str()).components().any(|part| {
                matches!(
                    part,
                    std::path::Component::RootDir
                        | std::path::Component::ParentDir
                        | std::path::Component::Prefix(_)
                )
            }) {
                writeln!(
                    err,
                    "::error:: exec: --lock takes a name under the git dir, not a path that leaves it — use --lock-path for a lock outside the repository"
                )?;
                return Ok(LockOutcome::Refused(ExitCode::Usage));
            }
            let Ok(git_dir) = crate::git::store_git_dir(env, Path::new(".")) else {
                writeln!(
                    err,
                    "::error:: exec: --lock names a lock under the git dir, and this is not a git repository — use --lock-path for a lock outside one"
                )?;
                return Ok(LockOutcome::Refused(ExitCode::Internal));
            };
            let lock = git_dir.join(task::SINGLETON_DIR).join(key);
            let claim = task::singleton_acquire_at(clock, &lock, &pid, LOCK_POLL, want.attempts);
            (lock, claim)
        }
        LockPlace::Path(path) => {
            let claim = task::singleton_acquire_at(clock, path, &pid, LOCK_POLL, want.attempts);
            (path.clone(), claim)
        }
    };
    match claim {
        task::Claim::Taken | task::Claim::Reclaimed(_) => Ok(LockOutcome::Held(HeldLock { lock })),
        // Stdout belongs to the child even on the path where there is no child:
        // a caller parsing this command's stdout must not find a lock's
        // narration in it, so the success channel is a sink here.
        refused => Ok(LockOutcome::Refused(task::report_claim(
            &refused,
            &want.label,
            &mut std::io::sink(),
            err,
        )?)),
    }
}

/// Run a command and report WHICH declared patterns its output matched,
/// whatever it exited.
///
/// # This asks a different question from [`run_in_with_env`], and the difference
/// is the exit code
///
/// [`report_bundle`] scans for patterns only on a `0`, and says so in as many
/// words: *"Only `0` is promotable, and only a declared pattern promotes it."*
/// That is right for CLOUD-117, whose question is **is this green run lying** —
/// a child that already failed needs no promotion, and re-deciding a failure
/// Batten did not diagnose would make the wrapper's verdict unreadable.
///
/// The question here is the other one: **a run already failed, and what KIND of
/// failure was it.** CLOUD-861 is the measured case — a `verify` that died on a
/// full disk is not a defect in the tree, and reporting it as one sends an
/// author to reproduce a condition their branch did not create. Reusing the
/// promotion path could not answer it, because the promotion path returns before
/// it scans.
///
/// So this is a sibling rather than a flag on that one: one function answering
/// both questions would have to decide, per caller, whether a hit means *promote
/// this success* or *explain this failure*, and those produce opposite verdicts
/// from identical inputs.
///
/// # It returns hits, never bytes
///
/// [`Hit`] is `stream:line id` and carries no matched text, so a caller learns
/// which class of failure it was without the output passing through its hands —
/// non-negotiable rule 4 held in the return TYPE rather than by each caller
/// remembering. A wrapped command's output is the likeliest place in this whole
/// engine for a secret to appear, which is what makes that load-bearing here.
///
/// The exit code is returned rather than raised: a gate that ran and refused is
/// an ANSWER to its caller, and wrapping it in [`Passthrough`] would make the
/// caller unwrap an error to read a verdict it asked for.
///
/// # Errors
///
/// A malformed bundle, or a boundary that could not start the child. A child
/// that ran and failed is `Ok`, with its code.
pub(crate) fn classify_in_env(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    patterns: &[OutputPattern],
    settings: &ExecConfig,
    published: &[(String, String)],
) -> Result<(i32, Vec<Hit>, Vec<String>)> {
    let bundle = split_bundle(command)?;
    let outcomes = dispatch(cache, repo_root, &bundle, settings, published, next_run())?;
    reraise(&outcomes)?;
    let code = bundle_code(&outcomes);
    let mut found: Vec<Hit> = Vec::new();
    // THE STORED LOG'S HANDLES (CLOUD-2223): the caller points at the output
    // rather than streaming it, so it needs the address the bytes were sealed at.
    let mut handles = Vec::new();
    for outcome in &outcomes {
        found.extend(outputs::hits(patterns, Stream::Stdout, &outcome.out_bytes));
        found.extend(outputs::hits(patterns, Stream::Stderr, &outcome.err_bytes));
        handles.extend(outcome.captures.iter().map(capture::Capture::handle));
    }
    Ok((code, found, handles))
}

/// Die of the signal a child was killed by, where one was.
///
/// **AN INTERRUPT IS NOT A VERDICT ABOUT THE TREE** (review of #848). Only
/// `report_bundle` acted on `Outcome::received`, and [`classify_in_env`] goes
/// `dispatch` → `bundle_code` → return, so it bypassed the re-raise entirely.
/// Measured shape: Ctrl-C while `mise run verify` is `land`'s child returns
/// `130`, `land::verify` falls past its `3 | 126 | 127` arm into the pattern
/// scan, and the lap records `verify refused <sha>` in the landing log and
/// prints "reproduce and fix locally" — for an interrupt the tree had nothing to
/// do with. Batten also exited normally, so a shell `for` loop around
/// `batten land` did not abort, which is the `WIFSIGNALED` property CLOUD-746 S2
/// exists for.
///
/// Extracted rather than copied so the two entry points cannot drift about when
/// a signal is honoured; `report_bundle` states the ordering argument at its own
/// site, and the same one holds here — there is no record to seal on this path,
/// so nothing is lost by raising as soon as the outcomes are in hand.
///
/// **A PER-TARGET PAIR RATHER THAN AN INLINE `#[cfg(unix)]`**, because the whole
/// body is unix-only and the parameter would then be unused on Windows —
/// `cross-check` denies warnings on `x86_64-pc-windows-gnu` (CLOUD-397), so that
/// spelling does not type-check there. `report_bundle` gets away with the inline
/// form only because it reads `outcomes` elsewhere in the same function.
#[cfg(unix)]
fn reraise(outcomes: &[Outcome]) -> Result<()> {
    if let Some(signal) = outcomes.iter().find_map(|outcome| outcome.received) {
        terminate(signal)?;
    }
    Ok(())
}

/// The other half of [`reraise`]: a target with no POSIX signal to re-raise.
///
/// `Ok(())` rather than an error — the caller's next statement is the classify
/// path, and a platform that cannot be interrupted this way has nothing to say
/// about it.
#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the unix twin can fail; both arms share one signature"
)]
fn reraise(_outcomes: &[Outcome]) -> Result<()> {
    Ok(())
}

/// A bundle's exit code: the FIRST non-zero in declaration order.
///
/// Extracted rather than written twice (CLOUD-430). A bundle where command 2 of
/// 3 failed and command 3 succeeded must not report `0`; and reading the FIRST
/// failure rather than the last keeps the answer a property of the bundle rather
/// than of the scheduler, which `--jobs` would otherwise make non-deterministic.
/// Two spellings of that reduction is two authorities over one number.
fn bundle_code(outcomes: &[Outcome]) -> i32 {
    outcomes
        .iter()
        .map(|outcome| outcome.exit)
        .find(|exit| *exit != 0)
        .unwrap_or(0)
}

/// Run a program at `root/<program>` with `stdin` piped in, and read back its
/// exit code and stdout.
///
/// **The cheap sibling of [`run_in`], and it lives here because `exec` is the
/// placed child-process adapter** (`policy/spawn-adapters.rego`). Two callers
/// needed exactly this — the end-of-turn nudge invoking the programs the retired
/// `stop-guard.sh` invoked, and a `[[recorder]]` row running the gate whose
/// verdict it records — and each had grown its own `Command::new`, which is two
/// spawns in two unplaced modules and one shape written twice.
///
/// It is deliberately NOT `run_in`: no tee, no capture spool, no process group,
/// no signal forwarding, no report. Those exist because `exec` is a supervisor
/// for a command a human named; this runs a program the committed config named,
/// wants its stdout as a value, and must stay cheap enough for the mediated path.
///
/// **stderr is discarded, deliberately.** Every program reached this way is a
/// gate whose stderr is its own pointer report, and a caller that surfaced it
/// would be a second, unasked-for channel for another rule's findings.
///
/// `None` is could-not-look, collapsed on purpose: absent, unrunnable, a broken
/// pipe and a child that died without a code are all "no answer", and no caller
/// can act differently on which. A caller that needs clean-versus-unreadable
/// apart must not infer it from here.
pub(crate) fn piped(
    cache: &crate::config::ParseCache,
    root: &Path,
    program: &Path,
    args: &[String],
    stdin: &str,
) -> Option<(i32, String)> {
    let path = root.join(program);
    if !path.is_file() {
        return None;
    }
    // `None` for the resolve root: the program is already absolute here, so a
    // relative name cannot arise and handing a directory would only be a guess at
    // one.
    // `Drop`: both callers of this entry point parse the string it returns.
    piped_through(
        (cache, root),
        None,
        path.to_str()?,
        args,
        stdin,
        Diagnostics::Drop,
        &[],
    )
}

/// The one spawn both piped entry points share.
///
/// **Extracted rather than duplicated, and the reason is the gate this branch
/// owes** (CLOUD-1338). [`piped_argv`] was written with its own `Command::new`
/// and its own `#[expect(clippy::disallowed_types)]`, which is the inventory
/// growing by one for a body byte-identical to this one — an annotation is meant
/// to record a spawn somebody decided on, not to be the cheap way past the lint.
/// `policy/spawn-widening.rego` refuses an added escape now, and this is what
/// that refusal asks for: one site, two callers.
///
/// The two callers differ in exactly one thing and it is the argument they pass:
/// how the first word RESOLVES. See [`piped_argv`]'s header for why that
/// difference may not be folded away.
///
/// THROUGH THE RESOLUTION LADDER, never `Command::new` directly, and Windows CI
/// is what said so: a `#!/usr/bin/env bash` program has no extension and no
/// executable image, so `CreateProcess` refuses it and the caller read the
/// refusal as could-not-look — a recorder column that said `-` where it should
/// have said `ready`. `spawn_resolving`'s third rung reads the shebang and runs
/// the interpreter.
fn piped_through(
    (cache, root): (&crate::config::ParseCache, &Path),
    resolve_root: Option<&Path>,
    program: &str,
    args: &[String],
    stdin: &str,
    diagnostics: Diagnostics,
    published: &[(String, Option<String>)],
) -> Option<(i32, String)> {
    let (status, output) = piped_through_status(
        (cache, root),
        resolve_root,
        program,
        args,
        stdin,
        diagnostics,
        published,
    )?;
    Some((status.code()?, output))
}

/// [`piped_through`] with the child's whole exit status, so a caller can tell a
/// child a signal ended from one that never spawned (CLOUD-3038): `None` here is
/// only a spawn or wait that failed.
fn piped_through_status(
    (cache, root): (&crate::config::ParseCache, &Path),
    resolve_root: Option<&Path>,
    program: &str,
    args: &[String],
    stdin: &str,
    diagnostics: Diagnostics,
    published: &[(String, Option<String>)],
) -> Option<(std::process::ExitStatus, String)> {
    let (runtime, child) = crate::capture::spawned(|| {
        piped_child(
            cache,
            root,
            resolve_root,
            (program, args),
            diagnostics,
            published,
        )
    })
    .ok()?;
    // TAKEN AND DROPPED EVEN WHEN EMPTY, because a gate that reads stdin blocks
    // until it closes. THE BODY IS A TASK OF THE SAME RUNTIME (CLOUD-2692), never
    // a thread: the write and both reads make progress together, so a gate that
    // fills stderr before reading all of stdin cannot deadlock it (review of
    // #848), and one that ignores stdin leaves the write pending, dropped with
    // the runtime once the child has exited, which closes the pipe. A write the
    // gate refused (`EPIPE`) decides nothing: the gate's exit does.
    let finished =
        crate::capture::drained(&runtime, child, Some(stdin.as_bytes().to_vec())).ok()?;
    Some(piped_answer(&finished, diagnostics))
}

/// [`piped_argv`] on the runtime the caller is already driving (CLOUD-3135):
/// a step's own reads await their child, never nest a `block_on`.
pub(crate) async fn piped_argv_on(
    cache: &crate::config::ParseCache,
    root: &Path,
    argv: &[String],
    stdin: &str,
    diagnostics: Diagnostics,
    published: &[(String, Option<String>)],
) -> Option<(i32, String)> {
    let (program, operands) = argv.split_first()?;
    let child = piped_child(
        cache,
        root,
        Some(root),
        (program, operands),
        diagnostics,
        published,
    )
    .ok()?;
    let finished = crate::capture::drained_on(child, Some(stdin.as_bytes().to_vec()))
        .await
        .ok()?;
    let (status, output) = piped_answer(&finished, diagnostics);
    Some((status.code()?, output))
}

/// A piped child's exit and its answer: stdout, then, where `diagnostics`
/// keeps it, what it said on stderr.
fn piped_answer(
    finished: &std::process::Output,
    diagnostics: Diagnostics,
) -> (std::process::ExitStatus, String) {
    let mut output = String::from_utf8_lossy(&finished.stdout).into_owned();
    // A PASSED STDERR THAT WAS PIPED (a collection was open): what the child
    // said goes where an inheriting child's would have, through `Console`.
    if diagnostics == Diagnostics::Pass && !finished.stderr.is_empty() {
        let _ = std::io::Write::write_all(&mut stderr(), &finished.stderr);
    }
    if diagnostics == Diagnostics::Keep {
        // STDOUT FIRST, because that is where a verdict is written and a caller
        // parsing one must not skip a diagnostic to find it.
        let reason = String::from_utf8_lossy(&finished.stderr);
        if !reason.trim().is_empty() {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(reason.trim_end());
        }
    }
    (finished.status, output)
}

/// A piped child of `program` started on the current runtime.
fn piped_child(
    cache: &crate::config::ParseCache,
    root: &Path,
    resolve_root: Option<&Path>,
    (program, args): (&str, &[String]),
    diagnostics: Diagnostics,
    published: &[(String, Option<String>)],
) -> std::io::Result<compio::process::Child> {
    {
        crate::rules::spawn_resolving(cache, resolve_root, program, |resolved, extra| {
            let mut command =
                batten_ambient::process::compio_declared_in(&cache.env(), OsString::from(resolved));
            command
                .args(extra.iter().map(OsString::from))
                .args(args)
                .current_dir(root);
            let _ = command.stdin(Stdio::piped());
            let _ = command.stdout(Stdio::piped());
            let _ = command.stderr(diagnostics.redirection());
            // THE BET TRAVELS TO EVERY GATE THAT READS THE COMMIT RANGE, not only to
            // `verify`'s (CLOUD-1770). `BATTEN_SPEC_BASE` is the boundary
            // `claimed-keys` narrows on, and it was published into the verify child's
            // environment alone — so `closing-key-check`, which runs at a later step
            // and delegates to the same reader, saw no bet and counted the holder's
            // borrowed keys as this branch's own. Measured: two lease acquisitions
            // spent and handed back on keys the speculation adopted.
            // A `None` REMOVES rather than skips, and the difference is the whole
            // reason this is `Option` (measured: this file's own suite runs INSIDE a
            // `land` gate, which exports the variable, so a child that merely
            // inherited it read a bet that was not its own). Publishing must be a
            // FUNCTION of the bet — a lap with none outstanding has to say so, or a
            // stale value from an outer process narrows the inner lap's commit range
            // against a base it never borrowed.
            for (name, value) in published {
                match value {
                    Some(value) => command.env(name, value),
                    None => command.env_remove(name),
                };
            }
            command.spawn()
        })
    }
}

/// Start `program` with `args` and **do not wait** (CLOUD-1480).
///
/// `piped`'s opposite number, and the pair is the whole of this module's
/// contract: `piped` runs a child for its ANSWER, this one runs a child because
/// the work must outlive the caller. A mediated boundary has a per-call budget
/// the work cannot fit in, so it starts the child and returns; waiting is the
/// defect the caller exists to remove, which is why nothing here is returned to
/// wait on.
///
/// Placed HERE rather than at the caller for `spawn-adapters`' reason: `lib.rs`
/// is not on that table and the table's own comment refuses to put it there,
/// because placing the CLI dispatch would admit every future spawn in the
/// crate's largest file at once. The caller composes the argv — which flags mean
/// what is its business — and this module owns the process.
///
/// `env` is applied after the inherited environment, so a caller marks the child
/// without reaching for a second mechanism.
///
/// Silent: no `Result`, because there is no caller that could act on the
/// difference. A boundary that cannot start its own background work must not
/// turn that into a verdict about the call it was mediating.
pub(crate) fn detached(
    host: &batten_ambient::host::HostEnv,
    program: &Path,
    args: &[String],
    env: &[(&str, &str)],
) {
    let _ = spawn_detached(host, program, args, env, None);
}

fn spawn_detached(
    host: &batten_ambient::host::HostEnv,
    program: &Path,
    args: &[String],
    env: &[(&str, &str)],
    dir: Option<&Path>,
) -> Option<u32> {
    let mut builder = batten_ambient::process::declared_in(host, program.as_os_str());
    if let Some(dir) = dir {
        builder.current_dir(dir);
    }
    builder
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (name, value) in env {
        builder.env(name, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Its own group, so a harness reaping the caller's group does not take
        // this child with it.
        builder.process_group(0);
    }
    // SPAWNED AND DROPPED. No `wait`, no `status`, no handle kept.
    builder.spawn().ok().map(|child| child.id())
}

// Carried from the retired shim's `forks-instead-of-execing` row (CLOUD-843): a
// fork leaves the recorded pid pointing at a process that is not the server.
/// Become `argv`: replace this process, or say why it could not be.
///
/// # Why this is a THIRD shape beside `piped` and `detached`
///
/// Both of those leave this process alive — one waiting, one not — and there is
/// a caller for whom that is the defect rather than the mechanism. `mcp spawn`
/// records a launch and then hands the process to the server, and CLOUD-714's
/// whole constraint is that nothing survives to supervise it: not a retry, not a
/// keepalive. A shim that recovered from a failed launch would hide the failure
/// it exists to expose. `exec` is what makes that structural instead of a
/// promise — after it there is no process left that could restart anything.
///
/// So the guarantee is a PROPERTY OF THE SYSCALL, not of the code above it,
/// which is why the launch line goes through here rather than through a spawn a
/// later edit could quietly wrap in a loop.
///
/// # Placed here rather than widening the adapter table
///
/// `policy/spawn-adapters.rego` names `exec` as *"the sanctioned child-process
/// boundary"*, and its own prose records why the table is not the place to grow:
/// two rows were once added by a branch whose justification was false, with every
/// sensor green over them. `mcp` calling this reaches the boundary that already
/// exists; adding `mcp` to that set would cost `spawn-widening`'s refusal for a
/// capability the placed adapter already owns.
///
/// # Errors
///
/// Only when the replacement fails — a program that is not on `PATH`, or not
/// executable. Success does not return.
#[cfg(unix)]
pub fn become_argv<S: AsRef<std::ffi::OsStr>>(argv: &[S]) -> Result<std::convert::Infallible> {
    use std::os::unix::process::CommandExt as _;
    // An empty argv is unreachable — the surface declares the trailing list
    // `num_args(1..)` — and is a refusal rather than a panic, because a launch
    // line nobody named must never read as a launch that happened.
    let Some((program, rest)) = argv.split_first() else {
        return Err(UsageError::raise(
            "no launch line to become, so nothing was started".to_owned(),
        ));
    };
    let program = program.as_ref();
    let mut command = batten_ambient::process::declared(program);
    command.args(rest);
    // `exec` returns only on failure, so reaching the next line IS the error.
    let failed = command.exec();
    Err(UsageError::raise(format!(
        "could not become `{}`: {failed}",
        Path::new(program).display()
    )))
}

/// The same, where a process cannot be replaced.
///
/// **A refusal rather than a spawn**, and the difference from
/// `provision::become_process`'s fallback is deliberate: that one runs the child
/// and takes its status, which is right for a launcher. It is wrong here. The
/// caller's whole guarantee is that no supervisor survives the launch, and a
/// parent waiting on a child IS a supervisor — one that a later edit could give a
/// restart loop without any gate noticing. Refusing says the guarantee cannot be
/// made on this host instead of quietly making a weaker one.
///
/// Nothing in this repository links on such a host today; the arm exists so the
/// cross-target build is honest about it.
///
/// # Errors
///
/// Always.
#[cfg(not(unix))]
pub fn become_argv<S: AsRef<std::ffi::OsStr>>(argv: &[S]) -> Result<std::convert::Infallible> {
    let _ = argv;
    Err(UsageError::raise(
        "mcp spawn: this host cannot replace a process, and the launch guarantee is that no \
         supervisor survives it — running the server as a child would be a weaker promise wearing \
         the same name"
            .to_owned(),
    ))
}

/// Whether a spawn's stderr joins its stdout, and it is per CALL SITE.
///
/// **A shared spawn may not decide this, which is what the first attempt got
/// wrong** (review of #848). Capturing everywhere fixed `land::ready`'s empty
/// `detail` and broke two callers that PARSE the string it returns:
/// `review::ready` runs `serde_json::from_str` over it, so a runner emitting any
/// diagnostic — a deprecation warning, a TLS notice — would fail to parse and
/// read as *never dispatched*, which is the one arm a predicate over
/// `input.tree.review` may refuse on; and `recorder::run_program`'s own doc
/// states the contract verbatim, *"stderr is discarded, deliberately … a
/// recorder that surfaced another gate's findings would be a second, unasked-for
/// channel for them"*, so a gate writing `path:line` to stderr would have written
/// it into a recorded column.
///
/// So the question is the caller's: a gate whose REASON is the payload keeps it,
/// and a program whose stdout is a parsed value does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Diagnostics {
    /// Discard stderr. For a caller that parses the returned string.
    Drop,
    /// Fold stderr in after stdout. For a caller reporting a gate's own reason.
    Keep,
    /// Leave stderr on this process's own stderr, uncaptured (CLOUD-843). For a
    /// caller that PARSES stdout and must still show the child's diagnostics as
    /// they arrive — `batten ci step` running a build whose log is the step's
    /// only evidence when it fails. Neither folding it in (the parse breaks) nor
    /// dropping it (the failure is silent) is right there.
    Pass,
}

impl Diagnostics {
    fn redirection(self) -> Stdio {
        match self {
            Self::Drop => Stdio::null(),
            Self::Keep => Stdio::piped(),
            // PIPED WHILE AN IN-PROCESS CALLER COLLECTS (#1276): an inheriting
            // child writes past the collection, so its bytes are taken and
            // written through `Console` once it exits ([`piped_argv`]).
            Self::Pass if offered(None, true) => Stdio::piped(),
            Self::Pass => Stdio::from(stderr()),
        }
    }
}

/// [`piped`] over an ARGV rather than a program path.
///
/// # Why a sibling rather than a widened `piped`
///
/// The two resolve differently and the difference is not cosmetic. [`piped`]
/// takes a program AT A PATH — `root.join(program)`, guarded by `is_file`, with
/// no resolve root because the result is already absolute. This takes a command
/// whose first word is a NAME the ladder resolves on `PATH`, which is what a task
/// runner's invocation is. Folding them would give one function whose first
/// argument means two things depending on whether it happens to exist as a file,
/// and the guard that makes `piped` safe is exactly wrong here: a task name is
/// not a file, so `is_file` would answer could-not-look for every one of them —
/// a gate that reads as unreachable rather than as refusing, which is the dead
/// class this engine exists to refuse.
///
/// # Why it exists
///
/// The landing lap's ready phase runs gates that take the pull request's BODY on
/// stdin, and nothing here could spell that shape: [`run_in`] has no stdin
/// channel and [`piped`] has no argv. The alternative was a fifth `Command::new`
/// in whichever module needed it, which is the second-spawn-in-an-unplaced-module
/// shape `piped`'s own header records being added to remove.
///
/// **It never spells an argv.** Both the runner and the task names arrive from
/// the consumer's own configuration, because a task name inside `crates/batten`
/// is non-negotiable rule 1's plainest violation.
///
/// `None` is could-not-look, collapsed for [`piped`]'s reason: unresolvable, a
/// broken pipe, and a child that died without a code are all "no answer", and no
/// caller can act differently on which.
///
/// # [`Diagnostics`] IS THE CALLER'S, and hardcoding it here was the same defect
/// one layer up
///
/// This entry point pinned [`Diagnostics::Keep`] because the LANDING GATES need
/// their refusal reason: their verdict is the exit code and the coordinate is on
/// stderr, so dropping it left `Readied::Refused { detail }` empty and the
/// operator reading a refusal with nowhere to look.
///
/// **But the same entry point also fetches the pull request's BODY** (review of
/// #848), and there the returned string is PARSED rather than shown. A forge
/// client's notice on stderr — an auth warning, a deprecation, a proxy line —
/// was folded into the body, which defeats `land::ready`'s empty-body pass and
/// runs the body gates over text nobody wrote. [`Diagnostics`]' own doc forbids
/// `Keep` for a caller that parses.
///
/// That is [`piped`]'s history repeated: one shared spawn changed to fix one
/// caller's symptom, breaking the callers that read the stream. The answer is the
/// same both times — the call site says which it wants.
pub(crate) fn piped_argv(
    cache: &crate::config::ParseCache,
    root: &Path,
    argv: &[String],
    stdin: &str,
    diagnostics: Diagnostics,
    published: &[(String, Option<String>)],
) -> Option<(i32, String)> {
    let (program, operands) = argv.split_first()?;
    // `Some(root)`, where [`piped`] passes `None`: the first word here is a NAME
    // the ladder resolves, so rung 3 needs a directory to read a shebang out of.
    // That one argument IS the difference between the two entry points, which is
    // why they share [`piped_through`] and not a signature.
    piped_through(
        (cache, root),
        Some(root),
        program,
        operands,
        stdin,
        diagnostics,
        published,
    )
}

/// [`piped_argv`] with the child's whole exit status (CLOUD-3038): a run a
/// signal ended is told apart from one that never spawned.
pub(crate) fn piped_argv_status(
    cache: &crate::config::ParseCache,
    root: &Path,
    argv: &[String],
    stdin: &str,
    diagnostics: Diagnostics,
    published: &[(String, Option<String>)],
) -> Option<(std::process::ExitStatus, String)> {
    let (program, operands) = argv.split_first()?;
    piped_through_status(
        (cache, root),
        Some(root),
        program,
        operands,
        stdin,
        diagnostics,
        published,
    )
}

/// This process's next dispatch number, for the live-capture key.
///
/// The key has to name a *run*, not just a command: through the CLI there is
/// exactly one dispatch per process and the pid would be enough, but a library
/// caller running two bundles at once — or a test binary running several cases in
/// parallel — would otherwise give both the same spool. Starting at zero keeps
/// the CLI's handle derivable by the caller that spawned it, which is what makes
/// a live capture addressable at all without printing a pid.
fn next_run() -> u64 {
    // PROCESS-WIDE: a process-unique sequence, so no two runs in one process share a capture key
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// mise's bundle separator, spelled as it is upstream.
///
/// Adopted rather than invented: `mise run task1 a b ::: task2 a b` is a shape a
/// caller already knows, and a second separator meaning the same thing is a
/// second vocabulary to learn for nothing.
pub const BUNDLE_SEPARATOR: &str = ":::";

/// Split a trailing argv into the commands it declares.
///
/// No clap change was needed for this and that is worth stating: the tail is
/// already a `Vec<String>` of every token after `--`, so a bundle is a property
/// of the tokens rather than of the parser.
///
/// # Errors
///
/// Returns a [`UsageError`] when the argv declares no command, or declares an
/// empty one — `a ::: ::: b` is a typo, and running two commands where three
/// were written is exactly the silent narrowing a gate must not do.
fn split_bundle(command: &[String]) -> Result<Vec<&[String]>> {
    if command.is_empty() {
        // Unreachable through the CLI: `num_args(1..)` makes clap refuse an empty
        // tail. Kept total because the workspace lints forbid panicking on a
        // reachable path, and a library caller can construct one.
        return Err(UsageError::raise(
            "exec: no command given — write `batten exec -- <cmd> [args…]`",
        ));
    }
    let bundle: Vec<&[String]> = command.split(|token| token == BUNDLE_SEPARATOR).collect();
    if let Some(index) = bundle.iter().position(|segment| segment.is_empty()) {
        return Err(UsageError::raise(format!(
            "exec: command {index} of the `{BUNDLE_SEPARATOR}` bundle is empty"
        )));
    }
    Ok(bundle)
}

/// Run every command in `bundle`, in declaration order, up to `jobs` at a time.
///
/// Returns the outcomes of the commands that RAN. A short list is not an error:
/// without `continue_on_error` a bundle stops at the first failure, and the
/// record says how many of how many ran.
fn dispatch(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    bundle: &[&[String]],
    settings: &ExecConfig,
    published: &[(String, String)],
    run: u64,
) -> Result<Vec<Outcome>> {
    // ONE OBSERVATION, READ TWICE (CLOUD-427). Computed here and carried as a
    // value to each run's spawn and teardown; see `GroupDecision` for why
    // re-asking is the bug rather than the tidier spelling.
    //
    // AND DECLINED OUTRIGHT ABOVE ONE JOB. Batten reports `128 + the signal it
    // received`, which is one answer; owning N groups at once would make it N,
    // and a supervisor that cannot say what it tore down is not one.
    let decided = Decided::observed(&cache.env(), settings, PIPE_DRAIN_TIMEOUT);
    dispatch_decided(
        cache,
        repo_root,
        bundle,
        settings,
        published,
        (run, None),
        decided,
    )
}

/// What [`dispatch`] settled before any command runs: whether Batten owns the
/// group, and the pipe-drain budget a leaked writer may cost. Production
/// carries [`PIPE_DRAIN_TIMEOUT`]; a case passes the budget its event needs,
/// so no case waits a production bound out (CLOUD-2789).
#[derive(Debug, Clone, Copy)]
struct Decided {
    group: GroupDecision,
    drain: Duration,
    /// How long the forwarder waits for a signalled group to empty before it
    /// escalates to `SIGKILL`: [`GROUP_GRACE`] everywhere but a test that
    /// asserts the escalation itself (CLOUD-2904).
    grace: Duration,
}

impl Decided {
    /// THE ONE OBSERVATION (CLOUD-427): [`dispatch`] and [`run_in_within`]
    /// both settle a run here, so the group decision is asked in one place
    /// and every later reader takes the value.
    fn observed(
        env: &batten_ambient::host::HostEnv,
        settings: &ExecConfig,
        drain: Duration,
    ) -> Self {
        Self {
            group: GroupDecision::observe(env, wants_group(settings)),
            drain,
            grace: GROUP_GRACE,
        }
    }
}

/// The grouping decision under the lap's `boundary` (plan G3, 8 Dec).
///
/// UNDER A LAP CGROUP THE ANCESTOR'S MARKER DOES NOT DECLINE: `mise run land`
/// sets `MISE_TASK_PGID_MANAGED`, so the gate's group was never owned, no
/// `group.<pid>` note was written, and a watcher that saw a newer pushed head
/// could not stop the gate (`lap moved` recorded, the lap ran on). The marker
/// guards a group no one else reaps; the lap's cgroup reaps every descendant
/// whatever group it is in, so owning one inside it leaks nothing.
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "a truth table over four independent facts the caller reads; an enum per fact would name each twice"
)]
const fn decision_under(
    cgroup: bool,
    opt_in: bool,
    marker_present: bool,
    session_leader: bool,
) -> GroupDecision {
    GroupDecision::decide(opt_in, marker_present && !cgroup, session_leader)
}

/// [`classify_in_env`] under the lap's `boundary`: the gate's group is owned
/// inside a lap cgroup whatever an ancestor's marker says ([`decision_under`]).
///
/// # Errors
///
/// As [`classify_in_env`].
pub(crate) fn classify_bounded(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    command: &[String],
    patterns: &[OutputPattern],
    settings: &ExecConfig,
    published: &[(String, String)],
    boundary: &Boundary,
) -> Result<(i32, Vec<Hit>, Vec<String>)> {
    let bundle = split_bundle(command)?;
    #[cfg(unix)]
    let group = decision_under(
        matches!(boundary, Boundary::Cgroup(_)),
        wants_group(settings),
        // THROUGH THE HOST SEAM (CLOUD-2904): an in-process caller states the
        // environment it means, rather than inheriting its harness's marker.
        cache.env().var(TASK_PGID_MANAGED_ENV).is_some(),
        is_session_leader(),
    );
    // NO SECOND OBSERVATION (CLOUD-427, `the_decision_is_observed_exactly_once_
    // per_run`): where there are no process groups, `observe` is
    // `decide(opt_in, true, true)`, which this is.
    #[cfg(not(unix))]
    let group = {
        let _ = boundary;
        decision_under(false, wants_group(settings), true, true)
    };
    let decided = Decided {
        group,
        drain: PIPE_DRAIN_TIMEOUT,
        grace: GROUP_GRACE,
    };
    let outcomes = dispatch_decided(
        cache,
        repo_root,
        &bundle,
        settings,
        published,
        (next_run(), None),
        decided,
    )?;
    reraise(&outcomes)?;
    let code = bundle_code(&outcomes);
    let mut found: Vec<Hit> = Vec::new();
    let mut handles = Vec::new();
    for outcome in &outcomes {
        found.extend(outputs::hits(patterns, Stream::Stdout, &outcome.out_bytes));
        found.extend(outputs::hits(patterns, Stream::Stderr, &outcome.err_bytes));
        handles.extend(outcome.captures.iter().map(capture::Capture::handle));
    }
    Ok((code, found, handles))
}

/// Whether a run asks Batten to own its group: declared, and one job at a time.
const fn wants_group(settings: &ExecConfig) -> bool {
    settings.manage_process_group && settings.jobs <= 1
}

/// A task a dispatch runs beside its commands, on their runtime, ended with it:
/// a step's progress watcher (CLOUD-2692), which once took a thread of its own.
pub(crate) type Beside =
    Box<dyn FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>>;

/// Every future of `futures` to its end on this thread, polled together, in
/// order of the outputs. A wave's commands run at once this way, as tasks of
/// one runtime rather than a thread each (CLOUD-2692).
async fn all<T>(
    futures: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = T> + '_>>>,
) -> Vec<T> {
    let mut pending: Vec<Option<std::pin::Pin<Box<dyn std::future::Future<Output = T> + '_>>>> =
        futures.into_iter().map(Some).collect();
    let mut done: Vec<Option<T>> = pending.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut waiting = false;
        for (slot, out) in pending.iter_mut().zip(done.iter_mut()) {
            if let Some(future) = slot {
                match future.as_mut().poll(cx) {
                    std::task::Poll::Ready(value) => {
                        *out = Some(value);
                        *slot = None;
                    }
                    std::task::Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    done.into_iter().flatten().collect()
}

fn dispatch_decided(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    bundle: &[&[String]],
    settings: &ExecConfig,
    published: &[(String, String)],
    (run, beside): (u64, Option<Beside>),
    decided: Decided,
) -> Result<Vec<Outcome>> {
    // ONE COMPLETION RUNTIME FOR THE DISPATCH (CLOUD-2692): every command is
    // spawned in it and teed by its tasks, a wave's commands run at once as its
    // futures, and `beside` runs with them, dropped when the dispatch ends.
    let runtime = batten_ambient::runtime::shared().context("exec: build the runtime")?;
    runtime.block_on(async move {
        let _beside = beside.map(|start| compio::runtime::spawn(start()));
        dispatch_on(
            cache,
            repo_root,
            bundle,
            settings,
            (published, None),
            run,
            decided,
        )
        .await
    })
}

/// [`dispatch_decided`]'s body on the runtime the caller is already driving:
/// a wave's commands run at once as its futures, so a caller running several
/// dispatches side by side (a step graph's rows) awaits each on one runtime.
async fn dispatch_on(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    bundle: &[&[String]],
    settings: &ExecConfig,
    (published, hook): (&[(String, String)], Option<&OnWrite>),
    run: u64,
    decided: Decided,
) -> Result<Vec<Outcome>> {
    {
        let jobs = settings.jobs.max(1);
        let mut done: Vec<Outcome> = Vec::with_capacity(bundle.len());
        for wave in bundle.chunks(jobs) {
            let first = done.len();
            let mut results: Vec<Result<Outcome>> = all(wave
                .iter()
                .enumerate()
                .map(|(offset, command)| {
                    Box::pin(run_one(
                        (cache, repo_root),
                        run,
                        first + offset,
                        command,
                        settings,
                        (published, hook),
                        decided,
                    ))
                        as std::pin::Pin<
                            Box<dyn std::future::Future<Output = Result<Outcome>> + '_>,
                        >
                })
                .collect())
            .await;
            for result in results.drain(..) {
                done.push(result?);
            }
            if !settings.continue_on_error && done.iter().any(|outcome| outcome.exit != 0) {
                break;
            }
        }
        Ok(done)
    }
}

/// The lap tree a stage runs in, as the lap names it in the environment it
/// hands its stages (CLOUD-2971), as the [`crate::git::WorktreeRoot`] it is
/// (task #31); `None` outside a lap.
pub(crate) fn lap_tree_of(published: &[(String, String)]) -> Option<crate::git::WorktreeRoot> {
    published
        .iter()
        .find(|(name, _)| name == crate::lap_tree::TREE_VAR)
        .and_then(|(_, dir)| crate::git::WorktreeRoot::at(Path::new(dir)).ok())
}

/// Where a spawn resolves its tools (task #31): the lap's tree when it runs
/// in one, so the owner checkout's toolchain manifest and lock never reach
/// it; else the root the run was handed. The lap's half is typed: only a
/// [`crate::git::WorktreeRoot`] stands for a lap.
pub(crate) fn tools_root<'a>(
    lap_tree: Option<&'a crate::git::WorktreeRoot>,
    repo_root: &'a Path,
) -> &'a Path {
    lap_tree.map_or(repo_root, crate::git::WorktreeRoot::path)
}

/// `run_one`'s one spawn: the program resolved in `tools_root`, the declared
/// environment and the lap's tree applied, the group set at the spawn. A name
/// not found is a usage error naming it, as any other spawn failure is.
/// What [`launched`] needs of a spawned child: its pid, which is also its
/// group's id. A `Child` in production; a bare pid where a case spawned the
/// group itself.
trait Launched {
    fn id(&self) -> u32;
}

impl Launched for compio::process::Child {
    fn id(&self) -> u32 {
        compio::process::Child::id(self)
    }
}

#[cfg(test)]
impl Launched for u32 {
    fn id(&self) -> u32 {
        *self
    }
}

/// Arm the forwarder, spawn, then hand the group to the reaper and the
/// forwarder: `run_one`'s one launch, split out so a case can reach the
/// window between the spawn and the adopt (CLOUD-2904).
///
/// THE ORDER IS CLOUD-746 S3's WHOLE FIX. Armed AFTER the spawn, a signal in
/// the window met the default disposition, killed Batten, and orphaned a
/// group that was already its own leader. Armed first, the registry owns the
/// disposition before the child exists, and `adopt` only tells it which group.
/// `Reaper::arm` precedes any `?` (CLOUD-2238), so an error past the spawn
/// ends the child rather than abandoning it.
fn launched<C: Launched>(
    decision: GroupDecision,
    grace: Duration,
    spawn: impl FnOnce() -> Result<C>,
    in_the_window: impl FnOnce(),
) -> Result<(Forwarding, C, Reaper)> {
    let forwarding = Forwarding::arm(decision, grace)?;
    let child = spawn()?;
    in_the_window();
    let reaper = Reaper::arm(child.id(), decision);
    forwarding.adopt(child.id())?;
    Ok((forwarding, child, reaper))
}

fn spawn_child(
    cache: &crate::config::ParseCache,
    tools_root: &Path,
    program: &str,
    args: &[String],
    published: &[(String, String)],
    lap_tree: Option<&crate::git::WorktreeRoot>,
    decision: GroupDecision,
) -> Result<compio::process::Child> {
    let spawned =
        crate::rules::spawn_resolving(cache, Some(tools_root), program, |program, extra| {
            let mut builder =
                batten_ambient::process::compio_declared_in(&cache.env(), OsString::from(program));
            builder
                .args(extra.iter().map(OsString::from))
                .args(args.iter().map(OsString::from));
            let _ = builder.stdout(Stdio::piped());
            let _ = builder.stderr(Stdio::piped());
            keep_only_declared(cache, &mut builder, published);
            // THE CALLER'S STATED HOST REACHES THE CHILD (CLOUD-2904): a scope
            // answers only this process's reads, so a gate spawned under an
            // in-process lap read the real host's state home and saw no reach.
            // THROUGH THE SAME DECLARED FILTER (C6b): applied after it, a stated
            // variable the row never declared reached the unit, which an inherited
            // one never does, and the in-process lap recorded a blind receipt.
            for (name, value) in cache.env().stated() {
                match value {
                    Some(_) if !declared_for(published, &name) => {}
                    Some(value) => {
                        builder.env(name, value);
                    }
                    None => {
                        builder.env_remove(name);
                    }
                }
            }
            builder.envs(published.iter().map(|(name, value)| (name, value)));
            // Every other run inherits the caller's working directory.
            if let Some(tree) = &lap_tree {
                builder.current_dir(tree.path());
            }
            group_at_spawn(&mut builder, decision);
            builder.spawn()
        });

    match spawned {
        Ok(child) => Ok(child),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(UsageError::raise(format!(
            "exec: cannot run `{program}`: not found on PATH"
        ))),
        Err(err) => Err(UsageError::raise(format!(
            "exec: cannot run `{program}`: {err}"
        ))),
    }
}

/// A scripted command's [`Outcome`]: `ran`'s bytes sealed under the key a
/// spawned run of the same position takes, and its exit as reported.
fn answered_outcome(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    (run, index): (u64, usize),
    ran: Answered,
) -> Result<Outcome> {
    let key = format!("{}.{run}.{index}", std::process::id());
    let captures = [
        capture::Spool::open(cache, repo_root, capture::LiveStream::STDOUT, &key)?.seal(
            cache,
            repo_root,
            Stream::Stdout,
            &ran.stdout,
        )?,
        capture::Spool::open(cache, repo_root, capture::LiveStream::STDERR, &key)?.seal(
            cache,
            repo_root,
            Stream::Stderr,
            &ran.stderr,
        )?,
    ];
    Ok(Outcome {
        index,
        exit: ran.exit,
        out_bytes: ran.stdout,
        err_bytes: ran.stderr,
        captures,
        notices: Vec::new(),
        received: None,
    })
}

/// Run one command: spawn it, tee it, capture it, and report nothing.
///
/// Everything that used to be the whole of `run_in_with`, minus the reporting.
/// The split is what `--jobs` forces: with several children in flight nothing may
/// write to a shared stream on the completion path, or the bundle's own output
/// would be ordered by the machine.
/// One command of a dispatch, on the dispatch's completion runtime: spawned in
/// it, so its pipes attach to it, its two tees tasks of it beside the wait,
/// never a thread per pipe or per command (CLOUD-2692).
/// K18's stop, at a spawned child whose exit is not yet read.
///
/// ONLY A STEP'S UNIT COUNTS (17 Dec, the lap contract): a spawned lap
/// passes here twice a unit, once spawning its node and once the node
/// spawning the unit, where an in-process lap passes once, so a count over
/// every spawn named another moment on each side. A unit's spawn carries
/// its step (`batten_facts::lap_probe::STEP`, named at the leaf crate: named
/// through the lap counter's re-export it closed a nine-module cycle).
fn stopped_at_k18(published: &[(String, String)]) {
    if published
        .iter()
        .any(|(name, _)| name == batten_facts::lap_probe::STEP)
    {
        batten_ambient::stop::nth("K18");
    }
    batten_ambient::stop::at("K18");
}

async fn run_one(
    (cache, repo_root): (&crate::config::ParseCache, &Path),
    run: u64,
    index: usize,
    command: &[String],
    settings: &ExecConfig,
    (published, hook): (&[(String, String)], Option<&OnWrite>),
    decided: Decided,
) -> Result<Outcome> {
    let decision = decided.group;
    let Some((program, args)) = command.split_first() else {
        return Err(UsageError::raise(
            "exec: no command given — write `batten exec -- <cmd> [args…]`",
        ));
    };
    // A SCRIPTED COMMAND IS ANSWERED, NEVER SPAWNED (CLOUD-3135): its bytes are
    // sealed as a run's would be, so the record and the report read the same.
    if let Some(ran) = answered(command) {
        return answered_outcome(cache, repo_root, (run, index), ran);
    }

    // THE SAME RESOLUTION EVERY SPAWNING KIND GETS (CLOUD-617). `exec` runs
    // whatever a consumer names, which on Windows is the widest exposure to the
    // two refusals of the lot: an extensionless binary `CreateProcess` will not
    // find, and a shell script it will not read a `#!` for. `.` is the directory
    // this spawn resolves a relative name against, since it inherits the working
    // directory rather than setting one.
    //
    // `decision` is `dispatch`'s one observation, read here at the spawn and
    // again at the teardown below.

    // ARMED BEFORE THE SPAWN, and that ordering is CLOUD-746 S3's whole fix.
    // Everything between the spawn and this call used to be a window in which
    // the child was already a group leader while Batten still held the default
    // dispositions — see `Forwarding::arm`. The group is published by `adopt`
    // the moment the child exists.
    // A LAP'S STAGE RUNS IN THE LAP'S WORKTREE (CLOUD-2971), which the lap
    // names in the environment it hands its stages; `repo_root` stays the owner
    // checkout, which keys the capture store.
    let lap_tree = lap_tree_of(published);
    // THE PIN OF THE ROOT THIS RUN WAS HANDED (CLOUD-2904), never the working
    // directory's: `"."` answered about whichever checkout the process stood in.
    // A LAP'S STAGE RESOLVES ITS TOOLS IN THE LAP'S TREE (task #31): resolved
    // at `repo_root`, the owner checkout, a lap read that checkout's
    // toolchain manifest and lock (traced 8 Dec), so an uncommitted toolchain
    // edit there changed what the lap ran.
    let tools_root = tools_root(lap_tree.as_ref(), repo_root);
    let (forwarding, mut child, reaper) = launched(
        decision,
        decided.grace,
        || {
            spawn_child(
                cache,
                tools_root,
                program,
                args,
                published,
                lap_tree.as_ref(),
                decision,
            )
        },
        || {},
    )?;
    // K18 (conformance X9 and the held-lap cases): the step's unit running,
    // its child spawned and its exit not yet read, where a lap was killed
    // with a unit alive. A KILL LEFT THE UNIT RUNNING (17 Dec, the kill_point
    // contract): it finished as an orphan and recorded itself, so a stop here
    // lets go of the child and its reaper, never reaping it on the unwind.
    // COUNTED TOO (17 Dec): a lap's second unit is stopped here by its count
    // (`arm_nth`), where `at` alone stopped the first unit to reach it.
    if let Err(stopped) = std::panic::catch_unwind(|| stopped_at_k18(published)) {
        std::mem::forget((child, reaper, forwarding));
        std::panic::resume_unwind(stopped);
    }

    // A missing pipe is unreachable — both were just requested as `piped()` — but
    // the workspace lints forbid unwrapping on a path the compiler cannot rule
    // out, and an internal error here is honest: it means the spawn lied.
    let (Some(out_pipe), Some(err_pipe)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(anyhow::anyhow!(
            "exec: the spawned child exposed no pipes to tee"
        ));
    };
    // The pipes' identities, read before the drains take them: what a member
    // of the group still holding one looks like on the clean path.
    let pipes = [pipe_identity(&out_pipe), pipe_identity(&err_pipe)];

    // The live-capture key (CLOUD-430): this process, this dispatch, and this
    // command's position. Through the CLI the dispatch is always `0`, so the
    // whole key is derivable by the caller that spawned Batten — which is the
    // point, since printing it would put a pid in Batten's output and §6
    // byte-stability forbids a field that differs between identical runs.
    let key = format!("{}.{run}.{index}", std::process::id());

    // One thread per pipe. See the module docs: draining them in sequence
    // deadlocks as soon as a child fills the one not being read.
    let out_drain = Drain::spawn(
        out_pipe,
        ChildSink::of(settings, program, capture::LiveStream::STDOUT).with_hook(hook),
        capture::Spool::open(cache, repo_root, capture::LiveStream::STDOUT, &key)?,
    );
    let err_drain = Drain::spawn(
        err_pipe,
        ChildSink::of(settings, program, capture::LiveStream::STDERR).with_hook(hook),
        capture::Spool::open(cache, repo_root, capture::LiveStream::STDERR, &key)?,
    );

    let group = GroupRecord::write(&cache.env(), repo_root, decision, child.id())?;

    let status = child.wait().await.context("wait for the wrapped command")?;
    reaper.reaped();
    // A CLEAN EXIT ENDS AN OWNED GROUP STILL HOLDING THE PIPES (CLOUD-2789).
    // Only the error and unwind paths signalled the group, so a child that
    // exited 0 left a grandchild on its stdout running past `exec`, and the
    // drain below waited out its whole budget on a pipe that could never
    // close. A member holding a capture pipe is the run still running; one
    // that let go of both is a background job the child meant to leave, and
    // a clean run leaves it alone (`a_clean_managed_run_leaves_its_group_alone`).
    // Read off the process table, not a clock: the holder is a fact now.
    //
    // ORPHANS REAPED FIRST (CLOUD-2904): a member that died with the leader is
    // a zombie this subreaper adopted, and a zombie still answers the group's
    // signal-0 probe, so `group_holds` fell through to its whole-`/proc` scan
    // — 93 `stat` reads after every grouped TERM — to find a process holding
    // nothing. The leader is reaped above, so `reap_orphans` takes only them.
    #[cfg(unix)]
    if reaper.grouped
        && let Some(pgid) = rustix::process::Pid::from_raw(i32::try_from(reaper.child).unwrap_or(0))
    {
        reap_orphans(pgid);
    }
    if reaper.grouped && group_holds(reaper.child, &pipes) {
        reaper.end_group();
    }
    let (received, escalated) = forwarding.finish_reporting();
    group.clear();

    // Deadline-bounded (see the module docs). A grandchild that inherited the
    // write end keeps the pipe open past the child's own death, and a bare
    // `join()` on that is a hang with no upper bound. The notices are BUFFERED
    // rather than written, so a bundle's diagnostics land in declaration order.
    //
    // ONE BUDGET ACROSS BOTH, taken here rather than per stream: `PIPE_DRAIN_TIMEOUT`
    // and its floor assertion both describe what a leak costs in total, and two
    // fresh deadlines made that twenty seconds (CLOUD-1288).
    let mut notices = Vec::new();
    // AN ESCALATION SAYS WHY (CLOUD-2059). Pointer-only — the command's index and
    // one word — and held with the drain's notices so it lands in bundle order.
    if let Some(escalation) = escalated {
        writeln!(
            notices,
            "exec: command {index}: group escalated to SIGKILL ({})",
            escalation.as_str()
        )?;
    }
    //
    // THE HOST'S CLOCK, never the run's: the bound is on a live child's pipe,
    // which a fake cannot hurry, so a fake would report a leak nobody left.
    let drained = batten_ambient::clock::Clock::host().deadline(decided.drain);
    let (out_bytes, out_spool) = out_drain
        .collect_remaining(&drained, Stream::Stdout, &mut notices)
        .await?;
    let (err_bytes, err_spool) = err_drain
        .collect_remaining(&drained, Stream::Stderr, &mut notices)
        .await?;

    // Both streams are stored, including an empty one: zero bytes is the real
    // answer "the command said nothing", and it must be distinguishable from a run
    // that was never captured at all. The handles are addressable, never printed —
    // emitting them here would put Batten's bookkeeping on a channel this verb
    // promises is the child's (CLOUD-121 owns the verbs that read them).
    //
    // Sealing is `capture::store` unchanged, which is what makes a bundled
    // command's record byte-identical to the same command run on its own.
    let captures = [
        out_spool.seal(cache, repo_root, Stream::Stdout, &out_bytes)?,
        err_spool.seal(cache, repo_root, Stream::Stderr, &err_bytes)?,
    ];
    reaper.disarm();

    // A signal Batten was SENT outranks whatever the child died of. A child that
    // ignored TERM and fell to the escalated KILL must not report `137` to a
    // caller that sent `15` — the caller's question is what happened to the
    // command it asked for, and the answer is "the signal you sent stopped it".
    let exit = match received {
        Some(signal) => 128 + signal,
        None => status.code().unwrap_or_else(|| signal_code(status)),
    };

    Ok(Outcome {
        index,
        exit,
        out_bytes,
        err_bytes,
        captures,
        notices,
        received,
    })
}

/// Render everything the bundle has to say, and decide its exit code.
fn report_bundle(
    cache: &crate::config::ParseCache,
    repo_root: &Path,
    bundle: &[&[String]],
    outcomes: &[Outcome],
    patterns: &[OutputPattern],
    settings: &ExecConfig,
    report: &mut dyn Write,
) -> Result<ExitCode> {
    for outcome in outcomes {
        report.write_all(&outcome.notices)?;
    }

    // `keep-order` is the one style that cannot be rendered as the bytes arrive:
    // its whole claim is that each stream appears WHOLE, so nothing may be
    // written until both are complete. The sinks discarded during the run and
    // this is where the streams are laid down, in a fixed order.
    if settings.tee
        && !settings.style.suppresses_child()
        && settings.style.style_only() == OutputStyle::KeepOrder
    {
        for outcome in outcomes {
            if collected(&outcome.out_bytes, false) && collected(&outcome.err_bytes, true) {
                continue;
            }
            crate::exec::stdout().write_all(&outcome.out_bytes)?;
            crate::exec::stdout().flush()?;
            crate::exec::stderr().write_all(&outcome.err_bytes)?;
            crate::exec::stderr().flush()?;
        }
    }

    // THE BUNDLE'S CODE IS THE FIRST NON-ZERO IN DECLARATION ORDER (CLOUD-430),
    // never whichever child happened to finish last. A bundle where command 2 of
    // 3 failed and command 3 succeeded must not report `0`; and reading the
    // FIRST failure rather than the last keeps the answer a property of the
    // bundle rather than of the scheduler, which `--jobs` would otherwise make
    // non-deterministic.
    let code = bundle_code(outcomes);

    // CLOUD-429: the record IS the default answer, and it is emitted before the
    // passthrough below because a non-zero child must not lose it. On `report`,
    // which is stderr: stdout belongs to the wrapped command, so a document
    // there would corrupt one the caller may be parsing.
    if !settings.style.suppresses_batten() {
        Record {
            verb: "exec",
            exit: code,
            declared: bundle.len(),
            commands: outcomes
                .iter()
                .map(|outcome| CommandRecord {
                    index: outcome.index,
                    exit: outcome.exit,
                    captures: &outcome.captures,
                })
                .collect(),
        }
        .emit(settings.format, report)?;
        // CAPTURED, NOT SHOWN, SO POINTED AT (CLOUD-2284): with no tee the
        // child's words reached nobody, and a handle alone is one more call
        // away. Each command's streams get the one pointer every stored output
        // takes, a view read in one hop.
        if !settings.tee && settings.format == OutputFormat::Human {
            for outcome in outcomes {
                // A CHILD'S STREAMS, sealed from its live spool onto the disk:
                // they move with the child-output slice (CLOUD-2904 AU31).
                if let Some(line) = capture::streams_pointer(
                    cache,
                    &crate::fsio::files::Disk,
                    repo_root,
                    &outcome.captures,
                ) {
                    writeln!(report, "{line}")?;
                }
            }
        }
    }

    // BATTEN DIES OF THE SIGNAL BATTEN WAS SENT (CLOUD-746 S2), and this is the
    // module's own boundary applied to the one case that was handled
    // inconsistently rather than a fourth exit shape. The doc above already
    // records that §7's table governs the codes Batten *chooses*, and that a
    // passthrough cannot honour it because the code is not Batten's to choose.
    // A child that dies of a signal is still reported `128 + N` — there Batten
    // is describing the CHILD, which is correct. Batten describing ITSELF with
    // that convention is the wrapper lying about what happened.
    //
    // There is no tradeoff: a shell sets `$?` to `128 + N` for a signalled
    // process anyway, so every `$?`-reading caller sees the same number, while a
    // caller using `waitpid` gains `WIFSIGNALED` — strictly more information.
    // That is exactly why `timeout`, `env`, `nice` and `tini` interrupt a shell
    // loop and `batten exec` did not:
    //
    //     for f in *.toml; do batten exec -- some-check "$f"; done
    //
    // Ctrl-C there killed the child, Batten exited 130, and bash kept looping,
    // because a shell decides whether to abort a loop by checking `WIFSIGNALED`
    // and not by reading the number.
    //
    // AFTER the record and after every capture is sealed, never instantly.
    // Abrupt-death safety is already the documented design — the spool watermark
    // plus the kernel-released file lock — so re-raising here is strictly safer
    // than the `SIGKILL` case that is already handled, and the caller still gets
    // the record describing what happened before the process goes.
    #[cfg(unix)]
    if let Some(signal) = outcomes.iter().find_map(|outcome| outcome.received) {
        report.flush()?;
        terminate(signal)?;
    }

    if code != 0 {
        // Batten only ever ADDS failure (CLOUD-117). A child that already failed
        // needs no promotion, and re-deciding a failure Batten did not diagnose
        // would make the wrapper's verdict unreadable. Its code passes through.
        return Err(Passthrough::raise(code));
    }

    // Only `0` is promotable, and only a declared pattern promotes it.
    let mut found: Vec<Hit> = Vec::new();
    for outcome in outcomes {
        found.extend(outputs::hits(patterns, Stream::Stdout, &outcome.out_bytes));
        found.extend(outputs::hits(patterns, Stream::Stderr, &outcome.err_bytes));
    }
    if found.is_empty() {
        return Ok(ExitCode::Success);
    }

    // Pointer-only (non-negotiable rule 4): `stream:line <id>` per hit, then the
    // count, then each pattern's reason once. Never the matched line — a wrapped
    // command's output is the likeliest place in this whole engine for a secret to
    // appear, which is what makes pointer-only load-bearing here.
    for hit in &found {
        writeln!(report, "{}", hit.line_text())?;
    }
    writeln!(report, "exec: {} output match(es)", found.len())?;
    for reason in outputs::reasons(patterns, &found) {
        writeln!(report, "{reason}")?;
    }
    // Exit 1, not 2: this is a statement that the invocation's own report was
    // untrustworthy, not a rule finding over the repository. Stated on the issue as
    // a chosen asymmetry rather than an oversight.
    Err(UsageError::raise(format!(
        "exec: the wrapped command exited 0 but its output matched {} declared \
         pattern(s) meaning it is not actually done",
        outputs::reasons(patterns, &found).len()
    )))
}

// THE PROCESS ADAPTER moved to `crate::capture::child_io` (#1276): `secrets`
// captured through it, and reaching `exec` pulled `task` along, past the
// recorded worst closure. Callers name it at `capture`; the `exec` re-export
// was retired with every other shim (CLOUD-2793).
use crate::capture::{Keep, Streamed};
// The section's declaration lives with the model (CLOUD-2789).
use crate::config_model::{ExecConfig, ExecProgress as Progress, OutputFormat, OutputStyle};

// THE ONE SPAWN of the adapter stays in `exec`, the placed module: the traits
// live in `capture` so a caller names them without an edge onto `exec`, and the
// impl for `Command` is here, where the spawn-placement table already allows
// it, rather than widening that table to `capture` (#1276).
impl Streamed for std::process::Command {
    /// The command run on a completion runtime in this thread: its program,
    /// arguments, environment and directory as this command holds them, both
    /// output pipes read as tasks of the one runtime, never a thread each
    /// (CLOUD-2692). Every caller's kept stream is `piped` or `null`; a nulled
    /// one is read and dropped here, so `keep` decides nothing the output does.
    fn streamed_output_keeping(&mut self, keep: Keep) -> std::io::Result<std::process::Output> {
        let _ = keep;
        self.streamed_output_set(crate::capture::Stdios::default())
    }

    fn streamed_output_set(
        &mut self,
        stdios: crate::capture::Stdios,
    ) -> std::io::Result<std::process::Output> {
        let mut command = crate::capture::on_runtime(self);
        let _ = command.stdin(stdios.stdin.unwrap_or_else(std::process::Stdio::null));
        let _ = command.stdout(stdios.stdout.unwrap_or_else(std::process::Stdio::piped));
        let _ = command.stderr(stdios.stderr.unwrap_or_else(std::process::Stdio::piped));
        let (runtime, child) = crate::capture::spawned(|| command.spawn())?;
        crate::capture::drained(&runtime, child, None)
    }
}

/// [`detached`] in `dir`, answering the child's pid (CLOUD-2840).
///
/// TEST-ONLY since the hook stopped spawning the session's setup (CLOUD-2840,
/// the owner's ruling): the agent dispatches that task, and no production path
/// starts a child whose pid it must register. The registry's zombie and pid
/// cases still need a child they can name.
#[cfg(test)]
pub(crate) fn detached_in(
    host: &batten_ambient::host::HostEnv,
    program: &Path,
    args: &[String],
    env: &[(&str, &str)],
    dir: &Path,
) -> Option<u32> {
    spawn_detached(host, program, args, env, Some(dir))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    use std::sync::Arc;

    fn cgroup_scratch(case: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("batten-cap-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("v2leaf")).unwrap();
        dir
    }

    #[test]
    fn a_hybrid_host_caps_the_lap_on_a_v1_leaf_it_joins() {
        let dir = cgroup_scratch("v1");
        let v1 = dir.join("memory");
        std::fs::create_dir_all(&v1).unwrap();
        std::fs::write(v1.join("memory.limit_in_bytes"), "9223372036854771712").unwrap();
        let total = 16u64 << 30;
        assert!(cap_lap_memory(
            Some(&v1),
            &dir.join("v2leaf"),
            "lap-7",
            4242,
            total
        ));
        let leaf = v1.join("lap-7");
        assert_eq!(
            crate::fsio::stream::source_text(leaf.join("memory.limit_in_bytes")).unwrap(),
            (total - LAP_MEMORY_HEADROOM).to_string()
        );
        assert_eq!(
            crate::fsio::stream::source_text(leaf.join("cgroup.procs")).unwrap(),
            "4242"
        );
        assert!(
            !dir.join("v2leaf/memory.max").exists(),
            "no v2 controller, no v2 write"
        );
    }

    #[test]
    fn a_v2_leaf_with_the_controller_is_capped_in_place() {
        let dir = cgroup_scratch("v2");
        std::fs::write(dir.join("v2leaf/memory.max"), "max").unwrap();
        let total = 16u64 << 30;
        assert!(cap_lap_memory(None, &dir.join("v2leaf"), "lap-7", 1, total));
        assert_eq!(
            crate::fsio::stream::source_text(dir.join("v2leaf/memory.max")).unwrap(),
            (total - LAP_MEMORY_HEADROOM).to_string()
        );
    }

    #[test]
    fn no_controller_anywhere_caps_nothing_and_refuses_nothing() {
        let dir = cgroup_scratch("none");
        assert!(!cap_lap_memory(
            Some(&dir.join("memory")),
            &dir.join("v2leaf"),
            "lap-7",
            1,
            16 << 30
        ));
    }

    #[test]
    fn a_machine_smaller_than_the_headroom_is_left_uncapped() {
        let dir = cgroup_scratch("small");
        std::fs::write(dir.join("v2leaf/memory.max"), "max").unwrap();
        assert!(!cap_lap_memory(
            None,
            &dir.join("v2leaf"),
            "lap-7",
            1,
            LAP_MEMORY_HEADROOM
        ));
        assert_eq!(
            crate::fsio::stream::source_text(dir.join("v2leaf/memory.max")).unwrap(),
            "max"
        );
    }

    #[test]
    fn an_empty_command_is_a_usage_error_never_a_verdict() {
        let err = run(&crate::config::ParseCache::off(), &[])
            .expect_err("an empty command cannot be run");
        assert!(err.downcast_ref::<UsageError>().is_some());
    }

    #[test]
    fn an_absent_program_is_a_usage_error_never_a_verdict() {
        let err = run(
            &crate::config::ParseCache::off(),
            &["batten-no-such-program-exists".to_owned()],
        )
        .expect_err("an absent program cannot be run");
        assert!(
            err.downcast_ref::<UsageError>().is_some(),
            "a program that is not there is a statement about the invocation"
        );
    }

    /// The code `run` reports for a shell exiting `code`.
    #[cfg(unix)]
    fn exit_with(script: &str) -> Result<ExitCode> {
        run(
            &crate::config::ParseCache::off(),
            &["sh".to_owned(), "-c".to_owned(), script.to_owned()],
        )
    }

    #[cfg(unix)]
    #[test]
    fn a_clean_child_is_success() {
        assert_eq!(exit_with("exit 0").expect("sh runs"), ExitCode::Success);
    }

    #[cfg(unix)]
    #[test]
    fn the_childs_code_is_reported_unchanged_including_outside_the_table() {
        // The exception, asserted at the unit boundary as well as end-to-end: a
        // code the §7 table does not contain must survive intact.
        for expected in [1, 2, 7, 42, 255] {
            let err =
                exit_with(&format!("exit {expected}")).expect_err("non-zero travels as an error");
            let carried = err
                .downcast_ref::<Passthrough>()
                .expect("a non-zero child code is a Passthrough");
            assert_eq!(carried.0, expected);
            assert_eq!(i32::from(carried.byte()), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_signalled_child_is_never_reported_as_success() {
        // `ExitStatus::code()` is `None` for a signalled child. Reporting `0`
        // there would call a killed build a pass.
        let err = exit_with("kill -TERM $$").expect_err("a signalled child is not success");
        let carried = err
            .downcast_ref::<Passthrough>()
            .expect("a signalled child is a Passthrough");
        assert_ne!(carried.0, 0, "a signalled child must not read as success");
        assert_eq!(
            carried.0,
            128 + 15,
            "the shell's own 128 + signal convention"
        );
    }

    // --- what the caller is charged for (CLOUD-429) --------------------------

    #[test]
    fn the_default_is_a_record_and_the_bytes_are_opt_in() {
        const { assert!(!ExecConfig::DEFAULT.tee) };
        assert_eq!(ExecConfig::DEFAULT.format, OutputFormat::Human);
        assert_eq!(ExecConfig::DEFAULT.style, OutputStyle::Interleave);
    }

    #[test]
    fn style_only_separates_the_stream_style_from_the_suppression() {
        // mise's own function, by its own name, and the distinction the issue is
        // explicit must not collapse into one key: `quiet` is not a way of
        // rendering a line, it is a statement about whose lines are rendered.
        assert_eq!(OutputStyle::Quiet.style_only(), OutputStyle::Interleave);
        assert_eq!(OutputStyle::Silent.style_only(), OutputStyle::Interleave);
        for style in [
            OutputStyle::Prefix,
            OutputStyle::Interleave,
            OutputStyle::KeepOrder,
            OutputStyle::Replacing,
            OutputStyle::Timed,
        ] {
            assert_eq!(style.style_only(), style, "{style:?} IS a stream style");
            assert!(!style.suppresses_batten());
            assert!(!style.suppresses_child());
        }
        assert!(OutputStyle::Quiet.suppresses_batten());
        assert!(
            !OutputStyle::Quiet.suppresses_child(),
            "quiet silences the tool, not the task — that is the whole point of it"
        );
        assert!(OutputStyle::Silent.suppresses_batten());
        assert!(OutputStyle::Silent.suppresses_child());
    }

    #[test]
    fn the_record_names_the_bytes_without_carrying_them() {
        // Rule 4, asserted over the rendering rather than over the type: a field
        // that never holds bytes cannot leak them, and this is the check that the
        // renderer did not go looking for some anyway.
        let captures = [
            capture::Capture {
                stream: "stdout",
                bytes: 11,
                digest: "aa".repeat(32),
            },
            capture::Capture {
                stream: "stderr",
                bytes: 0,
                digest: "bb".repeat(32),
            },
        ];
        let record = Record {
            verb: "exec",
            exit: 7,
            declared: 1,
            commands: vec![CommandRecord {
                index: 0,
                exit: 7,
                captures: &captures,
            }],
        };
        for format in [OutputFormat::Human, OutputFormat::Json, OutputFormat::Jsonl] {
            let mut said = Vec::new();
            record.emit(format, &mut said).expect("the record renders");
            let said = String::from_utf8(said).expect("the record is text");
            assert!(said.contains('7'), "{format:?} dropped the exit code");
            assert!(
                said.contains(&"aa".repeat(32)),
                "{format:?} dropped a digest"
            );
            assert!(said.contains("11"), "{format:?} dropped a byte count");
            // Repeated rendering is identical: §6 byte-stability, and the reason
            // `timed` may not carry a clock.
            let mut again = Vec::new();
            record.emit(format, &mut again).expect("the record renders");
            assert_eq!(said.as_bytes(), again.as_slice());
        }
    }

    #[test]
    fn a_discarding_sink_still_accounts_for_every_byte() {
        // The tee loop writes what it read and expects the count back. A sink
        // that reported a short write because nobody was listening would spin on
        // bytes the capture already has.
        let mut sink = ChildSink::of(&ExecConfig::DEFAULT, "child", capture::LiveStream::STDOUT);
        assert!(sink.discard, "the default shows the caller nothing");
        assert_eq!(sink.write(b"hello").expect("a discard cannot fail"), 5);
    }

    /// Fails by: a stage or sweep line not echoed, a payload line echoed, or a
    /// progress line split across reads matched in halves rather than whole.
    #[test]
    fn a_discarded_stream_echoes_its_progress_lines_and_nothing_else() {
        for line in [
            "[verify:test-replay] stage test-replay ran 774.369\n",
            "[hooks]   cargo-clippy – stage lint:clippy hit 663.809\n",
            "[hooks]   mutant:changed – mutate sweep: row 24/351 branch-age reuse caught 1s\n",
            "mutate schema: build 1 clean, 857 unviable\n",
            // A graph node's verdict (CLOUD-2838), behind a runner prefix and bare.
            "[verify:gated] step graph: red verify-2 test-replay 1 1118.004 stdout:ab12,stderr:cd34\n",
            "step graph: ok verify-1 deny 0 34.413 -\n",
        ] {
            assert!(is_progress_line(line), "{line}");
        }
        for line in [
            "[deny] warning[duplicate]: found 2 duplicate entries for crate 'cfg-if'\n",
            "the stage is set\n",
            "stage left ran away\n",
            "test result: ok. 1 passed\n",
            // The other `step graph:` shapes stay in the stored log.
            "step graph: verify-2 peak 2 of 2\n",
            "step graph: test-replay ran 1 1118.004\n",
            "step graph: hk-checks skipped (hk-quick failed)\n",
            "step graph: red verify-2 test-replay ran 1\n",
            "step graph: red verify-2 hk-checks skipped\n",
        ] {
            assert!(!is_progress_line(line), "{line}");
        }
        let settings = ExecConfig {
            progress: Progress::Echo,
            ..ExecConfig::DEFAULT
        };
        let mut sink = ChildSink::of(&settings, "child", capture::LiveStream::STDERR);
        assert!(sink.discard && sink.echo, "echo rides a discarded stream");
        sink.write_all(b"[x] stage x r").expect("write");
        assert_eq!(
            sink.pending, b"[x] stage x r",
            "an unterminated line is held"
        );
        sink.write_all(b"an 1.0\nnext").expect("write");
        assert_eq!(sink.pending, b"next", "the whole line was taken at its end");
        let quiet = ChildSink::of(&settings, "child", capture::LiveStream::STDOUT);
        assert!(!quiet.echo, "only stderr carries progress");
    }

    #[test]
    fn a_prefix_lands_at_every_line_start_across_chunk_boundaries() {
        // A pipe splits wherever it likes, so the prefix has to be a function of
        // where the last byte left the line rather than of where a read ended.
        let settings = ExecConfig {
            tee: true,
            style: OutputStyle::Prefix,
            ..ExecConfig::DEFAULT
        };
        let mut sink = ChildSink::of(&settings, "child", capture::LiveStream::STDOUT);
        let mut said = Vec::new();
        sink.dress(&mut said, b"on").expect("write");
        sink.dress(&mut said, b"e\ntw").expect("write");
        sink.dress(&mut said, b"o\n").expect("write");
        assert_eq!(said, b"child| one\nchild| two\n");
    }

    // --- process-group ownership (CLOUD-427) --------------------------------

    #[test]
    fn the_opt_in_defaults_off_so_the_topology_is_unchanged() {
        // The acceptance clause a consumer feels: with nothing declared, `exec`
        // makes no group, installs no disposition and writes no record. Asserted
        // over the default value rather than over an absent config key, because
        // both `run`/`run_in` and an empty `[exec]` table land here.
        const { assert!(!ExecConfig::DEFAULT.manage_process_group) };
        assert_eq!(ExecConfig::default(), ExecConfig::DEFAULT);
        assert!(!GroupDecision::decide(false, false, false).groups());
    }

    /// Fails by: an ancestor's mise marker declining the gate's group inside a
    /// lap cgroup, which left the race's cancel nothing to stop (8 Dec), or the
    /// marker ignored outside one.
    #[test]
    fn inside_a_lap_cgroup_the_marker_does_not_decline() {
        assert!(super::decision_under(true, true, true, false).groups());
        assert!(!super::decision_under(false, true, true, false).groups());
        assert!(!super::decision_under(true, false, true, false).groups());
        assert!(!super::decision_under(true, true, false, true).groups());
    }

    #[test]
    fn each_decline_rule_refuses_on_its_own() {
        // mise's two, plus Batten's declaration. Every rule is asserted to be
        // individually sufficient to decline: a predicate that only refuses when
        // several hold at once would pass an "all three off" case and still leak.
        assert!(
            GroupDecision::decide(true, false, false).groups(),
            "opt-in, no ancestor managing, not the session leader: Batten owns it"
        );
        assert!(
            !GroupDecision::decide(true, true, false).groups(),
            "MISE_TASK_PGID_MANAGED means an ancestor already manages the group"
        );
        assert!(
            !GroupDecision::decide(true, false, true).groups(),
            "a session leader manages nothing an ancestor was not already placed to"
        );
        assert!(
            !GroupDecision::decide(false, false, false).groups(),
            "the residual case is declared, never inferred — off means off"
        );
    }

    /// THE ANCESTOR'S MARKER IS READ FROM THE RUN (27 Dec, CLOUD-2904 AU30):
    /// whether an ancestor already manages the group is the run's
    /// environment's answer, whatever the process's states.
    ///
    /// Fails by: `observe` reading the process slot — the run that states no
    /// marker then declines its group on the process's.
    #[test]
    fn the_ancestors_marker_is_read_from_the_runs_environment() {
        if !cfg!(unix) {
            return;
        }
        assert!(
            !is_session_leader(),
            "the premise: the test process leads no session"
        );
        let bare = batten_ambient::host::HostEnv::default().sealed();
        let marked = bare.clone().set(TASK_PGID_MANAGED_ENV, "1");
        let process = batten_ambient::host::HostEnv::default().set(TASK_PGID_MANAGED_ENV, "1");
        batten_ambient::host::with_env(process, || {
            assert!(
                GroupDecision::observe(&bare, true).groups(),
                "a run stating no marker owns its group"
            );
            assert!(
                !GroupDecision::observe(&marked, true).groups(),
                "a run stating the marker declines it"
            );
        });
    }

    #[test]
    fn the_decision_is_observed_exactly_once_per_run() {
        // "Computed once and read again" is the property, and it is structural
        // rather than behavioural: two observations could disagree (a `setsid`
        // in between, an inherited marker) and the failure is silent — only the
        // direct pid gets the signal, and the grandchildren leak. So the source
        // is asserted to contain exactly one observation, in `dispatch`, with
        // every later reader taking the value.
        // Counted over the module's own code, never over this file whole: the
        // needle appears in this very assertion, and a test that counts itself
        // reports a number nobody can reason about.
        let source = include_str!("exec.rs");
        let shipped = source
            .split("#[cfg(test)]")
            .next()
            .expect("the module has code before its tests");
        let observations = shipped.matches("GroupDecision::observe(").count();
        assert_eq!(
            observations, 1,
            "expected exactly one observation, in `dispatch`. A second call \
             site means the spawn and the teardown can disagree, which is \
             CLOUD-427's own bug."
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_marker_batten_reads_is_the_marker_mise_writes() {
        // A protocol token shared with another tool. Spelling it differently
        // would not be a rename, it would be a silent opt-out: Batten would stop
        // seeing mise's marker and mise would stop seeing Batten's, and both ends
        // would group.
        assert_eq!(TASK_PGID_MANAGED_ENV, "MISE_TASK_PGID_MANAGED");
    }

    #[cfg(unix)]
    #[test]
    fn grouping_always_propagates_the_marker() {
        // Without the propagation, grouping is strictly worse than not grouping:
        // a nested mise groups again under Batten's group, so Batten's `killpg`
        // reaches mise and not the leaves. Asserted on the builder rather than on
        // a live child, because `process_group` has no getter — what is checkable
        // is that the two are set by one function and cannot be separated.
        let source = include_str!("exec.rs");
        let body = source
            .split("pub(crate) fn lead_group(builder: &mut compio::process::Command) {")
            .nth(1)
            .expect("the unix grouping function is declared here");
        let body = &body[..body.find("\n}").expect("the function closes")];
        assert!(body.contains(".process_group(0)"), "it must make the group");
        assert!(
            body.contains(".env(TASK_PGID_MANAGED_ENV"),
            "and it must tell a nested manager to stand down, in the same call"
        );
    }

    /// THE CANCEL READS A RECORD, AND EVERY WAY IT CAN FAIL TO NAME A GROUP IS A
    /// REFUSAL (CLOUD-1586).
    ///
    /// `cancel_owned_group` exists so a watcher thread can stop a gate whose pid
    /// it never saw, and it gets there through a file. Three of the four arms
    /// below are could-not-look — no state dir, no record, an unreadable one —
    /// and all three must answer `false`: the caller records that answer as
    /// *"the base moved and the gate was NOT reclaimed"*, which is the honest
    /// reading and the one that says this mechanism did nothing.
    ///
    /// **The `0` arm is the one that matters**, and it is here rather than left
    /// to `resolve_group`'s own cases because this function reaches `kill`
    /// through a *different* route than [`terminate_group`]'s callers do. A
    /// record carrying `0` names the CALLER's own group, so a cancel that
    /// resolved it would signal the lap doing the cancelling — and on this path
    /// that is the test runner. Pinned at this entry point, not only at the leaf.
    ///
    /// **NO `#[cfg(unix)]`** — `cfg-gated-test` found this case carrying one, and
    /// [`cancel_owned_group`] is compiled on every target: it reaches `kill` only
    /// through [`terminate_group`] and [`escalate_group`], whose
    /// `#[cfg(not(unix))]` twins return `false`. So all four refusals hold off
    /// unix as well, where they are the only thing pinning that path at all.
    #[test]
    fn a_cancel_that_cannot_resolve_its_record_signals_nothing() {
        let root = crate::scratch::scratch("exec-cancel-record");
        // The records below are seeded under this case's own state root, never
        // the developer's (CLOUD-2059).
        crate::testing::contain_state(&root.join("state"));

        // No record at all: the common case, and not a failure. A gate run
        // without the grouping opt-in writes none.
        assert!(
            !cancel_owned_group(&batten_ambient::host::HostEnv::default(), &root),
            "an absent record is could-not-look, never a reclaimed group"
        );

        let dir = crate::state::repo_state_dir(&root).expect("the contained state root resolves");
        let exec_dir = dir.join("exec");
        std::fs::create_dir_all(&exec_dir).expect("seed the record directory");
        let path = exec_dir.join(format!("group.{}", std::process::id()));

        // THE ARM THAT WOULD KILL THIS PROCESS. `kill(0, …)` addresses the
        // caller's own group, so this is the one case where a missing guard is
        // not a false report but a suicide.
        std::fs::write(&path, "0\n").expect("seed a self-addressing record");
        assert!(
            !cancel_owned_group(&batten_ambient::host::HostEnv::default(), &root),
            "0 names this process's own group and must never be signalled"
        );

        std::fs::write(&path, "not-a-number\n").expect("seed an unparseable record");
        assert!(
            !cancel_owned_group(&batten_ambient::host::HostEnv::default(), &root),
            "a record that will not parse names no group"
        );

        // Above every assignable pid on Linux, so the group is provably empty
        // rather than merely unlikely.
        std::fs::write(&path, "4194305\n").expect("seed an empty group");
        assert!(
            !cancel_owned_group(&batten_ambient::host::HostEnv::default(), &root),
            "an empty group is nothing to cancel and must not be counted as one"
        );
    }

    /// THE REAPER SIGNALS NOTHING IT CANNOT RESOLVE, and every arm here is a
    /// refusal rather than a kill (CLOUD-1148).
    ///
    /// `terminate_group` is handed a `pgid` read out of a record another process
    /// wrote, possibly on a previous boot. Each way that string can fail to name
    /// a live group must return `false` and send no signal — a caller counts the
    /// `true`s and reports them, so a no-op counted as a reap is a false claim
    /// that the machine was cleaned.
    ///
    /// The `true` arm is deliberately not here: it needs a real group with a real
    /// member, which is a spawn, and a unit test that spawned one would be
    /// asserting over `Command` rather than over this function. The compiled tier
    /// drives it instead.
    ///
    /// **NO `#[cfg(unix)]`, AND THE ABSENCE IS THE ASSERTION** — `cfg-gated-test`
    /// found this case carrying one. Every arm here is a REFUSAL, and
    /// `terminate_group` and `escalate_group` both have `#[cfg(not(unix))]` twins
    /// that return `false` unconditionally, so every assertion holds on Windows
    /// too. The attribute bought nothing and cost the one thing that matters: it
    /// took the case out of the off-unix build, where the twins are the only
    /// implementation there is and nothing else pins them at all.
    #[test]
    fn a_group_that_cannot_be_resolved_is_not_reaped() {
        assert!(
            !terminate_group("not-a-number"),
            "a pgid that will not parse names no group"
        );
        assert!(
            !terminate_group(""),
            "an entry written before the field existed carries an empty pgid"
        );
        assert!(
            !terminate_group("0"),
            "0 is the caller's OWN group to `kill`, and reaping it would signal this process"
        );
        assert!(
            !terminate_group("-1"),
            "a negative pgid is `kill`'s every-process form and must never be resolved"
        );
        // Above every assignable pid on Linux, so the group is provably empty
        // rather than merely unlikely — `ESRCH`, which `group_is_empty` reads.
        assert!(
            !terminate_group("4194305"),
            "an empty group is nothing to reap and must not be counted as one"
        );
        // THE ESCALATION HALF TAKES THE SAME REFUSALS, and asserting it
        // separately is the point: it is a second entry point over the same
        // `kill`, so a guard added to one and not the other is a live defect
        // that the first function's cases cannot see.
        assert!(!escalate_group("not-a-number"));
        assert!(!escalate_group(""));
        assert!(
            !escalate_group("0"),
            "escalation would `SIGKILL` this process's own group"
        );
        assert!(!escalate_group("-1"));
        assert!(
            !escalate_group("4194305"),
            "an empty group did not ignore a term; it is simply gone"
        );
    }

    /// Fails by: the wake pipe failing to arm, which ends the grace at once,
    /// so every signalled group would be killed without its grace.
    #[test]
    fn the_wake_pipe_arms() {
        if !cfg!(unix) {
            return;
        }
        wake_pipe_arms();
    }

    /// `Wake` is a unix socket pair the compiler refuses elsewhere, so only
    /// this body is gated; the case above states the off-unix answer.
    #[cfg(unix)]
    fn wake_pipe_arms() {
        let (reader, writer) = Wake::pair().expect("a socket pair");
        assert!(Wake::arm(reader, &writer).is_some());
    }

    #[cfg(not(unix))]
    fn wake_pipe_arms() {}

    /// Fails by: a wait that parks past its deadline, or one that sleeps
    /// instead of returning when a byte arrives.
    #[test]
    fn a_wake_returns_on_a_byte_and_at_its_deadline() {
        if !cfg!(unix) {
            return;
        }
        wake_returns_on_a_byte_and_at_its_deadline();
    }

    #[cfg(unix)]
    fn wake_returns_on_a_byte_and_at_its_deadline() {
        use std::io::Write as _;
        let (reader, writer) = Wake::pair().expect("a socket pair");
        let wake = Wake::arm(reader, &writer).expect("armed");
        let clock = batten_ambient::clock::Clock::host();
        let far = clock.deadline(Duration::from_secs(60));
        (&writer).write_all(&[0]).expect("poke");
        // THE RETURN IS THE OUTCOME: a wait the byte did not end would hold
        // until `far`, past the profile's kill, and fail the case as TIMEOUT.
        wake.wait(&far);
        // And a passed deadline returns without a byte.
        wake.wait(&clock.deadline(Duration::ZERO));
    }

    #[cfg(not(unix))]
    fn wake_returns_on_a_byte_and_at_its_deadline() {}

    #[cfg(unix)]
    #[test]
    fn only_the_four_job_control_signals_are_forwarded() {
        // KILL is absent because it cannot be caught — that case is recordable,
        // never preventable — and USR1/USR2 are absent because they mean whatever
        // a consumer's tooling has agreed they mean.
        assert_eq!(
            FORWARDED,
            [
                signal_hook::consts::SIGHUP,
                signal_hook::consts::SIGINT,
                signal_hook::consts::SIGQUIT,
                signal_hook::consts::SIGTERM,
            ]
        );
        assert!(!FORWARDED.contains(&signal_hook::consts::SIGKILL));
    }

    #[cfg(unix)]
    #[test]
    fn an_unmanaged_run_installs_nothing_and_records_nothing() {
        let decision = GroupDecision::decide(false, false, false);
        let forwarding = Forwarding::arm(decision, GROUP_GRACE).expect("no forwarder to install");
        forwarding
            .adopt(std::process::id())
            .expect("adopting an unmanaged run is a no-op");
        assert_eq!(
            forwarding.finish(),
            None,
            "nothing was forwarded, so the child's own status is the answer"
        );

        // A path that does not exist, on purpose: an unmanaged run must not so
        // much as resolve the state directory, and this case fails loudly if it
        // starts to.
        let record = GroupRecord::write(
            &batten_ambient::host::HostEnv::default(),
            Path::new("/batten-no-such-repo"),
            decision,
            4242,
        )
        .expect("an unmanaged run writes no record");
        assert!(record.path.is_none());
    }

    /// A RUN'S GROUP RECORD IS UNDER ITS OWN STATE ROOT (27 Dec, CLOUD-2904
    /// AU30): written and found under the environment the run states, whatever
    /// the process's says.
    ///
    /// Fails by: the write or the lookup resolving the state root from the
    /// process slot — the write lands under `/process/data`, or the lookup
    /// finds nothing where the run wrote.
    #[test]
    fn a_group_record_is_under_the_runs_state_root() {
        let dir = crate::scratch::scratch("exec-group-record-state-root");
        let repo = dir.join("repo");
        crate::gitwrite::init_on_main(&repo).unwrap();
        let data = dir.join("run-data");
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", data.to_str().unwrap());
        let process =
            batten_ambient::host::HostEnv::default().set("XDG_DATA_HOME", "/process/data");
        batten_ambient::host::with_env(process, || {
            let record =
                GroupRecord::write(&run, &repo, GroupDecision::decide(true, false, false), 4242)
                    .expect("the run's state root takes the record");
            let written = record
                .path
                .clone()
                .expect("a managed run writes its record");
            assert!(
                written.starts_with(&data),
                "written under the run's state root: {}",
                written.display()
            );
            assert_eq!(
                recorded_group(&run, &repo, std::process::id()),
                Some((written, 4242)),
                "found under the run's state root"
            );
            record.clear();
        });
    }

    /// A spool under this process's own scratch directory.
    ///
    /// `Spool::open_in` rather than `Spool::open`: resolving the state root reads
    /// the OS data directory, and a unit test must not write into a developer's.
    fn scratch_spool(name: &str, stream: capture::LiveStream) -> capture::Spool {
        let dir = std::env::temp_dir().join(format!("batten-exec-unit-{}", std::process::id()));
        capture::Spool::open_in(&dir, stream, name).expect("open a scratch spool")
    }

    /// A drain whose tee is `task`, holding `seen`, built inside the runtime
    /// the case drives it on.
    fn drain_of(
        name: &str,
        stream: capture::LiveStream,
        seen: &[u8],
        task: compio::runtime::JoinHandle<std::io::Result<()>>,
    ) -> Drain {
        Drain {
            task,
            seen: crate::stream::Shared::new(seen.to_vec()),
            spool: crate::stream::Shared::new(scratch_spool(name, stream)),
        }
    }

    /// `body` on a completion runtime of its own, as a drain runs.
    fn on_runtime<T>(body: impl std::future::Future<Output = T>) -> T {
        batten_ambient::runtime::shared()
            .expect("a runtime")
            .block_on(body)
    }

    #[test]
    fn the_drain_reports_what_arrived_when_the_pipe_never_closes() {
        // The live hang CLOUD-162 introduced and this issue bounds: EOF arrives
        // when the LAST holder of the write end closes it, which is not the
        // moment the child is reaped. Modelled as a tee that spoke one chunk and
        // never reported — its sender held and unsent — so the case cannot pass at
        // all without the deadline: a bare wait on this shape does not return.
        let mut report = Vec::new();
        let (bytes, _spool) = on_runtime(async {
            // A PIPE THAT NEVER CLOSES: its tee is a task that never ends.
            let task = compio::runtime::spawn(std::future::pending());
            drain_of("never-ends", capture::LiveStream::STDOUT, b"partial", task)
                .collect_within(Duration::ZERO, Stream::Stdout, &mut report)
                .await
        })
        .expect("a drain that timed out is not a failed command");
        assert_eq!(
            bytes, b"partial",
            "the bytes that did arrive are still stored"
        );
        let said = String::from_utf8(report).expect("the report is text");
        assert!(
            said.contains("did not reach EOF") && said.contains("7 byte(s)"),
            "a truncated capture must say so, as a count: {said}"
        );
        assert!(
            !said.contains("partial"),
            "pointer-only (rule 4): the notice names a count, never the bytes"
        );
    }

    #[test]
    fn a_drain_that_reaches_eof_reports_nothing_at_all() {
        // The other half, and the one that runs on every ordinary command: no
        // notice on the happy path, or `exec` would be writing on a channel it
        // promises is the child's.
        let mut report = Vec::new();
        let (bytes, _spool) = on_runtime(async {
            Drain::spawn(
                &b"hello"[..],
                std::io::sink(),
                scratch_spool("clean-eof", capture::LiveStream::STDOUT),
            )
            .collect_within(PIPE_DRAIN_TIMEOUT, Stream::Stdout, &mut report)
            .await
        })
        .expect("clean EOF");
        assert_eq!(bytes, b"hello");
        assert!(report.is_empty(), "the happy path emits nothing");
    }

    /// The zero-remaining case, and it is an OUTPUT property rather than a data
    /// one (CLOUD-1288).
    ///
    /// Once the two drains share one budget, the second stream's deadline can
    /// legitimately be `Duration::ZERO` — the first spent it all. A stderr whose
    /// tee finished cleanly seconds earlier must still emit NOTHING: a "did not
    /// reach EOF" pointer on a healthy stream is a false finding on a channel
    /// house-style §6 requires to be byte-stable, and it would fire on exactly
    /// the runs the shared budget exists to speed up.
    ///
    /// # What this case does and does not discriminate, measured rather than assumed
    ///
    /// CLOUD-1288 predicted this would fail against a naive `saturating_sub`,
    /// on the premise that `recv_timeout(Duration::ZERO)` can report `Timeout`
    /// without examining a value already in the channel. **That does not
    /// reproduce on this toolchain**: 10,000 trials over a channel holding a
    /// ready value returned it 10,000 times and reported `Timeout` zero times.
    ///
    /// So this case pins the property rather than separating the two spellings,
    /// and that is worth saying plainly instead of claiming a discrimination it
    /// does not have. The `try_recv` in `collect_within` stands anyway, because
    /// "has this stream already finished" and "how long may I wait" are different
    /// questions, and answering the first through the second leaves the notice
    /// depending on an `mpsc` detail std does not promise.
    #[test]
    fn a_finished_stream_emits_no_notice_when_the_budget_is_gone() {
        // A tee that appended its bytes and then reported EOF — the state this
        // case is about, built rather than waited for.
        let mut report = Vec::new();
        let (bytes, _spool) = on_runtime(async {
            let task = compio::runtime::spawn(async { Ok(()) });
            // RUN TO ITS END before the drain is asked: a task spawned after
            // it is run after it, so awaiting that one has run this one.
            let _ = compio::runtime::spawn(async {}).await;
            drain_of("zero-budget", capture::LiveStream::STDERR, b"hello", task)
                .collect_within(Duration::ZERO, Stream::Stderr, &mut report)
                .await
        })
        .expect("a finished stream is not a failed command");
        assert_eq!(bytes, b"hello", "the bytes are taken regardless");
        assert!(
            report.is_empty(),
            "a stream that reached EOF must emit no notice even at a zero \
             remaining budget — the notice says a process still holds the pipe \
             open, and none does: {}",
            String::from_utf8_lossy(&report)
        );
    }

    #[test]
    fn the_drain_deadline_is_long_enough_to_be_about_a_leak() {
        // A deadline short enough to fire on a slow-but-healthy command would
        // truncate real captures, which is a false negative in every gate reading
        // the store. Ten seconds after the child is already reaped is a leak.
        assert!(PIPE_DRAIN_TIMEOUT >= Duration::from_secs(10));
        // `cfg(unix)` with the mechanism it belongs to: Windows has no group to
        // give a grace period, and `cross-check` denies warnings there, so an
        // unconditional reference is a build failure on a platform that has
        // nothing to assert.
        #[cfg(unix)]
        assert!(GROUP_GRACE >= Duration::from_secs(5));
    }

    #[test]
    fn a_code_outside_one_byte_saturates_rather_than_truncating() {
        // Truncation could turn a failure into a success: `0x100` would report
        // `0`. Only a non-POSIX child can produce one, but the direction matters.
        assert_eq!(Passthrough(0x100).byte(), u8::MAX);
        assert_eq!(Passthrough(-1).byte(), u8::MAX);
        assert_eq!(Passthrough(7).byte(), 7);
    }

    /// Fails by: an absent `jobs` key reading as anything but one at a time.
    #[test]
    fn an_empty_exec_table_runs_one_job_at_a_time() {
        let empty: ExecConfig = batten_facts::json::from_str("{}").expect("an empty table parses");
        assert_eq!(empty.jobs, 1);
        assert_eq!(empty, ExecConfig::DEFAULT);
    }

    /// Fails by: a sink showing bytes its style withholds, or withholding
    /// bytes `--tee` asked to show, or prefixing a style that carries none.
    #[test]
    fn a_sink_shows_the_child_only_where_tee_and_the_style_allow() {
        let sink = |tee: bool, style: OutputStyle| {
            let settings = ExecConfig {
                tee,
                style,
                ..ExecConfig::DEFAULT
            };
            let sink = ChildSink::of(&settings, "child", capture::LiveStream::STDOUT);
            (sink.prefix, sink.discard)
        };
        assert_eq!(sink(true, OutputStyle::Interleave), (None, false));
        assert_eq!(sink(false, OutputStyle::Interleave), (None, true));
        assert_eq!(sink(true, OutputStyle::KeepOrder), (None, true));
        assert_eq!(
            sink(true, OutputStyle::Prefix),
            (Some("child| ".to_owned()), false)
        );
        assert_eq!(sink(true, OutputStyle::Quiet), (None, false));
        assert_eq!(sink(true, OutputStyle::Silent), (None, true));
    }

    /// Fails by: a bare command's lines growing a bundle tag, a bundle's
    /// losing theirs, or the "ran" line appearing anywhere but a bundle that
    /// stopped short.
    #[test]
    fn a_record_tags_only_a_bundle_and_says_when_it_stopped_short() {
        let captures = [
            capture::Capture {
                stream: "stdout",
                bytes: 1,
                digest: "d1".to_owned(),
            },
            capture::Capture {
                stream: "stderr",
                bytes: 0,
                digest: "d2".to_owned(),
            },
        ];
        let rendered = |declared: usize, ran: usize| {
            let record = Record {
                verb: "exec",
                exit: 0,
                declared,
                commands: (0..ran)
                    .map(|index| CommandRecord {
                        index,
                        exit: 0,
                        captures: &captures,
                    })
                    .collect(),
            };
            let mut said = Vec::new();
            record
                .emit(OutputFormat::Human, &mut said)
                .expect("the record renders");
            String::from_utf8(said).expect("the record is text")
        };
        assert_eq!(
            rendered(1, 1),
            "exec: stdout 1 byte(s) stdout:d1\nexec: stderr 0 byte(s) stderr:d2\nexec: exit 0\n"
        );
        assert_eq!(rendered(1, 0), "exec: exit 0\n");
        let both = "exec: [0] exit 0\nexec: [0] stdout 1 byte(s) stdout:d1\n\
                    exec: [0] stderr 0 byte(s) stderr:d2\nexec: [1] exit 0\n\
                    exec: [1] stdout 1 byte(s) stdout:d1\nexec: [1] stderr 0 byte(s) stderr:d2\n";
        assert_eq!(rendered(2, 2), format!("{both}exec: exit 0\n"));
        assert_eq!(
            rendered(3, 2),
            format!("{both}exec: 2 of 3 command(s) ran\nexec: exit 0\n")
        );
    }

    /// Fails by: an escalation's notice word drifting from the one a case reads.
    #[test]
    fn each_escalation_names_itself() {
        assert_eq!(Escalation::SecondSignal.as_str(), "second-signal");
        assert_eq!(Escalation::GraceExpired.as_str(), "grace-expired");
    }

    /// Fails by: two dispatches in one process sharing a run number, and so a
    /// live-capture spool.
    #[test]
    fn two_dispatches_never_share_a_run_number() {
        let first = next_run();
        let second = next_run();
        assert!(second > first, "{first} then {second}");
    }

    /// Fails by: a held lock surviving its guard.
    #[test]
    fn a_held_lock_is_released_when_its_guard_drops() {
        let dir = crate::scratch::scratch("exec-held-lock");
        let path = dir.join("the.lock");
        let want = Lock {
            place: LockPlace::Path(path.clone()),
            attempts: 1,
            label: "the test".to_owned(),
        };
        let mut err = Vec::new();
        let LockOutcome::Held(guard) = hold(
            &batten_ambient::clock::Clock::default(),
            &batten_ambient::host::HostEnv::default(),
            Some(&want),
            &mut err,
        )
        .expect("hold") else {
            panic!("a free lock is taken: {}", String::from_utf8_lossy(&err));
        };
        assert!(path.exists(), "premise: holding it put it on disk");
        drop(guard);
        assert!(!path.exists(), "the guard's drop releases it");
    }

    /// `sh -c script` through [`piped_argv`], from a scratch root.
    fn sh(
        root: &Path,
        script: &str,
        stdin: &str,
        diagnostics: Diagnostics,
    ) -> Option<(i32, String)> {
        let argv = ["sh".to_owned(), "-c".to_owned(), script.to_owned()];
        piped_argv(
            &crate::config::ParseCache::off(),
            root,
            &argv,
            stdin,
            diagnostics,
            &[],
        )
    }

    /// Fails by: a piped child's code, stdout or stdin going astray, or
    /// stderr being folded in where the caller dropped it, folded with a
    /// doubled or missing separator, or folded when it said nothing.
    /// A scripted command is answered and never spawned: its exit is the run's
    /// code, its bytes are captured, and a command it does not script spawns.
    ///
    /// Fails by: the runner consulted and ignored (the run spawns a program that
    /// does not exist and fails), its exit dropped for 0, or its stdout not
    /// reaching the report.
    #[test]
    fn a_scripted_command_is_answered_and_never_spawned() {
        let root = crate::scratch::scratch("exec-scripted");
        crate::gitwrite::commit_paths(&root, &[], "base").expect("a repository");
        let scripted = [
            String::from("no-such-program-anywhere"),
            String::from("--go"),
        ];
        let mut report = Vec::new();
        let carried = |ran: Result<ExitCode>| {
            ran.err().and_then(|error| {
                error
                    .downcast_ref::<crate::error::Passthrough>()
                    .map(|code| code.0)
            })
        };
        let ran = with_runner(
            |command: &[String]| {
                (command.first().map(String::as_str) == Some("no-such-program-anywhere")).then(
                    || Answered {
                        exit: 7,
                        stdout: b"scripted out\n".to_vec(),
                        stderr: Vec::new(),
                    },
                )
            },
            || {
                run_in_with(
                    &crate::config::ParseCache::off(),
                    &root,
                    &scripted,
                    &[],
                    &ExecConfig::DEFAULT,
                    &mut report,
                )
            },
        );
        assert_eq!(carried(ran), Some(7), "the scripted exit is the run's code");
        let unscripted = with_runner(
            |_: &[String]| None,
            || {
                run_in_with(
                    &crate::config::ParseCache::off(),
                    &root,
                    &scripted,
                    &[],
                    &ExecConfig::DEFAULT,
                    &mut Vec::new(),
                )
            },
        );
        assert_eq!(
            carried(unscripted),
            None,
            "an unscripted command spawns, and this one is absent, so nothing carries a code"
        );
    }

    #[test]
    fn a_piped_child_answers_its_code_and_stdout_and_keeps_stderr_only_when_asked() {
        let root = crate::scratch::scratch("exec-piped-argv");
        assert_eq!(
            piped_argv(
                &crate::config::ParseCache::off(),
                &root,
                &[],
                "",
                Diagnostics::Drop,
                &[]
            ),
            None,
            "an empty argv names nothing to run"
        );
        if !cfg!(unix) {
            // Off unix there is no `sh` to drive the cases below.
            return;
        }
        let both = "printf out; printf why >&2; exit 3";
        assert_eq!(
            sh(&root, both, "", Diagnostics::Drop),
            Some((3, "out".to_owned()))
        );
        assert_eq!(
            sh(&root, both, "", Diagnostics::Keep),
            Some((3, "out\nwhy".to_owned()))
        );
        assert_eq!(
            sh(
                &root,
                "printf 'out\\n'; printf why >&2",
                "",
                Diagnostics::Keep
            ),
            Some((0, "out\nwhy".to_owned())),
            "a stdout that already ends its line gets no second separator"
        );
        assert_eq!(
            sh(&root, "printf why >&2", "", Diagnostics::Keep),
            Some((0, "why".to_owned())),
            "an empty stdout needs no separator"
        );
        assert_eq!(
            sh(
                &root,
                "printf out; printf '  \\n' >&2",
                "",
                Diagnostics::Keep
            ),
            Some((0, "out".to_owned())),
            "a blank stderr adds nothing"
        );
        assert_eq!(
            sh(&root, "cat; exit 5", "fed", Diagnostics::Drop),
            Some((5, "fed".to_owned()))
        );
    }

    /// Fails by: `piped` refusing a program that is there, or answering for
    /// one that is not.
    #[test]
    fn piped_runs_a_program_at_its_root_and_refuses_an_absent_one() {
        let root = crate::scratch::scratch("exec-piped-path");
        std::fs::write(root.join("prog"), "#!/bin/sh\nprintf \"$1\"\ncat\nexit 4\n")
            .expect("write the program");
        crate::engine::make_executable(&root.join("prog")).expect("make the program executable");
        if cfg!(unix) {
            assert_eq!(
                piped(
                    &crate::config::ParseCache::off(),
                    &root,
                    Path::new("prog"),
                    &["arg-".to_owned()],
                    "in"
                ),
                Some((4, "arg-in".to_owned()))
            );
        }
        assert_eq!(
            piped(
                &crate::config::ParseCache::off(),
                &root,
                Path::new("absent"),
                &[],
                ""
            ),
            None
        );
    }

    /// Fails by: a spawn failure being called "not found" when it was
    /// something else, or not being called that when it was.
    #[test]
    fn a_spawn_failure_names_its_own_cause() {
        let root = crate::scratch::scratch("exec-spawn-failure");
        let message = |program: &str| {
            let err = run_in_with(
                &crate::config::ParseCache::off(),
                &root,
                &[program.to_owned()],
                &[],
                &ExecConfig::DEFAULT,
                &mut std::io::sink(),
            )
            .expect_err("the program cannot be started");
            assert!(err.downcast_ref::<UsageError>().is_some(), "{err:#}");
            format!("{err:#}")
        };
        let absent = message("batten-no-such-program-exists");
        assert!(absent.contains("not found on PATH"), "{absent}");
        if cfg!(unix) {
            // Neither executable nor a script: refused, but not "not found".
            let plain = root.join("plain");
            std::fs::write(&plain, "no shebang here\n").expect("write the file");
            let refused = message(plain.to_str().expect("a utf-8 scratch path"));
            assert!(refused.contains("cannot run"), "{refused}");
            assert!(!refused.contains("not found on PATH"), "{refused}");
        }
    }

    /// Fails by: the terminate hook not being stored, not being withdrawn,
    /// running twice, or being skipped by a re-raise. Signal 23's default is to
    /// ignore — SIGURG on Linux, SIGIO on the BSDs and macOS — so the re-raise
    /// returns and the case can read the hook.
    #[test]
    fn the_terminate_hook_runs_once_before_a_reraise_and_not_once_withdrawn() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        const IGNORED_BY_DEFAULT: i32 = 23;
        let ran = Arc::new(AtomicUsize::new(0));
        let hook = || {
            let ran = Arc::clone(&ran);
            move || {
                ran.fetch_add(1, Ordering::SeqCst);
            }
        };
        let outcome = |received: Option<i32>| Outcome {
            index: 0,
            exit: 0,
            out_bytes: Vec::new(),
            err_bytes: Vec::new(),
            captures: [
                capture::Capture {
                    stream: "stdout",
                    bytes: 0,
                    digest: String::new(),
                },
                capture::Capture {
                    stream: "stderr",
                    bytes: 0,
                    digest: String::new(),
                },
            ],
            notices: Vec::new(),
            received,
        };
        let signalled = [outcome(None), outcome(Some(IGNORED_BY_DEFAULT))];
        let ran_now = || ran.load(Ordering::SeqCst);

        on_terminate(hook());
        reraise(&[outcome(None)]).expect("nothing to re-raise");
        assert_eq!(ran_now(), 0, "no signal, no re-raise");
        reraise(&signalled).expect("an ignored signal re-raises cleanly");
        reraise(&signalled).expect("an ignored signal re-raises cleanly");
        let once = usize::from(cfg!(unix));
        assert_eq!(
            ran_now(),
            once,
            "the re-raise runs the hook first, and only once; off unix there is nothing to re-raise"
        );

        on_terminate(hook());
        clear_on_terminate();
        reraise(&signalled).expect("an ignored signal re-raises cleanly");
        assert_eq!(ran_now(), once, "a withdrawn hook never runs");
    }

    /// A named pipe a child writes to and this case waits on: the event itself,
    /// never a poll of the filesystem. This case holds it open read-write for
    /// its whole life, so no open of either end waits for the other and what a
    /// child writes before the case reads stays in the pipe. A child writes
    /// with `1<>`, which never blocks either, so a writer that outlives a
    /// failed case cannot hang on a pipe nobody reads. Unix only.
    struct Fifo {
        path: PathBuf,
        file: std::fs::File,
    }

    impl Fifo {
        fn at(path: PathBuf) -> Self {
            let dir = path.parent().expect("a fifo inside the case's scratch");
            let made = sh(
                dir,
                &format!("mkfifo '{}'", path.display()),
                "",
                Diagnostics::Keep,
            );
            assert_eq!(made, Some((0, String::new())), "make the fifo");
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .expect("hold the fifo open");
            Self { path, file }
        }

        /// The shell redirection that writes one line to this pipe.
        fn write(&self, line: &str) -> String {
            format!("echo {line} 1<>'{}'", self.path.display())
        }

        /// Write `line` from this case's own end, waking a waiter.
        fn say(&self, line: &str) {
            use std::io::Write as _;

            let mut writer = &self.file;
            writer
                .write_all(format!("{line}\n").as_bytes())
                .expect("write the fifo");
        }

        /// The first write a child makes, waited for with no bound at all: the
        /// read returns the moment the child writes (CLOUD-2789). For a wait
        /// whose missing event leaves nothing running — no child was started
        /// to write — so a case that hangs here holds no process a cut would
        /// orphan, and the mutation judge files the hang as the timeout it is.
        fn awaited(&self) -> String {
            use std::io::Read as _;

            let mut reader = &self.file;
            let mut said = [0u8; 64];
            let read = reader.read(&mut said).expect("read the fifo");
            String::from_utf8_lossy(&said[..read]).trim().to_owned()
        }

        /// [`Fifo::awaited`], for a child that IS running: blocked on the same
        /// event and nothing else (CLOUD-2789), and an empty read fails the
        /// case naming `what` never happened. A write that never comes hangs
        /// it, and the mutation judge's per-case cut files that as the timeout
        /// it is; [`spin`] is what stops the child outliving that cut.
        fn first(&self, what: &str) -> String {
            let said = self.awaited();
            assert!(!said.is_empty(), "{what} never happened");
            said
        }
    }

    /// The signal number every case here sends: TERM is 15 on every unix.
    const TERM: i32 = 15;

    /// A detached group's leader pid, which ends the group when dropped unless
    /// [`reap`] has already reaped the leader — so a case that fails part-way
    /// cannot leave its spinner running. Once reaped the pid is free for reuse,
    /// so the guard signals nothing after that.
    struct Group {
        pid: String,
        reaped: bool,
    }

    impl std::ops::Deref for Group {
        type Target = str;

        fn deref(&self) -> &str {
            &self.pid
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            if !self.reaped {
                let _ = escalate_group(&self.pid);
            }
        }
    }

    /// A detached `sh` leading its own group, its pid read back from the pipe
    /// it writes once `trap` is set. It then spins on builtins alone, so the
    /// group holds that one process and nothing else. Unix only: the caller
    /// holds the platform split.
    fn detached_group(dir: &Path, trap: &str) -> Group {
        let pid = Fifo::at(dir.join("pid"));
        let script = format!("{trap} {}; {}", pid.write("$$"), spin());
        detached(
            &batten_ambient::host::HostEnv::default(),
            Path::new("/bin/sh"),
            &["-c".to_owned(), script],
            &[],
        );
        // THE EVENT, NOT A CLOCK: the child's pid arrives once it runs with its
        // trap set; `detached` that starts nothing leaves this read waiting.
        Group {
            pid: pid.awaited(),
            reaped: false,
        }
    }

    /// The spinner every detached child here runs: builtins alone, so its
    /// group holds that one process, and it spins only WHILE THIS TEST
    /// PROCESS LIVES. `kill -0` sends nothing; it asks whether the pid is
    /// there. That is what lets [`reap`] wait on the leader's exit with no
    /// bound (CLOUD-2789): a cancel mutated into a no-op hangs the case, the
    /// mutation judge's cut kills this process without running a `Drop`, and
    /// the spinner then ends on its own rather than outliving its case and
    /// spinning a core for fourteen hours (#1276).
    fn spin() -> String {
        format!(
            "while kill -0 {} 2>/dev/null; do :; done",
            std::process::id()
        )
    }

    /// Reap this process's child `group` leader, which the caller has made
    /// sure is exiting: a wait on the EVENT, its exit, with no bound
    /// (CLOUD-2789). A cancel mutated into a no-op leaves the leader running
    /// and the case hangs; the judge's per-case cut files that as a timeout,
    /// and [`spin`] is what stops the group outliving the cut.
    #[cfg(unix)]
    fn reap(group: &mut Group) {
        let pid: u32 = group.pid.parse().expect("a numeric pid");
        await_reaped(pid);
        group.reaped = true;
    }

    /// No process groups off unix.
    #[cfg(not(unix))]
    fn reap(group: &mut Group) {
        group.reaped = true;
    }

    /// Send TERM to this case's own group, asserting the premise that the
    /// harness makes each case lead one (nextest does). Unix only.
    ///
    /// The premise is checked BEFORE the signal, by reading this process's group
    /// rather than sending anything: a case that does not lead its group would
    /// otherwise have signalled whatever group happens to carry its pid as an id.
    fn term_self() {
        let pid = std::process::id().to_string();
        assert_eq!(
            crate::task::process_group(&pid),
            pid,
            "premise: the harness makes this case lead its own process group"
        );
        assert!(
            terminate_group(&pid),
            "the group this case leads takes the signal"
        );
    }

    /// Batten's state for `root`, contained under the case's own scratch.
    fn contained(name: &str) -> PathBuf {
        let root = crate::scratch::scratch(name);
        crate::testing::contain_state(&root.join("state"));
        root
    }

    /// Fails by: a live group read as empty, never signalled, or a reap and an
    /// escalation reported over a group that is not there.
    #[test]
    fn a_live_group_is_asked_then_escalated_and_then_is_gone() {
        if !cfg!(unix) {
            // No process groups: the twins answer that nothing was there.
            assert!(!terminate_group("1"));
            assert!(!escalate_group("1"));
            return;
        }
        let dir = crate::scratch::scratch("exec-live-group");
        let mut pid = detached_group(&dir, "trap '' TERM;");
        assert!(terminate_group(&pid), "a live group was asked to leave");
        assert!(
            escalate_group(&pid),
            "it ignores TERM, so it was still there and was killed"
        );
        reap(&mut pid);
        assert!(
            !terminate_group(&pid),
            "an emptied group is nothing to reap"
        );
        assert!(!escalate_group(&pid), "nor anything to escalate");
    }

    /// THE CHILD READS THE RUN'S ENVIRONMENT (27 Dec, CLOUD-2904 AU30): a
    /// detached child sees what the run states, whatever the process's scope
    /// states.
    ///
    /// Fails by: `spawn_detached` building its child from the process's scope.
    #[test]
    fn a_detached_child_runs_under_the_runs_environment() {
        const PROBE: &str = "BATTEN_DETACHED_PROBE";
        // The child is a shell, which only unix runs here; off unix the run's
        // environment is carried by the same builder.
        if !cfg!(unix) {
            return;
        }
        let root = contained("exec-detached-env");
        let seen = Fifo::at(root.join("seen"));
        let script = seen.write(&format!("${PROBE}"));
        let run = batten_ambient::host::HostEnv::default().set(PROBE, "run");
        let process = batten_ambient::host::HostEnv::default().set(PROBE, "process");
        batten_ambient::host::with_env(process, || {
            detached_in(
                &run,
                Path::new("/bin/sh"),
                &["-c".to_owned(), script],
                &[],
                &root,
            )
        })
        .expect("the child starts");
        assert_eq!(seen.awaited(), "run");
    }

    /// Fails by: `detached_in` answering a pid that is not its child's, so the
    /// task the hook registers names another process (CLOUD-2789).
    #[test]
    fn a_child_detached_in_a_directory_answers_its_own_pid() {
        let root = contained("exec-detached-in");
        if !cfg!(unix) {
            assert!(
                detached_in(
                    &batten_ambient::host::HostEnv::default(),
                    Path::new("cmd"),
                    &["/c".to_owned(), "exit".to_owned()],
                    &[],
                    &root
                )
                .is_some(),
                "the child starts"
            );
            return;
        }
        let pid = Fifo::at(root.join("pid"));
        let script = format!("{}; {}", pid.write("$$"), spin());
        let answered = detached_in(
            &batten_ambient::host::HostEnv::default(),
            Path::new("/bin/sh"),
            &["-c".to_owned(), script],
            &[],
            &root,
        )
        .expect("the child starts");
        // ASKED OF THE KERNEL BEFORE THE PIPE IS READ: a pid that names no
        // child started here answers at once, where waiting on the pipe for a
        // child that never ran would hang the case to its bound.
        if cfg!(target_os = "linux") {
            assert_eq!(
                std::fs::read_link(format!("/proc/{answered}/cwd")).ok(),
                root.canonicalize().ok(),
                "the answered pid is a process standing in the directory asked"
            );
        }
        let mut group = Group {
            pid: pid.first("the detached child writing its pid"),
            reaped: false,
        };
        assert_eq!(answered.to_string(), group.pid, "the child's own pid");
        assert!(
            terminate_group(&group.pid),
            "the spinner was asked to leave"
        );
        reap(&mut group);
    }

    /// Fails by: the owned-group cancel reporting nothing over a live group.
    #[test]
    fn cancelling_the_owned_group_reaches_a_live_one() {
        let root = contained("exec-cancel-live");
        let dir = crate::state::repo_state_dir(&root)
            .expect("state")
            .join("exec");
        std::fs::create_dir_all(&dir).expect("seed the record directory");
        let record = dir.join(format!("group.{}", std::process::id()));
        if !cfg!(unix) {
            std::fs::write(&record, "1\n").expect("seed the record");
            assert!(
                !cancel_owned_group(&batten_ambient::host::HostEnv::default(), &root),
                "no process groups to cancel"
            );
            return;
        }
        let mut pid = detached_group(&root, "trap '' TERM;");
        std::fs::write(&record, format!("{}\n", &*pid)).expect("seed the record");
        assert!(
            cancel_owned_group(&batten_ambient::host::HostEnv::default(), &root),
            "a live owned group was cancelled"
        );
        reap(&mut pid);
    }

    /// Fails by: a run asking for its group undeclared or above one job, or
    /// not asking at one job or below.
    #[test]
    fn only_a_declared_run_of_one_job_asks_for_its_group() {
        let asks = |manage_process_group: bool, jobs: usize| {
            wants_group(&ExecConfig {
                manage_process_group,
                jobs,
                ..ExecConfig::DEFAULT
            })
        };
        assert!(asks(true, 1));
        assert!(asks(true, 0), "an unset width runs one at a time");
        assert!(!asks(true, 2));
        assert!(!asks(false, 1));
        assert!(!asks(false, 2));
    }

    /// The marker a case's own harness may have exported (mise does, for every
    /// task), published empty so that only Batten's grouping can set it.
    fn unmarked() -> [(String, String); 1] {
        [(TASK_PGID_MANAGED_ENV.to_owned(), String::new())]
    }

    /// One `sh -c script` dispatched under the decision a managed run reaches
    /// with no ancestor managing: Batten owns the group. Stated rather than
    /// observed, because the observation reads this process's environment,
    /// which is the harness's — `mise run` exports the marker and so declines.
    /// `each_decline_rule_refuses_on_its_own` holds the observation's rules.
    fn owned_run(root: &Path, script: &str) -> Result<Vec<Outcome>> {
        owned_run_within(root, script, PIPE_DRAIN_TIMEOUT)
    }

    /// [`owned_run`] with the pipe-drain budget supplied: a case whose writer
    /// outlives the run by construction passes `ZERO`, so the drain gives up
    /// at once and no elapsed time decides anything (CLOUD-2789).
    fn owned_run_within(root: &Path, script: &str, drain: Duration) -> Result<Vec<Outcome>> {
        let managed = ExecConfig {
            manage_process_group: true,
            ..ExecConfig::DEFAULT
        };
        let command = ["sh".to_owned(), "-c".to_owned(), script.to_owned()];
        dispatch_decided(
            &crate::config::ParseCache::off(),
            root,
            &[&command[..]],
            &managed,
            &unmarked(),
            (next_run(), None),
            super::Decided {
                group: GroupDecision::OWNED,
                drain,
                grace: super::GROUP_GRACE,
            },
        )
    }

    /// A fifo a background job holds open for writing (`exec 3>`) for as long
    /// as it lives. This case's end is read-only, so its read returns what the
    /// job said, or EOF the moment the job is dead: the group's teardown is an
    /// EVENT the case reads, never a hang a judge's cut has to end
    /// (CLOUD-2789).
    struct Life {
        path: PathBuf,
        file: std::fs::File,
    }

    impl Life {
        fn at(path: PathBuf) -> Self {
            let dir = path.parent().expect("a fifo inside the case's scratch");
            let made = sh(
                dir,
                &format!("mkfifo '{}'", path.display()),
                "",
                Diagnostics::Keep,
            );
            assert_eq!(made, Some((0, String::new())), "make the fifo");
            let file = read_end_now(&path);
            Self { path, file }
        }

        /// The shell that takes this fifo's write end as fd 3 for the job's life.
        fn hold(&self) -> String {
            format!("exec 3>'{}'", self.path.display())
        }

        /// Everything the job said before its write end closed: `yes` from a
        /// job that lived to say it, nothing from one the group's end killed.
        fn said(self) -> String {
            use std::io::Read as _;

            let mut file = blocking(self.file);
            let mut said = String::new();
            file.read_to_string(&mut said).expect("read the fifo");
            said.trim().to_owned()
        }
    }

    /// Open `path`'s read end without waiting for a writer, so a job's
    /// `exec 3>` finds a reader at once.
    #[cfg(unix)]
    fn read_end_now(path: &Path) -> std::fs::File {
        use rustix::fs::{Mode, OFlags};
        std::fs::File::from(
            rustix::fs::open(path, OFlags::RDONLY | OFlags::NONBLOCK, Mode::empty())
                .expect("open the fifo's read end"),
        )
    }

    /// No fifos off unix; the cases that use one return first there.
    #[cfg(not(unix))]
    fn read_end_now(path: &Path) -> std::fs::File {
        std::fs::File::open(path).expect("open the fifo's read end")
    }

    /// `file` with its reads blocking again, so EOF waits for the last writer.
    #[cfg(unix)]
    fn blocking(file: std::fs::File) -> std::fs::File {
        rustix::fs::fcntl_setfl(&file, rustix::fs::OFlags::empty()).expect("clear O_NONBLOCK");
        file
    }

    /// Off unix nothing was opened non-blocking.
    #[cfg(not(unix))]
    const fn blocking(file: std::fs::File) -> std::fs::File {
        file
    }

    /// Fails by: an owned run not grouping its child, an opted-out one
    /// grouping it, or the ownership record outliving the reap.
    #[test]
    fn an_opted_in_run_groups_its_child_and_clears_its_record() {
        if !cfg!(unix) {
            return;
        }
        let root = contained("exec-managed-run");
        let record = crate::state::repo_state_dir(&root)
            .expect("state")
            .join("exec")
            .join(format!("group.{}", std::process::id()));
        let outcomes = owned_run(&root, &format!("test \"${TASK_PGID_MANAGED_ENV}\" = 1"))
            .expect("the owned run has an outcome");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].exit, 0, "the child saw Batten's marker");
        assert!(!record.exists(), "the reap clears the record");

        let unmanaged = run_in_with_env(
            &crate::config::ParseCache::off(),
            &root,
            &[
                "sh".to_owned(),
                "-c".to_owned(),
                format!("test -z \"${TASK_PGID_MANAGED_ENV}\""),
            ],
            &[],
            &ExecConfig::DEFAULT,
            &unmarked(),
            &mut std::io::sink(),
        )
        .expect("an opted-out child is not marked");
        assert_eq!(unmanaged, ExitCode::Success);
    }

    /// Fails by: a CLEAN managed run tearing down what its child left
    /// behind. Only an error, an unwind, or a member still holding a capture
    /// pipe ends the group.
    ///
    /// DETERMINISTIC UNDER THE GROUP TEST INVERTED (`==` for `!=` in
    /// `group_holds`, missed at 34c6e4d1f, then caught once in two runs): a
    /// holder OUTSIDE the group (`setsid`) keeps the capture pipes open past
    /// the run, so a non-member always holds one when the run asks, never only
    /// this process's drain racing to EOF. The drain budget is `ZERO`, so the
    /// outsider costs no clock, and the job's death is EOF on [`Life`], read
    /// at once rather than waited out.
    #[test]
    fn a_clean_managed_run_leaves_its_group_alone() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let root = contained("exec-clean-leaves");
        let left = Fifo::at(root.join("left"));
        let hold = Fifo::at(root.join("hold"));
        let up = Fifo::at(root.join("up"));
        let go = Fifo::at(root.join("go"));
        let life = Life::at(root.join("life"));
        // The outsider leaves the group still holding the capture pipes and
        // says so; the job stays in the group holding neither, takes its life
        // line, and says so. Only then does the child exit.
        let script = format!(
            "setsid sh -c \"{left_write}; read _ < '{hold}'\" &\n\
             read _ < '{left}'\n\
             ({life_hold}; {up_write}; read _ < '{go}'; echo yes >&3) >/dev/null 2>&1 &\n\
             read _ < '{up}'",
            left_write = left.write("out"),
            hold = hold.path.display(),
            left = left.path.display(),
            life_hold = life.hold(),
            up_write = up.write("up"),
            go = go.path.display(),
            up = up.path.display(),
        );
        let outcomes =
            owned_run_within(&root, &script, Duration::ZERO).expect("the child exits clean");
        hold.say("go");
        go.say("go");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].exit, 0);
        assert_eq!(
            life.said(),
            "yes",
            "the group's job outlived a clean run only an outsider's pipe was open on"
        );
    }

    /// Fails by: a published group not reaching the waiter, or a later
    /// abandonment overwriting it (`settle` changing a settled slot).
    #[test]
    fn an_adoption_publishes_its_group_once() {
        let adoption = std::sync::Arc::new(super::Adoption::default());
        let waiting = std::sync::Arc::clone(&adoption);
        let (waited, ()) = batten_ambient::thread::both(
            move || waiting.wait(),
            || adoption.settle(super::Adopted::Group(4242)),
        );
        assert_eq!(waited, Some(4242));
        adoption.settle(super::Adopted::Abandoned);
        assert_eq!(adoption.wait(), Some(4242), "a settled slot stays settled");
    }

    /// Fails by: a forwarder ending without a group leaving its worker waiting
    /// for one — the guard's drop is the event that wakes it, where a grace
    /// clock used to be (CLOUD-2789).
    #[test]
    fn a_forwarder_that_ends_unadopted_wakes_its_waiter() {
        let adoption = std::sync::Arc::new(super::Adoption::default());
        let guard = super::AdoptionGuard(std::sync::Arc::clone(&adoption));
        let waiting = std::sync::Arc::clone(&adoption);
        let (waited, ()) =
            batten_ambient::thread::both(move || waiting.wait(), move || drop(guard));
        assert_eq!(waited, None);
    }

    /// Fails by: a stat line's group read from the wrong field, or from inside
    /// a command name that holds spaces and parentheses.
    #[test]
    fn a_stat_line_names_its_group_past_any_command_name() {
        assert_eq!(super::stat_group("42 (sh) S 1 4242 4242 0"), Some(4242));
        assert_eq!(
            super::stat_group("42 (a) b (c) S 7 99 1 0"),
            Some(99),
            "the LAST `) ` ends the command name"
        );
        assert_eq!(super::stat_group("garbage"), None);
    }

    /// Fails by: a bundle running fewer commands than its width and failure
    /// policy allow, more than its stop-at-first-failure allows, or its
    /// concurrent commands losing their declared positions.
    #[test]
    fn a_bundle_runs_what_its_width_and_failure_policy_say() {
        let root = contained("exec-bundle-dispatch");
        let bundle = |first: &str, second: &str| -> Vec<String> {
            ["sh", "-c", first, BUNDLE_SEPARATOR, "sh", "-c", second]
                .iter()
                .map(|word| (*word).to_owned())
                .collect()
        };
        let declared = bundle("exit 0", "exit 0");
        assert_eq!(split_bundle(&declared).expect("a bundle").len(), 2);
        if !cfg!(unix) {
            // Off unix there is no `sh` to drive the runs below.
            return;
        }
        let classify = |command: &[String], settings: &ExecConfig| {
            let (code, hits, handles) = classify_in_env(
                &crate::config::ParseCache::off(),
                &root,
                command,
                &[],
                settings,
                &[],
            )
            .expect("the bundle ran");
            assert!(hits.is_empty());
            (code, handles.len())
        };
        let wide = ExecConfig {
            jobs: 2,
            ..ExecConfig::DEFAULT
        };
        let onward = ExecConfig {
            continue_on_error: true,
            ..ExecConfig::DEFAULT
        };
        assert_eq!(
            classify(&bundle("exit 0", "exit 0"), &wide),
            (0, 4),
            "one wave of two"
        );
        assert_eq!(
            classify(&bundle("exit 0", "exit 0"), &ExecConfig::DEFAULT),
            (0, 4),
            "a clean first command does not stop the bundle"
        );
        assert_eq!(
            classify(&bundle("exit 3", "exit 0"), &ExecConfig::DEFAULT),
            (3, 2),
            "a failure stops it"
        );
        assert_eq!(
            classify(&bundle("exit 3", "exit 0"), &onward),
            (3, 4),
            "unless it is told to carry on"
        );

        let mut said = Vec::new();
        run_in_with(
            &crate::config::ParseCache::off(),
            &root,
            &bundle("exit 0", "exit 0"),
            &[],
            &wide,
            &mut said,
        )
        .expect("both commands pass");
        let said = String::from_utf8(said).expect("the record is text");
        assert!(
            said.starts_with("exec: [0] exit 0\n") && said.contains("\nexec: [1] exit 0\n"),
            "each concurrent command keeps its declared position: {said}"
        );
    }

    /// Fails by: `quiet` failing to silence Batten's record, or the default
    /// failing to emit it.
    #[test]
    fn quiet_silences_the_record_and_the_default_emits_it() {
        assert!(OutputStyle::Quiet.suppresses_batten());
        if !cfg!(unix) {
            // Off unix there is no `sh` to drive the runs below.
            return;
        }
        let root = contained("exec-quiet-record");
        let command = ["sh".to_owned(), "-c".to_owned(), "exit 0".to_owned()];
        let said = |style: OutputStyle| {
            let mut said = Vec::new();
            run_in_with(
                &crate::config::ParseCache::off(),
                &root,
                &command,
                &[],
                &ExecConfig {
                    style,
                    ..ExecConfig::DEFAULT
                },
                &mut said,
            )
            .expect("a clean child");
            String::from_utf8(said).expect("the record is text")
        };
        assert!(said(OutputStyle::Quiet).is_empty());
        assert!(said(OutputStyle::Interleave).ends_with("exec: exit 0\n"));
    }

    /// An owned forwarder over a detached group whose TERM trap is `on_term`,
    /// adopted, with TERM then sent to this case and seen to reach the group.
    /// Returns the forwarder and the group's pid. Unix only.
    fn forwarded(name: &str, on_term: &str) -> (Forwarding, Group) {
        let dir = crate::scratch::scratch(name);
        let got = Fifo::at(dir.join("got"));
        let forwarder = Forwarding::arm(GroupDecision::OWNED, GROUP_GRACE).expect("arm");
        let trap = on_term.replace("GOT", &got.write("got"));
        let pid = detached_group(&dir, &format!("trap \"{trap}\" TERM;"));
        forwarder
            .adopt(pid.parse().expect("a numeric pid"))
            .expect("adopt");
        term_self();
        assert_eq!(got.first("the forwarded TERM reaching the group"), "got");
        (forwarder, pid)
    }

    /// Fails by: `launched` arming the forwarder AFTER the spawn. A TERM landing
    /// between the spawn and the adopt then meets the default disposition and
    /// kills this case outright, as it killed Batten and orphaned the group
    /// (CLOUD-746 S3).
    ///
    /// IN PROCESS (CLOUD-2904), and deterministic where the binary sweep it
    /// replaces was a probabilistic walk across 13 offsets: the seam puts the
    /// signal exactly in the window. Surviving to `reap` is the assertion that
    /// the disposition was already Batten's; the group's leader being reaped
    /// is the assertion that nothing was left behind.
    #[test]
    fn a_signal_between_the_spawn_and_the_adopt_leaves_no_orphan() {
        if !cfg!(unix) {
            return;
        }
        // THE PID FROM THE SPAWN, NEVER FROM THE CHILD: a TERM in the window
        // can end `sh` before it could report itself, and a read waiting on
        // that report would wait forever.
        let script = spin();
        let (forwarder, child, _reaper) = launched(
            GroupDecision::OWNED,
            GROUP_GRACE,
            || {
                super::spawn_detached(
                    &batten_ambient::host::HostEnv::default(),
                    Path::new("/bin/sh"),
                    &["-c".to_owned(), script],
                    &[],
                    None,
                )
                .ok_or_else(|| anyhow::anyhow!("the detached group did not start"))
            },
            term_self,
        )
        .expect("launched");
        let mut group = Group {
            pid: child.to_string(),
            reaped: false,
        };
        reap(&mut group);
        assert_eq!(forwarder.finish(), Some(TERM));
    }

    /// Fails by: a signal Batten was sent not reaching the group it owns, or
    /// a group that left promptly being reported as escalated.
    #[test]
    fn a_forwarded_signal_reaches_the_group_and_a_prompt_exit_is_not_escalated() {
        if !cfg!(unix) {
            let forwarder = Forwarding::arm(GroupDecision::OWNED, GROUP_GRACE).expect("arm");
            assert_eq!(
                forwarder.finish_reporting(),
                (None, None),
                "nothing forwards"
            );
            return;
        }
        let (forwarder, mut pid) = forwarded("exec-forward-exit", "GOT; exit 0");
        reap(&mut pid);
        assert_eq!(forwarder.finish_reporting(), (Some(TERM), None));
    }

    /// Fails by: the signal Batten was sent not being what `finish` reports.
    #[test]
    fn finish_reports_the_signal_batten_was_sent() {
        if !cfg!(unix) {
            let forwarder = Forwarding::arm(GroupDecision::OWNED, GROUP_GRACE).expect("arm");
            assert_eq!(forwarder.finish(), None, "nothing forwards");
            return;
        }
        let (forwarder, mut pid) = forwarded("exec-forward-finish", "GOT; exit 0");
        reap(&mut pid);
        assert_eq!(forwarder.finish(), Some(TERM));
    }

    /// Fails by: a second signal waiting out the grace instead of escalating.
    #[test]
    fn a_second_signal_escalates_and_says_why() {
        if !cfg!(unix) {
            return;
        }
        // The trap notes the first TERM and stays, so only the escalation ends it.
        let (forwarder, mut pid) = forwarded("exec-forward-second", "GOT");
        term_self();
        reap(&mut pid);
        assert_eq!(
            forwarder.finish_reporting(),
            (Some(TERM), Some(Escalation::SecondSignal))
        );
    }

    /// Fails by: a command Batten was signalled over reporting anything but
    /// `128 + the signal Batten was sent`.
    #[test]
    fn a_signalled_run_reports_128_plus_the_signal_batten_was_sent() {
        if !cfg!(unix) {
            return;
        }
        let root = contained("exec-signalled-run");
        let started = Fifo::at(root.join("started"));
        // Held by [`spin`], not `sleep 10`: it runs while this case lives and
        // no clock decides when it stops; the forwarded TERM ends it (CLOUD-2789).
        let script = format!("{}; {}", started.write("started"), spin());
        let ((), outcomes) = batten_ambient::thread::both(
            || {
                assert_eq!(started.first("the child starting"), "started");
                term_self();
            },
            || {
                let outcomes = owned_run(&root, &script);
                // A run that returned without its child ever starting must
                // not leave the waiter above waiting out its bound: it reads
                // this instead, and fails at once.
                started.say("returned");
                outcomes
            },
        );
        let outcomes = outcomes.expect("a signalled run still has an outcome");
        assert_eq!(outcomes.len(), 1);
        // `received` is not read here: off unix nothing may read it, and the
        // exit below is derived from it.
        assert_eq!(outcomes[0].exit, 128 + TERM);
    }

    /// CLOUD-2789: a capture pipe a MEMBER of the group still holds is the run
    /// still running, so a clean exit ends the group. The job here keeps the
    /// child's stdout and stderr open past the child's own exit.
    ///
    /// Fails by: the clean path never ending the group (`group_holds` always
    /// `false`, or its `&&` read as `||` the other way), so the member lives on
    /// holding the pipe and says so on [`Life`] when this case lets it.
    ///
    /// Through the managed run itself (`owned_run_within`), so no spawn of its
    /// own, and with a `ZERO` drain budget: the member is ended by the group's
    /// teardown, not waited out. `/proc` is how a group is read, so off Linux
    /// the case returns at once; `cfg!` keeps it compiled everywhere.
    #[test]
    fn only_a_member_of_the_group_holds_its_pipe() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let root = contained("exec-member-holds");
        let up = Fifo::at(root.join("up"));
        let go = Fifo::at(root.join("go"));
        let life = Life::at(root.join("life"));
        let script = format!(
            "({life_hold}; {up_write}; read _ < '{go}'; echo yes >&3) &\n\
             read _ < '{up}'",
            life_hold = life.hold(),
            up_write = up.write("up"),
            go = go.path.display(),
            up = up.path.display(),
        );
        let outcomes =
            owned_run_within(&root, &script, Duration::ZERO).expect("the child exits clean");
        go.say("go");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].exit, 0);
        assert_eq!(
            life.said(),
            "",
            "a member still holding the capture pipe was ended with the clean run"
        );
    }
}

/// WHAT HOLDS THIS PROCESS'S LAP, as [`enter_lap_cgroup`] armed it
/// once at the process's start (CLOUD-2991). An answer threaded down to the
/// gate, never a probe re-asked at it: a second arming cannot answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Boundary {
    /// The cgroup v2 leaf this process entered; `cgroup.kill` ends every
    /// descendant, whatever group or session it moved to.
    Cgroup(std::path::PathBuf),
    /// The process-group kill alone: no writable cgroup2 here.
    Group,
}

impl Boundary {
    /// The one word the stderr line names it by.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Cgroup(_) => "cgroup",
            Self::Group => "group",
        }
    }
}
