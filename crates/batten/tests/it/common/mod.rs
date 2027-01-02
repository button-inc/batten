//! The one fixture materializer for every integration target (CLOUD-63).
//!
//! Before this module each `tests/*.rs` file re-typed its own command builder
//! and its own scratch-repo builder, and the copies had already diverged on the
//! two behaviours that decide whether a suite is hermetic:
//!
//! * **Clearing the scratch directory before writing it.** Most copies did;
//!   `cli.rs`'s did not. `312b320 test(fail-on-warning): start each fixture from
//!   an empty directory` is that drift being repaired one file at a time, its
//!   message recording a suite turned red by a stray source file an earlier run
//!   left behind. Here it is unconditional: [`scratch`] wipes first, always.
//! * **Scrubbing the ambient environment.** The copied `fn batten()` scrubbed
//!   nothing at all, so an exported `BATTEN_FAIL_ON_WARNING` in a developer's
//!   shell could move a verdict. [`batten`] removes **every** `BATTEN_`
//!   variable the surface declares — derived by walking [`ROOT`] and [`SURFACE`]
//!   rather than copied into a list here, so a flag that mints a new variable is
//!   scrubbed the day it lands and cannot be forgotten.
//!
//! Cargo compiles a `tests/` subdirectory as a test target only when it holds a
//! `main.rs`, so this module is included by `mod common;` and is not itself a
//! target.
//!
//! **`GIT_CEILING_DIRECTORIES` fences the fixture's own `git` invocations**
//! ([`git_in`]), not the `batten` child: `git::repo_root` scrubs that variable
//! from the process it spawns on purpose, so discovery depends on the path and
//! the filesystem and never on ambient state. That is exactly why a fixture
//! whose subject is "this directory is *not* a repository" must be materialized
//! **outside** this repository's tree — [`scratch_outside_tree`] — since a
//! scratch dir under `target/` would discover the real checkout and the case
//! would pass by accident.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// Each integration target uses the part of this module it needs; the unused
// remainder is not dead code, it is another target's.
#![allow(dead_code)]

pub(crate) mod git;
pub(crate) mod held;
pub(crate) mod smart_http;
pub(crate) mod state_host;

use batten::capture::Streamed as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use batten::surface::ROOT;
use batten::surface_table::SURFACE;

/// Set `path`'s times, file or directory, on every platform the suite runs on.
///
/// WINDOWS WRITES TIMES ONLY THROUGH A HANDLE OPENED FOR WRITING, and opens a
/// directory only with backup semantics: measured on #1132's `windows` job, a
/// read-only `File::open` here failed thirty fixtures with `Access is denied`
/// before the collector they set up ever ran. Elsewhere a read-only handle sets
/// them, and is the only handle a directory takes.
pub(crate) fn set_times(path: &Path, times: fs::FileTimes) {
    #[cfg(windows)]
    let handle = {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    };
    #[cfg(not(windows))]
    let handle = fs::File::open(path);
    handle
        .and_then(|handle| handle.set_times(times))
        .unwrap_or_else(|error| panic!("set the times of {}: {error}", path.display()));
}

/// The scratch root inside this crate's `target/`, where fixtures that *are*
/// repositories live: THIS RUN'S own directory under [`scratch_parent`].
///
/// # Owned by a lock, never by a guess about who else is running (CLOUD-2789)
///
/// Every nextest run writes under `<parent>/run-<id>`, `<id>` its
/// `NEXTEST_RUN_ID` (a pid outside nextest), and every case process of that run
/// holds a SHARED lock on `<parent>/run-<id>.lock` for its whole life. What
/// collects a finished run is [`reap_finished`], here, on first use: it removes
/// an entry only once it has taken that entry's lock EXCLUSIVELY, so never while
/// any case of its run is alive.
///
/// The collector it replaces was a shell glob over `target/tmp` and
/// `target/*/tmp`, guarded by guessing which other `cargo-nextest` processes
/// shared the directory from their working directory and `CARGO_TARGET_DIR`.
/// `batten test replay` builds under `target/replay` from a tree outside the
/// checkout, which neither guess named, so a suite started here wiped
/// `target/replay/tmp` under a live replay's cases. A lock is the owner itself,
/// so every layout is covered, `target/mutate` and the next one included, and
/// each run reaps only its own parent, so no glob reaches another's.
#[must_use]
pub(crate) fn target_tmp() -> PathBuf {
    run_scratch().to_path_buf()
}

/// The directory every run's scratch lives under.
pub(crate) fn scratch_parent() -> PathBuf {
    // A RUNTIME OVERRIDE FIRST: cargo bakes `CARGO_TARGET_TMPDIR` into the
    // binary, so a mutation sweep running one case on several workers at once
    // gives each its own root here, or two runs would share a fixture path.
    batten_ambient::host::var(TEST_TMPDIR)
        .map(std::ffi::OsString::from)
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from)
}

/// The suffix of the lock file beside each run's scratch directory.
pub(crate) const RUN_LOCK: &str = ".lock";

/// This run's directory name: one per nextest invocation, shared by its cases.
fn run_name() -> String {
    match batten_ambient::host::var("NEXTEST_RUN_ID") {
        Some(id) if !id.is_empty() => format!("run-{}", id.chars().take(8).collect::<String>()),
        _ => format!("run-pid{}", std::process::id()),
    }
}

/// This TEST PROCESS's scratch directory inside the run's, created on first
/// use, with every sibling whose process has exited reaped first (CLOUD-3018).
///
/// nextest runs one process per case, and a run's directory is reaped only
/// when the NEXT run starts, so one lap kept every case's fixtures: 11,271
/// directories, 9.1 G, measured 6 Dec, enough to stop a lap at its disk floor.
/// Per process, a case's fixtures last until a sibling process starting after
/// it has exited: about one directory per live worker. CRASH-ONLY: no exit hook
/// is needed, and a killed case's directory goes at the next start, as
/// [`collect_leaked_state`] does for leaked state.
fn run_scratch() -> &'static Path {
    static RUN: std::sync::OnceLock<(PathBuf, batten_ambient::lock_wait::Held)> =
        std::sync::OnceLock::new();
    static OWN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let own = OWN.get_or_init(|| {
        let run = &RUN.get_or_init(|| held_run(&scratch_parent())).0;
        // OFF THE CASE'S CLOCK (CLOUD-2904): the reap deletes exited siblings'
        // fixtures, never this process's own, so the case need not wait on it.
        // A process that exits mid-reap leaves the rest to the next one, which
        // is the crash-only contract above.
        let own = run.join(format!("{PROCESS_PREFIX}{}", std::process::id()));
        fs::create_dir_all(&own).expect("create this process's scratch");
        // THE TRASH EARLIER CASES OF THIS RUN RETIRED ([`OwnScratch::teardown`]),
        // deleted off this case's clock: the disk holds at most about one
        // retired directory per worker.
        {
            let run = run.clone();
            let _ = batten_ambient::reactor::off_clock(move || reap_trash(&run));
        }
        // A CASE CLEANS ITS OWN SCRATCH, AND ONLY ITS OWN (CLOUD-2904): the test
        // thread's end removes this process's directory, unless the case
        // failed. Sweeping exited siblings from every case was cost each case
        // paid and none tested; a killed case's directory is the reclaim job's
        // (`batten collect` over `target/tmp`). Armed below, on every request,
        // so the case's thread holds the guard whichever thread came first.
        share_compiled_policy();
        // A FAILED CASE KEEPS ITS FIXTURES: a failure message points into
        // them (a step's capture, a fixture's store), and the reap below a
        // sibling's start would take them before anyone reads it. The mark is
        // written on the panic, before the previous hook prints it.
        let marked = own.join(FAILED_MARK);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = fs::write(&marked, "");
            previous(info);
        }));
        own
    });
    OwnScratch::arm(own);
    own
}

/// Point this process's compiled-policy cache at the directory every case of
/// every run shares (CLOUD-2904).
///
/// AN ENTRY IS A FUNCTION OF ITS KEY ALONE: the sources, the pattern table, the
/// origin and the running binary's build ID, so a rebuild misses and nothing
/// stale is read. Keyed per state root, as each case's own containment would
/// have it, every case compiled its module cold — about 300 ms for the largest
/// committed module — and no case that loads a policy fit the trophy. One level
/// above the run scratch, because `reap_finished` collects every entry of that
/// parent that is not a live run; `cargo clean` still collects it.
pub(crate) fn share_compiled_policy() {
    let shared = scratch_parent()
        .parent()
        .map(|target| target.join("batten-policy-cache"));
    if let Some(shared) = shared
        && fs::create_dir_all(&shared).is_ok()
    {
        batten::testing::share_policy_cache(&shared);
        // THE PARSE TOO (CLOUD-2904): with a shared directory set, the parse
        // cache files there, so one process's validated authority is every
        // other's one decode rather than its own whole parse.
        batten::loader::config::persist_parses();
    }
}

/// The prefix of a test process's directory inside its run's scratch.
pub(crate) const PROCESS_PREFIX: &str = "p";

/// The file a process's scratch carries once a case in it panicked: the
/// directory then outlives the process, until its whole run is reaped.
pub(crate) const FAILED_MARK: &str = ".failed";

/// The marker beside a run's lock that a sweep of finished runs FINISHED for
/// it: from then on the run sweeps no more.
pub(crate) const RUN_SWEEP: &str = ".swept";

/// Whether a sweep of finished runs has finished for `run` under `parent`.
///
/// FINISHED, NEVER MERELY CLAIMED (#1276): the marker was taken when a sweep
/// started, on a thread off the case's clock, and the case's process exited
/// in milliseconds, long before a gigabyte of ended runs was removed; every
/// later process of the run saw the marker and swept nothing, and 143 ended
/// runs held 11 GB. Until a sweep finishes, each process of the run starts
/// one; two at once are safe, as each takes an ended run's lock exclusively.
pub(crate) fn run_swept(parent: &Path, run: &str) -> bool {
    parent.join(format!("{run}{RUN_SWEEP}")).exists()
}

/// [`reap_finished`], then the run's [`RUN_SWEEP`] marker.
pub(crate) fn reap_and_mark(parent: &Path, run: &str) {
    reap_finished(parent, run);
    let _ = fs::File::create(parent.join(format!("{run}{RUN_SWEEP}")));
}

/// A test thread's own scratch, removed when that thread ends (CLOUD-2904).
///
/// THE THREAD'S END IS THE CASE'S END: libtest runs a case on its own thread,
/// and a thread-local's destructor runs when that thread exits, so this is the
/// exit hook the crate cannot otherwise have without `unsafe`. Armed on the
/// case's own thread only ([`is_case_thread`]), on every request for scratch;
/// a failed case keeps its directory for its message to point into.
///
/// NEVER A HELPER'S THREAD: armed on whichever thread first asked, a fixture's
/// server or worker thread that asked before the case did removed the whole
/// directory on its exit, its tls dir and git `current_dir` with it, while the
/// case still ran in it (`receipt_conformance::case::x6b` and `x1`, from
/// f25a56b8d).
///
/// ONLY WHAT THIS CASE MADE (18 Dec): the guard retired the whole process
/// directory, which every case of the process shares. One process running
/// many cases (`cargo test`, unlike nextest's one per process) had its live
/// cases' fixtures renamed away the moment the first case ended: a bare repo
/// gone mid-push, a branch gone before its checkout, a compare-and-swap
/// failing on equal ids. In such a process it retires the directories
/// [`make_empty`] made on this case's own thread ([`retired`]).
pub(crate) struct OwnScratch {
    /// The process directory, whose failure mark keeps everything.
    own: Option<PathBuf>,
    /// The directories this case made.
    made: Vec<PathBuf>,
}

/// Whether a thread named `name` is a case's own: libtest names each case's
/// thread after the case, and a helper `std::thread::spawn` starts is unnamed.
pub(crate) fn is_case_thread(name: Option<&str>) -> bool {
    name.is_some_and(|name| name != "main")
}

impl OwnScratch {
    /// Arm this thread's guard over `own` where this is a case's own thread.
    pub(crate) fn arm(own: &Path) {
        if is_case_thread(std::thread::current().name()) {
            OWN_SCRATCH.with(|guard| guard.borrow_mut().own = Some(own.to_path_buf()));
        }
    }

    /// Record `dir` as made by this case, where this is a case's own thread.
    pub(crate) fn made(dir: &Path) {
        if is_case_thread(std::thread::current().name()) {
            OWN_SCRATCH.with(|guard| guard.borrow_mut().made.push(dir.to_path_buf()));
        }
    }

    /// Retire `own` unless the case failed in it: the teardown, apart from
    /// the thread end that triggers it, so a case can show what it touches.
    ///
    /// ONE RENAME ON THE CASE'S CLOCK (CLOUD-2904): the directory moves to a
    /// [`TRASH_PREFIX`] name beside it, and [`reap_trash`] — a background thread
    /// of the next case process in the run, or the run's own reap once it ends
    /// — deletes it. A recursive delete here was hundreds of `unlinkat` paid by
    /// the case that made the files. CRASH-ONLY: trash left by a killed process
    /// is the next one's, and a rename that fails falls back to the delete.
    pub(crate) fn teardown(own: &Path) {
        if own.join(FAILED_MARK).exists() {
            return;
        }
        let Some(name) = own.file_name().and_then(|name| name.to_str()) else {
            let _ = fs::remove_dir_all(own);
            return;
        };
        let stamp = batten_ambient::clock::real::wall()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let trash = own.with_file_name(format!("{TRASH_PREFIX}{name}-{stamp}"));
        if fs::rename(own, &trash).is_err() {
            let _ = fs::remove_dir_all(own);
        }
    }
}

/// The prefix of a retired case directory awaiting [`reap_trash`]. Never a
/// [`PROCESS_PREFIX`] name, so no reaper reads it as a live process's.
pub(crate) const TRASH_PREFIX: &str = "trash-";

/// Delete every retired case directory under `run` ([`OwnScratch::teardown`]).
/// Off the case's clock: run on a background thread a case process starts.
pub(crate) fn reap_trash(run: &Path) {
    let Ok(listing) = fs::read_dir(run) else {
        return;
    };
    for entry in listing.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with(TRASH_PREFIX) {
            let _ = fs::remove_dir_all(entry.path());
        } else if name.starts_with(PROCESS_PREFIX) {
            // A CASE'S OWN DIRECTORIES RETIRE INSIDE ITS PROCESS'S, beside
            // where they were made ([`OwnScratch`]): collected here too.
            reap_trash(&entry.path());
        }
    }
}

impl Drop for OwnScratch {
    fn drop(&mut self) {
        let Some(own) = self.own.take() else {
            return;
        };
        if std::thread::panicking() || own.join(FAILED_MARK).exists() {
            return;
        }
        let made = std::mem::take(&mut self.made);
        for dir in retired(
            own,
            made,
            batten_ambient::host::var(EXECUTION_MODE).as_deref(),
        ) {
            Self::teardown(&dir);
        }
    }
}

/// How nextest says one process runs one case.
const EXECUTION_MODE: &str = "NEXTEST_EXECUTION_MODE";

/// What a finished case retires: the process's whole directory `own` where
/// `runner` says the process runs this case alone, else the directories it
/// `made`, since a live case of the same process may stand in the rest.
///
/// THE PROCESS'S OWN HOMES AND STORES GO TOO (28 Dec): retiring only what each
/// case made left every process's state, home and templates until the run
/// ended, 6.4 GB per suite run, and a lap runs the suite more than once.
pub(crate) fn retired(own: PathBuf, made: Vec<PathBuf>, runner: Option<&str>) -> Vec<PathBuf> {
    if runner == Some("process-per-test") {
        vec![own]
    } else {
        made
    }
}

thread_local! {
    static OWN_SCRATCH: std::cell::RefCell<OwnScratch> =
        const { std::cell::RefCell::new(OwnScratch { own: None, made: Vec::new() }) };
}

/// Remove every `p<pid>` entry of `run` whose process has exited. Off Linux no
/// process table is read, so nothing is removed and the run reaper collects it.
pub(crate) fn reap_exited(run: &Path) {
    let Ok(listing) = fs::read_dir(run) else {
        return;
    };
    for entry in listing.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|name| name.strip_prefix(PROCESS_PREFIX))
            .filter(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        if cfg!(target_os = "linux")
            && !Path::new("/proc").join(pid).exists()
            && !entry.path().join(FAILED_MARK).exists()
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// THIS RUN'S directory under the shared temp root, for fixtures whose subject
/// is that they are NOT inside this checkout: `<temp>/batten-suite/run-<id>`,
/// held and reaped exactly as [`target_tmp`]'s run is (CLOUD-2334).
///
/// The collector it replaces was the nextest setup script, `sh -c`, which wiped
/// the whole temp root only when it guessed no other `cargo-nextest` was alive
/// and published the root through `$NEXTEST_ENV`. The lock is the owner, so no
/// guess is needed, and the root reaches a case and its children through this
/// helper and [`batten`], never through the process environment.
#[must_use]
pub(crate) fn outside_tmp() -> PathBuf {
    static RUN: std::sync::OnceLock<(PathBuf, batten_ambient::lock_wait::Held)> =
        std::sync::OnceLock::new();
    RUN.get_or_init(|| {
        collect_leaked_state();
        held_run(&std::env::temp_dir().join(SUITE_TMP))
    })
    .0
    .clone()
}

/// The data home the developer running the suite has, never a case's scratch
/// state: the one place outside a child's environment a suite names the XDG
/// variable (CLOUD-619), so a case reaching this repository's own provisioned
/// tools asks here rather than deriving it.
pub(crate) fn developer_data_home() -> Option<PathBuf> {
    batten_ambient::host::var("XDG_DATA_HOME")
        .map(std::ffi::OsString::from)
        .map(PathBuf::from)
        .or_else(|| {
            batten_ambient::host::var("HOME")
                .map(std::ffi::OsString::from)
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
}

/// Remove the state dirs earlier runs leaked into the user's real data home
/// (CLOUD-3043), before children got a data home of their own.
///
/// A leaked entry is named `<fixture>-<pid>-<hex>`: three or more parts.
/// The real store is `batten-<hex>`, two parts, so it never matches. An entry
/// whose pid is still alive is left, since an older run may be using it.
/// Linux only: the liveness check reads `/proc`.
fn collect_leaked_state() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let Some(home) = developer_data_home() else {
        return;
    };
    let root = home.join("batten");
    for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let parts: Vec<&str> = name.split('-').collect();
        let leaked = parts.len() >= 3
            && parts[parts.len() - 2].bytes().all(|b| b.is_ascii_digit())
            && parts[parts.len() - 1]
                .bytes()
                .all(|b| b.is_ascii_hexdigit());
        if leaked && !Path::new("/proc").join(parts[parts.len() - 2]).exists() {
            fs::remove_dir_all(entry.path()).unwrap_or_default();
        }
    }
}

/// The directory under the system temp root that every run's
/// [`outside_tmp`] lives in.
pub(crate) const SUITE_TMP: &str = "batten-suite";

/// `parent`'s directory for this run, created, held shared for the process's
/// life, and with every finished sibling run reaped first.
fn held_run(parent: &Path) -> (PathBuf, batten_ambient::lock_wait::Held) {
    {
        let parent = parent.to_path_buf();
        fs::create_dir_all(&parent).expect("create the scratch parent");
        // OFF LINUX A HELD LOCK IS WAITED ON THROUGH A HELPER PROCESS, which is
        // the batten binary; a test binary installs none of its own.
        let _ = batten_ambient::lock_wait::install(lock_helper);
        let run = run_name();
        let lock = parent.join(format!("{run}{RUN_LOCK}"));
        let held = hold_linked(&lock, batten_ambient::lock_wait::Mode::Shared, true)
            .unwrap_or_else(|error| panic!("hold {}: {error}", lock.display()))
            .expect("a waiting hold answers only once it holds");
        // HELD BEFORE THE REAP, so this run is never a finished one to a
        // sibling reaping at the same moment. OFF THE CASE'S CLOCK
        // (CLOUD-2904): it deletes other, finished runs only, so the case need
        // not wait on it; a process exiting mid-reap leaves the rest to the next.
        // ONCE PER RUN, NOT PER CASE: the first process of the run to claim the
        // sweep reaps the finished runs; every other case skips it.
        if !run_swept(&parent, &run) {
            let parent = parent.clone();
            let run = run.clone();
            let _ = batten_ambient::reactor::off_clock(move || reap_and_mark(&parent, &run));
        }
        let dir = parent.join(&run);
        fs::create_dir_all(&dir).expect("create this run's scratch");
        // THE IN-PROCESS DOOR (CLOUD-2904): a library call over a fixture here
        // that is not a repository panics rather than reading the checkout
        // around it, as a spawn there is refused ([`Batten`]).
        batten::testing::fence_discovery(&dir);
        (dir, held)
    }
}

/// The off-Linux lock-wait helper: the batten binary this suite built.
fn lock_helper(
    path: &Path,
    mode: batten_ambient::lock_wait::Mode,
) -> std::io::Result<std::process::Child> {
    batten::exec::spawn_lock_helper_as(Path::new(batten_exe()), path, mode)
}

/// Lock the file at `path` in `mode` — waiting on its holder's release when
/// `wait`, else answering `None` when it is held — and answer only a lock on
/// the file STILL LINKED at `path`.
///
/// A reaper unlinks a lock file once it has removed the run it guarded, so a
/// process that opened the old file and was then handed its lock holds a file
/// nobody else can see: it would believe it owns a path a fresh lock file now
/// guards. Each such hand-over follows an unlink, so it reopens and tries
/// again; nothing here waits on a clock.
pub(crate) fn hold_linked(
    path: &Path,
    mode: batten_ambient::lock_wait::Mode,
    wait: bool,
) -> std::io::Result<Option<batten_ambient::lock_wait::Held>> {
    use batten_ambient::lock_wait::{Taken, acquire, try_acquire};
    loop {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let held = if wait {
            let opened = identity(&file);
            // A WAIT THAT FAILS BECAUSE ITS FILE WAS UNLINKED is the same
            // hand-over as below, met earlier: off this process the wait runs
            // in a helper that opens `path` itself, and a reaper that removed
            // the run and unlinked the lock first leaves it nothing to open, so
            // it exits 2. The path no longer names the file this process
            // opened, so it reopens and waits again; any other failure stands.
            let taken = match acquire(file, path, mode, None) {
                Ok(taken) => taken,
                Err(_) if opened.is_some() && identity_at(path) != opened => continue,
                Err(error) => return Err(error),
            };
            match taken {
                Taken::Held(held) => held,
                Taken::Stopped | Taken::Reentrant => {
                    return Err(std::io::Error::other("the run lock could not be waited on"));
                }
            }
        } else {
            match try_acquire(file, mode)? {
                Some(held) => held,
                None => return Ok(None),
            }
        };
        if still_linked(held.file(), path) {
            return Ok(Some(held));
        }
    }
}

/// The device and inode of `file`, where the platform has them.
fn identity(file: &fs::File) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        file.metadata().ok().map(|meta| (meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        None
    }
}

/// The device and inode of the file linked at `path` right now, if any.
fn identity_at(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(path).ok().map(|meta| (meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Whether `file` is the file linked at `path` right now.
fn still_linked(file: &fs::File, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        match (file.metadata(), fs::metadata(path)) {
            (Ok(open), Ok(linked)) => open.dev() == linked.dev() && open.ino() == linked.ino(),
            _ => false,
        }
    }
    // Windows refuses to delete a file another handle holds open, so a lock
    // file is never unlinked under a holder there.
    #[cfg(not(unix))]
    {
        let _ = (file, path);
        true
    }
}

/// Remove every entry of `parent` but `own` whose run has ended: one whose lock
/// this process takes EXCLUSIVELY, which no live case of that run would allow.
/// An entry with no lock file is a run that predates the lock, or a stray, and
/// its lock is free by construction. A lock file whose entry is gone goes too.
/// Every failure leaves the entry for the next reaper: this deletes what it has
/// proven finished and nothing else.
pub(crate) fn reap_finished(parent: &Path, own: &str) {
    let Ok(listing) = fs::read_dir(parent) else {
        return;
    };
    for entry in listing.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // A RUN'S COMPANIONS — its lock and its sweep marker — are decided
        // with the run, never as strays of their own.
        let run = name
            .strip_suffix(RUN_LOCK)
            .or_else(|| name.strip_suffix(RUN_SWEEP))
            .unwrap_or(&name);
        if run == own || (run != name && parent.join(run).exists()) {
            // A companion beside a live entry is decided with that entry.
            continue;
        }
        let lock = parent.join(format!("{run}{RUN_LOCK}"));
        let Ok(Some(held)) = hold_linked(&lock, batten_ambient::lock_wait::Mode::Exclusive, false)
        else {
            continue;
        };
        let target = parent.join(run);
        if target.is_dir() {
            let _ = fs::remove_dir_all(&target);
        } else {
            let _ = fs::remove_file(&target);
        }
        if !target.exists() {
            let _ = fs::remove_file(parent.join(format!("{run}{RUN_SWEEP}")));
            let _ = fs::remove_file(&lock);
        }
        drop(held);
    }
}

/// The variable a mutation sweep sets to move [`target_tmp`] per worker.
pub(crate) const TEST_TMPDIR: &str = "BATTEN_TEST_TMPDIR";

/// A committed file at the repository root, located from this crate's manifest
/// directory.
///
/// Deliberately not a repo-root resolver: `git::repo_root` is the one
/// implementation of that (CLOUD-34), and a test helper that rediscovered the
/// root would be a second one.
#[must_use]
/// This repository's own `[[pattern]]` rows, as TOML a fixture can append to its
/// config.
///
/// **Read from the committed table, never re-typed** (CLOUD-1100). The Ready
/// grammar is the consumer's vocabulary and lives in `batten.toml`; a fixture
/// that spelled those expressions again would be the second implementation the
/// registry exists to remove, and it would drift the moment a token was tuned.
///
/// A fixture without them is not broken — it is a consumer that has not declared
/// a grammar, and `batten ready lint` tells it so by id. That is the behaviour,
/// so a fixture opts IN by calling this rather than getting the rows by default.
pub(crate) fn declared_patterns() -> String {
    // Memoized (CLOUD-1291): one committed
    // file that cannot change during a run. This one only re-READS rather than
    // re-parsing, so its own share is the smaller one — it is here because
    // leaving one of the three unmemoized is how the next reader concludes the
    // pattern was deliberate somewhere and accidental here.
    static ROWS: std::sync::LazyLock<String> = std::sync::LazyLock::new(scan_declared_patterns);
    ROWS.clone()
}

/// The committed `[board]` table, for a fixture that must be judged against a
/// declared board (CLOUD-1623).
///
/// [`declared_patterns`]'s sibling and for its reason: the columns are the
/// consumer's, so a fixture re-spelling them here would be a second authority on
/// this repository's own vocabulary — and one that drifts the first time the
/// board is renamed. Reading the committed table keeps the fixture in step by
/// construction.
pub(crate) fn declared_board() -> String {
    static TABLE: std::sync::LazyLock<String> = std::sync::LazyLock::new(scan_declared_board);
    TABLE.clone()
}

fn scan_declared_board() -> String {
    let text =
        batten::fsio::stream::source_text(at_root("batten.toml")).expect("the committed config");
    // A table closes at the NEXT header of any kind ([`tables`]).
    let rows = tables(&text, "[board]");
    assert!(
        rows.contains("ready"),
        "the committed config declares no board, so every fixture built on it \
         would assert about a missing column rather than about a claim"
    );
    rows
}

/// Every table under `header` in `text`, each preceded by a blank line: from a
/// line starting with `header` through the line before the NEXT line starting
/// with `[` of any kind — including the next row of the same header, so every
/// row closes and none is swallowed by the one after it.
///
/// FOUND, NOT WALKED (CLOUD-3129): the committed config is ~20k lines, and a
/// line-by-line walk in this unoptimised crate was ~22M instructions a scan,
/// once per case process. `str::find` is std's, optimised; the bytes cut are
/// the walk's.
fn tables(text: &str, header: &str) -> String {
    let mut rows = String::new();
    let mut from = 0;
    while let Some(found) = text[from..].find(header) {
        let start = from + found;
        from = start + header.len();
        if start != 0 && text.as_bytes()[start - 1] != b'\n' {
            continue;
        }
        let end = text[from..]
            .find("\n[")
            .map_or(text.len(), |next| from + next + 1);
        rows.push('\n');
        rows.push_str(&text[start..end]);
        if !rows.ends_with('\n') {
            rows.push('\n');
        }
        from = end;
    }
    rows
}

/// [`tables`] cuts exactly the bytes the line walk it replaced cut, over the
/// committed config, for both headers a fixture reads (CLOUD-3129).
///
/// Fails by: a row swallowed by the next, a header matched mid-line, or the
/// last table's trailing newline lost.
#[test]
fn the_found_tables_are_the_walked_ones() {
    fn walked(text: &str, header: &str) -> String {
        let mut rows = String::new();
        let mut inside = false;
        for line in text.lines() {
            if inside && line.starts_with('[') {
                inside = false;
            }
            if line.starts_with(header) {
                inside = true;
                rows.push('\n');
            }
            if inside {
                rows.push_str(line);
                rows.push('\n');
            }
        }
        rows
    }
    let text =
        batten::fsio::stream::source_text(at_root("batten.toml")).expect("the committed config");
    for header in ["[[pattern]]", "[board]"] {
        assert_eq!(tables(&text, header), walked(&text, header), "{header}");
    }
    let edge = "x = 1\n[board]\na = 1\n[[pattern]]\nid = \"p\"\n[board.x]\n[[pattern]]\nid = \"q\"";
    for header in ["[[pattern]]", "[board]"] {
        assert_eq!(
            tables(edge, header),
            walked(edge, header),
            "{header} over the edge text"
        );
    }
}

/// [`scan_patterns_now`], kept ON DISK beside the scratch parent and keyed by
/// the committed config's CONTENT (CLOUD-2904). nextest runs every case in its
/// own process, so the in-memory memo above never hits: measured, the scan was
/// 12.2M of a 49.9M-instruction `board_receipts` case (callgrind, 12 Dec),
/// re-done by every case. A blake3 of the text, not its length and mtime: a
/// same-length edit inside the mtime resolution would replay a stale scan. The
/// hash is `build.rs`'s ([`COMMITTED_CONFIG_DIGEST`]): over 1.1 MB in every
/// case it was 3.7M Ir.
fn scan_declared_patterns() -> String {
    let stamp = format!("{COMMITTED_CONFIG_DIGEST}\n");
    let home = scratch_parent();
    let home = home.parent().unwrap_or(&home).to_path_buf();
    let cache = home.join("declared-patterns.txt");
    if let Ok(body) = batten::fsio::stream::source_text(&cache)
        && let Some(rows) = body.strip_prefix(stamp.as_str())
    {
        return rows.to_owned();
    }
    let text =
        batten::fsio::stream::source_text(at_root("batten.toml")).expect("the committed config");
    let rows = scan_patterns_now(&text);
    // A RENAME, so a concurrent reader sees the old file or the new one.
    let partial = home.join(format!("declared-patterns.{}.tmp", std::process::id()));
    if fs::write(&partial, format!("{stamp}{rows}")).is_ok() {
        let _ = fs::rename(&partial, &cache);
    }
    rows
}

/// The committed `batten.toml`'s blake3, taken by `build.rs` when this binary
/// was built: as stale as the `[[pattern]]` table the build embeds, and held to
/// the runtime hash by [`the_build_time_config_key_is_the_committed_texts`].
pub(crate) const COMMITTED_CONFIG_DIGEST: &str =
    include_str!(concat!(env!("OUT_DIR"), "/committed_config_digest.txt"));

/// The build-time key is the hash of the committed config as it reads now, so
/// a drift between them fails here rather than replaying a stale scan.
///
/// Fails by: `build.rs` hashing another file, or a binary built before the
/// committed config last changed.
#[test]
fn the_build_time_config_key_is_the_committed_texts() {
    let text =
        batten::fsio::stream::source_bytes(at_root("batten.toml")).expect("the committed config");
    assert_eq!(
        COMMITTED_CONFIG_DIGEST,
        blake3::hash(&text).to_hex().as_str()
    );
}

fn scan_patterns_now(text: &str) -> String {
    // A row opens at its own header and closes at the NEXT table header of any
    // kind — including the next `[[pattern]]` ([`tables`]).
    let rows = tables(text, "[[pattern]]");
    assert!(
        rows.contains("ready-opener"),
        "the committed config declares no Ready grammar, so every fixture built \
         on it would assert about a missing row rather than about a Ready block"
    );
    rows
}

/// The pointers a refusal of `class` printed, between the class and the `rule`
/// that refused, exactly as a reader would copy them — trimmed, NOT rejoined
/// (CLOUD-1826).
///
/// `said` is a run's stdout followed by its stderr. The one place a binary case
/// reads the refusal line's grammar, so a change to that grammar re-points this.
///
/// # Panics
///
/// When no line carries the class, naming what was said.
pub(crate) fn printed_pointers(said: &str, class: &str, rule: &str) -> String {
    // CLOUD-2145's grammar: `batten <severity> <class> at <subjects>; …`, the
    // class read by the engine's own reader and the row by `raised_by`.
    let opener = " at ";
    said.lines()
        .find_map(|line| {
            let parsed = batten::refusal::parse_finding(line)?;
            if parsed.verdict.as_deref() != Some(class) || raised_by(line) != rule {
                return None;
            }
            let rest = line.split_once(opener)?.1;
            let pointers = rest.split("; ").next()?.split(" —").next()?;
            Some(pointers.trim().to_owned())
        })
        .unwrap_or_else(|| panic!("no line refuses as `{class}`: {said}"))
}

/// The row a headed finding line names as having raised it: its override
/// route's `--rule`, else the first sighting's `— <rule>:`, else — a row whose
/// id is its class, or a classless row — the line's own name.
fn raised_by(line: &str) -> String {
    if let Some((_, rest)) = line.split_once("--rule '")
        && let Some((rule, _)) = rest.split_once('\'')
    {
        return rule.to_owned();
    }
    if let Some((_, tail)) = line.split_once(" — ")
        && let Some((rule, _)) = tail.split_once(": ")
        && !rule.contains(['.', ',', ';'])
    {
        return rule.to_owned();
    }
    batten::refusal::parse_finding(line)
        .and_then(|parsed| parsed.verdict)
        .unwrap_or_default()
}

/// The rule that refused, read off the finding line (CLOUD-2145): see
/// [`raised_by`]. Never guessed from word positions.
pub(crate) fn refusing_rule(said: &str) -> Option<String> {
    said.lines()
        .find(|line| batten::refusal::parse_finding(line).is_some())
        .map(raised_by)
}

pub(crate) fn at_root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name)
}

/// The `[[rule]]` row the committed `batten.toml` declares under `id` — read,
/// never copied, so a suite exercising a row cannot drift from the row the
/// engine runs (the `line_sources` a copy pins is exactly the field that rots).
pub(crate) fn committed_rule(id: &str) -> batten::config_model::Rule {
    let config = batten::loader::config::load(
        &batten::run_cache::ParseCache::off(),
        &at_root("batten.toml"),
    )
    .expect("the committed config loads");
    config
        .rules()
        .iter()
        .find(|rule| rule.id == id)
        .unwrap_or_else(|| panic!("the committed config declares `{id}`"))
        .clone()
}

/// Every tracked file in this repository declaring a `MUTANT` row at column
/// zero, under either opener `mutate.rs` honours — the population a row gate
/// over declarations must be able to read.
pub(crate) fn declaring_files() -> Vec<String> {
    let root = at_root(".").canonicalize().expect("this checkout exists");
    git_in(&root, &["grep", "-lE", "^(#|//)MUTANT "])
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The declaring files no glob in `rule`'s `line_sources` selects, as the
/// engine selects them (`batten::selector`, `literal_separator`).
pub(crate) fn declaring_files_unread(rule: &batten::config_model::Rule) -> Vec<String> {
    let selectors: Vec<batten::selector::Selector> = rule
        .line_sources
        .iter()
        .map(|glob| batten::selector::Selector::new(glob).expect("a committed glob compiles"))
        .collect();
    declaring_files()
        .into_iter()
        .filter(|path| !selectors.iter().any(|selector| selector.matches(path)))
        .collect()
}

/// The committed `dist-workspace.toml`, parsed: cargo-dist's config, which the
/// release, its installers and the package channels all read.
pub(crate) fn dist_config() -> toml::Table {
    batten::fsio::stream::source_text(at_root("dist-workspace.toml"))
        .expect("dist-workspace.toml")
        .parse()
        .expect("dist-workspace.toml parses")
}

/// One task's table out of this repository's `mise.toml`, header included.
///
/// **THE ENGINE'S DEFINITION, NOT A COPY OF IT** (CLOUD-1909). Where a task's table
/// begins and ends is decided once, by `batten::mutate::task_block`, because the
/// sweep reads a `task-` gate's declarations through exactly that boundary. A suite
/// pinning a task's body through a second definition could disagree with the sweep
/// about which lines are the task — and four suites had grown private copies,
/// one of which ended a block at the first column-zero `[`, which is also how a
/// shell test line begins.
///
/// Read through [`at_root`], so under `mutate sweep` it is the STAGED manifest and
/// a mutation of the body is what the suite sees.
pub(crate) fn task_block(name: &str) -> Option<String> {
    task_block_template(name).map(|block| rendered(&block))
}

/// [`task_block`] as the manifest spells it, `{{vars.batten}}` unrendered: for
/// a pin on HOW a task names the engine rather than on what it runs.
pub(crate) fn task_block_template(name: &str) -> Option<String> {
    let manifest = batten::fsio::stream::source_text(at_root("mise.toml"))
        .expect("the task manifest is readable");
    let lines: Vec<String> = manifest.lines().map(str::to_owned).collect();
    batten::mutate::task_block(&lines, name).map(|block| block.join("\n"))
}

/// `text` with `{{vars.batten}}` rendered as mise renders it in CI: `[vars]
/// batten` reads `BATTEN_BIN` and never `$CI` (CLOUD-2588), and `ci.yml`'s
/// workflow `env` sets it to the tree's cargo build (CLOUD-3026), so the value
/// is read from that workflow. A task spells batten through that var, and a
/// tier asserting what a task runs asserts the argv mise hands the shell, not
/// the template.
pub(crate) fn rendered(text: &str) -> String {
    let workflow = batten::fsio::stream::source_text(at_root(".github/workflows/ci.yml"))
        .expect("the CI workflow");
    let engine = workflow
        .lines()
        .find_map(|line| line.strip_prefix("  BATTEN_BIN: "))
        .expect("ci.yml's workflow env names BATTEN_BIN");
    text.replace("{{vars.batten}}", engine.trim())
}

/// One declared key's value out of a task block: a string as its contents, any
/// other value in its TOML spelling, and an absent key as empty.
///
/// PARSED, because a block is a standalone TOML table — it ends at the next table
/// header — and the manifest spells `run` as a basic string, a `"""` block and a
/// `'''` literal in different tasks. A text split handles whichever quoting its
/// author had in front of them and silently returns the delimiters for the rest.
pub(crate) fn task_value(block: &str, key: &str) -> String {
    let parsed: toml::Value = toml::from_str(block).expect("a task block is a TOML table");
    let value = parsed
        .get("tasks")
        .and_then(toml::Value::as_table)
        .and_then(|tasks| tasks.values().next())
        .and_then(|task| task.get(key));
    match value {
        None => String::new(),
        Some(toml::Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

/// `[tasks.<name>]`'s COMMANDS from the committed `mise.toml`, whichever way the
/// task spells its `run`.
///
/// A task body is a shell string or a `run = [...]` argv list, and the campaign
/// that retires the shell (CLOUD-843) moves tasks from the first to the second
/// one at a time — so a tier that pins a property of a task's invocation reads
/// what the task RUNS, never how it happened to be quoted. A string yields its
/// non-blank, non-comment lines; a list yields each entry, with a
/// `{ task = "x" }` entry read as the `mise run x` it means. Comments are
/// dropped because these bodies discuss the flags they carry at length, and a
/// pin that passes on its own documentation is not a pin.
///
/// An absent task or an absent `run` is the empty list, which every caller
/// asserts against rather than reading as a pass.
#[must_use]
pub(crate) fn task_commands(name: &str) -> Vec<String> {
    let manifest = batten::fsio::stream::source_text(at_root("mise.toml")).expect("the manifest");
    let parsed: toml::Value = toml::from_str(&manifest).expect("mise.toml parses as TOML");
    let Some(run) = parsed
        .get("tasks")
        .and_then(|tasks| tasks.get(name))
        .and_then(|task| task.get("run"))
    else {
        // A WRAPPER THAT RETIRED INTO ITS ROW (CLOUD-2974): callers run the
        // `[[step]]` row of the same id, so the row's argv is what it RUNS.
        return step_row_command(name).into_iter().collect();
    };
    // RENDERED, as `task_block` is: what a task RUNS is the argv mise hands the
    // shell, and a task spells batten through `{{vars.batten}}` (step 22).
    match run {
        toml::Value::String(body) => body
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter(|line| !line.contains("{% raw %}") && !line.contains("{% endraw %}"))
            .map(rendered)
            .collect(),
        toml::Value::Array(entries) => entries
            .iter()
            .filter_map(|entry| match entry {
                toml::Value::String(command) => Some(rendered(command)),
                toml::Value::Table(table) => table
                    .get("task")
                    .and_then(toml::Value::as_str)
                    .map(|task| format!("mise run {task}")),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The committed `[[step]]` row `id`'s `run`, joined into the one command it
/// spawns, or `None` where no row of that id carries a `run`.
fn step_row_command(id: &str) -> Option<String> {
    let text = batten::fsio::stream::source_text(at_root("batten.toml")).ok()?;
    let parsed: toml::Value = toml::from_str(&text).ok()?;
    let run = parsed
        .get("step")?
        .as_array()?
        .iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some(id))?
        .get("run")?
        .as_array()?
        .iter()
        .filter_map(toml::Value::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    (!run.is_empty()).then_some(run)
}

/// `[tasks.<name>].depends` from the committed `mise.toml`, as task names.
///
/// A single string and a list are both spellings mise accepts, so both read the
/// same here; an absent key is the empty list.
#[must_use]
pub(crate) fn task_depends(name: &str) -> Vec<String> {
    let manifest = batten::fsio::stream::source_text(at_root("mise.toml")).expect("the manifest");
    let parsed: toml::Value = toml::from_str(&manifest).expect("mise.toml parses as TOML");
    match parsed
        .get("tasks")
        .and_then(|tasks| tasks.get(name))
        .and_then(|task| task.get("depends"))
    {
        Some(toml::Value::String(one)) => vec![one.clone()],
        Some(toml::Value::Array(many)) => many
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// Every task a task reaches directly: its `depends`, each `mise run X` step, and
/// each `::: X` member of a `mise run --continue-on-error` fan (the verify fan of
/// 2026-11-11). A gate moved from `depends` into the fan is still reached, so a
/// test asking "does verify run X" must not care which of the two spells it.
pub(crate) fn task_reaches(name: &str) -> Vec<String> {
    let mut reached = task_depends(name);
    for line in task_body(name).lines() {
        // A `step graph run <group>` line (CLOUD-2785) reaches every task its
        // group's `[[step]]` rows run, which the step table holds, not the body.
        let groups = graph_groups(line);
        if !groups.is_empty() {
            for group in groups {
                reached.extend(group_rows(&group).into_iter().map(GroupRow::reached));
            }
            continue;
        }
        let Some(rest) = line.trim().strip_prefix("mise run ") else {
            continue;
        };
        for member in rest.split(":::") {
            // A FLAG'S VALUE IS NOT A TASK: `--jobs 1 verify:tiers` names
            // `verify:tiers` (CLOUD-2904's ordered fan), never `1`.
            let mut words = member.split_whitespace();
            let mut task = None;
            while let Some(word) = words.next() {
                if word == "--jobs" || word == "-j" {
                    words.next();
                } else if !word.starts_with('-') {
                    task = Some(word);
                    break;
                }
            }
            let Some(task) = task else {
                continue;
            };
            reached.push(task.to_owned());
            // ONE HOP INTO A FAN MEMBER THAT IS A GRAPH (CLOUD-2904):
            // `verify:tiers` holds the `step graph run` line tiers 1 and 2 are.
            for inner in task_body(task).lines() {
                for group in graph_groups(inner) {
                    reached.extend(group_rows(&group).into_iter().map(GroupRow::reached));
                }
            }
        }
    }
    reached
}

/// The groups a `… step graph run <group>...` line runs, in order, or none for
/// any other line: every word before the first flag, a `NAME=N` bound read as
/// its `NAME` (CLOUD-2789).
pub(crate) fn graph_groups(line: &str) -> Vec<String> {
    let Some((_, rest)) = line.split_once("step graph run ") else {
        return Vec::new();
    };
    rest.split_whitespace()
        // A raw manifest line ends its array entry with `",`.
        .map(|word| word.trim_matches(|c| c == '"' || c == ','))
        .take_while(|word| !word.is_empty() && !word.starts_with('-'))
        .map(|word| {
            word.split_once('=')
                .map_or(word, |(group, _)| group)
                .to_owned()
        })
        .collect()
}

/// One `[[step]]` row of a graph group, as the committed `batten.toml` declares it.
#[derive(Debug)]
pub(crate) struct GroupRow {
    /// The row's `id`.
    pub id: String,
    /// The mise task its `run` starts, where it is `mise run <task> …`.
    pub task: Option<String>,
    /// The rows it waits for.
    pub depends_on: Vec<String>,
    /// Its `run` argv.
    pub run: Vec<String>,
}

impl GroupRow {
    /// The name a graph run reaches this row by: the task its `run` starts,
    /// or, for a row that runs its own command (CLOUD-2974), its own id, which
    /// is what callers run.
    fn reached(self) -> String {
        self.task.unwrap_or(self.id)
    }
}

/// Every `[[step]]` row in `group`, in the order the committed `batten.toml`
/// lists them.
pub(crate) fn group_rows(group: &str) -> Vec<GroupRow> {
    let text = batten::fsio::stream::source_text(at_root("batten.toml")).expect("the authority");
    let parsed: toml::Value = toml::from_str(&text).expect("batten.toml parses as TOML");
    let words = |value: Option<&toml::Value>| -> Vec<String> {
        value
            .and_then(toml::Value::as_array)
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    };
    parsed
        .get("step")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.get("group").and_then(toml::Value::as_str) == Some(group))
        .map(|row| {
            let run = words(row.get("run"));
            GroupRow {
                id: row
                    .get("id")
                    .and_then(toml::Value::as_str)
                    .expect("every step row has an id")
                    .to_owned(),
                task: (run.len() > 2 && run[0] == "mise" && run[1] == "run")
                    .then(|| run[2].clone()),
                depends_on: words(row.get("depends_on")),
                run: run.clone(),
            }
        })
        .collect()
}

/// Every `BATTEN_` variable the command surface declares, derived from the
/// surface itself so the set cannot drift behind a new flag.
fn declared_env_vars() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = std::iter::once(&ROOT)
        .chain(SURFACE.iter())
        .flat_map(|command| command.flags.iter())
        .filter_map(|flag| flag.env.name())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// The compiled binary, with the ambient environment scrubbed.
///
/// Unconditional by design: a helper that scrubbed only where a suite
/// remembered to ask is a helper that is wrong exactly where it matters.
///
/// # `BATTEN_BIN` names the binary UNDER TEST, and it is set here for the same
/// reason
///
/// A `[[hook.handler]]` the binary dispatches can shell out to a batten
/// resolved the way the retired `payload-field` wrapper documented it:
/// `$BATTEN_BIN`, then `<root>/target/{release,debug}/batten`, then whatever
/// `command -v batten` finds — where `<root>` is resolved beside the SCRIPT, so
/// in a fixture repository it is the fixture, which has no `target/`. Without
/// this the extractor resolves off the developer's `PATH` or, finding nothing,
/// exits 1 — and every caller guards that read `|| exit 0`, so the guard allows
/// silently and the door reports nothing at all.
///
/// Measured 2026-08-29: `the_committed_guard_writes_a_host_document_so_its_
/// verdict_is_dropped` passed on a container carrying `batten` on `PATH` and
/// failed on a CI runner that does not, with an empty stderr — a case asserting
/// a defect, green because the mechanism never ran. Set after the scrub so it
/// survives it, and set unconditionally for the reason above: a suite that opted
/// in would be the suites that remembered.
///
/// # The state root is the case's own, on every spawn (CLOUD-2059)
///
/// Pinned to [`scratch_state_root`] here rather than by the suites that
/// remembered to ask. Before, only a suite whose subject was the committed
/// configuration asked, and every other spawn wrote the developer's real store:
/// 768 test segments beside the repository's own under `~/.local/share/batten`
/// on one container, none of them reaped. The case's OWN library calls resolve
/// the same root, because [`scratch_state_root`] contains this process
/// (`batten::testing::contain_state`), so what a child writes is what the case
/// reads back.
///
/// # In process (CLOUD-2904)
///
/// The door runs the library, never the binary: `output()` and its kin read
/// the argv, environment and directory the case set and call the entry `main`
/// calls. A case whose subject IS the process (a signal, a pid, a held pipe)
/// takes [`spawned_batten`] under a `PROCESS-BOUNDARY` mark instead.
#[must_use]
pub(crate) fn batten() -> Batten {
    // THE COMMAND IS BUILT, NEVER SPAWNED: the flag below runs it in process,
    // so it is no spawn and carries no boundary mark.
    let mut door = hook_command(Path::new(batten_exe()));
    door.2 = true;
    door
}

/// The compiled binary itself, for a case whose subject is the process
/// boundary; counted by `binary_spawn_ratchet` unless marked
/// `PROCESS-BOUNDARY <reason>` (CLOUD-2904).
#[must_use]
pub(crate) fn spawned_batten() -> Batten {
    // PROCESS-BOUNDARY: the spawning door itself; each caller's site is marked
    batten_as(Path::new(batten_exe()))
}

/// [`batten`], running the engine at `program` instead: the same scrubbed and
/// pinned environment, so a copy of the binary placed elsewhere (inside a
/// fixture checkout, say) reads the same state store the case does.
#[must_use]
/// The variables a case never inherits from the run that hosts it: the sweep's
/// own selection, the host session's signals, the lap's exports. ONE LIST, read
/// by [`batten_as`] and [`task_bash`] alike (CLOUD-2970): `task_bash` kept the
/// lap's `BATTEN_LAP_BASE`, a commit of this repository, and a fixture's sweep
/// refused it as `cannot resolve HEAD`, so `an_orphaned_sweep_…` hung.
pub(crate) fn case_scrubbed() -> Vec<&'static str> {
    vec![
        "MUTANT_GATES",
        "MUTANT_TASKS",
        "BATTEN_LAP_BASE",
        // NOR THE LAP'S BRANCH (6 Dec, CLOUD-2971): a lap exports it because
        // its worktree is detached, and a case's `batten` that inherited it
        // stamped every fixture record with the LAP's branch, so a record on the
        // fixture's `main` read as the fixture branch's own and
        // `a_miss_compares_to_the_merge_target` took `diff_base=record` in
        // every lap while it passed bare.
        "BATTEN_LAP_BRANCH",
        // NOR WHAT A LAP PUBLISHES FOR `land corpus` (CLOUD-3123): a fixture's
        // corpus step that inherited them read the host lap's scenario.
        batten::lap_corpus::SCENARIO_ENV,
        batten::lap_corpus::RATES_ENV,
        batten::lap_corpus::CHANGE_ENV,
        // NOR THE STEP THIS SUITE RUNS UNDER (lap 0173a91): `step run
        // test:cargo` exports it, and a fixture's `land` that inherited it
        // stamped its own counters as `test:cargo`, so a cold fixture lap
        // read five ledger rows for its four stages.
        batten_facts::unit_store::STEP_ENV,
        batten::mutate::WHOLE_TREE,
        batten::mutate::RUNNERS,
        batten::mutate::RUNNER,
        batten::mutate::SHARD,
        "MUTANT_PRESETS",
        "MUTANT_OVERLAY_ENV",
        "MUTANT_OVERLAY_FEATURES",
        "MUTANT_OVERLAY_ROOTS",
        // THE HOST SIGNALS (CLOUD-2709): a suite run inside a cloud session
        // inherited them and decided `host` one way, and CI the other. A case
        // that means a host sets it.
        "CLAUDE_CODE_REMOTE",
        "BATTEN_ENVIRONMENT",
        // NOR THE USER'S CLAUDE CODE CONFIG DIRECTORY (CLOUD-2953): it moves
        // the user-level surface out of the pinned scratch home, so a case that
        // inherited it would read, and repair, the developer's own settings.
        "CLAUDE_CONFIG_DIR",
        // NOR THE HOST SESSION'S ID (CLOUD-2953): setup run outside a checkout
        // looks the session's recorded home up by it, so an inherited one would
        // name the developer's own session.
        "CLAUDE_CODE_SESSION_ID",
        // NOR THE REMOTE SESSION'S ID (CLOUD-2967): the Stop rung reads it
        // (`hook.rs`, `Harness::ClaudeCode`) to name this session among those a
        // final message mentions, so an inherited one names the host's own.
        "CLAUDE_CODE_REMOTE_SESSION_ID",
        // NOR THE HOST'S LIVE SESSION (CLOUD-2789): the retired
        // `wiring::live_session_root` read the cwd of the process this names
        // (gone with CLOUD-2953), so `doctor`'s `hook-wiring` judged the host
        // container's session root, and
        // `doctor::this_repository_is_healthy` and `init`'s read-verb case were
        // red wherever that session's wiring differed from the land's. A case
        // that means a live session sets it.
        "CLAUDE_PID",
        // NOR THE HOST SESSION'S OWNER (CLOUD-2789): the attribution and
        // identity judgments read it, so a case inherited whoever ran the suite.
        // A case that means an owner sets it, as `attribution.rs` does.
        "CLAUDE_CODE_USER_EMAIL",
        // THE LAP'S GATE MARKER (CLOUD-2707): a lap exports it to the whole gate,
        // the suite included, so a placement case would read every head as the
        // lap's own and its refusal arm could never fail.
        "BATTEN_LAND_GATE",
        // THE DISK TRACE (#1276): a lap run under it to measure its collector
        // handed it to every case, and 17 that read a child's stderr found a
        // `disk-call` line before the one they assert. A case tracing sets it.
        "BATTEN_DISK_TRACE",
        // NOR THE RUNNER'S WATCH (CLOUD-2789): `step run` publishes
        // `BATTEN_DISK_WATCHED` to the command it watches, the suite under
        // `test:cargo` and `test:traced` included, and a wrapped compile that
        // sees it collects nothing. Both `a_wrapped_compile_*` cases failed in
        // every lap and passed bare. A case about a watched step sets it.
        batten::step::DISK_WATCHED,
        // NOR AN AMBIENT SWITCH (CLOUD-2718, carried from 03d50c20 for
        // CLOUD-1544): the state repository is named by the environment and is
        // deliberately not a surface flag, so the derivation cannot see it. A
        // cloud environment sets it for every session, and a case that inherited
        // it would publish a fixture's receipts to a real remote.
        batten::session::STATE_REPO_ENV,
        // NOR THE SCHEMA SWEEP'S RECORDER (#1276): the reach baseline runs this
        // suite with both exported, so every `batten` a case started recorded
        // into the OUTER sweep's reach and read its tree. The cases driving a
        // sweep of their own failed, the baseline failed with them, and no
        // mutant was ever judged.
        batten::mutate::schema::REACH,
        batten::mutate::schema::TREE_ENV,
        // NOR THE SWEEP'S CARGO SETTINGS OR NEXTEST PROFILE (#1276). The schema
        // runs its baseline and its judging with these exported, and nextest
        // hands every case its own profile name. A case driving `cargo` or
        // `nextest` over a fixture then built into the sweep's shared directory
        // or asked for `batten-cover`, a profile its fixture has none of: 13 of
        // 10,086 baseline cases failed for it, and a failed baseline judges no
        // mutant. `test:cargo` sets none of them.
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_BUILD_DIR",
        "CARGO_INCREMENTAL",
        "CARGO_PROFILE_TEST_DEBUG",
        "NEXTEST_PROFILE",
        // NOT the overlay variable itself: it is how a mutated preset reaches the
        // `batten` a suite spawns, and scrubbing it judged every preset row
        // against the embedded, unmutated text (85 false survivors).
    ]
}

/// The one door to the compiled binary, for cases whose subject is the process
/// boundary (argv, exit codes, signals, stdout framing); every other caller is
/// a defect counted by `binary_spawn_ratchet` (CLOUD-2904).
pub(crate) fn batten_as(program: &Path) -> Batten {
    hook_command(program)
}

/// What the engine's command hands its child for `name` — set, removed, or
/// left to inheritance — read off the command [`batten_as`] builds, which is
/// never spawned here (CLOUD-2904): the in-process cases compare it with
/// [`spawn_env`]'s scope so the two paths cannot diverge.
pub(crate) fn hook_env(name: &str) -> Settled {
    hook_command(Path::new(batten_exe())).env_of(name)
}

/// What a command, or the in-process scope, does with one variable: leaves it
/// to inheritance, removes it, or sets it — three answers kept apart, since
/// "removed" and "not mentioned" are the distinction these cases test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Settled {
    /// Not mentioned: the child inherits this process's value.
    Inherited,
    /// Removed for the child.
    Removed,
    /// Set for the child to this value.
    Value(String),
}

impl Settled {
    /// `env`'s own answer for `name`, as a [`Settled`].
    pub(crate) fn scoped(env: &batten_ambient::host::HostEnv, name: &str) -> Self {
        match env.answer(name) {
            None => Self::Inherited,
            Some(None) => Self::Removed,
            Some(Some(value)) => Self::Value(value),
        }
    }
}

/// The free space every case runs with, as the engine reads it: 1 TB.
pub(crate) const ROOM: (&str, &str) = ("TARGET_PRUNE_FREE_MB", "1000000");

/// The command [`batten_as`] spawns, configured and not yet run. Private, so
/// its only callers are that door and [`hook_env`], which reads it.
fn hook_command(program: &Path) -> Batten {
    let mut command = batten_ambient::process::declared(program);
    // SEALED, AS THE IN-PROCESS DOOR IS (18 Dec, AU14): the child starts from
    // nothing the host holds but `RUNS_WITH`, and every setting below goes on
    // top. The removals that follow stay as the record of why each name is
    // never inherited; the seal is what makes the list stop leaking.
    // EACH NAME REMOVED, NEVER `env_clear` (18 Dec): under a cleared builder
    // `std`'s `env_remove` deletes the name from the builder's map instead of
    // recording a removal, so the scrubs below were invisible to `get_envs`
    // and `harness_isolation::every_spawn_scrubs_the_host_session_the_engine_reads`
    // read five scrubbed names as reaching every spawn. The engine's door
    // (`batten_ambient::process::command`) seals the same way.
    for (name, _) in batten_ambient::host::vars_os() {
        command.env_remove(name);
    }
    for name in RUNS_WITH {
        if let Some(value) = batten_ambient::host::var(name) {
            command.env(name, value);
        }
    }
    for name in declared_env_vars() {
        command.env_remove(name);
    }
    // NOR THE SWEEP'S OWN SELECTION. A registered runner runs this suite as its
    // baseline from inside `mutant:changed`, which exports
    // the variables below, so every case that drives `batten mutate sweep`
    // inherited the job's slice: measured on #1132, shard 15/16 sliced each
    // case's one gate away and the `mutate.rs` baseline came back red. They are
    // not surface flags, so the derivation above cannot see them; a case that
    // wants one sets it after this.
    for name in case_scrubbed() {
        command.env_remove(name);
    }
    // NOR THE HOST'S GLOBAL GIT CONFIG PATH (CLOUD-2904): `spawn_env` unsets it
    // for the in-process verb, so the child must not see it either, or a host
    // that sets it splits the two paths.
    command.env_remove("GIT_CONFIG_GLOBAL");
    command.env("BATTEN_BIN", batten_exe());
    // THE SUITE'S TEMP ROOT AND ENGINE, ON THE CHILD'S OWN ENVIRONMENT
    // (CLOUD-2334): the nextest setup script used to publish both to every case
    // process; now the helper that spawns the engine sets them, so a case run
    // by plain `cargo test` gets the same. BATTEN PINS BATTEN (#1276): the
    // engine under test answers the tree's source pin by the digest it was
    // built from (`engine::built_digest`), never by an exempting variable.
    command.env("TMPDIR", outside_tmp());
    // NO `batten` RESOLVABLE BY NAME from anything the binary under test starts
    // (CLOUD-1951) — see [`ambient_path`].
    command.env("PATH", ambient_path());
    pin_mise(&mut command);
    command.envs(batten::testing::state_pins(scratch_state_root()));
    pin_home(&mut command);
    // NOR THE HOST'S BACKGROUND LIMITS (CLOUD-2365). The engine reads them to
    // compute the ceiling it pins, so a developer whose environment raises one
    // would see every pinned value move. LAST, after the pins above, which carry
    // the developer's environment forward; a case that wants one sets it after.
    // NOR THE PROGRAM ROOT `mise.toml`'s `[env]` exports to every task (CLOUD-2366):
    // under it a `land` case reaps the developer's own abandoned landings, so a
    // case that wants the reap sets it after.
    for name in [
        "BASH_MAX_TIMEOUT_MS",
        "BASH_DEFAULT_TIMEOUT_MS",
        "BATTEN_TASK_PROGRAM_ROOT",
    ] {
        command.env_remove(name);
    }
    // NOR THE REAL RELEASE HOST (CLOUD-2595). An engine that finds a config
    // pinning nothing fetches its own release's `SHA256SUMS` to write the pin,
    // so with network a case's starter or session start was rewritten by
    // whatever GitHub served that minute. A loopback port nothing listens on
    // fails the fetch at once; a case that wants a release serves its own and
    // sets this after, as the engine suites do.
    command.env("BATTEN_RELEASES", "https://127.0.0.1:9/no-release-host");
    // NOR THE HOST'S FREE DISK: a lap refuses to start under `[prune]
    // min_free_mb`, so a case answered by how full this machine is. A case
    // whose subject is a full disk states its own reading after this.
    command.env(ROOM.0, ROOM.1);
    // THE CASE'S OWN FIXTURE BY DEFAULT (D3, CLOUD-2904): a spawn given no
    // directory inherited the case's, the crate directory inside the checkout,
    // and read the real checkout's HEAD, refs and receipts — 181 cases of one
    // suite. A case that names a directory replaces this one.
    command.current_dir(case_fixture());
    Batten::spawning(command)
}

/// Place the compiled binary at `at`, by LINK where the filesystem allows one.
///
/// The test binary is ~140 MiB and several suites want it elsewhere, so copying
/// would write most of a gigabyte per run — and those cases carry
/// `MUTANT-SUITE` rows, so a sweep replays them. A hard link is enough: the
/// kernel reports the path it was exec'd by (`/proc/self/exe`), which is what a
/// case placing it inside a checkout needs, and nothing writes THROUGH it. A
/// symlink would not do, because the exe path resolves to its target. A
/// cross-device link falls back to the copy.
///
/// ANY FILE ALREADY AT `at` GOES FIRST: if it were a hard link to the build, the
/// copy fallback would open it truncating and empty the test binary itself.
pub(crate) fn place_build(at: &Path) -> PathBuf {
    fs::create_dir_all(at.parent().expect("a parent directory")).expect("create the parent");
    let built = Path::new(batten_exe());
    let _ = fs::remove_file(at);
    fs::hard_link(built, at)
        .or_else(|_| fs::copy(built, at).map(|_| ()))
        .expect("place the compiled binary");
    at.to_path_buf()
}

/// The case's own home, and the toolchain the developer's home holds pinned
/// beside it (CLOUD-2059).
///
/// `RUSTUP_HOME` and `CARGO_HOME` are resolved from THIS process — set, or the
/// `~/.rustup` and `~/.cargo` its own home holds — exactly as [`mise_dirs`]
/// resolves mise's, because the `cargo` on `PATH` is a rustup proxy that would
/// otherwise look for a toolchain under the empty home and find none.
fn pin_home(command: &mut Command) {
    static TOOLCHAIN: std::sync::LazyLock<Vec<(&'static str, PathBuf)>> =
        std::sync::LazyLock::new(|| {
            let home = std::env::home_dir();
            [("RUSTUP_HOME", ".rustup"), ("CARGO_HOME", ".cargo")]
                .into_iter()
                .filter_map(|(name, default)| {
                    batten_ambient::host::var(name)
                        .map(std::ffi::OsString::from)
                        .map(PathBuf::from)
                        .or_else(|| home.as_ref().map(|home| home.join(default)))
                        .filter(|dir| dir.is_dir())
                        .map(|dir| (name, dir))
                })
                .collect()
        });
    for (name, dir) in TOOLCHAIN.iter() {
        command.env(name, dir);
    }
    command.envs(batten::testing::home_pins(scratch_home()));
}

/// This process's own home directory, for [`batten`]'s pin. Per process for
/// [`scratch_state_root`]'s reason, and created on first use.
pub(crate) fn scratch_home() -> &'static Path {
    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let dir = target_tmp().join(format!("home-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("create the scratch home");
        dir
    })
}

/// The home directories a command has been pointed at, as `(name, value)` pairs.
///
/// SPELLED HERE, NOT READ FROM `batten::testing::home_pins`, for
/// [`state_roots`]'s reason: this is the oracle the door is checked against.
#[must_use]
pub(crate) fn homes(command: &Command) -> Vec<(String, PathBuf)> {
    command
        .get_envs()
        .filter_map(|(name, value)| {
            let name = name.to_str()?.to_owned();
            (name == "HOME" || name == "USERPROFILE")
                .then(|| Some((name, PathBuf::from(value?))))?
        })
        .collect()
}

/// [`batten`]'s command, which refuses to have run where it would FALL THROUGH
/// to the checkout holding this build (CLOUD-2059).
///
/// A fixture under [`target_tmp`] with no repository of its own resolves to this
/// checkout, because `git::repo_root` ignores discovery ceilings by design: the
/// case then reads the real configuration and writes the real `.git` while it
/// believes it judged its fixture. Measured on `cli.rs`'s `repo_with_config`,
/// `fail_on_warning.rs` and `acceptance_corpus.rs`.
///
/// # Refused BEFORE the spawn, with `Drop` behind it
///
/// The builder methods a chain uses are inherent here and hand back `&mut Self`,
/// so `batten().args(…).current_dir(…).output()` never leaves this type and its
/// `output`/`spawn`/`status` refuse before the child exists — a fixture that
/// falls through never touches the checkout at all. Inherent methods win method
/// resolution over [`DerefMut`], which is why all 437 sites compile unchanged.
///
/// A chain CAN still leave through `DerefMut` — a helper taking `&mut Command`
/// and spawning it — so `Drop`, matklad's drop-bomb shape, asserts the same
/// thing once the statement ends. That one has already run; it is the backstop
/// that keeps the exit red, not the guard that keeps the checkout clean.
/// The door to the engine: a `Command` the case builds, and whether it RUNS IN
/// PROCESS (the third field). [`batten`] hands out an in-process one, so a
/// case's `output()` calls the library over the same argv, environment and
/// directory; only [`spawned_batten`], marked `PROCESS-BOUNDARY`, starts the
/// binary (CLOUD-2904, the testing trophy).
pub(crate) struct Batten(
    Command,
    batten::capture::Keep,
    bool,
    /// The forge an in-process run reads ([`Batten::forge`], AU27).
    Option<batten::rest::RunForge>,
    /// Where an in-process run stops ([`Batten::stops`]).
    batten_ambient::stops::Stops,
    /// Where an in-process run keeps its unit stores ([`Batten::stores`]).
    Option<std::sync::Arc<dyn batten_facts::unit_store::Stores>>,
);

impl std::ops::Deref for Batten {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.0
    }
}

impl std::ops::DerefMut for Batten {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.0
    }
}

/// Panic if a spawn in `cwd` would fall through to the checkout holding this
/// build. [`Batten`] applies it before every spawn and again on drop, and both
/// doors hand one out: [`batten`] for the binary, [`task_bash`] for a task body
/// that reaches it through `PATH`.
fn refuse_fall_through_at(cwd: &Path) {
    let cwd = std::path::absolute(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    assert!(
        !batten::testing::falls_through(&cwd, &target_tmp()),
        "batten ran in {}, which falls through to the checkout holding this build: \
         make the fixture a repository (`common::init_repo`), or put a fixture whose \
         subject is \"not a repository\" in `common::scratch_outside_tree`",
        cwd.display()
    );
}

/// A fixture repository carrying a copy of every committed file outside
/// `crates/`, committed once and with `origin/main` pinned at that commit: the
/// committed tree, as a case about it reads it, in a repository of its own.
///
/// THE MOVE OFF THE REAL ROOT (D3, CLOUD-2904). A case about the committed
/// configuration ran the binary at the checkout itself, so its result read that
/// checkout's HEAD, refs and receipts as well as the files it was about. The
/// files are listed by [`batten::git::tree_files`], which reads no `.git`, and
/// copied as files. One per process, built on first use.
pub(crate) fn committed_repo() -> &'static Path {
    static REPO: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    REPO.get_or_init(|| committed_copy("committed", false))
}

/// [`committed_repo`] with `crates/` too, for a case whose subject reads the
/// sources: a census over them, a corpus of the suite's own cases.
pub(crate) fn committed_repo_whole() -> &'static Path {
    static REPO: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    REPO.get_or_init(|| committed_copy("committed-whole", true))
}

/// The fixture [`committed_repo`] and [`committed_repo_whole`] build.
fn committed_copy(name: &str, crates: bool) -> PathBuf {
    {
        let dir = scratch_repo(&format!("{name}-{}", std::process::id()));
        let root = at_root(".");
        for relative in batten::git::tree_files(&batten_ambient::host::HostEnv::default(), &root)
            .expect("the committed tree is walkable")
        {
            if !crates && relative.starts_with("crates/") {
                continue;
            }
            let (from, to) = (root.join(&relative), dir.join(&relative));
            fs::create_dir_all(to.parent().expect("a file has a parent")).expect("parent");
            // A LINK STAYS A LINK, as git checks one out: `CLAUDE.md` names
            // `AGENTS.md`, and a copy of its target would be another file.
            let link = fs::symlink_metadata(&from).is_ok_and(|meta| meta.file_type().is_symlink());
            #[cfg(unix)]
            if link {
                let target = fs::read_link(&from).expect("read a committed link");
                std::os::unix::fs::symlink(target, &to).expect("recreate a committed link");
                continue;
            }
            if link && from.is_dir() {
                continue;
            }
            fs::copy(&from, &to).unwrap_or_else(|error| panic!("copy {relative}: {error}"));
        }
        crate::common::commit_all(&dir, "the committed tree");
        pin_origin_main(&dir);
        dir
    }
}

/// The cases that still spawn the binary inside the checkout, one name a line,
/// sorted: [`refuse_in_checkout`] refuses every other case.
///
/// A RATCHET, NOT AN ALLOWANCE (CLOUD-2904). Each is a case about the
/// committed tree that runs at the real root rather than in a fixture carrying
/// copies of what it reads; the list shrinks as each moves, and
/// `harness_isolation` holds it to live cases in order, so a name cannot linger
/// after its case moves or is renamed.
pub(crate) const AT_ROOT_CASES: &str = include_str!("../at_root_cases.txt");

/// Whether the case this process runs is one of [`AT_ROOT_CASES`]: nextest runs
/// each case in its own process, named after `--exact`.
fn this_case_runs_at_root() -> bool {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|arg| arg == "--exact")
        .and_then(|at| args.get(at + 1))
        .is_some_and(|case| AT_ROOT_CASES.lines().any(|listed| listed == case))
}

/// The fixture repository a spawn runs in when its case names no directory:
/// one per process, so a case's spawns share it as they shared a directory.
pub(crate) fn case_fixture() -> &'static Path {
    static FIXTURE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    // PER PROCESS BY NAME: the scratch root is the RUN's, shared by every case's
    // process, so a fixed name would be wiped under a sibling mid-spawn.
    FIXTURE.get_or_init(|| scratch_repo(&format!("case-cwd-{}", std::process::id())))
}

/// Panic if a spawn in `cwd` would run inside the checkout holding this build
/// rather than in a fixture under its scratch root (D3, CLOUD-2904).
///
/// THE OTHER HALF OF THE DOOR. [`refuse_fall_through_at`] judges a cwd under
/// the scratch root; a spawn given NO cwd inherits the case's own, the crate
/// directory, and one given the root runs there on purpose — either way the
/// child discovers the real checkout and its result depends on its HEAD, refs
/// and receipts, not on the case's fixture. A case about the committed tree
/// copies what it reads into a fixture repository.
pub(crate) fn refuse_in_checkout(cwd: &Path) {
    if this_case_runs_at_root() {
        return;
    }
    let cwd =
        batten::git::canonical(&std::path::absolute(cwd).unwrap_or_else(|_| cwd.to_path_buf()));
    let checkout = batten::git::canonical(&at_root("."));
    let scratch = batten::git::canonical(&target_tmp());
    assert!(
        !cwd.starts_with(&checkout) || cwd.starts_with(&scratch),
        "batten ran in {}, inside the checkout holding this build: run it in a fixture \
         repository (`common::scratch_repo`), copying in what a case about the committed \
         tree reads (CLOUD-2904)",
        cwd.display()
    );
}

impl Batten {
    /// `command` as the door to a spawned engine, until a caller moves it in
    /// process.
    fn spawning(command: Command) -> Self {
        Self(
            command,
            batten::capture::Keep::NONE,
            false,
            None,
            batten_ambient::stops::Stops::none(),
            None,
        )
    }

    /// What this command hands the child for `name` — the same three answers
    /// [`Settled::scoped`] reads in process.
    pub(crate) fn env_of(&self, name: &str) -> Settled {
        match self
            .0
            .get_envs()
            .find(|(key, _)| *key == std::ffi::OsStr::new(name))
        {
            // THE DOOR CLEARS ITS CHILD'S ENVIRONMENT (AU14), so a name it
            // never mentions is not inherited: it is absent.
            None | Some((_, None)) => Settled::Removed,
            Some((_, Some(value))) => Settled::Value(value.to_string_lossy().into_owned()),
        }
    }

    /// Panic if this command's working directory — its own, or the case's it
    /// inherits — falls through to the checkout or runs inside it.
    fn refuse_fall_through(&self) {
        let cwd = self.0.get_current_dir().map_or_else(
            || std::env::current_dir().expect("the case's working directory"),
            Path::to_path_buf,
        );
        refuse_fall_through_at(&cwd);
        refuse_in_checkout(&cwd);
    }

    /// [`std::process::Command::arg`], returning the door so a chain keeps its refusal.
    pub(crate) fn arg<S: AsRef<std::ffi::OsStr>>(&mut self, arg: S) -> &mut Self {
        self.0.arg(arg);
        self
    }

    /// [`std::process::Command::args`], returning the door so a chain keeps its refusal.
    pub(crate) fn args<I, S>(&mut self, args: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        self.0.args(args);
        self
    }

    /// [`std::process::Command::current_dir`]. Read again when the command
    /// spawns, so moving it after construction is still judged.
    pub(crate) fn current_dir<P: AsRef<Path>>(&mut self, dir: P) -> &mut Self {
        self.0.current_dir(dir);
        self
    }

    /// [`std::process::Command::env`], returning the door so a chain keeps its refusal.
    pub(crate) fn env<K, V>(&mut self, key: K, value: V) -> &mut Self
    where
        K: AsRef<std::ffi::OsStr>,
        V: AsRef<std::ffi::OsStr>,
    {
        self.0.env(key, value);
        self
    }

    /// [`std::process::Command::envs`], returning the door so a chain keeps its refusal.
    pub(crate) fn envs<I, K, V>(&mut self, vars: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<std::ffi::OsStr>,
        V: AsRef<std::ffi::OsStr>,
    {
        self.0.envs(vars);
        self
    }

    /// [`std::process::Command::env_remove`], returning the door so a chain keeps
    /// its refusal.
    pub(crate) fn env_remove<K: AsRef<std::ffi::OsStr>>(&mut self, key: K) -> &mut Self {
        self.0.env_remove(key);
        self
    }

    /// [`std::process::Command::stdin`], returning the door so a chain keeps its refusal.
    pub(crate) fn stdin<T: Into<std::process::Stdio>>(&mut self, cfg: T) -> &mut Self {
        self.0.stdin(cfg);
        self.1.stdin = true;
        self
    }

    /// [`std::process::Command::stdout`], returning the door so a chain keeps its refusal.
    pub(crate) fn stdout<T: Into<std::process::Stdio>>(&mut self, cfg: T) -> &mut Self {
        self.0.stdout(cfg);
        self.1.stdout = true;
        self
    }

    /// [`std::process::Command::stderr`], returning the door so a chain keeps its refusal.
    pub(crate) fn stderr<T: Into<std::process::Stdio>>(&mut self, cfg: T) -> &mut Self {
        self.0.stderr(cfg);
        self.1.stderr = true;
        self
    }

    /// [`batten::stream::Streamed::streamed_output`], refused first where it would
    /// fall through: every stream of the binary under test through the one pump.
    pub(crate) fn streamed_output(&mut self) -> std::io::Result<Output> {
        use batten::capture::Streamed as _;
        if self.2 {
            return self.in_process();
        }
        self.refuse_fall_through();
        self.0.streamed_output()
    }

    /// This door's argv, environment and directory, run through the library
    /// entry `main` calls ([`in_process`]), answered as the spawn's `Output`.
    fn in_process(&self) -> std::io::Result<Output> {
        self.in_process_with(None)
    }

    /// [`Self::in_process`] with `stdin` scoped as the verb's input.
    fn in_process_with(&self, stdin: Option<&str>) -> std::io::Result<Output> {
        let mut run = in_process().args(
            self.0
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned()),
        );
        for (key, value) in self.0.get_envs() {
            let key = key.to_string_lossy().into_owned();
            run = match value {
                Some(value) => run.env(key, value.to_string_lossy().into_owned()),
                None => run.env_remove(key),
            };
        }
        if let Some(dir) = self.0.get_current_dir() {
            run = run.current_dir(dir);
        }
        if let Some(stdin) = stdin {
            run = run.stdin_text(stdin);
        }
        if let Some(forge) = &self.3 {
            run = run.forge(forge);
        }
        if let Some(stores) = &self.5 {
            run = run.stores(std::sync::Arc::clone(stores));
        }
        run.stops(&self.4).streamed_output()
    }

    /// The in-process run keeps its unit stores in `stores`, a case's double
    /// with it. A spawned door's child cannot be handed a value, so it is
    /// refused there.
    #[track_caller]
    pub(crate) fn stores(
        &mut self,
        stores: std::sync::Arc<dyn batten_facts::unit_store::Stores>,
    ) -> &mut Self {
        assert!(self.2, "a spawned engine reads no value of this process");
        self.5 = Some(stores);
        self
    }

    /// The in-process run stops as `stops` says; a spawned one is stopped by
    /// its environment (`batten_ambient::stop::STOP`) and refused here.
    #[track_caller]
    pub(crate) fn stops(&mut self, stops: &batten_ambient::stops::Stops) -> &mut Self {
        assert!(
            self.2,
            "a spawned engine reads no value of this process: name its stop in \
             its environment"
        );
        self.4 = stops.clone();
        self
    }

    /// Whether this door runs the engine in this process, where it can be
    /// handed a value ([`Batten::forge`]).
    pub(crate) const fn runs_in_process(&self) -> bool {
        self.2
    }

    /// The in-process run reads `forge`, a case's stand-in with it (AU27): the
    /// case's remote answers this run alone, never the process. A spawned
    /// door's child cannot be handed a value, so it is refused there.
    #[track_caller]
    pub(crate) fn forge(&mut self, forge: &batten::rest::RunForge) -> &mut Self {
        assert!(
            self.2,
            "a spawned engine reads no value of this process: hand the forge to \
             an in-process door"
        );
        self.3 = Some(forge.clone());
        self
    }

    /// [`Batten::streamed_output`] under `main`'s name. Without it a body that
    /// spells `.output()` derefs to `std`'s `Command::output`, which captures
    /// without the pump and skips the refusal above — measured on #1276, where
    /// the replayed base bodies of `harness_isolation` panicked on drop.
    ///
    /// **`std`'s `output` KEEPS A STREAM ITS CALLER SET**, and only captures the
    /// rest; this door records each one its own setters set, so the old
    /// spelling keeps them too — a reader that hangs up stays the reader.
    pub(crate) fn output(&mut self) -> std::io::Result<Output> {
        let keep = self.1;
        self.streamed_output_keeping(keep)
    }

    /// [`Self::output`] with `input` as stdin, closed after it (CLOUD-2904).
    ///
    /// An in-process door runs the library with `input` scoped as its stdin;
    /// a spawned one pipes it to the child. The spawn-write-`finished` triple
    /// the `stdin-through-output` recipe folds into this call needed a live
    /// child only to carry bytes, which is no process boundary.
    pub(crate) fn output_with_stdin(&mut self, input: &str) -> std::io::Result<Output> {
        use std::io::Write as _;
        use std::process::Stdio;
        if self.2 {
            return self.in_process_with(Some(input));
        }
        self.refuse_fall_through();
        let mut child = self
            .0
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // A CHILD THAT EXITS BEFORE READING STDIN IS A LEGITIMATE OUTCOME, as
        // `stdin_run` records: a closed pipe is not a failure of the run.
        if let Some(stdin) = child.stdin.as_mut() {
            match stdin.write_all(input.as_bytes()) {
                Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => return Err(error),
                _ => {}
            }
        }
        finished(child)
    }

    /// [`batten::stream::Streamed::streamed_output_keeping`], refused first where
    /// it would fall through: the streams this door's own `stdin`/`stdout`/
    /// `stderr` set are kept, as `output` kept them.
    /// [`batten::capture::Streamed::streamed_output_set`], refused where the
    /// directory falls through to an enclosing checkout.
    pub(crate) fn streamed_output_set(
        &mut self,
        stdios: batten::capture::Stdios,
    ) -> std::io::Result<Output> {
        use batten::capture::Streamed as _;
        assert!(
            !self.2,
            "a run in process collects its own streams and holds no handed one: its subject is the \
             binary's own stream, so it takes the spawned door"
        );
        self.refuse_fall_through();
        self.0.streamed_output_set(stdios)
    }

    pub(crate) fn streamed_output_keeping(
        &mut self,
        keep: batten::capture::Keep,
    ) -> std::io::Result<Output> {
        use batten::capture::Streamed as _;
        if self.2 {
            return self.in_process();
        }
        self.refuse_fall_through();
        self.0.streamed_output_keeping(keep)
    }

    /// [`std::process::Command::spawn`], refused first where it would fall
    /// through. A live child is a process: only [`spawned_batten`]'s door
    /// starts one.
    #[track_caller]
    pub(crate) fn spawn(&mut self) -> std::io::Result<std::process::Child> {
        assert!(
            !self.2,
            "a live child is the process boundary: start it with `spawned_batten()` \
             under a `PROCESS-BOUNDARY <reason>` mark"
        );
        self.refuse_fall_through();
        self.0.spawn()
    }

    /// [`std::process::Command::status`], refused first where it would fall through.
    pub(crate) fn status(&mut self) -> std::io::Result<std::process::ExitStatus> {
        if self.2 {
            return self.in_process().map(|output| output.status);
        }
        self.refuse_fall_through();
        self.0.status()
    }
}

/// [`StateHome`] on the door itself, so a chain through `.state_home(…)` stays on
/// this type and keeps its pre-spawn refusal.
impl StateHome for Batten {
    fn state_home(&mut self, home: &Path) -> &mut Self {
        state_home(&mut self.0, home);
        self
    }

    fn state_dir(&mut self, dir: &Path) -> &mut Self {
        state_dir(&mut self.0, dir);
        self
    }

    fn at_home(&mut self, home: &Path) -> &mut Self {
        at_home(&mut self.0, home);
        self
    }
}

impl Drop for Batten {
    fn drop(&mut self) {
        // A second panic while unwinding aborts the process and loses the first
        // one's message, which is the failure the case was reporting.
        if std::thread::panicking() {
            return;
        }
        self.refuse_fall_through();
    }
}

/// This process's `PATH` with no `batten` resolvable by name — every directory
/// holding one swapped for a shadow of its other entries (CLOUD-1951).
///
/// # Why the suite needs it, and why it lives HERE now
///
/// CI's test job has neither this checkout's `target/release` (mise's `_.path`)
/// nor an installed release in `~/.local/bin`; a developer's box has both. So a
/// case — or a hook the binary under test dispatches — that spawns a bare
/// `batten` passed here and failed there; the retired `doctor` handler on #928
/// cost a matrix that way. `test:cargo`'s shell body used to mask the whole
/// suite's `PATH` before `cargo nextest` ran. That body retired to one argv
/// (CLOUD-843), and the mask moved to the doors that hand a child its `PATH`:
/// [`batten`], [`task_bash`] and the retired `git_command` set this, and a tier that builds
/// its own `PATH` starts from this rather than from the ambient one.
///
/// NARROWER THAN THE SHELL MASK, and said so rather than implied: that covered
/// the whole nextest process tree. A lib unit test, or a case spawning some
/// other program without one of these doors, inherits the ambient `PATH`.
///
/// A SHADOW, NOT A DROP: `mise` shares `~/.local/bin` with the installed
/// release, so removing the directory would hide the tool runner a case may
/// need along with the binary it must not find. The shadow links every other
/// entry, and is built idempotently because nextest runs each case in a process
/// of its own: a link another process made first is an answer, not a failure.
#[must_use]
pub(crate) fn ambient_path() -> std::ffi::OsString {
    static MASKED: std::sync::LazyLock<std::ffi::OsString> = std::sync::LazyLock::new(|| {
        mask_batten(
            &std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default()),
            &target_tmp().join("no-batten-path"),
        )
    });
    MASKED.clone()
}

/// `path` with every directory holding a `batten` replaced by a shadow of its
/// other entries under `shadows`, one shadow per directory.
#[must_use]
pub(crate) fn mask_batten(path: &std::ffi::OsStr, shadows: &Path) -> std::ffi::OsString {
    let entries: Vec<PathBuf> = std::env::split_paths(path)
        .map(|dir| {
            if dir.as_os_str().is_empty() || !holds_batten(&dir) {
                return dir;
            }
            // Named after the directory it shadows, never after its position: a
            // PATH that reorders between runs must not reuse another
            // directory's links.
            let name: String = dir
                .to_string_lossy()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let shadow = shadows.join(name);
            shadow_of(&dir, &shadow);
            shadow
        })
        .collect();
    std::env::join_paths(entries).unwrap_or_else(|_| path.to_os_string())
}

/// Whether `dir` holds a `batten` a name lookup would find.
fn holds_batten(dir: &Path) -> bool {
    dir.join("batten").exists() || dir.join("batten.exe").exists()
}

/// Link every entry of `dir` but `batten` into `shadow`.
///
/// Its mutation is declared in `test_cargo_path.rs`, the file whose cases
/// observe it (see the block there).
#[cfg(unix)]
fn shadow_of(dir: &Path, shadow: &Path) {
    let _ = fs::create_dir_all(shadow);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == "batten" {
            continue;
        }
        let link = shadow.join(&name);
        if link.symlink_metadata().is_ok() {
            continue;
        }
        let _ = std::os::unix::fs::symlink(entry.path(), &link);
    }
}

/// Where no symlink can be made cheaply, the directory is dropped outright: its
/// other programs are hidden too, which is the cost the shadow exists to avoid,
/// paid only where it cannot be built.
#[cfg(not(unix))]
fn shadow_of(_dir: &Path, shadow: &Path) {
    let _ = fs::create_dir_all(shadow);
}

/// Where mise keeps its installs, cache and state, resolved from THIS process's
/// environment the way mise resolves them, before any case redirects anything.
///
/// # Why a state redirect must never move these (CLOUD-2021)
///
/// [`state_dir`] points `XDG_DATA_HOME` at a fixture so the child's STATE STORE
/// is the suite's own. mise reads the same variable for `$XDG_DATA_HOME/mise`,
/// which is every installed tool, so a mise reached through such a spawn — the
/// `connector-allow-guard` handler runs one for every `mcp__*` payload — saw an
/// empty install tree and installed the whole `[tools]` set before running its
/// task. Measured: **20.87s and 1.8 GB** for one call, against 0.20s ambient;
/// **19.44 CPU-seconds** of `cli::the_committed_shape_rules_fire_on_every_banned_
/// shape`, the most expensive case in the suite. `MISE_*_DIR` outranks the XDG
/// variables, so pinning them here leaves the store redirect intact and the
/// toolchain where it is.
fn mise_dirs() -> &'static [(&'static str, PathBuf)] {
    static DIRS: std::sync::LazyLock<Vec<(&'static str, PathBuf)>> =
        std::sync::LazyLock::new(|| {
            let home = batten_ambient::host::var("HOME")
                .map(std::ffi::OsString::from)
                .map(PathBuf::from);
            let resolve = |own: &str, xdg: &str, fallback: &[&str]| {
                batten_ambient::host::var(own)
                    .map(std::ffi::OsString::from)
                    .map(PathBuf::from)
                    .or_else(|| {
                        batten_ambient::host::var(xdg)
                            .map(std::ffi::OsString::from)
                            .map(|base| PathBuf::from(base).join("mise"))
                    })
                    .or_else(|| {
                        home.as_ref().map(|home| {
                            fallback.iter().fold(home.clone(), |at, part| at.join(part))
                        })
                    })
            };
            // mise's own defaults per platform. UNIX ONLY, because Windows keeps
            // all three under `%LOCALAPPDATA%\mise` and a `HOME`-relative guess
            // would pin a directory mise never reads — an empty tree, which is the
            // defect this exists to remove.
            let cache: &[&str] = if cfg!(target_os = "macos") {
                &["Library", "Caches", "mise"]
            } else {
                &[".cache", "mise"]
            };
            if cfg!(windows) {
                return Vec::new();
            }
            [
                (
                    "MISE_DATA_DIR",
                    "XDG_DATA_HOME",
                    &[".local", "share", "mise"][..],
                ),
                ("MISE_CACHE_DIR", "XDG_CACHE_HOME", cache),
                (
                    "MISE_STATE_DIR",
                    "XDG_STATE_HOME",
                    &[".local", "state", "mise"][..],
                ),
            ]
            .into_iter()
            .filter_map(|(own, xdg, fallback)| resolve(own, xdg, fallback).map(|dir| (own, dir)))
            .collect()
        });
    &DIRS
}

/// [`mise_dirs`] pinned on `command`, and CI's two auto-install settings with them.
///
/// THE SETTINGS ARE THE BAN. `.github/workflows/ci.yml` sets both workflow-wide,
/// so a case reaching a mise with a missing tool fails there naming the tool; left
/// at mise's default here, the same case silently installs for twenty seconds on
/// a developer's machine and nowhere else. The harness now answers the way CI
/// does, so a cold mise is a named failure in both places rather than a cost in one.
fn pin_mise(command: &mut Command) {
    // cargo-mutants never mutates `tests/`, so this loop's guard is a case:
    // `primitives::a_redirected_state_root_leaves_mises_installs_where_they_are`
    // fails when it is skipped (CLOUD-2021, measured on CLOUD-2917).
    for (name, dir) in mise_dirs() {
        command.env(name, dir);
    }
    for (name, value) in mise_bans() {
        command.env(name, value);
    }
}

/// CI's two auto-install settings and the walk ceiling [`pin_mise`] sets,
/// without the install tree: what a case that states its own pins (or none)
/// carries, so a mise it reaches fails fast on a missing tool instead of
/// installing it (18 Dec: a hook case's `mise run -q mcp:guard` under the
/// scratch home installed rust and node until its 5 s timeout, three times).
///
/// A FIXTURE RESOLVES ITS OWN MANIFEST AND NO OTHER (CLOUD-2176). Every
/// `Fixture` is created under `CARGO_TARGET_TMPDIR`, which sits inside this
/// checkout, and mise walks up from its cwd: without the ceiling, a fixture
/// config naming `mise run <task>` runs THIS checkout's task of that name.
/// Measured on CLOUD-2173: one `SessionStart` in a fixture ran every
/// `session:*` task against the host, 200 processes and 78s. A case run over
/// the real repository has its manifest in its own cwd, below no ceiling.
/// Its guard, for the reason above:
/// `harness_isolation::every_spawn_stops_mises_walk_at_the_fixture_root`.
fn mise_bans() -> [(&'static str, std::ffi::OsString); 3] {
    [
        ("MISE_TASK_RUN_AUTO_INSTALL", "false".into()),
        ("MISE_EXEC_AUTO_INSTALL", "false".into()),
        ("MISE_CEILING_PATHS", target_tmp().into()),
    ]
}

/// The mise data dir [`batten`] pins, for the case asserting a state redirect
/// leaves it alone.
#[must_use]
pub(crate) fn pinned_mise_data_dir() -> Option<&'static Path> {
    mise_dirs()
        .iter()
        .find(|(name, _)| *name == "MISE_DATA_DIR")
        .map(|(_, dir)| dir.as_path())
}

/// The state root a suite whose subject is the REAL repository must run under.
///
/// `[tasks.<name>]`'s `run` body from the committed `mise.toml`, `{% raw %}`
/// fences stripped — the bytes mise hands bash.
///
/// One reader for every task-body tier, so a suite asserts the committed task
/// rather than a copy of it.
#[must_use]
pub(crate) fn task_body(name: &str) -> String {
    let manifest = batten::fsio::stream::source_text(at_root("mise.toml")).expect("the manifest");
    let parsed: toml::Value = toml::from_str(&manifest).expect("mise.toml parses as TOML");
    // A `run` ARRAY is a body too (CLOUD-843): mise runs its entries in order, so
    // the text a tier reads is those entries, one per line — the shape the
    // retired shell bodies took when they became argv.
    let run = &parsed["tasks"][name]["run"];
    let body = match run.as_array() {
        Some(steps) => steps
            .iter()
            .filter_map(toml::Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        None => run
            .as_str()
            .unwrap_or_else(|| panic!("[tasks.{name}] declares a run body"))
            .to_owned(),
    };
    rendered(
        &body
            .lines()
            .filter(|line| !line.contains("{% raw %}") && !line.contains("{% endraw %}"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// `[env].<name>` from the committed `mise.toml` — the one declaration a task
/// body and its tier both read, so a tier never restates a shared name.
pub(crate) fn task_env(name: &str) -> String {
    let manifest = batten::fsio::stream::source_text(at_root("mise.toml")).expect("the manifest");
    let parsed: toml::Value = toml::from_str(&manifest).expect("mise.toml parses as TOML");
    parsed["env"][name]
        .as_str()
        .unwrap_or_else(|| panic!("[env] declares {name}"))
        .to_owned()
}

/// `bash -c <body>` in `dir`, with `dir/bin` first on `PATH` for the stubs a
/// tier plants there.
#[must_use]
pub(crate) fn task_bash(dir: &Path, body: &str) -> Batten {
    let inherited = ambient_path();
    let path = std::env::join_paths(
        std::iter::once(dir.join("bin")).chain(std::env::split_paths(&inherited)),
    )
    .expect("a PATH entry carries no separator");
    // THE SHELL IS THE SUBJECT: a tier's body is a mise task, and mise runs a
    // task's body under the bash it declares, so the body is run as declared.
    let mut command = batten_ambient::process::declared("bash");
    command
        .args(["-c", body])
        .current_dir(dir)
        .env("PATH", path)
        // A body that reaches the engine writes the case's own state root, as
        // [`batten`] does (CLOUD-2059) — and so keeps mise's installs pinned,
        // which the XDG redirect would otherwise move ([`pin_mise`]).
        .envs(batten::testing::state_pins(scratch_state_root()));
    pin_mise(&mut command);
    pin_home(&mut command);
    // NO SUITE VARIABLE THE CASE ITSELF INHERITED (U1): a body that runs
    // nextest over a fixture read the sweep's `NEXTEST_PROFILE` and asked the
    // fixture for a profile it has none of. The sweep's own spawns remove the
    // same set ([`batten::mutate::suite_scrubbed`]).
    for name in case_scrubbed() {
        command.env_remove(name);
    }
    for key in batten::mutate::suite_scrubbed(
        batten_ambient::host::vars_os().filter_map(|(key, _)| key.into_string().ok()),
        &[],
    ) {
        command.env_remove(key);
    }
    // THE BINARY'S DOOR GUARDS THIS ONE TOO (review of #1089). A task body runs
    // the engine through `PATH` from wherever the command stands WHEN IT SPAWNS,
    // so a fixture that is no repository of its own falls through to this
    // checkout here exactly as it would there. Returned as a `Batten`, the check
    // reads the final directory — a caller's later `current_dir` included.
    Batten::spawning(command)
}

/// `[tasks.<task>]` ready to run in `dir` under [`batten`]'s scrubbed
/// environment, for a tier that sets its own readings before running it.
pub(crate) fn task_command(dir: &Path, task: &str) -> Batten {
    let mut command = task_bash(dir, &task_body(task));
    scrub(&mut command, dir);
    command
}

/// `mise run -q <task>` in `dir` against THIS repository's manifest, with
/// `input` on stdin, under [`task_command`]'s environment — for a task whose
/// `run` is an argv array, which has no single body for [`task_body`] to read.
///
/// `MISE_CONFIG_FILE` names the committed manifest so the task resolved is the
/// one under test, and a task declaring `dir = "{{cwd}}"` then runs in `dir`,
/// the fixture — the same seam `board-sweep` composes its gates through. The
/// manifest's `vars.batten` reads `BATTEN_BIN`, which [`batten`] sets to the
/// binary under test, so the task never builds whatever workspace cargo finds.
/// `env` is set last, for the variables a task's own vars read.
///
/// # `MISE_CEILING_PATHS` is what makes `MISE_CONFIG_FILE` the ONLY manifest
///
/// mise still walks up from the working directory and a manifest it finds there
/// OUTRANKS the named one for a task of the same name. A fixture lives under
/// `CARGO_TARGET_TMPDIR`, and with a shared `CARGO_TARGET_DIR` that is inside
/// ANOTHER checkout, whose tasks then answer. Measured 2026-09-29: from
/// `<checkout>/target/tmp/<x>`, `mise run -n done-check` with
/// `MISE_CONFIG_FILE` naming a worktree's manifest printed the parent checkout's
/// `done-check`; with the ceiling at the fixture it printed the worktree's.
#[must_use]
pub(crate) fn mise_task(dir: &Path, task: &str, env: &[(&str, &str)], input: &str) -> Output {
    let mut command = task_bash(dir, &format!("mise run -q {task}"));
    scrub(&mut command, dir);
    command.env("MISE_CONFIG_FILE", at_root("mise.toml"));
    command.env("MISE_CEILING_PATHS", dir);
    command.envs(env.iter().copied());
    stdin_run(&mut command, dir, &[], input)
}

/// Put [`batten`]'s scrubbed environment on a [`task_bash`] command, with the
/// stubs in `dir/bin` and then the engine under test first on `PATH`. It
/// configures the caller's command rather than returning one, so the spawn stays
/// with [`task_bash`], the factory that names it (`policy/spawn-factory.rego`).
fn scrub(command: &mut std::process::Command, dir: &Path) {
    let template = batten();
    for (name, value) in template.get_envs() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    // The stubs stay first even when the template carries a `PATH` of its own.
    let base = template
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(std::ffi::OsStr::to_os_string))
        .or_else(|| batten_ambient::host::var("PATH").map(std::ffi::OsString::from))
        .unwrap_or_default();
    // The engine under test follows the stubs, ahead of any installed release.
    let engine = Path::new(batten_exe()).parent().map(Path::to_path_buf);
    let path = std::env::join_paths(
        std::iter::once(dir.join("bin"))
            .chain(engine)
            .chain(std::env::split_paths(&base)),
    )
    .expect("a PATH entry carries no separator");
    command.env("PATH", path);
    // NO WALL CLOCK IN A TASK BODY'S OUTPUT. `mise.toml` sets `task.timings` so
    // a human reading a gate sees each step's cost (CLOUD-1891), and a body that
    // runs a nested `mise run` then prints `Finished in 96.2ms` — which made a
    // byte-stability case compare two clocks and fail on #1036's macOS leg. The
    // environment setting outranks the file, and the report is the human's, never
    // part of the task's output contract.
    command.env("MISE_TASK_TIMINGS", "0");
}

/// Run `[tasks.<task>]` in `dir` the way `mise run <task>` would, with the
/// engine the suite built and [`batten`]'s scrubbed environment, `stdin` piped
/// in — so a developer's shell cannot move a producer's reading.
pub(crate) fn produce(dir: &Path, task: &str, stdin: &str) -> Output {
    use std::process::Stdio;

    task_command(dir, task)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output_with_stdin(stdin)
        .expect("run the producer")
}

/// Whether the committed authority declares the OWNER'S protected-path set.
///
/// The owner switched that gate off until admission statements are adjudicated.
/// Cases asserting the COMMITTED gate refuses hold only while it is declared, and
/// return to force the moment it is; an undeclared set must carry the owner's
/// marker, so a set that silently vanished still reds.
///
/// "Declared" means the owner's classes are in it, not merely that a
/// `protected` line exists: since CLOUD-1078 a narrower set guarding only the
/// asked ledger is live, and reading that line as the owner's gate being on sent
/// four cases to assert `rm .serena/memories/core.md` refuses against a set that
/// does not name it.
#[must_use]
pub(crate) fn committed_protected_declared() -> bool {
    let authority = batten::fsio::stream::source_text(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../batten.toml"),
    )
    .expect("read the committed config");
    let declared = authority
        .lines()
        .any(|line| line.starts_with("protected = [") && line.contains("\"batten.toml\""));
    assert!(
        declared || authority.contains("# DISABLED by the owner."),
        "the committed protected set vanished without the owner's marker"
    );
    declared
}

/// The tool `mise.toml` pins under `name`, resolved the way `mise exec` resolves it.
///
/// A MISSING TOOL IS A FAILURE (CLOUD-2059). Every leg that runs this suite
/// installs what it pins, so a tool that does not resolve is a misprovisioned leg;
/// the three suites that each kept their own copy of this lookup returned `None`
/// there and their cases returned with it, passing over a tool they never ran.
///
/// # Panics
///
/// When `mise` cannot run, or the tool does not resolve to a file.
#[must_use]
pub(crate) fn require_tool(name: &str) -> PathBuf {
    require_bin(name, name)
}

/// Whether a reach run started from this case traces its cases, as the schema
/// asks (`mutate::trace::Host::tracer`): on Linux, with `strace` on `PATH`, and never
/// from a process already traced. A suite run under `step run`'s own tracer — a
/// keyed miss of `test:cargo` on Linux (CLOUD-2784) — is such a process, so
/// every reach it starts records its cases untraced, and each keys on the
/// whole tree. A case whose subject is a traced selection asserts that
/// selection here and the untraced fallback elsewhere, never one of them on
/// every host (CLOUD-2789).
///
/// ONE LANE MUST TAKE THE TRACED BRANCH, and [`TRACED_REQUIRED`] names it:
/// `test:traced`, which `verify` and the `ci` job run outside any `step run`.
/// There an untraceable host is a misprovisioned lane, so this panics rather
/// than answer `false` and let the fallback pass for the selection it stands in
/// for.
///
/// # Panics
///
/// When [`TRACED_REQUIRED`] is set and this process cannot trace its reach runs.
#[must_use]
pub(crate) fn traced() -> bool {
    let traced = cfg!(target_os = "linux")
        && !batten::fsio::stream::source_text("/proc/self/status").is_ok_and(|status| {
            status
                .lines()
                .find_map(|line| line.strip_prefix("TracerPid:"))
                .is_some_and(|pid| pid.trim() != "0")
        })
        && std::env::split_paths(&std::ffi::OsString::from(
            batten_ambient::host::var("PATH").unwrap_or_default(),
        ))
        .any(|dir| dir.join("strace").is_file());
    assert!(
        traced || batten_ambient::host::var(TRACED_REQUIRED).is_none(),
        "`{TRACED_REQUIRED}` is set, so this lane must trace: Linux, `strace` on PATH, \
         and no tracer already attached (run it outside `step run`)"
    );
    traced
}

/// Set by `test:traced` (mise.toml): the lane whose cases must take their
/// traced branch ([`traced`]), so the selection they assert is judged somewhere.
pub(crate) const TRACED_REQUIRED: &str = "BATTEN_TEST_TRACED_REQUIRED";

/// [`require_tool`] for a pinned tool whose program has another name: `tool` is
/// the `[tools]` entry's last segment, `bin` the program it provides.
///
/// THE CALL IS THE DECLARATION (CLOUD-2388). `ci_tools.rs` reads the first
/// argument of every `require_tool`/`require_bin` call as a tool the suite needs
/// and holds every workflow job that runs the suite to installing it, so a case
/// that spawns a pinned tool any other way states a requirement no gate sees.
/// `tool` is that declaration only; `bin` is what resolves.
///
/// # Panics
///
/// When `mise` cannot run, or `bin` does not resolve to a file.
#[must_use]
pub(crate) fn require_bin(tool: &str, bin: &str) -> PathBuf {
    let output = batten_ambient::process::command(&batten_ambient::process::Program::Mise)
        .args(["which", bin])
        .current_dir(at_root("."))
        .streamed_output()
        .expect("run `mise which`");
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    assert!(
        output.status.success() && path.is_file(),
        "`{bin}` (`{tool}`) is provisioned by mise.toml on every leg that runs this suite: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    path
}

/// The `--ca-certificates` selection a `pkl` spawn carries, given the two
/// candidates: `batten_ca` (`BATTEN_CA_BUNDLE`) when it names a file, else
/// `ssl_cert` (`SSL_CERT_FILE`) when it names a file, else nothing.
///
/// THE SAME RULE AS `mise.toml`'s `vars.pkl_ca`, WHICH OWNS IT (CLOUD-2409):
/// the flag REPLACES pkl's roots, so a set-but-missing bundle, or a set-but-empty
/// one, is never passed. Pure over its arguments, so `pkl_ca.rs` covers it
/// without mutating the process environment parallel cases read (CLOUD-2841).
#[must_use]
pub(crate) fn pkl_ca_selection(
    batten_ca: Option<std::ffi::OsString>,
    ssl_cert: Option<std::ffi::OsString>,
) -> Vec<std::ffi::OsString> {
    [batten_ca, ssl_cert]
        .into_iter()
        .flatten()
        .find(|bundle| Path::new(bundle).is_file())
        .map_or_default(|bundle| vec!["--ca-certificates".into(), bundle])
}

/// `pkl eval`, with the CA selection already applied: THE ONE WAY THIS SUITE
/// SPAWNS `pkl` (CLOUD-2841). A case that spawns bare `pkl` in a
/// TLS-intercepting sandbox fails the handshake on a cold cache and reads a
/// could-not-fetch as its verdict; one helper means no spawn can forget the
/// flag, and `pkl_ca.rs`'s census holds every other test file to it.
#[must_use]
pub(crate) fn pkl_command() -> Command {
    let mut command = batten_ambient::process::declared(require_tool("pkl"));
    command.args(pkl_argv(
        batten_ambient::host::var("BATTEN_CA_BUNDLE").map(std::ffi::OsString::from),
        batten_ambient::host::var("SSL_CERT_FILE").map(std::ffi::OsString::from),
    ));
    command
}

/// [`pkl_command`]'s argv over explicit CA candidates rather than the
/// environment: `eval`, then [`pkl_ca_selection`]'s flag.
///
/// AN ARGV, NOT A SPAWN, so `pkl_ca.rs` can show the selection rides on a
/// runner whose environment sets neither variable (CLOUD-2917) without a
/// second function returning `Command`, which `spawn bind loose` refuses.
#[must_use]
pub(crate) fn pkl_argv(
    batten_ca: Option<std::ffi::OsString>,
    ssl_cert: Option<std::ffi::OsString>,
) -> Vec<std::ffi::OsString> {
    let mut argv = vec![std::ffi::OsString::from("eval")];
    argv.extend(pkl_ca_selection(batten_ca, ssl_cert));
    argv
}

/// The `pipeline` row this repository retired (CLOUD-2698), byte for byte as it
/// was committed.
///
/// The ROW is gone from `batten.toml` by owner ruling; the `pipeline` kind and
/// the `tool run loose` class it raised stay in the engine, because a consumer
/// may still declare one. So the suites that exercise that kind and the refusal
/// machinery over it carry the row as a fixture instead of borrowing it from
/// the repository's policy.
pub(crate) const SUBSTITUTION_ROW: &str = "
[[rule]]
id = \"tool select other\"
kind = \"pipeline\"
scope = \"mediated_call\"
severity = \"deny\"
substitutes = [\"cat\", \"head\", \"tail\", \"sed:-n\", \"grep\", \"rg\", \"find\", \"ls\", \"wc\"]
reason = \"Use the structured surface this session offers: a range of one file, a pattern across the tree, paths by glob, or what a name resolves to; `rules/scanning.md` picks between them. After a pipe these utilities are allowed.\"
";

/// [`committed_fixture_with_protected`], plus [`SUBSTITUTION_ROW`]: this
/// repository's rows with the retired substitution row declared, so the
/// `pipeline` kind stays under test (CLOUD-2698).
#[must_use]
pub(crate) fn committed_fixture_with_substitution(name: &str) -> PathBuf {
    let dir = committed_fixture_with_protected(name);
    let path = dir.join("batten.toml");
    let mut config = batten::fsio::stream::source_text(&path).expect("read the fixture config");
    config.push_str(SUBSTITUTION_ROW);
    std::fs::write(&path, config).expect("write the fixture config");
    recommit_all(&dir, "declare the substitution row");
    dir
}

/// Commit every file present in `dir` over `HEAD`, in process (CLOUD-2904):
/// `git add -A` + `git commit` with no fork, by the walk [`Fixture::base_commit`]
/// commits with.
pub(crate) fn recommit_all(dir: &Path, message: &str) {
    let mut paths = Vec::new();
    worktree_files(dir, dir, &mut paths);
    batten::gitwrite::commit_paths(dir, &paths, message).expect("commit in process");
}

/// A fixture carrying the committed `batten.toml` and policy modules, with the
/// protected-path set DECLARED — the engine's protected-path mechanism under
/// this repository's own rows, independent of whether the owner has the
/// committed gate switched on.
#[must_use]
pub(crate) fn committed_fixture_with_protected(name: &str) -> PathBuf {
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let config = protected_config();
    let dir = Fixture::new(name)
        .config(&config)
        .git()
        .base_commit()
        .build();
    let modules = dir.join("policy");
    std::fs::create_dir_all(&modules).expect("the fixture's policy directory is creatable");
    for entry in std::fs::read_dir(committed.join("policy")).expect("read committed policy") {
        let path = entry.expect("a policy entry").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "rego")
        {
            std::fs::copy(&path, modules.join(path.file_name().expect("a file name")))
                .expect("copy a policy module");
        }
    }
    dir
}

/// The committed config with the owner's protected set declared and the pin
/// naming the build under test: [`committed_fixture_with_protected`]'s
/// config, as text, for an in-process decision over it.
pub(crate) fn protected_config() -> String {
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let authority = batten::fsio::stream::source_text(committed.join("batten.toml"))
        .expect("read the committed config");
    // The owner's three classes, UNIONED into whatever set is declared rather
    // than injected only when none is. Since CLOUD-1078 a narrower set is live —
    // just the asked ledger — and reading "a set is declared" as "the owner's
    // set is on" left this fixture guarding the ledger alone, so every
    // `.serena/memories` case here turned green-for-the-wrong-reason red.
    let owners = [".serena/memories/**", "batten.toml", ".github/workflows/**"];
    let config = if authority
        .lines()
        .any(|line| line.starts_with("protected = ["))
    {
        let line = authority
            .lines()
            .find(|line| line.starts_with("protected = ["))
            .expect("the declared set's line")
            .to_owned();
        let declared: toml::Value =
            toml::from_str(&line).expect("the declared set is one TOML key");
        let mut entries: Vec<String> = declared["protected"]
            .as_array()
            .expect("an array")
            .iter()
            .filter_map(|entry| entry.as_str().map(str::to_owned))
            .collect();
        for owner in owners {
            if !entries.iter().any(|entry| entry == owner) {
                entries.push(owner.to_owned());
            }
        }
        let quoted: Vec<String> = entries.iter().map(|entry| format!("\"{entry}\"")).collect();
        authority.replacen(&line, &format!("protected = [{}]", quoted.join(", ")), 1)
    } else {
        authority.replacen(
            "must_land_on = \"origin/main\"\n",
            "must_land_on = \"origin/main\"\nprotected = [\".serena/memories/**\", \
             \"batten.toml\", \".github/workflows/**\"]\n",
            1,
        )
    };
    // THE PIN NAMES THE BUILD UNDER TEST (CLOUD-2903). The committed row pins a
    // published release, and a test build is a dev pre-release run outside its
    // tree here, so it answers that pin with nothing and every case would meet
    // the pin's follow instead of the rows it means to judge.
    match batten::engine::declared(&config).and_then(|pin| pin.release) {
        Some(release) => config.replacen(
            &format!("engine = {{ release = \"{release}\" }}"),
            &format!("engine = {{ release = \"{}\" }}", batten::engine::release()),
            1,
        ),
        None => config,
    }
}

/// **A THIRD SUPPRESSION CHANNEL, AND THE ONE NEITHER SCRUB IN [`batten`] CAN
/// SEE.** That function removes every `BATTEN_` variable the surface declares and
/// every bypass name beside it, and both of those are walks over ENVIRONMENT
/// VARIABLES. An **admission** is not one: CLOUD-1051 retired
/// `BATTEN_FILED_HERE_BYPASS` and its siblings precisely so that suppressing a
/// refusal would cost a signed record in the state store rather than a knowable
/// string anyone could export. So the channel that replaced the scrubbed ones is
/// unreachable from the scrub by construction — the same shape as `BATTEN_BIN`,
/// and for the same reason.
///
/// **Measured 2026-09-02, and it is a false green in the unsafe direction.** A
/// spent admission for `batten.toml` in the DEVELOPER'S OWN store turned
/// `cli.rs::the_committed_protected_paths_fire_on_a_mutating_verb` green-side:
/// `mv batten.toml elsewhere.toml` answered exit `0` where the case demands `2`,
/// and the case reported that the committed protected-path policy refuses a
/// write while a record on that machine was admitting it.
///
/// **THE DEFAULT IN [`batten`] SINCE CLOUD-2059.** It was first applied only by
/// the suites whose subject is the committed configuration, because a fixture
/// suite reading a record back IN-PROCESS — `admission.rs`'s
/// `a_correctly_answered_override_completes_end_to_end` — resolved the root from
/// the PARENT's environment and missed what the redirected child filed. The fix
/// was to contain the parent too: resolving this root also points the process's
/// own state at it (`batten::testing::contain_state`), so the case and its
/// children read one store and neither writes the developer's.
///
/// **Per PROCESS**, because nextest runs each case in its own process: state one
/// spawn writes is still there for the next spawn in the same case, and no case
/// can reach another's. Under `target/`, so `cargo clean` collects it, and
/// resolved once so the directory is created on the first use rather than every.
pub(crate) fn scratch_state_root() -> &'static Path {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = target_tmp().join(format!("state-{}", std::process::id()));
        // WIPED FIRST, LIKE EVERY SCRATCH PATH: pid_max is 32768 here and a run
        // spawns more processes than that, so this name is a dead process's.
        // Inherited, it kept that process's store AND its old mtime, so the disk
        // collector dated a live root stale and removed it between a spend and
        // the hook that read it (bypass_scrub, a mutation baseline).
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create the scratch state root");
        // THIS process's own library calls resolve the same root its children
        // are pinned to, so a case that spawns and calls in-process reads one
        // store, and neither half writes the developer's.
        batten::testing::contain_state(&dir);
        dir
    })
}

/// The state ROOTS a command has been pointed at, as `(name, value)` pairs.
///
/// Here rather than in the asserting suite because this module is the one place
/// the variables may be named at all —
/// `primitives::no_suite_sets_the_state_dir_variables_itself` enforces exactly
/// that, and it is right to: CLOUD-619's defect was fourteen copies of the name,
/// one of which was POSIX-only and redirected nothing on Windows. A suite
/// checking the redirect must therefore ask this module rather than re-type the
/// names, or it becomes the fifteenth copy while asserting that there are none.
///
/// SPELLED HERE, NOT READ FROM `batten::testing::state_pins`, and that is the
/// one copy that must stay a copy: this is the oracle the door is checked
/// against, and an oracle that read the door's own list would agree with any pin
/// that dropped a name.
///
/// `LOCALAPPDATA` is deliberately absent: [`state_dir`] points it at a `cache`
/// subdirectory rather than at the root, so including it would make a caller
/// compare two different things under one name.
#[must_use]
pub(crate) fn state_roots(command: &Command) -> Vec<(String, PathBuf)> {
    command
        .get_envs()
        .filter_map(|(name, value)| {
            let name = name.to_str()?.to_owned();
            (name == "XDG_DATA_HOME" || name == "APPDATA")
                .then(|| Some((name, PathBuf::from(value?))))?
        })
        .collect()
}

/// Run `batten` with `args` in `place`, under the environment [`batten`] gives.
#[must_use]
pub(crate) fn run(place: impl Stands, args: &[&str]) -> Output {
    place
        .start(in_process())
        .args(args)
        .streamed_output()
        .expect("run batten")
}

/// Point Batten's OS data directory at `home`, on **every** platform.
///
/// A third hermeticity behaviour, in the module whose header already names the
/// other two — and it arrived the same way they did, as a per-suite copy that
/// was right about one platform (CLOUD-113's Windows job found it).
///
/// Suites redirect state by exporting `XDG_DATA_HOME`, which is the whole of the
/// answer on Linux and macOS and none of it on Windows: [`state_root`] resolves
/// through `etcetera`, whose Windows strategy reads `%APPDATA%` and has never
/// heard of the XDG variable. So on Windows a suite that "redirected" its state
/// wrote to the **real user's** roaming profile, and only the one test that
/// reads a record back off disk ever noticed — everything else passed while
/// polluting.
///
/// `<home>/data` for both, so the resolved root is the same
/// `<home>/data/batten` path a reader can then assert against without asking
/// which platform it is on. `LOCALAPPDATA` is set too: it is a different known
/// folder from `APPDATA`, and leaving it ambient would let a cache escape the
/// fixture even once the data dir is contained.
///
/// [`state_root`]: ../../src/state.rs
pub(crate) fn state_home<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    at_home(state_dir(command, &home.join("data")), home)
}

/// Point the child's HOME DIRECTORY at `home`, on **every** platform.
///
/// The fourth hermeticity behaviour, and the same defect as [`state_home`]'s one
/// axis over — a redirect spelled for POSIX and inert on Windows. `HOME` alone
/// is the whole answer on Linux and macOS and none of it on Windows:
/// `etcetera::home_dir()` wraps `std::env::home_dir()`, which reads
/// `USERPROFILE` there. So a suite that "overrode" its home read the **real
/// user's** profile, and only the cases asserting a positive count noticed —
/// the ones asserting an absence passed over a home that simply had nothing in
/// it (CLOUD-113's Windows job, again, on `wiring_reclaim.rs`).
///
/// Separate from [`state_home`] because the two answer different questions: that
/// one contains where Batten WRITES its state, this one contains what
/// `home_dir()` RESOLVES TO for a verb whose subject is a file under it. A suite
/// wanting both calls both; `state_home` calls this so no site can have the
/// data dir contained and the home ambient.
pub(crate) fn at_home<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command.envs(batten::testing::home_pins(home))
}

/// [`state_home`] and [`state_dir`] as chainable methods.
///
/// A trait rather than only the free functions above, because the free form does
/// not compose with the builder chains every suite already writes: `Command`'s
/// setters return `&mut Self`, so a helper taking `&mut Command` has to be
/// hoisted out into its own statement and the chain restructured around it. That
/// is a rewrite of fourteen call sites to move three lines, and a rewrite is
/// where a site quietly loses its isolation — which is the very defect
/// (CLOUD-619) this helper exists to prevent.
///
/// As a method it is a drop-in: the three `.env(…)` lines become one
/// `.state_home(…)` and nothing else about the site moves.
pub(crate) trait StateHome {
    /// Point the resolved state root at `<home>/data` on every platform, and the
    /// resolved home directory at `home` on every platform.
    fn state_home(&mut self, home: &Path) -> &mut Self;
    /// Point the resolved state root at `dir` itself, setting no home.
    fn state_dir(&mut self, dir: &Path) -> &mut Self;
    /// Point the resolved home directory at `home` on every platform, leaving
    /// the state root ambient.
    fn at_home(&mut self, home: &Path) -> &mut Self;
}

impl StateHome for Command {
    fn state_home(&mut self, home: &Path) -> &mut Self {
        state_home(self, home)
    }

    fn state_dir(&mut self, dir: &Path) -> &mut Self {
        state_dir(self, dir)
    }

    fn at_home(&mut self, home: &Path) -> &mut Self {
        at_home(self, home)
    }
}

/// [`state_home`] for a suite whose state root is a directory it names outright,
/// rather than `<home>/data`.
///
/// `config_epoch`'s fixtures point the data dir at the home itself, so the
/// `/data` join `state_home` performs would send them somewhere nothing writes.
/// Split rather than parameterised with a flag: both callers then say which
/// directory they mean, and neither has to know what the other assumed.
///
/// `HOME` is deliberately NOT set here — it is a fact about the user, not about
/// where state goes, and a helper that set it would be answering a question its
/// caller did not ask. [`state_home`] sets it because a home is exactly what it
/// takes.
pub(crate) fn state_dir<'a>(command: &'a mut Command, dir: &Path) -> &'a mut Command {
    command
        .envs(batten::testing::state_pins(dir))
        .env("LOCALAPPDATA", dir.join("cache"))
}

/// Run `batten` with `args` in `dir`, feeding `input` on stdin.
///
/// Here rather than per-suite for this module's founding reason: `defects add`
/// and `design audit` both read a JSONL stream on stdin, and two copies of a
/// spawn-and-pipe helper are two places the environment scrubbing can drift out
/// of agreement with [`batten`].
/// Record the OWNER's yes to overriding `rule`'s `verdict` on `subject`'s
/// path in `dir`'s asked ledger, the line the host's question hook appends
/// (CLOUD-2926). An owner-only override spends only with one, recorded no
/// earlier than the admission was issued, so a case calls this between its
/// `override request` and its `override spend`.
pub(crate) fn owner_admits(dir: &Path, rule: &str, verdict: &str, subject: &str) {
    use std::io::Write as _;
    let path = subject
        .split(|c: char| c.is_whitespace() || c == ',')
        .next()
        .unwrap_or(subject);
    let at = batten_ambient::clock::real::wall()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let entry = batten_facts::json::json!({
        "question": format!("Override `{rule}` (verdict `{verdict}`) for {path}?"),
        "options": [
            {"label": "Admit the edit", "description": "Override and make the edit."},
            {"label": "Refuse", "description": "Leave it alone."},
        ],
        "answer": "Admit the edit",
        "at": at,
    });
    let ledger = dir.join(".batten/asked.jsonl");
    std::fs::create_dir_all(ledger.parent().expect("the ledger has a parent"))
        .expect("the ledger directory");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&ledger)
        .expect("the ledger opens");
    writeln!(file, "{entry}").expect("the ledger line");
}

/// `batten` run in process over `dir`, `input` scoped as its stdin.
///
/// IN PROCESS SINCE EVERY VERB TAKES ITS STDIN AS A VALUE (#1276): `record`,
/// `lint` and `doctor` read [`batten::input::Input`], and `clippy.toml` bans
/// every other spelling of the three streams. The stdin scenario of the
/// `in_process` contract case holds this alike with a piped spawn.
#[must_use]
pub(crate) fn run_with_stdin(dir: &Path, args: &[&str], input: &str) -> Output {
    in_process()
        .args(args)
        .current_dir(dir)
        .stdin_text(input)
        .output()
        .expect("an in-process run answers")
}

/// One post-tool event, as the host sends it, through the hook in `dir`.
pub(crate) fn post_tool(
    dir: &Path,
    tool: &str,
    input: &batten_facts::json::Value,
    response: &batten_facts::json::Value,
) {
    let envelope = batten_facts::json::json!({
        "hook_event_name": "PostToolUse",
        "tool_name": tool,
        "tool_input": input,
        "tool_response": response,
    });
    // In process (CLOUD-2904): the verb's decision, not a spawn per event.
    let output = adjudicate_output(dir, &["--harness", "exit-code"], &envelope.to_string());
    assert_eq!(output.status.code(), Some(0), "the post-tool hook ran");
}

/// A skill dispatch, answered as the live host answers it: prose, not JSON.
pub(crate) fn dispatch_skill(dir: &Path, skill: &str) {
    dispatch_skill_with(dir, skill, None);
}

/// [`dispatch_skill`], with the `args` the skill was invoked with.
pub(crate) fn dispatch_skill_with(dir: &Path, skill: &str, args: Option<&str>) {
    let mut input = batten_facts::json::json!({"skill": skill});
    if let Some(args) = args {
        input["args"] = batten_facts::json::json!(args);
    }
    post_tool(
        dir,
        "Skill",
        &input,
        &batten_facts::json::json!(format!("Launching skill: {skill}")),
    );
}

/// The authority minus its `session-start` handler rows.
///
/// A CASE THAT SENDS A REAL `SessionStart` over the committed authority runs this
/// repository's own session setup from the fixture: a toolchain install, a
/// release build and a target prune that deletes the scratch directory the
/// fixture lives in. Measured: five minutes, then a spawn into a directory that
/// no longer existed. What such a case judges is the engine's lifecycle, not a
/// handler's, so the rows are dropped rather than run.
pub(crate) fn without_session_handlers(config: &str) -> String {
    let mut out = String::with_capacity(config.len());
    let mut block: Vec<&str> = Vec::new();
    let flush = |block: &mut Vec<&str>, out: &mut String| {
        let session = block.first() == Some(&"[[hook.handler]]")
            && block
                .iter()
                .any(|line| line.trim() == "on = \"session-start\"");
        if !session {
            for line in block.iter() {
                out.push_str(line);
                out.push('\n');
            }
        }
        block.clear();
    };
    for line in config.lines() {
        if line.starts_with('[') {
            flush(&mut block, &mut out);
        }
        block.push(line);
    }
    flush(&mut block, &mut out);
    out
}

/// A home whose `.claude.json` declares a `serena` server, so the
/// `claude-code-local` MCP source resolves it (CLOUD-2229): the memories row is
/// refused only where its read route can be taken.
///
/// ONE PER PROCESS, written once, and READ-ONLY to every case: it is not a
/// scratch directory any case owns, so it lives outside `scratch` (whose names
/// are per case) under this process's own temporary name.
pub(crate) fn serena_home() -> PathBuf {
    static HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let home =
            std::env::temp_dir().join(format!("batten-it-serena-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).expect("create the serena home");
        std::fs::write(
            home.join(".claude.json"),
            r#"{"mcpServers":{"serena":{"url":"http://127.0.0.1:9/mcp"}}}"#,
        )
        .expect("write the home's MCP wiring");
        home
    })
    .clone()
}

/// Run `command` in `dir` with `args`, writing `input` to its stdin and closing
/// it, and capture its output. Refuses a fall-through BEFORE the spawn, since it
/// runs below `Batten`'s own methods.
#[must_use]
pub(crate) fn stdin_run(command: &mut Batten, dir: &Path, args: &[&str], input: &str) -> Output {
    use std::io::Write as _;
    use std::process::Stdio;

    // AN IN-PROCESS DOOR RUNS THE LIBRARY with `input` scoped as its stdin
    // (CLOUD-2904): only `spawned_batten()` and a task body pipe a real child.
    if command.2 {
        command.args(args).current_dir(dir);
        return command
            .in_process_with(Some(input))
            .expect("an in-process run answers");
    }
    let command = &mut command.0;

    // BEFORE THE SPAWN, for the reason `Batten::output` checks first (review of
    // #1089): this takes the command as `&mut Command`, so it spawns below the
    // wrapper's own methods, and only the drop check would see a fall-through —
    // after the child had already run. `dir` is the directory set just below.
    refuse_fall_through_at(dir);
    refuse_in_checkout(dir);
    let mut child = command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn batten");
    // A CHILD THAT EXITS BEFORE READING STDIN IS A LEGITIMATE OUTCOME, so a
    // closed pipe is not a failure. Several cases assert exactly that shape —
    // `config_in_directory`'s
    // `a_named_directory_with_no_authority_is_could_not_look_never_defaults`
    // reports and exits without ever consuming stdin — and the parent then writes
    // into a pipe nobody holds open, which is `BrokenPipe`.
    //
    // Requiring the write to succeed is a stronger claim than any case makes: the
    // verdict under test is the child's exit code and output, which
    // `wait_with_output` still collects either way. Any other error still fails,
    // so this narrows the assertion rather than removing it.
    //
    // Timing-dependent, which is why it survived until now: measured red once
    // inside a full `test:cargo` with 2100 tests in flight, and green on six
    // consecutive runs of that target alone. Under load the child wins the race.
    let mut stdin = child.stdin.take().expect("stdin is piped");
    if let Err(error) = stdin.write_all(input.as_bytes()) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe,
            "write stdin: {error:?}"
        );
    }
    drop(stdin);
    finished(child).expect("wait for batten")
}

/// A fixture's child to its exit: its stdin already written and closed by the
/// caller, both outputs collected together. TEST-ONLY: the library's children
/// run on a completion runtime (`batten::capture::drive`), but a fixture's is a
/// std child whose pipes compio cannot adopt (its adopting constructor is
/// private), so they are drained here: on unix by ONE `poll` loop over both
/// pipes on the calling thread, never a thread per pipe (CLOUD-3135).
///
/// # Errors
///
/// A pipe that cannot be read, or a child that cannot be waited for.
pub(crate) fn finished(mut child: std::process::Child) -> std::io::Result<Output> {
    // STDIN CLOSES FIRST, as `Child::wait_with_output` closed it: a child that
    // reads its stdin to the end otherwise waits on a pipe nobody will close,
    // and every `checks_green` case timed out at 11 s.
    drop(child.stdin.take());
    let (stdout, stderr) = drain_both(child.stdout.take(), child.stderr.take())?;
    let status = child.wait()?;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Both pipes read to their ends at once, so neither fills while the other is
/// waited on: [`batten::capture::interleave`], the one reader of a child's two
/// streams. A pipe the child was not given reads as an empty one.
fn drain_both(
    stdout: Option<std::process::ChildStdout>,
    stderr: Option<std::process::ChildStderr>,
) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let log = batten::capture::interleave(piped(stdout)?, piped(stderr)?, |_, _| false)?;
    Ok((
        log.of(batten::capture::Stream::Stdout),
        log.of(batten::capture::Stream::Stderr),
    ))
}

/// A child's pipe as a [`std::io::PipeReader`], through its OS handle, or an
/// already-closed one for a pipe it was not given.
fn piped<P>(pipe: Option<P>) -> std::io::Result<std::io::PipeReader>
where
    Handle: From<P>,
{
    match pipe {
        Some(pipe) => Ok(std::io::PipeReader::from(Handle::from(pipe))),
        None => std::io::pipe().map(|(read, _closed)| read),
    }
}

/// The OS handle a child's pipe and a [`std::io::PipeReader`] share.
#[cfg(unix)]
type Handle = std::os::fd::OwnedFd;
/// The OS handle a child's pipe and a [`std::io::PipeReader`] share.
#[cfg(windows)]
type Handle = std::os::windows::io::OwnedHandle;

/// `output.stdout` as a `String`.
#[must_use]
pub(crate) fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

/// `output.stderr` as a `String`.
#[must_use]
pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr is UTF-8")
}

/// A pid no process can hold.
///
/// `/proc/sys/kernel/pid_max` is exclusive — the kernel never assigns it — so
/// this is a genuine "no such process" rather than a race against whatever
/// happens to be running. A literal high number would eventually collide, and
/// the collision would turn a crashed case green.
#[must_use]
pub(crate) fn unassignable_pid() -> String {
    batten::fsio::stream::source_text("/proc/sys/kernel/pid_max")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map_or_else(|| "4194304".to_owned(), |max| max.to_string())
}

/// `name` qualified by the RUNNING CASE, so a session id a payload sends is
/// that case's own (CLOUD-2789, `session_ids.rs`). A session's home is recorded
/// in the state root by its id, and under plain `cargo test` every case of this
/// binary shares one state root: two cases sending one fixed id were one
/// session, and the later one was judged in the earlier one's repository
/// (ca2f8b3e4).
///
/// The case is the name libtest gives the thread it runs each case on — the
/// case's own path, in process and under nextest alike — so the id is
/// deterministic run to run (no pid: see [`scratch`] for what a per-run value
/// in an identity costs). One case calling this twice with one `name` gets one
/// id back, which is what a case sending a start and then a stop needs.
#[must_use]
pub(crate) fn session_id(name: &str) -> String {
    let current = std::thread::current();
    format!("{name}@{}", current.name().unwrap_or("unnamed"))
}

/// An empty scratch directory under `target/`, wiped first.
///
/// Wiping is unconditional: a fixture that inherits a previous run's files is a
/// fixture whose assertions are about a tree nobody wrote.
///
/// # The path is per RUNNER LANE, not just per case (CLOUD-1164)
///
/// The wipe above is what makes this necessary. `CARGO_TARGET_TMPDIR` is shared
/// by every test binary in the workspace, so two processes running the same case
/// name resolve the same directory — and the second one's `remove_dir_all`
/// deletes the tree the first is mid-case in. The failure surfaces as a
/// `NotFound` on a file the fixture had just written, in a case that passes
/// whenever it is run alone.
///
/// That was unreachable while every gate ran its own shell program: no test
/// binary ran twice at once. CLOUD-1164 retired four of those onto `test:*`
/// tasks the `hk` steps call, and `verify` runs `hooks` (whose `test:cargo`
/// covers the whole workspace) CONCURRENTLY with `ci:quick` (whose steps call
/// the narrow tasks) — so four binaries now genuinely do run twice at once, and
/// nothing about a fixture's own name can tell the two runs apart. Measured on
/// `config_schema`, first in a case this change added and then in one that had
/// been landed for months.
///
/// **The qualifier is scoped to the LANE that needs it, and nowhere else.** A
/// lane alone does not separate these runs: `verify` reaches the hk gate through
/// both `hooks` (`hk check --all`) and `ci:quick` (`--profile '!slow'`), and the
/// narrow steps are untagged, so each narrow TASK runs twice at once as well as
/// beside `test:cargo`. Only a per-invocation qualifier separates two runs of one
/// task, so `$BATTEN_TEST_SCRATCH_LANE` carries the pid with it.
///
/// The default lane takes neither, and that is the point: the ~130 binaries only
/// `test:cargo` runs keep byte-identical paths run to run, and randomness is paid
/// exactly where the collision is.
///
/// A pid on EVERY path did separate them, and it also made every path random per
/// run — which is not free, because the engine fingerprints the worktree path.
/// `journal::merge`
/// concatenates shards in path-sort order, and a store's scan shard is named for
/// that fingerprint while its drain shard is named for a constant; so whether
/// evaluations precede presentations in the merged log was decided by comparing a
/// per-run hash against a fixed one. `emission::assess` scopes an identity's
/// emission budget by log POSITION, so on the losing draw every emission sorted
/// below the window and the flap policy silently stopped suppressing. Measured
/// here (1 of 13 stores drew it) and on the Windows job, as
/// `advisory_drain::an_alternating_rule_tracks_state_truthfully_while_its_emissions_stop_at_the_cap`.
/// The engine half is CLOUD-1252's; a deterministic lane keeps this helper from
/// drawing for it every run.
#[must_use]
pub(crate) fn scratch(name: &str) -> PathBuf {
    make_empty(target_tmp().join(in_lane(name)))
}

/// [`scratch`] as a repository of its own: the one shape a directory the binary
/// runs in may take under [`target_tmp`] (CLOUD-2059), since one without a `.git`
/// resolves to the checkout holding this build and [`Batten`] refuses the spawn.
/// Run options that decide on the program the hook decides on, loaded from the
/// compiled-policy cache the case processes share (CLOUD-2904).
///
/// FOR A CASE THAT ASSERTS VERDICTS: which clause of a committed module fires
/// over which fixture. `rules::run_static` loads with `ModuleChecks::Run`,
/// which re-derives the config-fault checks from source on every load — about
/// a second per case for `policy/ci-parity.rego`, so no such case fits the
/// trophy's budget — and those checks are about the CONFIG, which `verify`'s
/// run over the real checkout makes once. The verdict program is the same on
/// both paths: a checked load compiles the bytecode this one reads.
#[must_use]
pub(crate) fn on_the_cached_program() -> batten::rules::RunOptions<'static> {
    batten::rules::RunOptions {
        half: None,
        keyed_bases: &[],
        spill_bound: batten::capture::DEFAULT_RESULT_MAX_TOKENS,
        checks: batten::policy::ModuleChecks::SkipOnHotPath,
        scope: &batten::rules::Scope::Tree,
        surface: batten::facts::Surface::Check,
        now: None,
    }
}

#[must_use]
pub(crate) fn scratch_repo(name: &str) -> PathBuf {
    Fixture::new(name).build()
}

/// An empty scratch directory **outside** this repository's tree, wiped first.
///
/// For the one fixture shape that cannot live under `target/`: a directory that
/// must not be inside any git repository (see the module doc).
#[must_use]
pub(crate) fn scratch_outside_tree(group: &str, name: &str) -> PathBuf {
    // Under `batten::scratch::root()`, which carries this process's pid as a
    // segment and reaps dead ones, rather than a fixed `<tmp>/<group>/<name>`
    // that two concurrent runs share and nothing ever collects (CLOUD-2059).
    make_empty(batten::scratch::root().join(group).join(in_lane(name)))
}

/// A repository whose mediated policy is adjudicable at all, with `rows`
/// appended to its authority.
///
/// THE `protected` SET AND THE `[[verb]]` ROW ARE LOAD-BEARING AND MATCH NOTHING
/// a gate case runs. `Policy::is_empty` short-circuits `adjudicate` before any
/// gate when a config declares neither, so a fixture without them would allow
/// every call and pass for the wrong reason. `base_commit` commits AND pins
/// `refs/remotes/origin/main` there, so what is committed here is pushed.
pub(crate) fn adjudicable_with(name: &str, rows: &str) -> PathBuf {
    Fixture::new(name)
        .config(&format!(
            "version = 1\n\
             protected = [\"guarded.txt\"]\n\n\
             [[verb]]\n\
             verb = \"rm\"\n\
             effect = \"write\"\n\
             redirect = \"restore it with git\"\n\n\
             {rows}"
        ))
        .file("guarded.txt", "guarded\n")
        .git()
        .base_commit()
        .build()
}

/// A `native` row enabling `gate` at `severity` (CLOUD-2291).
///
/// The id is three words for a fixture loading this repository's own
/// vocabulary, which refuses any other arity; it is the rule id only, so its
/// spelling decides nothing.
pub(crate) fn native_row(gate: &str, severity: &str) -> String {
    let id = match gate {
        "destructive-reset" => "gate guard ahead",
        "singleton" => "gate guard other",
        _ => "gate guard wrong",
    };
    format!(
        "[[rule]]\nid = \"{id}\"\nkind = \"native\"\ngate = \"{gate}\"\n\
         scope = \"mediated_call\"\nseverity = \"{severity}\"\n\
         no_fix_reason = \"the refusal is the gate's own\"\n\n"
    )
}

/// `name` qualified by this runner's lane and invocation, so no two concurrent
/// runs covering one binary resolve the same directory. See [`scratch`] for why
/// that happens and why the pid rides the lane rather than every path.
///
/// Absent or empty is the default lane and adds nothing, which is what keeps the
/// ~130 binaries only `test:cargo` runs on the exact paths they have always had.
///
/// **NO COLLECTOR READS THIS NAME** (CLOUD-1912, CLOUD-2789). A run's scratch
/// is removed whole, by a reaper holding that run's lock ([`target_tmp`]),
/// never by sparing or matching names.
fn in_lane(name: &str) -> String {
    match batten_ambient::host::var("BATTEN_TEST_SCRATCH_LANE") {
        Some(lane) if !lane.is_empty() => format!("{name}.lane-{lane}-{}", std::process::id()),
        _ => name.to_owned(),
    }
}

fn make_empty(dir: PathBuf) -> PathBuf {
    // Every fixture primitive passes here, so a case that builds one is
    // contained before its first library call can resolve the real store.
    let _ = scratch_state_root();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    OwnScratch::made(&dir);
    dir
}

/// Write `contents` to `dir/path`, creating parent directories.
pub(crate) fn write(dir: &Path, path: &str, contents: &str) {
    let full = dir.join(path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).expect("create parent directory");
    }
    fs::write(full, contents).expect("write fixture file");
}

/// Run `git` in `dir`, asserting success.
///
/// Global and system config are blanked so a developer's `commit.gpgsign` or
/// `core.hooksPath` cannot break a fixture, and identity comes through `-c` so
/// the fixture's own `.git/config` stays as bare as a fresh clone's.
/// `git add -A && git commit --allow-empty -m message` in `dir`, IN THIS
/// PROCESS (CLOUD-2904, the testing trophy): one gix handle writes the tree of
/// every worktree file and a commit on `HEAD`, where the pair forked two
/// processes. Deleted files leave the tree, as `add -A` drops them.
pub(crate) fn commit_all(dir: &Path, message: &str) {
    // THROUGH THE GIT FAKE, NEVER THE ENGINE'S WRITER (AU11): a fixture the
    // engine's own `gitwrite` built was read back by the same engine, so a
    // shared misreading passed both. The fake answers `add -A` and `commit`
    // as real git does (`the_git_fake_answers_as_real_git_does`).
    // ITS OWN REPOSITORY, NEVER A PARENT'S: the writer this replaced initialised
    // `dir` when it held no `.git`, and the git fake, like git, walks upward to
    // the nearest one — for a fixture under `target/tmp`, this checkout. A
    // fixture that never called `init_main` is initialised here, as before.
    if !dir.join(".git").exists() {
        init_main(dir);
    }
    git_in(dir, &["add", "-A"]);
    git_in(dir, &["commit", "-q", "--allow-empty", "-m", message]);
}

/// `git init -b main` in `dir`, IN THIS PROCESS (CLOUD-3135), through the git
/// fake (AU11).
pub(crate) fn init_main(dir: &Path) {
    git_in(dir, &["init", "-q", "-b", "main"]);
}

/// `git rev-parse HEAD` in `dir`, IN THIS PROCESS (CLOUD-3135).
pub(crate) fn head(dir: &Path) -> String {
    batten::git::head_commit(&batten_ambient::host::HostEnv::default(), dir)
        .expect("resolve HEAD in process")
}

/// `git update-ref <reference> <rev>` in `dir`, IN THIS PROCESS (CLOUD-3135):
/// `rev` is `HEAD`, a branch name, or a full id.
pub(crate) fn set_ref(dir: &Path, reference: &str, rev: &str) {
    let id = match rev {
        "HEAD" => head(dir),
        id if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) => id.to_owned(),
        branch => batten::git::resolve_ref(
            &batten_ambient::host::HostEnv::default(),
            dir,
            &format!("refs/heads/{branch}"),
        )
        .expect("read the branch")
        .expect("the branch exists"),
    };
    batten::gitwrite::set_ref(
        &batten_ambient::host::HostEnv::default(),
        dir,
        reference,
        &id,
    )
    .expect("set the ref in process");
}

/// `git checkout -b <branch>` in `dir`, IN THIS PROCESS (CLOUD-3135): the
/// branch is made at HEAD and HEAD attached to it, the worktree untouched.
pub(crate) fn branch_here(dir: &Path, branch: &str) {
    use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit};
    let reference = format!("refs/heads/{branch}");
    // AN UNBORN HEAD ONLY MOVES, as `git checkout -b` does on a repository
    // with no commits: there is nothing for the branch to point at yet.
    if batten::git::head_commit(&batten_ambient::host::HostEnv::default(), dir).is_ok() {
        set_ref(dir, &reference, "HEAD");
    }
    let repo = gix::open(dir).expect("open in process");
    repo.edit_reference(RefEdit {
        change: Change::Update {
            log: LogChange::default(),
            expected: PreviousValue::Any,
            new: gix::refs::Target::Symbolic(reference.as_str().try_into().expect("a ref name")),
        },
        name: "HEAD".try_into().expect("HEAD"),
        deref: false,
    })
    .expect("attach HEAD in process");
}

pub(crate) fn git_in(dir: &Path, args: &[&str]) -> String {
    git::run(dir, args)
        .unwrap_or_else(|why| panic!("git {args:?} failed in {}: {why}", dir.display()))
}

/// [`git_in`] for a call whose failure is the answer: `Err` is git's non-zero
/// exit, in process, where a case asserted on a spawned git's status.
pub(crate) fn git_try(dir: &Path, args: &[&str]) -> Result<String, String> {
    git::run(dir, args)
}

/// An origin with `main` and a `feature` one commit ahead of it.
///
/// Lifted from `linear_check.rs` (CLOUD-2589) so `land.rs` drives `land replay`
/// and `land lap` over the same shallow and full clones `land linear` is driven
/// over.
pub(crate) fn feature_origin(dir: &Path) -> PathBuf {
    let origin = dir.join("origin");
    let seed = dir.join("seed");
    let git = |at: &Path, args: &[&str]| {
        git_in(at, args);
    };
    std::fs::create_dir_all(&origin).expect("origin dir");
    std::fs::create_dir_all(&seed).expect("seed dir");
    // Both from the shared template rather than a spawned `git init`. The
    // origin takes pushes to its unborn default branch as a bare one would.
    init_repo(&origin);
    git(&origin, &["config", "receive.denyCurrentBranch", "ignore"]);
    init_repo(&seed);
    git(&seed, &["config", "user.email", "t@example.com"]);
    git(&seed, &["config", "user.name", "t"]);
    git(&seed, &["config", "commit.gpgsign", "false"]);
    git(&seed, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(&seed, &["branch", "-M", "main"]);
    let url = format!("file://{}", origin.display());
    git(&seed, &["push", "-q", &url, "main"]);
    git(&seed, &["checkout", "-q", "-b", "feature"]);
    git(&seed, &["commit", "-q", "--allow-empty", "-m", "work"]);
    git(&seed, &["push", "-q", &url, "feature"]);
    origin
}

/// A `--single-branch` clone of [`feature_origin`]'s `feature`, `--depth 1`
/// when `shallow`.
pub(crate) fn feature_clone(dir: &Path, origin: &Path, name: &str, shallow: bool) -> PathBuf {
    let into = dir.join(name);
    let url = format!("file://{}", origin.display());
    let mut args = vec!["clone", "-q", "--branch", "feature", "--single-branch"];
    if shallow {
        args.extend(["--depth", "1"]);
    }
    let into_str = into.display().to_string();
    args.extend([url.as_str(), into_str.as_str()]);
    git_in(dir, &args);
    into
}
/// The one `git init` this suite pays: an empty repository under
/// `CARGO_TARGET_TMPDIR` that every in-tree fixture copies instead of forking.
///
/// # Per FILESYSTEM, not per process, and that is what makes it work at all
///
/// nextest runs each of the ~2,800 cases in its own process, so a `OnceLock`
/// here is a `OnceLock` per CASE and would fork `git init` once per case —
/// exactly the cost it exists to remove. The shared artifact has to live on the
/// filesystem; the `OnceLock` below memoizes only the resolved PATH within one
/// process.
///
/// # Published by rename, which cannot land on a non-empty directory
///
/// The build goes into a pid-unique staging directory and is published with one
/// `fs::rename`. `rename(2)` of a directory onto a non-empty one fails with
/// `ENOTEMPTY`, so the publish is exclusive by construction: two racing
/// processes each build a COMPLETE repository, exactly one wins, and the loser
/// deletes its own copy and reads the winner's. A partial template is
/// unreachable because nothing is ever written *into* the published path.
///
/// No file lock: serialising a handful of concurrent builders to save a handful
/// of redundant `git init`s is the wrong trade for a once-per-filesystem cost,
/// and a lock file is one more thing to leak.
///
/// # `None` is an answer, not a failure (CLOUD-1832)
///
/// Every reading of a failed publish that does NOT leave a complete template
/// behind ends here, and the honest report is that this process has no template
/// — not a path it hopes is one. The caller's fallback is the `git init` fork
/// this template exists to avoid, which is a cost rather than a defect, so the
/// suite stays green on a filesystem where the publish cannot land. The state is
/// printed, not swallowed: the next run that hits it says why.
///
/// # The stamp is the `git` binary's own metadata
///
/// A hand-bumped version constant would leave a stale template behind whenever
/// the builder or the local git changed, and the failure would be silent — every
/// fixture inheriting a repository built by a different git. The path carries the
/// resolved binary's length and mtime instead, so a git upgrade mints a new
/// template rather than reusing the old one. Resolved by scanning `PATH` rather
/// than by asking `git --version`, because a fork per process is the thing being
/// removed.
///
/// # The identity lives in the template's own config
///
/// 53 sites spend two extra forks on `git config user.email`/`user.name` after
/// `init`, and those are NOT redundant with the retired `git_command`'s `-c` pins: the
/// binary under test reads the value through `git::config_value`, and a `-c`
/// flag on the harness's own git never reaches it. Baking it into the template's
/// `.git/config` is the same values by a cheaper route. A fixture that wants a
/// DIFFERENT identity still sets it after the copy, and one whose subject is an
/// UNSET identity unsets it — `attribution.rs` already does exactly that.
pub(crate) fn git_init_template() -> Option<&'static Path> {
    static TEMPLATE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    TEMPLATE.get_or_init(build_git_init_template).as_deref()
}

/// Establish the template once per process, or report that this process could
/// not — see [`git_init_template`] for why the answer is an `Option`.
fn build_git_init_template() -> Option<PathBuf> {
    let published = target_tmp().join(format!("git-init-template-{}", git_stamp()));
    if is_template(&published) {
        return Some(published);
    }
    let staging = target_tmp().join(format!(
        "git-init-template-{}.staging-{}",
        git_stamp(),
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).expect("create the template staging directory");
    fork_the_template_into(&staging);
    // Publish the `.git` itself rather than the work tree around it: what a
    // fixture copies is a repository directory, and lifting it here keeps
    // `init_repo` from having to know the template's internal layout.
    if let Err(error) = fs::rename(staging.join(".git"), &published) {
        // A FAILED RENAME IS NOT A REPORT THAT SOMEBODY ELSE WON (CLOUD-1832).
        // That is the LIKELY reading — `rename(2)` onto a non-empty directory
        // is `ENOTEMPTY` and the winner's copy is complete — but it is not the
        // only one. A `staging/.git` that was never created, a cross-device
        // error, a publish interrupted mid-flight: every one of them arrives
        // here, and returning the path unasked turns "I could not establish a
        // template" into "here is a template". `init_repo` then copies
        // whatever is at that path into a fixture, and the first thing to
        // notice is a `git add -A` three calls later reporting a directory
        // that is not a repository — a could-not-look wearing a result's
        // clothes, which is the one thing this repository refuses.
        //
        // So the loser's branch reports what it could not establish rather
        // than assuming it. It does NOT fail the case: the template is a
        // COST optimisation over a `git init` this module still knows how to
        // fork, so the sound answer is `None` and one fork for this process.
        // Failing here would red a suite whose subject is elsewhere for a
        // reason that is purely about how the fixture was built — the
        // measured CI failure of exactly that shape is why this is a
        // fallback and not an assertion.
        let listing = fs::read_dir(&published).map_or_else(
            |error| format!("unreadable: {error}"),
            |entries| {
                let mut names: Vec<String> = entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                format!("[{}]", names.join(" "))
            },
        );
        let staged_git = staging.join(".git").is_dir();
        let _ = fs::remove_dir_all(&staging);
        if is_template(&published) {
            return Some(published);
        }
        // Diagnostics rather than a verdict: this names the state that the
        // assertion used to only assert, so the next run that hits it says
        // WHY instead of that it happened.
        //
        // `print_stderr` is allowed here and only here. The lint exists so the
        // BINARY never writes an ungoverned line to a channel its output
        // contract owns (house-style §6); this is the test harness, whose
        // stderr nextest already captures per process and prints on failure.
        // The alternative is a fallback that leaves no trace at all — a silent
        // change of route, which is the shape that made this defect expensive
        // to see. The allowance sits on the function rather than here because
        // a statement-scoped one does not reach this macro — clippy reports it
        // as an unused attribute.
        _ = writeln!(
            batten::exec::stderr(),
            "note: the template publish at {} failed ({error}; staged .git \
                 present: {staged_git}) and {} is not a complete template \
                 (contents: {listing}), so this process forks `git init` per \
                 fixture instead — see CLOUD-1832",
            staging.display(),
            published.display()
        );
        return None;
    }
    let _ = fs::remove_dir_all(&staging);
    Some(published)
}

/// Build the repository [`git_init_template`] publishes, by forking, in `dir`.
///
/// The route [`init_repo`] falls back to when no template could be established,
/// and the reason it is a named function rather than three lines inside that
/// `else`: the two `config` calls are not decoration. The template bakes the
/// identity into its own `config`, the binary under test reads it through
/// `git::config_value`, and a fallback that forked `init` alone would hand the
/// fixture an UNSET identity — a difference no fixture asks about and every
/// attribution case would feel. Same commands, same order, same values as the
/// staging build above.
pub(crate) fn fork_the_template_into(dir: &Path) {
    // THE LAYOUT `git init -q` AND TWO `git config` CALLS LEAVE, WRITTEN
    // DIRECTLY (CLOUD-2904), as `GixRepo::init` writes its own: the template is
    // per process, so those three forks were paid by every case that built a
    // scratch repository — 5.1 ms of `wait4` in a 10 ms budget (strace, 12 Dec).
    // Every directory `is_template` and an archiver-safe copy require is here,
    // and the default branch is the `main` that `init.defaultBranch` named.
    let git = dir.join(".git");
    for sub in [
        "objects/info",
        "objects/pack",
        "refs/heads",
        "refs/tags",
        "branches",
        "info",
    ] {
        fs::create_dir_all(git.join(sub)).expect("the git layout");
    }
    fs::write(git.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    fs::write(
        git.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\
         \tlogallrefupdates = true\n[user]\n\temail = t@example.com\n\tname = t\n",
    )
    .expect("the repository config");
}

/// Whether `dir` is a published template this module may copy from.
///
/// Named once so the pre-check, the loser's branch and the post-copy check
/// cannot drift into disagreeing about what "published" means. Deliberately
/// cheap and structural rather than a `git` fork: the question is whether the
/// directory is a repository at all, and a fork per fixture is the cost this
/// template exists to remove.
///
/// # The two directory clauses are what an ARCHIVER drops, and CLOUD-1832 was
/// red without them
///
/// `HEAD` and `config` alone were the whole predicate, and they are the two
/// entries that survive a round trip through an archiver which skips empty
/// directories — because a fresh `init`'s `objects/` and `refs/` contain nothing
/// but empty directories (`branches`, `objects/info`, `objects/pack`,
/// `refs/heads`, `refs/tags`, the list [`copy_tree`]'s own note already carries).
/// So the damaged shape passed every gate CLOUD-1832 added, was copied into each
/// fixture, and git refused them all.
///
/// THAT IS THE MISSING REPRODUCTION, and it is a cache rather than the race
/// CLOUD-1832 looked for — which is why thirty cold-start races found nothing and
/// a wiped scratch root passed. `rust.yml`'s `musl` job restores
/// `target/x86_64-unknown-linux-musl/` from a cache `cache-warm-musl` wrote, on a
/// runner image whose `git` gives [`git_stamp`] the same answer, so the template
/// arrives pre-published from another machine and is adopted before any publish
/// runs. Measured: with those three directories removed from the local template,
/// the musl suite reds on exactly the `adjudicate_absent` cases CI named, with
/// `git ["add", "-A"] failed …: fatal: not a git repository` byte for byte; with
/// these clauses in, that same damaged template passes the suite.
///
/// It asks what git asks and not more. `description`, `hooks/` and `info/` stay
/// out because git opens a repository without any of them, so requiring one would
/// reject a template that works.
pub(crate) fn is_template(dir: &Path) -> bool {
    dir.join("HEAD").is_file()
        && dir.join("config").is_file()
        && dir.join("objects").is_dir()
        && dir.join("refs").is_dir()
}

/// The resolved `git` binary's length and mtime, as one path-safe token.
///
/// Falls back to a literal when `PATH` carries no `git` this can stat — the
/// template is then shared across git versions, which is the pre-existing
/// behaviour rather than a new hazard, and a machine with no `git` on `PATH`
/// fails at the first [`git_in`] regardless.
fn git_stamp() -> String {
    static STAMP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let Some(path) = batten_ambient::host::var("PATH").map(std::ffi::OsString::from) else {
            return "unresolved".to_owned();
        };
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("git");
            let Ok(meta) = fs::metadata(&candidate) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let secs = meta
                .modified()
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_secs());
            return format!("{}-{secs}", meta.len());
        }
        "unresolved".to_owned()
    });
    STAMP.clone()
}

/// Copy `from` into `to` recursively — directories, including empty ones, and
/// Unix permission bits.
///
/// Hand-rolled rather than reaching for the walker the engine uses: that one
/// skips `.git` by default, which is the entire subject here. Files-only would
/// be wrong too — `objects/info`, `objects/pack`, `refs/heads`, `refs/tags` and
/// `branches` are all empty in a fresh `init`, and dropping them silently would
/// hand every fixture a repository git has to repair.
pub(crate) fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create the copy destination");
    for entry in fs::read_dir(from).expect("read the template directory") {
        let entry = entry.expect("a template entry");
        let target = to.join(entry.file_name());
        let kind = entry.file_type().expect("a template entry's type");
        if kind.is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy a template file");
        }
    }
}

/// Date the shared template as used now, so the disk collector keeps it.
///
/// A READ IS A USE THE COLLECTOR CANNOT SEE (#1276). It keeps a `target/tmp`
/// entry written since the earliest live test process started
/// (`collect::fixtures_since`), dating each by its newest write. The template
/// is written once and only read after, so once the process that published it
/// exited, a pass dated it stale and removed it under a live mutation sweep:
/// lap 9 failed `copy_tree`'s "read the template directory" on `NotFound`. Each
/// copy now rewrites `HEAD`'s mtime, a child `newest_write` reads, from a
/// process that is itself in the window. `HEAD`, not the directory: opening a
/// directory to set its time needs write-attribute access on Windows. A failed
/// touch is not fatal; the copy then fails where it names the cause.
fn mark_in_use(template: &Path) {
    let _ = fs::OpenOptions::new()
        .write(true)
        .open(template.join("HEAD"))
        .and_then(|head| head.set_modified(batten_ambient::clock::real::wall()));
}

/// Make `dir` a git repository.
///
/// Under `CARGO_TARGET_TMPDIR` this copies [`git_init_template`], at zero forks.
/// Anywhere else it forks a real `git init -q`, and the split is a correctness
/// requirement rather than a shortcut: a template published on one filesystem
/// carries THAT filesystem's answers for `core.filemode` and `core.ignorecase`
/// in its `config`, and the fixtures built by [`scratch_outside_tree`] live
/// under the system temp dir for reasons this module's header records.
///
/// # Panics
///
/// When `dir` is already a repository. `git init` over one is a silent re-init,
/// so the fork tolerated a double call; a copy would merge into the existing
/// `.git` instead and leave a fixture whose state neither caller intended.
pub(crate) fn init_repo(dir: &Path) {
    assert!(
        !dir.join(".git").exists(),
        "{} is already a repository: `git init` was a silent re-init and a \
         template copy is not, so a second initialisation has to be deliberate",
        dir.display()
    );
    if !dir.starts_with(target_tmp()) {
        crate::common::init_main(dir);
        return;
    }
    let Some(template) = git_init_template() else {
        // No template could be established (CLOUD-1832): fork what it stands
        // for.
        fork_the_template_into(dir);
        return;
    };
    {
        mark_in_use(template);
        copy_tree(template, &dir.join(".git"));
        // CHECK WHAT THE COPY PRODUCED, HERE (CLOUD-1832). `copy_tree` creates
        // its destination and copies whatever it finds, so a template that was
        // not a repository yields a `.git` that is not one either — silently.
        // The failure then surfaces wherever the fixture first runs git, which
        // in the measured case was `base_commit`'s `git add -A` reporting
        // "not a git repository" in a case about config loading. Asserting at
        // the point of creation is the difference between a defect that names
        // itself and one that reads as an unrelated test being broken.
        assert!(
            is_template(&dir.join(".git")),
            "copying the template {} into {} did not produce a repository — see \
             CLOUD-1832",
            template.display(),
            dir.display(),
        );
    }
}

/// Point `refs/remotes/origin/main` at `refs/heads/main` by writing the loose
/// ref.
///
/// That is what `git update-ref` does on a repository this young, MINUS THE
/// REFLOG, and the reflog is read: `git::remote_tips_before` takes a remote
/// tip's pre-call value from its reflog (CLOUD-2923), so a ref pinned here
/// counts as no tip before a call. A fixture that needs history already on a
/// remote when a call begins publishes it through `update-ref` instead —
/// `publish_origin_main(dir, Published::BeforeTheCall)` in `protected_escape.rs`.
///
/// # Panics
///
/// When the branch ref is not loose, or is not 40 hex characters. Both are
/// ASSERTED rather than assumed: `packed-refs` is written by `pack-refs`, `gc`
/// and `clone`, none of which a [`Fixture`] runs — and the retired `git_command`'s
/// `gc.auto=0` closes the auto path — so a fixture that ever packs its refs
/// should fail here by name rather than pin nothing and pass.
pub(crate) fn pin_origin_main(dir: &Path) {
    let git = dir.join(".git");
    assert!(
        !git.join("packed-refs").exists(),
        "{} has packed refs, so a loose-ref write would pin nothing",
        dir.display()
    );
    let head = batten::fsio::stream::source_text(git.join("refs/heads/main"))
        .expect("the fixture's own branch ref, written by the commit above");
    let sha = head.trim();
    assert!(
        sha.len() == 40 && sha.chars().all(|it| it.is_ascii_hexdigit()),
        "{} does not hold one object id",
        git.join("refs/heads/main").display()
    );
    let remote = git.join("refs/remotes/origin");
    fs::create_dir_all(&remote).expect("create the remote ref directory");
    fs::write(remote.join("main"), format!("{sha}\n")).expect("write the base ref");
}

/// Every file under `dir` outside `.git`, relative to `top`, as `add -A` would
/// stage it.
pub(crate) fn worktree_files(top: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            worktree_files(top, &path, out);
        } else if let Ok(relative) = path.strip_prefix(top) {
            out.push(relative.to_string_lossy().into_owned());
        }
    }
}

/// A scratch repository: a wiped directory, optionally a git repository,
/// carrying a `batten.toml` and any extra files.
///
/// One builder rather than the seven divergent `repo`/`repo_with_config`/
/// `pr_fixture` signatures it replaces: the differences between those were all
/// in *what is written*, never in *how*, so they become calls rather than
/// copies.
pub(crate) struct Fixture {
    dir: PathBuf,
    /// Set by [`Fixture::undeclared_trunk`]: [`Fixture::base_commit`] leaves
    /// `batten.toml` exactly as written.
    undeclared_trunk: bool,
}

impl Fixture {
    /// A fixture at `target/tmp/<name>`, wiped first, and A REPOSITORY from the
    /// start (CLOUD-2059).
    ///
    /// Under `target/tmp` a directory with no `.git` of its own resolves to the
    /// checkout holding this build, so a fixture that skipped [`Fixture::git`]
    /// was judged against the real configuration and wrote the real `.git` —
    /// and [`Batten`]'s door now refuses that spawn. A fixture whose subject is
    /// "not a repository" is [`Fixture::at`] over [`scratch_outside_tree`].
    #[must_use]
    pub(crate) fn new(name: &str) -> Self {
        let dir = scratch(name);
        init_repo(&dir);
        Fixture {
            dir,
            undeclared_trunk: false,
        }
    }

    /// A fixture at an explicit directory, wiped first, and NOT a repository
    /// until [`Fixture::git`] says so: the caller chose the place, so the caller
    /// says what it is — a home beside a repository is the common case.
    #[must_use]
    pub(crate) fn at(dir: PathBuf) -> Self {
        Fixture {
            dir: make_empty(dir),
            undeclared_trunk: false,
        }
    }

    /// A scratch fixture under [`scratch`] whose `.git` is only the layout git
    /// reads ([`GixRepo::init`]), for an IN-PROCESS case (CLOUD-2904) that needs
    /// a repository root and never runs `git`: [`Fixture::new`]'s template copy
    /// and its removal were ~200 of a prune case's ~3,000 syscalls (strace,
    /// 12 Dec). A case that commits through `git` keeps [`Fixture::new`].
    #[must_use]
    pub(crate) fn lean(name: &str) -> Self {
        let fixture = Fixture::at(scratch(name));
        // The layout alone: `lean` hands back a root, never a handle.
        GixRepo::layout(&fixture.dir);
        fixture
    }

    /// Keep [`Fixture::base_commit`] from declaring the pinned base the trunk,
    /// for a case whose SUBJECT is the config as written — a trunk nobody
    /// declared, or a base config compared byte-for-byte against a working one.
    #[must_use]
    pub(crate) fn undeclared_trunk(mut self) -> Self {
        self.undeclared_trunk = true;
        self
    }

    /// Write `batten.toml`.
    #[must_use]
    pub(crate) fn config(self, contents: &str) -> Self {
        write(&self.dir, "batten.toml", contents);
        self
    }

    /// Append to the config this fixture already wrote.
    ///
    /// For a table a fixture wants IN ADDITION to its own, where re-typing the
    /// whole config to add one section would put two spellings of it in the
    /// suite — [`declared_patterns`] is the case this exists for.
    pub(crate) fn config_append(self, contents: &str) -> Self {
        let path = self.dir.join("batten.toml");
        let existing = batten::fsio::stream::source_text(&path).unwrap_or_default();
        write(&self.dir, "batten.toml", &format!("{existing}\n{contents}"));
        self
    }

    /// Write one extra file.
    #[must_use]
    pub(crate) fn file(self, path: &str, contents: &str) -> Self {
        write(&self.dir, path, contents);
        self
    }

    /// Write several extra files.
    #[must_use]
    pub(crate) fn files(mut self, files: &[(&str, &str)]) -> Self {
        for (path, contents) in files {
            self = self.file(path, contents);
        }
        self
    }

    /// Make the fixture a git repository.
    ///
    /// ZERO PROCESSES since CLOUD-1419: [`init_repo`] copies the template
    /// [`git_init_template`] publishes once per filesystem. The trace that
    /// motivated it counted **1,819 `init` processes, 4.49s** over one run, from
    /// 79 hand-rolled call sites plus this one — a call site spent roughly twenty
    /// times per run, which is why nothing here counts call sites.
    ///
    /// **THE NAME AND EVERY ONE OF ITS 176 CALL SITES ARE UNCHANGED**, and that
    /// is the point rather than a convenience: the cost moves and the coverage
    /// does not. Every case that built a repository still builds one, asserting
    /// exactly what it asserted before.
    ///
    /// The `branch -M main` that used to follow the fork is deleted rather than
    /// replaced by `-b main` (CLOUD-1290). the retired `git_command` pins
    /// `-c init.defaultBranch=main` on every invocation, so the default already
    /// IS `main` and both the rename and the flag restate it. Measured on git
    /// 2.43.0 through those same pinned flags: `init -q` alone leaves `main`, and
    /// it is still `main` after the first commit — and the template is built
    /// through the same pinned invocation, so the copy inherits that default
    /// rather than re-deriving it.
    ///
    /// A no-op on a [`Fixture::new`], which is already one (CLOUD-2059); it
    /// initialises only a [`Fixture::at`] directory.
    #[must_use]
    pub(crate) fn git(self) -> Self {
        if !self.dir.join(".git").exists() {
            init_repo(&self.dir);
        }
        self
    }

    /// Commit everything present and pin `origin/main` to it — the trusted base
    /// ref a pull request is judged against.
    ///
    /// The `branch -M main` this used to spend a third process on is gone for
    /// [`Fixture::git`]'s reason, plus one this call site needs on its own: every
    /// `base_commit()` chain in the suite is preceded by `.git()`, checked with
    /// zero counterexamples, so there is no fixture arriving here through some
    /// other initialisation whose branch the rename was normalising.
    /// TWO PROCESSES, down from three: the `update-ref` is a loose-ref write now
    /// ([`pin_origin_main`], CLOUD-1419), which the trace counted at **1,020
    /// processes** over one run.
    ///
    /// `add -A` and `commit` STAY, and the reasons are checked rather than
    /// assumed. `commit -a` stages modifications and deletions of TRACKED files
    /// only, and a `base_commit()` runs over a tree whose files are all
    /// untracked, so it would commit nothing. `commit -- <pathspec>` is `--only`
    /// semantics and errors on a pathspec matching no known file. The one
    /// remaining single-fork route is writing the blob, tree and commit objects
    /// here, which is a third git implementation — and the retired `git_command`'s own
    /// annotation forbids exactly that: fixtures are built by the reference
    /// implementation on purpose.
    ///
    /// **AND IT DECLARES THAT BASE THE TRUNK** (CLOUD-2188). Pinning
    /// `origin/main` was enough while every verb read `origin/main` by name;
    /// since they ask `worktree::land_trunk`, a fixture with no `must_land_on`
    /// and no recorded remote HEAD is could-not-look — correctly, which is
    /// `trunk_name.rs`'s third case. A committed `batten.toml` that names no
    /// trunk gets `must_land_on = "origin/main"` prepended (a top-level key is
    /// valid TOML at the head of any document); one that names its own keeps it,
    /// and [`Fixture::undeclared_trunk`] opts a case out.
    #[must_use]
    pub(crate) fn base_commit(self) -> Self {
        let config = self.dir.join("batten.toml");
        if !self.undeclared_trunk
            && let Ok(text) = batten::fsio::stream::source_text(&config)
            && !text.contains("must_land_on")
        {
            fs::write(&config, format!("must_land_on = \"origin/main\"\n{text}"))
                .expect("declare the pinned base as the trunk");
        }
        // IN PROCESS (CLOUD-2904): one gix handle writes the blobs, trees,
        // commit and index that `add -A` + `commit` forked two processes for.
        let mut paths = Vec::new();
        worktree_files(&self.dir, &self.dir, &mut paths);
        batten::gitwrite::commit_paths(&self.dir, &paths, "base policy")
            .expect("commit the base in process");
        pin_origin_main(&self.dir);
        self
    }

    /// Commit everything present as the work under review.
    ///
    /// `--allow-empty`: a branch that changes nothing is a case the delta must
    /// still report, and it has nothing to commit.
    #[must_use]
    pub(crate) fn work_commit(self) -> Self {
        commit_all(&self.dir, "the pull request");
        self
    }

    /// Cut an ANNOTATED tag at `HEAD`, carrying a tagger header (CLOUD-1789).
    ///
    /// `-m` is what makes it annotated, and that is the whole point rather than
    /// a detail: a lightweight tag is a ref pointing straight at a commit and
    /// carries no identity at all, so a fixture built with `git tag <name>`
    /// would exercise the `Lightweight` arm while looking like it exercised the
    /// accountable one. The tagger is the template's `t <t@example.com>`, which
    /// is why a consumer of this builder declares that identity rather than
    /// `[attribution.identity]`'s.
    #[must_use]
    pub(crate) fn annotated_tag(self, name: &str) -> Self {
        git_in(&self.dir, &["tag", "-a", name, "-m", "release"]);
        self
    }

    /// The materialized directory.
    #[must_use]
    pub(crate) fn path(&self) -> &Path {
        &self.dir
    }

    /// The materialized directory, by value.
    #[must_use]
    pub(crate) fn build(self) -> PathBuf {
        self.dir
    }
}

/// A registry declaring `ids` as live classes, for a fixture whose module raises
/// tokens this binary does not vendor (CLOUD-1050).
///
/// Every entry is well formed by construction — a gloss, a class definition and
/// one `document` route — because `verdict::validate` runs at parse and a
/// fixture that had to hand-build a valid row would be testing the validator
/// rather than the thing it came for. The route is a `document` one pointing at
/// the committed authority: `command` would draw
/// `policy/verdict-routes-resolve.rego` into fixtures that are not about routes.
///
/// Returned by value so the caller can borrow it into a
/// [`batten::policy::Vocabulary`], which is a borrowing type on purpose.
#[must_use]
pub(crate) fn verdicts(ids: &[&str]) -> Vec<batten::config_model::DeclaredVerdict> {
    ids.iter()
        .map(|id| batten::config_model::DeclaredVerdict {
            id: (*id).to_owned(),
            gloss: format!("the fixture class {id}"),
            doc: batten::doc::Doc::default(),
            class: format!("What {id} means, at the length `batten policy explain` answers with."),
            // Advice, which is the default and what every fixture class wants:
            // a repairing class would make the boundary spawn this row's `fix`
            // in suites whose subject is something else entirely (CLOUD-1639).
            applicability: batten::preset_catalog::Applicability::Advice,
            routes: vec![batten::config_model::Route {
                id: "read the authority".to_owned(),
                kind: batten::preset_catalog::RouteKind::Document,
                target: "batten.toml".to_owned(),
                precondition: None,
            }],
            successor: None,
            withdrawn: None,
        })
        .collect()
}

/// The `[[pattern]]` registry, read out of the **committed** `batten.toml`.
///
/// **Derived rather than restated, for `install_module`'s own reason**
/// (CLOUD-1219). A fixture that copies the committed module in must resolve the
/// committed module's pattern references, and a table hand-written beside it
/// would drift — passing here while the real gate was broken, which is the
/// failure the copy exists to prevent.
///
/// The whole table rather than the subset a given module names: registry
/// equality runs in one direction for patterns — a module referencing an
/// undeclared id fails to load, while a declared row nothing references is
/// simply unused — so handing over everything is safe where `verdicts_in` had to
/// narrow.
///
/// # Panics
///
/// When the committed config cannot be read or does not parse; a fixture that
/// silently got an empty table would pass over a module whose references the
/// engine could never resolve.
#[must_use]
pub(crate) fn committed_patterns() -> Vec<batten::pattern::NamedPattern> {
    // The third of CLOUD-1291's re-reads, memoized on the same reasoning: the
    // committed file cannot change during a run, so the parse is repeated work
    // over identical bytes. The panics above stay panics — they fire on the first
    // call rather than on every one, which is where a reader wants them anyway.
    static PATTERNS: std::sync::LazyLock<Vec<batten::pattern::NamedPattern>> =
        std::sync::LazyLock::new(parse_committed_patterns);
    PATTERNS.clone()
}

fn parse_committed_patterns() -> Vec<batten::pattern::NamedPattern> {
    // THE BUILD SCRIPT PARSED THEM (CLOUD-2697): `build.rs` reads the whole
    // committed config with a full TOML parser once per build and writes its
    // `[[pattern]]` rows as a table into `OUT_DIR`, which cargo sets for every
    // target of this package. Reading and cutting 23,000 lines here cost each
    // case ~4.5 ms, half of the 10 ms trophy budget, for bytes that cannot
    // change during a run.
    const ROWS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/committed_patterns.rs"));
    let patterns: Vec<batten::pattern::NamedPattern> = ROWS
        .iter()
        .map(|(id, regex)| batten::pattern::NamedPattern {
            id: (*id).to_owned(),
            regex: (*regex).to_owned(),
        })
        .collect();
    assert!(
        !patterns.is_empty(),
        "the pattern registry came back empty, so every module reference would fail to resolve"
    );
    patterns
}

/// Every verdict token the `.rego` modules under `root` name, as a registry.
///
/// **Derived from the fixtures rather than listed beside them**, because
/// registry equality runs in BOTH directions: a table naming a token the
/// modules under test do not raise is dead vocabulary and the load refuses it,
/// which is the check doing its job. A shared hand-written list therefore fails
/// every fixture except the one it was written for — measured, eleven of twelve.
///
/// Text-scanned rather than parsed: a fixture module is a literal in a test
/// file, the tokens are literals in it, and a Rego parser here would be a second
/// one to keep in step with the engine's.
///
/// **Recursive, over the file set the gates see — `batten::git::tree_files`,
/// never a hand-rolled `read_dir` walk** (CLOUD-2035). Three callers pass the
/// checkout root, and an ignore-blind walk from there descends into `target/`,
/// where the running suite writes and removes other cases' fixture modules: 270
/// of the 406 `.rego` files one census found. That made a case's vocabulary a
/// function of which siblings had run, and let a stale fixture copy satisfy "the
/// committed table declares `<id>`" after the committed module stopped raising
/// it. A scratch fixture carries no `.gitignore`, so it is walked in full as
/// before.
#[must_use]
pub(crate) fn verdicts_in(root: &Path) -> Vec<batten::config_model::DeclaredVerdict> {
    // An absent root declares nothing, as the `read_dir` walk it replaces did; an
    // unreadable PRESENT one is loud, since an empty registry would pass a case
    // asserting that some token is declared nowhere.
    let files = if !root.exists() {
        Vec::new()
    } else if root.join(".gitignore").exists() {
        batten::git::tree_files(&batten_ambient::host::HostEnv::default(), root)
            .expect("the vocabulary root is walkable")
    } else {
        // A ROOT THAT IGNORES NOTHING NEEDS NO IGNORE ENGINE (CLOUD-2904):
        // `tree_files`' parallel walker built a gitignore matcher and a pool of
        // threads per call, 40% of a `policy_cache` case under callgrind, to
        // list a fixture's one or two modules. A plain walk, `.git` skipped,
        // lists the same files where no `.gitignore` sits at the root.
        let mut found = Vec::new();
        plain_files(root, root, &mut found);
        found
    };
    verdicts_raised_in(
        files
            .iter()
            .filter(|path| Path::new(path).extension().is_some_and(|ext| ext == "rego"))
            .filter_map(|path| batten::fsio::stream::source_text(root.join(path)).ok()),
    )
}

/// The registry the module `texts` need: every verdict token they raise that
/// this binary does not already vendor.
fn verdicts_raised_in(
    texts: impl Iterator<Item = String>,
) -> Vec<batten::config_model::DeclaredVerdict> {
    let found: std::collections::BTreeSet<String> =
        texts.flat_map(|text| tokens_in(&text)).collect();
    // A token this BINARY vendors is already in the registry, so declaring it
    // again is the collision `check` refuses (CLOUD-2089) — the binary's
    // definition is the one that renders, so the row would be dead. A fixture module raising a vendored class is a legitimate thing to
    // write, so the filter belongs here rather than in the fixtures.
    // BORROWED, NOT COPIED (CLOUD-2904): `vendored()` cloned every row's doc to
    // read its id; the shared table is built once per process either way.
    let vendored: std::collections::BTreeSet<&str> = batten::config_check::verdict::vendored_rows()
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    let ids: Vec<&str> = found
        .iter()
        .map(String::as_str)
        .filter(|id| !vendored.contains(id))
        .collect();
    verdicts(&ids)
}

/// Every file under `dir`, relative to `root` with `/` separators, `.git`
/// skipped: [`verdicts_in`]'s walk of a root that ignores nothing.
fn plain_files(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if path.is_dir() {
            plain_files(root, &path, found);
        } else if let Ok(relative) = path.strip_prefix(root) {
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Every token a module RAISES, read off the two spellings that raise one.
///
/// **Bound to the raising position, not to the prefix.** A bare `V-…` scan also
/// picks up the tokens a module's own `test_` rules construct as fixture input —
/// `policy/verdict-routes-resolve.rego` carries `x probe probex` in six of them — and
/// declaring one of those is dead vocabulary the load then refuses. Reading the
/// two positions that actually raise a class is what makes this a projection of
/// what the module emits rather than of what it mentions.
/// [`verdicts_in`], declaring only what the modules at `modules` (paths under
/// `root`) raise: a scan that runs some of a root's modules declares only
/// their classes, since a declared class nothing in the scan raises is the
/// registry exhaustion `check` refuses.
pub(crate) fn verdicts_raised_by(
    root: &Path,
    modules: &[&str],
) -> Vec<batten::config_model::DeclaredVerdict> {
    let raised: std::collections::BTreeSet<String> = modules
        .iter()
        .filter_map(|module| batten::fsio::stream::source_text(root.join(module)).ok())
        .flat_map(|text| tokens_in(&text))
        .collect();
    verdicts_in(root)
        .into_iter()
        .filter(|entry| raised.contains(&entry.id))
        .collect()
}

/// The openers a module raises a class after.
const RAISES: &[&str] = &["\"verdict\": \"", "deny contains \""];

fn tokens_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    // ONE SEARCH PER OPENER OVER THE WHOLE TEXT (CLOUD-2904): splitting each
    // line on each opener built a fresh substring searcher per line, 10M of a
    // 63M-instruction warm ci_parity case (callgrind, 12 Dec). A line still
    // yields at most its FIRST occurrence of an opener, and a token still ends
    // at the first quote on its own line ([`tokens_in_by_line`] is the oracle).
    for opener in RAISES {
        let mut taken_line_end = 0;
        for (at, _) in text.match_indices(opener) {
            if at < taken_line_end {
                continue;
            }
            let line_end = text[at..]
                .find('\n')
                .map_or(text.len(), |offset| at + offset);
            taken_line_end = line_end;
            let rest = text[at + opener.len()..line_end].trim_end_matches('\r');
            if let Some((token, _)) = rest.split_once('"')
                && shaped(token)
            {
                found.push(token.to_owned());
            }
        }
    }
    found
}

/// [`tokens_in`] a line at a time: the oracle the single search is held to.
fn tokens_in_by_line(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.lines() {
        for opener in RAISES {
            let Some(rest) = line.split_once(opener).map(|(_, rest)| rest) else {
                continue;
            };
            if let Some((token, _)) = rest.split_once('"')
                && shaped(token)
            {
                found.push(token.to_owned());
            }
        }
    }
    found
}

/// Whether `token` is shaped as a raised class.
///
/// THE SHAPE IS THE ARITY, NOT A PREFIX (CLOUD-1284). `V-` is gone, so what
/// distinguishes a raised class from anything else in this position is that it
/// is exactly three lowercase words. That is also what keeps the bound this
/// module's doc comment claims: a `test_` rule's fixture token — `x probe
/// probex`, `probe`, `one` — is not three words, so it is still filtered out
/// rather than declared as dead vocabulary the load would then refuse.
fn shaped(token: &str) -> bool {
    let words: Vec<&str> = token.split(' ').collect();
    words.len() == 3
        && words
            .iter()
            .all(|word| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase()))
}

/// Fails by: the single search yielding a token the line-by-line form does
/// not, or missing one — a second opener on a line, a token with no closing
/// quote on its line, a CRLF line (CLOUD-2904).
#[test]
fn the_token_search_finds_exactly_what_the_line_by_line_form_does() {
    let sorted = |mut tokens: Vec<String>| {
        tokens.sort();
        tokens
    };
    let mut texts: Vec<String> = [
        "",
        "deny contains \"a b c\" if { \"verdict\": \"d e f\" }\n",
        "deny contains \"a b c\" and deny contains \"x y z\"\n",
        "\"verdict\": \"a b\nc\"\n",
        "deny contains \"a b c\"\r\n\"verdict\": \"d e f\"",
        "deny contains \"Not Three\" \"verdict\": \"g h i\"\n",
    ]
    .map(str::to_owned)
    .to_vec();
    for path in batten::git::tree_files(
        &batten_ambient::host::HostEnv::default(),
        &at_root("policy"),
    )
    .expect("the committed modules")
    {
        if std::path::Path::new(&path)
            .extension()
            .is_some_and(|ext| ext == "rego")
        {
            texts.push(batten::fsio::stream::source_text(at_root("policy").join(&path)).unwrap());
        }
    }
    assert!(texts.len() > 50, "the committed modules were read");
    assert!(
        texts.iter().any(|text| !tokens_in(text).is_empty()),
        "some committed module raises a class"
    );
    for text in &texts {
        assert_eq!(
            sorted(tokens_in(text)),
            sorted(tokens_in_by_line(text)),
            "{text:.80}"
        );
    }
}

/// The text of every lint-level attribute in `source` naming `lint`, with the
/// 1-based line it starts on.
///
/// A PARSE, NOT A SCAN (#1276): `batten::codemod::lint_attributes` reads the
/// syntax tree, so an attribute spelled in a comment, a doc line, a string or a
/// raw string is no row, and a lint sharing a prefix is not this one. The text
/// scan it replaces took three bounds (the next opener, a `//` line start, an
/// odd quote count) and still read `codemod.rs`'s multi-line fixture string as
/// four undecided rows.
///
/// **This lives here because there are two inventories** — the spawn census
/// over `disallowed_types` and the delay inventory over `disallowed_methods`
/// (CLOUD-1177) — and two readers are two authorities that can disagree about
/// what an annotation IS. It is parameterized by the lint for exactly that reason.
pub(crate) fn annotations_naming(source: &str, lint: &str) -> Vec<(usize, String)> {
    // LAZY: an attribute naming the lint spells its last segment, so a file
    // that never does carries none — and is not parsed at all.
    let name = lint.rsplit_once("::").map_or(lint, |(_, name)| name);
    if !source.contains(name) {
        return Vec::new();
    }
    batten::codemod::lint_attributes(source, batten::codemod::Edition::E2024, lint)
        .into_iter()
        .map(|found| (found.line, found.text))
        .collect()
}

/// The `reason` an annotation carries, as the author wrote it rather than as the
/// source spells it.
///
/// Escape-aware in two directions, and both are load-bearing rather than
/// tidiness. A `\"` inside the reason is not its terminator — a naive
/// split-on-the-next-quote truncates there, and a delay verdict that quotes a
/// literal before naming its bound would lose the bound and read as a reason
/// that named nothing. A `\` at end of line is a continuation: Rust eats the
/// newline and the indent that follows it, so joining them here is what lets a
/// wrapped reason be read as the one sentence it is.
pub(crate) fn annotation_reason(attribute: &str) -> Option<String> {
    let (_, rest) = attribute.split_once("reason = \"")?;
    let mut reason = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(reason),
            '\\' => match chars.next()? {
                '\n' => while chars.next_if(|c| *c == ' ' || *c == '\t').is_some() {},
                other => reason.push(other),
            },
            other => reason.push(other),
        }
    }
    None
}

/// Every Rust source file an `--all-targets` lint run reaches: the library and
/// its test targets.
///
/// `--all-targets` is what `mise run lint:clippy` passes, so a test target's
/// annotation is as much an inventory row as the library's.
///
/// # Panics
///
/// When a workspace member with a `src/` or `tests/` directory contributes no
/// file to the sweep — a silently narrowed corpus is what makes every shape
/// assertion over it pass vacuously for the crates it dropped (CLOUD-2789).
#[must_use]
pub(crate) fn rust_sources() -> Vec<PathBuf> {
    // EVERY CRATE'S SOURCES (#1276), not `batten`'s alone: a leaf split out
    // of it (`batten-fsio`, `batten-stream`) carries the same code and must
    // stay under the same census, or the split is a way out of every gate.
    let members = workspace_members();
    let found = sources_of(&members);
    for dir in ["src", "tests"] {
        let gaps = census_gaps(&members, &found, dir);
        assert!(
            gaps.is_empty(),
            "the source sweep read no `{dir}/` file of {gaps:?}"
        );
    }
    found
}

/// Every workspace member's directory: each `crates/*` carrying a `Cargo.toml`,
/// sorted. The census [`rust_sources`] is held to, read independently of it.
///
/// # Panics
///
/// When the workspace's `crates` directory cannot be read.
#[must_use]
pub(crate) fn workspace_members() -> Vec<PathBuf> {
    let mut members: Vec<PathBuf> = fs::read_dir(at_root("crates"))
        .expect("the workspace's crates directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.join("Cargo.toml").is_file())
        .collect();
    members.sort();
    members
}

/// Every Rust file under each of `members`' `src/` and `tests/`, sorted.
#[must_use]
pub(crate) fn sources_of(members: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for member in members {
        for dir in ["src", "tests"] {
            collect_rust(&member.join(dir), &mut found);
        }
    }
    found.sort();
    found
}

/// The members carrying a `dir/` directory with a Rust file in it that `found`
/// has no file under: the crates a census silently dropped.
#[must_use]
pub(crate) fn census_gaps(members: &[PathBuf], found: &[PathBuf], dir: &str) -> Vec<PathBuf> {
    members
        .iter()
        .filter(|member| {
            let mut own = Vec::new();
            collect_rust(&member.join(dir), &mut own);
            !own.is_empty()
        })
        .filter(|member| !found.iter().any(|path| path.starts_with(member.join(dir))))
        .cloned()
        .collect()
}

/// Every workspace crate's PRODUCTION sources: each member's `src`, never its
/// `tests`. The census a split must not escape (#1276, CLOUD-2789) when the
/// claim is about engine code rather than about test code: a module moved into
/// `batten-core` is still engine code, and a walk of `crates/batten/src` alone
/// stops seeing it the commit it moves.
///
/// # Panics
///
/// When a member's `src/` contributes no file to the sweep, for the reason
/// [`rust_sources`] gives.
#[must_use]
pub(crate) fn engine_sources() -> Vec<PathBuf> {
    let src_of = |path: &PathBuf| {
        path.strip_prefix(at_root("crates"))
            .ok()
            .and_then(|rest| rest.components().nth(1))
            .is_some_and(|dir| dir.as_os_str() == "src")
    };
    let found: Vec<PathBuf> = rust_sources().into_iter().filter(src_of).collect();
    let gaps = census_gaps(&workspace_members(), &found, "src");
    assert!(
        gaps.is_empty(),
        "the engine sweep read no `src/` file of {gaps:?}"
    );
    found
}

/// Every workspace crate's TEST sources: each member's `tests/`, never its
/// `src`. [`engine_sources`]' other half, for a claim about how the suites are
/// written: a suite in a crate cut out of `batten` is still a suite, and a walk
/// of `crates/batten/tests` alone stops seeing it (CLOUD-2789).
///
/// # Panics
///
/// When a member's `tests/` contributes no file to the sweep, for the reason
/// [`rust_sources`] gives.
#[must_use]
pub(crate) fn test_sources() -> Vec<PathBuf> {
    let tests_of = |path: &PathBuf| {
        path.strip_prefix(at_root("crates"))
            .ok()
            .and_then(|rest| rest.components().nth(1))
            .is_some_and(|dir| dir.as_os_str() == "tests")
    };
    let found: Vec<PathBuf> = rust_sources().into_iter().filter(tests_of).collect();
    let gaps = census_gaps(&workspace_members(), &found, "tests");
    assert!(
        gaps.is_empty(),
        "the test sweep read no `tests/` file of {gaps:?}"
    );
    found
}

fn collect_rust(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// The schema node a config column resolves to, or `None` (CLOUD-1643).
///
/// `path` is spelled as `batten::loader::config::TEXT_CENSUS` spells one: split on `.`,
/// a segment ending `[]` steps into `properties[key]` and then `items`, and every
/// step dereferences `$ref` into `$defs` and an `anyOf` with exactly one
/// non-null branch into that branch.
pub(crate) fn schema_leaf<'a>(
    schema: &'a batten_facts::json::Value,
    path: &str,
) -> Option<&'a batten_facts::json::Value> {
    fn resolve<'a>(
        schema: &'a batten_facts::json::Value,
        mut node: &'a batten_facts::json::Value,
    ) -> Option<&'a batten_facts::json::Value> {
        // Bounded, so a self-referencing `$def` cannot spin.
        for _ in 0..64 {
            if let Some(name) = node
                .get("$ref")
                .and_then(batten_facts::json::Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/$defs/"))
            {
                node = schema.get("$defs")?.get(name)?;
                continue;
            }
            if let Some(branches) = node
                .get("anyOf")
                .and_then(batten_facts::json::Value::as_array)
            {
                let non_null: Vec<&batten_facts::json::Value> = branches
                    .iter()
                    .filter(|branch| branch.get("type") != Some(&batten_facts::json::json!("null")))
                    .collect();
                if let [only] = non_null.as_slice() {
                    node = only;
                    continue;
                }
            }
            return Some(node);
        }
        None
    }
    let mut node = resolve(schema, schema)?;
    for segment in path.split('.') {
        let (key, element) = match segment.strip_suffix("[]") {
            Some(key) => (key, true),
            None => (segment, false),
        };
        node = resolve(schema, node.get("properties")?.get(key)?)?;
        if element {
            node = resolve(schema, node.get("items")?)?;
        }
    }
    Some(node)
}

/// Spawn a just-copied binary, waiting out `ETXTBSY` on its EVENT.
///
/// A sibling case forking while this copy's write handle was still open hands
/// that handle to its child, and the kernel refuses to exec a file open for
/// writing until the child execs and closes it. Measured on #1132 as
/// `engine_update::the_hook_path_never_builds_a_source_pin` failing with "Text
/// file busy". The window is the sibling's fork-to-exec, and its END is an
/// event the kernel reports: the last write handle's close, `IN_CLOSE_WRITE`.
/// So the watch is armed BEFORE each attempt — a close between a refused exec
/// and the watch would otherwise be missed — and a refused attempt blocks on
/// that close rather than on a clock (CLOUD-2789). Linux is where `ETXTBSY`
/// lives; elsewhere a refused attempt is simply asked again.
pub(crate) fn spawn_copy(command: &mut std::process::Command) -> std::process::Child {
    loop {
        // The copy as the spawn will resolve it: a relative program is relative
        // to the command's own directory, when it sets one.
        #[cfg(target_os = "linux")]
        let closed = {
            use rustix::fs::inotify;
            let program = Path::new(command.get_program());
            let copy = match command.get_current_dir() {
                Some(dir) if program.is_relative() => dir.join(program),
                _ => program.to_path_buf(),
            };
            // BEST EFFORT: a program that is not there yet has no write handle
            // to wait out, and the spawn below reports its own absence.
            let watch = inotify::init(inotify::CreateFlags::CLOEXEC).expect("an inotify instance");
            inotify::add_watch(&watch, &copy, inotify::WatchFlags::CLOSE_WRITE)
                .ok()
                .map(|_| watch)
        };
        match command.spawn() {
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                #[cfg(target_os = "linux")]
                if let Some(closed) = &closed {
                    let mut event = [0_u8; 256];
                    let _ = rustix::io::read(closed, &mut event);
                }
            }
            spawned => return spawned.expect("run batten"),
        }
    }
}

/// Write `ca.pem`/`ca.key` and a `cert.pem`/`key.pem` the CA signed, into `tls`.
///
/// A real CA rather than a self-signed leaf, which is the difference from the
/// `curl`-era fixture: a verifier that must chain to a root will not accept an
/// end-entity certificate as its own issuer, so the old shape would fail the
/// trusted arm for a reason that has nothing to do with the property under test.
pub(crate) fn mint_ca_and_server_certificate(tls: &Path) {
    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose,
    };
    // MINTED IN PROCESS (CLOUD-3135): no `openssl` child. A CA with critical
    // `basicConstraints` and `keyCertSign`/`cRLSign`, and a leaf it signed.
    let ca_key = KeyPair::generate().expect("a CA key");
    let mut ca = CertificateParams::new(Vec::<String>::new()).expect("CA parameters");
    ca.distinguished_name
        .push(DnType::CommonName, "Batten Fixture CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca_pem = ca_key.serialize_pem();
    let issuer = CertifiedIssuer::self_signed(ca, ca_key).expect("the self-signed CA");
    // The SAN is what the verifier matches the URL's host against, so a
    // certificate without it fails the trusted arm however well it chains.
    let key = KeyPair::generate().expect("a server key");
    let mut leaf =
        CertificateParams::new(vec![String::from("localhost"), String::from("127.0.0.1")])
            .expect("server parameters");
    leaf.distinguished_name
        .push(DnType::CommonName, "localhost");
    leaf.is_ca = IsCa::ExplicitNoCa;
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let cert = leaf
        .signed_by(&key, &issuer)
        .expect("the CA signs the server");
    for (name, pem) in [
        ("ca.pem", issuer.pem()),
        ("ca.key", ca_pem),
        ("cert.pem", cert.pem()),
        ("key.pem", key.serialize_pem()),
    ] {
        fs::write(tls.join(name), pem).unwrap_or_else(|err| panic!("write {name}: {err}"));
    }
}

/// A loopback HTTPS host serving the files under `root` from the reactor, with
/// a certificate only the CA [`mint_ca_and_server_certificate`] wrote into
/// `tls` signs: `200` and the file, or `404` for a path with no file. Its
/// listener binds its own port and keeps it, so no parallel case can take the
/// port between choosing and listening. Stopped on drop: a connection after
/// that is closed unanswered.
pub(crate) struct TlsWww {
    /// The loopback port it listens on.
    pub(crate) port: u16,
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for TlsWww {
    fn drop(&mut self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The rustls server configuration over `tls`'s `cert.pem` and `key.pem`, as
/// [`mint_ca_and_server_certificate`] wrote them.
pub(crate) fn tls_server_config(tls: &Path) -> std::sync::Arc<rustls::ServerConfig> {
    use rustls_pki_types::pem::PemObject as _;
    let chain: Vec<rustls_pki_types::CertificateDer<'static>> =
        rustls_pki_types::CertificateDer::pem_file_iter(tls.join("cert.pem"))
            .expect("the server certificate")
            .map(|cert| cert.expect("a certificate"))
            .collect();
    let key = rustls_pki_types::PrivateKeyDer::from_pem_file(tls.join("key.pem"))
        .expect("the server key");
    std::sync::Arc::new(
        rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
            rustls_graviola::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("the provider's protocol versions")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("the server certificate and key"),
    )
}

/// Mint a CA into `tls` and serve `root` over HTTPS with it, from the reactor:
/// a task per connection, never a thread or an `openssl` child (CLOUD-3135).
pub(crate) fn tls_www(tls: &Path, root: &Path) -> TlsWww {
    let root = root.to_path_buf();
    // PROCESS-BOUNDARY: the server's one file-serving use; its callers are what is counted
    tls_serve(tls, move |request| {
        let target = request.split_whitespace().nth(1).unwrap_or("/");
        match www_file(&root, target) {
            Some(body) => {
                let mut response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                if !request.starts_with("HEAD") {
                    response.extend_from_slice(&body);
                }
                response
            }
            None => {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            }
        }
    })
}

/// The file under `root` a request for `target` names, its query dropped, or
/// `None` where the tree holds none.
fn www_file(root: &Path, target: &str) -> Option<Vec<u8>> {
    let path = target.split('?').next()?.trim_start_matches('/');
    batten::fsio::stream::source_bytes(root.join(path)).ok()
}

/// The host [`memory_www`] answers for: a name no resolver holds, so a run
/// that is not handed the forge fails instead of dialling somebody.
pub(crate) const MEMORY_WWW: &str = "https://www.invalid";

/// [`tls_www`] with no socket, TLS or certificate: a run's forge answering
/// every request under [`MEMORY_WWW`] from the tree at `root`. For a case whose
/// subject is what was published, never the transport that carried it; a
/// spawned engine cannot be handed it and keeps [`tls_www`].
pub(crate) fn memory_www(root: &Path) -> batten::rest::RunForge {
    let root = root.to_path_buf();
    batten::rest::RunForge::live().with_answering(batten::fetch::Answering::by(Box::new(
        move |calls| {
            calls
                .iter()
                .map(|call| {
                    let target = call
                        .url
                        .strip_prefix(MEMORY_WWW)
                        .ok_or_else(|| anyhow::Error::new(batten::fetch::Declined))?;
                    let (status, body) =
                        www_file(&root, target).map_or((404, Vec::new()), |body| (200, body));
                    let length = body.len().to_string();
                    Ok(batten::fetch::Response {
                        status,
                        body,
                        headers: vec![("content-length".to_owned(), length)],
                    })
                })
                .collect()
        },
    )))
}

/// Mint a CA into `tls` and answer every HTTPS request on loopback with the
/// bytes `respond` makes of its head, from the reactor. The one real TLS
/// server the suite's HTTP cases share: [`tls_www`] is its file-serving use,
/// and a fake's contract case writes the wire answer it compares against.
pub(crate) fn tls_serve(
    tls: &Path,
    respond: impl Fn(&str) -> Vec<u8> + Clone + Send + 'static,
) -> TlsWww {
    mint_ca_and_server_certificate(tls);
    let config = tls_server_config(tls);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("the bound port").port();
    listener
        .set_nonblocking(true)
        .expect("a non-blocking listener for the reactor");
    let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = std::sync::Arc::clone(&stopped);
    let serving = batten_ambient::reactor::spawn(move || async move {
        let Ok(listener) = compio::net::TcpListener::from_std(listener) else {
            return;
        };
        let acceptor = compio::tls::TlsAcceptor::from(config);
        while let Ok((stream, _)) = listener.accept().await {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let (acceptor, respond) = (acceptor.clone(), respond.clone());
            compio::runtime::spawn(async move {
                use compio::io::{AsyncRead as _, AsyncWrite as _, AsyncWriteExt as _};
                let Ok(mut stream) = acceptor.accept(stream).await else {
                    return;
                };
                let mut head = Vec::new();
                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                    let compio::BufResult(read, chunk) =
                        stream.read(Vec::with_capacity(4096)).await;
                    match read {
                        Ok(0) | Err(_) => return,
                        Ok(_) => head.extend_from_slice(&chunk),
                    }
                }
                let response = respond(&String::from_utf8_lossy(&head));
                let _ = stream.write_all(response).await;
                let _ = stream.shutdown().await;
            })
            .detach();
        }
    });
    assert!(serving, "a reactor runs to serve the TLS host");
    TlsWww { port, stopped }
}

/// A directory link on every host the suite runs on: Windows names the kind at
/// creation, so a case whose subject compiles everywhere need not be cfg-gated.
pub(crate) fn link_dir(target: impl AsRef<Path>, link: impl AsRef<Path>) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("the link is made");
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(target, link).expect("the link is made");
}

/// A file link, which may dangle: its target need not exist.
pub(crate) fn link_file(target: impl AsRef<Path>, link: impl AsRef<Path>) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("the link is made");
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(target, link).expect("the link is made");
}

/// This repository's committed config as a step key sees it (CLOUD-2960):
/// read at run time, without the `engine` pin and without the `[[step]]`
/// rows' scheduling ([`batten::step::config_view`]). A case that stages the
/// repository's own rows reads them through this, so it never compiles in the
/// bytes its step does not key; a case whose subject IS the pin or the
/// scheduling reads the file whole and says so.
#[allow(
    dead_code,
    reason = "not every test binary stages the committed config"
)]
pub(crate) fn committed_config_text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../batten.toml");
    batten::fsio::stream::source_text(&path).expect("this repository's batten.toml is readable")
}

/// [`committed_config_text`]'s view: the pin and scheduling removed.
#[allow(dead_code, reason = "not every test binary reads the view")]
pub(crate) fn committed_config() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../batten.toml");
    let text = batten::fsio::stream::source_text(&path)
        .expect("this repository's batten.toml is readable");
    batten::step::config_view(&text).expect("this repository's batten.toml parses")
}

/// The `[land]` table and the one row a fixture's lap runs, for `command`
/// word-split into the row's argv (CLOUD-3129): what `$LAND_VERIFY` named
/// before the lap became its declared groups. Empty for an empty command,
/// which is a lap with nothing to verify.
#[allow(dead_code, reason = "not every test binary declares a lap")]
pub(crate) fn land_gate_toml(command: &str) -> String {
    let argv: Vec<&str> = command.split_whitespace().collect();
    if argv.is_empty() {
        return String::new();
    }
    let run = argv
        .iter()
        .map(|word| format!("{word:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "\n[land]\ngroups = [\"lap-gate\"]\n\n\
         [[step]]\nid = \"lap-gate\"\ngroup = \"lap-gate\"\nrun = [{run}]\n"
    )
}

/// [`land_gate_toml`] appended to `repo`'s `batten.toml` and committed, so the
/// fixture's lap runs `command` as its one declared row.
#[allow(dead_code, reason = "not every test binary declares a lap")]
pub(crate) fn declare_land_gate(repo: &Path, command: &str) {
    const GROUPS: &str = "groups = [\"lap-gate\"]";
    const ROW: &str = "\n# lap-gate row\n";
    let argv: Vec<&str> = command.split_whitespace().collect();
    if argv.is_empty() {
        return;
    }
    let path = repo.join("batten.toml");
    let config =
        batten::fsio::stream::source_text(&path).unwrap_or_else(|_| String::from("version = 1\n"));
    // ONE DECLARATION, REPLACED: an earlier gate's row and groups line go, so
    // a second call never writes a second table.
    let base = config.split(ROW).next().unwrap_or(&config);
    let base: String = base
        .lines()
        .filter(|line| *line != GROUPS)
        .flat_map(|line| [line, "\n"])
        .collect();
    // A FIXTURE'S OWN `[land]` TABLE is kept, the groups line added to it.
    let base = if base.lines().any(|line| line == "[land]") {
        base.replacen("[land]\n", &format!("[land]\n{GROUPS}\n"), 1)
    } else {
        format!("{base}\n[land]\n{GROUPS}\n")
    };
    let run = argv
        .iter()
        .map(|word| format!("{word:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let declared =
        format!("{base}{ROW}[[step]]\nid = \"lap-gate\"\ngroup = \"lap-gate\"\nrun = [{run}]\n");
    // COMMITTED ONLY WHEN IT CHANGED, so a repeat call keeps HEAD, and with it
    // any receipt keyed to HEAD.
    if declared == config {
        return;
    }
    std::fs::write(&path, declared).expect("write the lap's config");
    git_in(repo, &["add", "batten.toml"]);
    git_in(repo, &["commit", "-qm", "declare the lap's gate"]);
}

/// Every row the lap runs, as `(id, run argv)` (CLOUD-3129): the rows of each
/// group `[land] groups` names, a `NAME=N` jobs bound read as its NAME. What
/// the retired `verify` task chain was, read off the config the lap reads.
#[allow(dead_code, reason = "not every test binary reads the lap")]
pub(crate) fn lap_rows() -> Vec<(String, Vec<String>)> {
    let config = committed_config_text();
    let block: String = config
        .lines()
        .skip_while(|line| *line != "[land]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .flat_map(|line| [line, "\n"])
        .collect();
    let land: toml::Table = toml::from_str(&block).expect("the `[land]` block parses");
    let groups: Vec<String> = land
        .get("groups")
        .and_then(toml::Value::as_array)
        .expect("`[land] groups`")
        .iter()
        .filter_map(toml::Value::as_str)
        .map(|entry| entry.split('=').next().unwrap_or(entry).to_owned())
        .collect();
    committed_steps()
        .iter()
        .filter(|row| {
            row.get("group")
                .and_then(toml::Value::as_str)
                .is_some_and(|group| groups.iter().any(|lap| lap == group))
        })
        .map(|row| {
            let id = row
                .get("id")
                .and_then(toml::Value::as_str)
                .unwrap_or_default();
            let run = row
                .get("run")
                .and_then(toml::Value::as_array)
                .map_or_default(|words| {
                    words
                        .iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                });
            (id.to_owned(), run)
        })
        .collect()
}

/// The committed step table's rows, read whole (CLOUD-2974): a case whose
/// subject is a row's `run`, `group` or `exclude` reads what [`committed_config`]'s
/// view strips, so the one other read of the checkout config is here too.
#[allow(dead_code, reason = "not every test binary reads the step table")]
pub(crate) fn committed_steps() -> Vec<toml::Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../batten.toml");
    let text = batten::fsio::stream::source_text(&path)
        .expect("this repository's batten.toml is readable");
    // ONLY THE STEP BLOCKS ARE PARSED (CLOUD-3129): the whole file is over the
    // trophy budget on its own. A table header sits at column 0, so a block runs
    // from `[[step]]` (or a `[step.…]` / `[[step.…]]` subtable) to the next
    // header that is neither; an array element or a string never starts a line
    // with `[` unindented.
    let mut steps = String::with_capacity(text.len() / 4);
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with('[') {
            inside = line.starts_with("[[step]]")
                || line.starts_with("[step.")
                || line.starts_with("[[step.");
        }
        if inside {
            steps.push_str(line);
            steps.push('\n');
        }
    }
    let table: toml::Value = toml::from_str(&steps).expect("this repository's step rows parse");
    table
        .get("step")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// [`committed_config`] written as `batten.toml` in a scratch directory of its
/// own, for a case that loads the config by path (CLOUD-2960).
#[allow(dead_code, reason = "not every test binary loads the committed config")]
pub(crate) fn committed_config_file(name: &str) -> PathBuf {
    // ONE DIRECTORY PER CALL: cases of one module run in parallel, and a name
    // shared between them lets one case clear the file another is reading.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = scratch(&format!(
        "committed-config-{name}-{}-{call}",
        std::process::id()
    ));
    let path = dir.join("batten.toml");
    std::fs::write(&path, committed_config()).expect("the committed config view is writable");
    path
}

/// A fifo at `path` (moved from `mutate`, CLOUD-2991). Compiled on every
/// target so `cross-check` type-checks its callers; a caller off Unix returns
/// before reaching it, by `cfg!`.
///
/// IN PROCESS ON EVERY UNIX (CLOUD-2904, CLOUD-3135): `mkfifoat` makes it
/// where `mkfifo` cost a fork and a PATH search per fifo, macOS included.
#[cfg(unix)]
pub(crate) fn fifo(path: &Path) {
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        path,
        rustix::fs::Mode::from_raw_mode(0o600),
    )
    .unwrap_or_else(|err| panic!("mkfifo {}: {err}", path.display()));
}

/// Block until `pid`, no child of this case, has exited, a zombie included.
/// A consumer of the reactor's one shared watch for that pid
/// (`batten_ambient::exit`), never a pidfd polled here.
#[cfg(unix)]
pub(crate) fn await_gone(pid: u32) {
    batten_ambient::exit::of(pid)
        .expect("a live pid")
        .wait()
        .expect("the exit is watched");
}

/// A gzipped tar of `entries` (archive path, bytes, mode), built in memory:
/// a release archive fixture with no staging tree on disk and no `tar` child
/// (CLOUD-3135). A parent directory is implied by its files' paths, as an
/// extractor creates it.
pub(crate) fn targz(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    for (path, bytes, mode) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(u64::try_from(bytes.len()).expect("an entry's size"));
        header.set_mode(*mode);
        header.set_entry_type(tar::EntryType::Regular);
        archive
            .append_data(&mut header, path, *bytes)
            .expect("append an entry");
    }
    archive
        .into_inner()
        .expect("finish the tar")
        .finish()
        .expect("finish the gzip")
}

/// When `pid` exits, open `fifo` for writing WITHOUT BLOCKING: a reader parked
/// on it then reads EOF, and with no reader left the open fails at once. The
/// wake runs on the reactor after the shared exit watch fires; no thread
/// waits for it.
#[cfg(unix)]
pub(crate) fn wake_on_exit(pid: u32, fifo: &Path) {
    let fifo = fifo.to_path_buf();
    let armed = batten_ambient::exit::of(pid)
        .expect("a live pid")
        .then(move || {
            use std::os::unix::fs::OpenOptionsExt as _;
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(rustix::fs::OFlags::NONBLOCK.bits().cast_signed())
                .open(&fifo);
        });
    assert!(armed, "a reactor runs to watch {pid}");
}

/// Whether `pid` runs in a lap's cgroup, so a lap's end or the next start
/// reaches it whatever session it moved to. Read while it lives.
pub(crate) fn in_a_lap_cgroup(pid: &str) -> bool {
    batten::fsio::stream::source_text(format!("/proc/{}/cgroup", pid.trim()))
        .is_ok_and(|groups| groups.contains("batten-lap-"))
}

/// Block until the process `pidfd` names has exited (CLOUD-2991): the pidfd
/// reads ready then, a zombie included. Held from before the wait, so a reused
/// pid is never mistaken for it.
#[cfg(target_os = "linux")]
pub(crate) fn await_gone_fd(pidfd: &std::os::fd::OwnedFd) {
    let mut fds = [rustix::event::PollFd::new(
        pidfd,
        rustix::event::PollFlags::IN,
    )];
    while let Err(rustix::io::Errno::INTR) = rustix::event::poll(&mut fds, None) {}
}

/// A repository policy module's text, read when the case runs, never compiled in.
///
/// `batten mutate sweep` mutates `policy/*.rego` in place and reruns the
/// already-built suite; an `include_str!` froze the unmutated text into the
/// binary, so every row whose suite embedded its module SURVIVED in 0 s without
/// the module being read at all.
pub(crate) fn policy_module(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../policy")
        .join(name);
    batten::fsio::stream::source_text(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The data homes this process's environment names explicitly: the XDG one,
/// and Windows' roaming folder. Read here, the one place a suite names them
/// (`primitives::no_suite_sets_the_state_dir_variables_itself`).
pub(crate) fn named_data_homes() -> Vec<PathBuf> {
    ["XDG_DATA_HOME", "APPDATA"]
        .iter()
        .filter_map(|name| batten_ambient::host::var(name))
        .map(PathBuf::from)
        .collect()
}

/// The engine binary this run executes, resolved at run time.
///
/// NEXTEST NAMES IT FOR AN ARCHIVED RUN (8 Dec): `env!("CARGO_BIN_EXE_batten")`
/// is fixed at compile time to the shared `target/debug/batten`, which any
/// build in the checkout rewrites, so a lap's archived suite ran a binary from
/// a later commit and six engine-pin cases saw two versions. An archive's run
/// sets `NEXTEST_BIN_EXE_batten` to its own extracted copy.
pub(crate) fn batten_exe() -> &'static str {
    static EXE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    EXE.get_or_init(|| {
        batten_ambient::host::var("NEXTEST_BIN_EXE_batten")
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_batten").to_owned())
    })
}

/// The committed policy, loaded once per case process from the committed
/// config and modules (CLOUD-2904): the trophy's in-process decision.
///
/// READS ONLY COMMITTED FILES (`batten.toml`, `policy/`), so no fixture copy
/// is needed; the boundary's tree facts (HEAD, refs, receipts) are
/// [`batten::hook::Facts::none`], could-not-look, which every row allows on.
pub(crate) fn committed_policy() -> &'static batten::hook::Policy {
    static POLICY: std::sync::OnceLock<batten::hook::Policy> = std::sync::OnceLock::new();
    POLICY.get_or_init(|| committed_policy_for(&batten::run_cache::ParseCache::off()))
}

/// [`committed_policy`] loaded for `run`: a row's modifiers judge the checkout
/// the run stands in.
pub(crate) fn committed_policy_for(run: &batten::run_cache::ParseCache) -> batten::hook::Policy {
    // THE RUN'S SHARED COMPILED-POLICY CACHE (CLOUD-2904): this load
    // touches no scratch, so nothing else in the case points the cache
    // there, and every case compiled every module cold (~430 ms).
    share_compiled_policy();
    let root = at_root(".");
    let resolved = batten::loader::resolve::resolve(
        &batten::run_cache::ParseCache::off(),
        &root,
        &batten::loader::resolve::Overrides::default(),
    )
    .expect("the committed config resolves");
    batten::hook::Policy::from_resolved(
        &run.clone().with_host_env(session_env()),
        &resolved,
        batten::config_model::Harness::ClaudeCode,
        &root,
        None,
        &|_| true,
    )
    .expect("the committed policy loads")
}

/// The committed policy's decision on `raw` and its advisories, one rendered
/// finding per line, over a call the boundary placed in the repository at
/// `root`: what the binary run there prints on its two streams. A module that
/// judges only a call reaching a repository (`input.call.roots`) sees one.
pub(crate) fn said_at(raw: &str, root: &Path) -> Option<String> {
    use batten::hook::Decision;
    let envelope = batten::hook::decode(batten::config_model::Harness::ClaudeCode, raw)?;
    let stop = batten::stop::StopFacts::default();
    let placed = root
        .canonicalize()
        .expect("the root canonicalises")
        .to_string_lossy()
        .into_owned();
    let reach = batten::hook::Reach {
        cwd: Some(placed.clone()),
        roots: Some(vec![placed]),
        home: None,
        grade: None,
    };
    let facts = batten::hook::Facts::none(&stop).with_reach(&reach);
    let mut said = match composed(committed_policy(), &envelope, &facts) {
        Decision::Deny(refusal) => {
            format!(
                "\"deny\"\n{}",
                refusal.render_finding(batten::refusal::Arm::Full)
            )
        }
        Decision::Ask(refusal) => {
            format!(
                "\"ask\"\n{}",
                refusal.render_finding(batten::refusal::Arm::Full)
            )
        }
        Decision::Preapproved(refusal) => {
            format!(
                "\"allow\"\n{}",
                refusal.render_finding(batten::refusal::Arm::Full)
            )
        }
        Decision::Allow | Decision::Repaired(_) => String::new(),
    };
    for (_, refusal) in batten::hook::nonblocking_findings(
        &batten_fsio::disk::Disk,
        committed_policy(),
        &envelope,
        &facts,
    ) {
        said.push('\n');
        said.push_str(&refusal.render_finding(batten::refusal::Arm::Full));
    }
    Some(said)
}

/// The committed policy's decision on a Claude Code payload, in-process,
/// rendered as text: `deny`/`ask` and the finding line, or empty for an allow.
/// `None` where the payload does not decode, which the boundary allows.
pub(crate) fn decide(raw: &str) -> Option<String> {
    decide_composed(committed_policy(), raw)
}

/// The decision as the binary's boundary composes it with no handler
/// (`compose` in `lib.rs`): the engine's answer whole, then a module's
/// `preapprove` asked only on `Allow`. `adjudicate` alone never mints a grant
/// (only the boundary does), so a case reading it saw every grant as a silent
/// allow (CLOUD-2904).
pub(crate) fn composed(
    policy: &batten::hook::Policy,
    envelope: &batten::hook::Envelope,
    facts: &batten::hook::Facts<'_>,
) -> batten::hook::Decision {
    match batten::hook::adjudicate(&batten_fsio::disk::Disk, policy, envelope, facts) {
        batten::hook::Decision::Allow => batten::hook::policy_preapproval(policy, envelope, facts)
            .map_or(
                batten::hook::Decision::Allow,
                batten::hook::Decision::Preapproved,
            ),
        decided => decided,
    }
}

/// [`decide`]'s body.
fn decide_composed(policy: &batten::hook::Policy, raw: &str) -> Option<String> {
    use batten::hook::Decision;
    let envelope = batten::hook::decode(batten::config_model::Harness::ClaudeCode, raw)?;
    let stop = batten::stop::StopFacts::default();
    let facts = batten::hook::Facts::none(&stop);
    // AS THE BOUNDARY COMPOSES IT (`compose`, no handler): the engine's answer
    // whole, then a module's `preapprove` asked only on `Allow`. `adjudicate`
    // alone never mints a grant, so every granted call read as a silent allow.
    let decision = composed(policy, &envelope, &facts);
    Some(match decision {
        Decision::Allow => String::new(),
        Decision::Deny(refusal) => format!(
            "\"deny\"\n{}",
            refusal.render_finding(batten::refusal::Arm::Full)
        ),
        Decision::Ask(refusal) => format!(
            "\"ask\"\n{}",
            refusal.render_finding(batten::refusal::Arm::Full)
        ),
        // A grant: the host's `allow` document.
        Decision::Preapproved(refusal) => format!(
            "\"allow\"\n{}",
            refusal.render_finding(batten::refusal::Arm::Full)
        ),
        Decision::Repaired(_) => "\"repaired\"".to_owned(),
    })
}

/// [`decide`]'s verdict word (`deny`, `ask`, `allow` for a grant) and its
/// finding line, or `None` for a silent allow — "left to the host".
pub(crate) fn decided(raw: &str) -> Option<(String, String)> {
    decided_by(committed_policy(), raw)
}

/// [`decided`] by `policy`.
pub(crate) fn decided_by(policy: &batten::hook::Policy, raw: &str) -> Option<(String, String)> {
    let text = decide_composed(policy, raw)?;
    let (word, reason) = text.split_once('\n').unwrap_or((&text, ""));
    let word = word.trim_matches('"');
    (!word.is_empty()).then(|| (word.to_owned(), reason.to_owned()))
}

/// [`decided`] under a policy loaded from `config` alone, in a scratch
/// directory holding nothing but that `batten.toml` — no repository, no
/// spawn (CLOUD-2904).
pub(crate) fn decided_under(name: &str, config: &str, raw: &str) -> Option<(String, String)> {
    use batten::hook::Decision;
    // OUTSIDE THE TREE (CLOUD-2904): the decision is over a config and a
    // payload, no repository, and a scratch dir under `target/` discovers the
    // checkout holding this build, which the discovery guard refuses.
    let dir = scratch_outside_tree("decided-under", name);
    write(&dir, "batten.toml", config);
    let resolved = batten::loader::resolve::resolve(
        &batten::run_cache::ParseCache::off(),
        &dir,
        &batten::loader::resolve::Overrides::default(),
    )
    .expect("the config resolves");
    let policy = policy_in_session(
        &resolved,
        batten::config_model::Harness::ClaudeCode,
        &dir,
        None,
        &|_| true,
    )
    .expect("the policy loads");
    let envelope = batten::hook::decode(batten::config_model::Harness::ClaudeCode, raw)?;
    let stop = batten::stop::StopFacts::default();
    let (word, refusal) = match composed(&policy, &envelope, &batten::hook::Facts::none(&stop)) {
        Decision::Allow | Decision::Repaired(_) => return None,
        Decision::Deny(refusal) => ("deny", refusal),
        Decision::Ask(refusal) => ("ask", refusal),
        Decision::Preapproved(refusal) => ("allow", refusal),
    };
    Some((
        word.to_owned(),
        refusal.render_finding(batten::refusal::Arm::Full),
    ))
}

/// [`decided`] under `config` read in place of the committed one, with the
/// checkout's own policy modules (CLOUD-2904): `config_in` moves layer 1 only,
/// as the boundary's own config-write probe does. Loaded once per process.
pub(crate) fn decided_with_config(config: fn() -> String, raw: &str) -> Option<(String, String)> {
    use batten::hook::Decision;
    let policy = policy_with_config(config);
    let envelope = batten::hook::decode(batten::config_model::Harness::ClaudeCode, raw)?;
    let stop = batten::stop::StopFacts::default();
    let (word, refusal) = match composed(policy, &envelope, &batten::hook::Facts::none(&stop)) {
        Decision::Allow | Decision::Repaired(_) => return None,
        Decision::Deny(refusal) => ("deny", refusal),
        Decision::Ask(refusal) => ("ask", refusal),
        Decision::Preapproved(refusal) => ("allow", refusal),
    };
    Some((
        word.to_owned(),
        refusal.render_finding(batten::refusal::Arm::Full),
    ))
}

/// The grant a module answers a PERMISSION event with under `config`, as the
/// granting rule's id (CLOUD-2768): `hook::permission_grant` over the policy
/// [`decided_with_config`] loads. A permission event's grant is never in the
/// composed decision, so a case asserting "left to the host" asks this.
pub(crate) fn permission_granted_with_config(config: fn() -> String, raw: &str) -> Option<String> {
    let envelope = batten::hook::decode(batten::config_model::Harness::ClaudeCode, raw)?;
    let policy = policy_with_config(config);
    let host = policy.host_on(&batten_ambient::host::HostEnv::default());
    batten::hook::permission_grant(
        &batten::run_cache::ParseCache::off(),
        policy,
        &envelope,
        host,
    )
}

/// The policy `config` loads over the checkout's own modules, once per process.
fn policy_with_config(config: fn() -> String) -> &'static batten::hook::Policy {
    static POLICY: std::sync::OnceLock<batten::hook::Policy> = std::sync::OnceLock::new();
    POLICY.get_or_init(|| {
        // The run's shared compiled-policy cache, as [`committed_policy`].
        share_compiled_policy();
        let root = at_root(".");
        let dir = scratch_outside_tree("config-in", &std::process::id().to_string());
        write(&dir, "batten.toml", &config());
        let mut overrides = batten::loader::resolve::Overrides::default();
        overrides.config_in = Some(dir.to_string_lossy().into_owned());
        let resolved = batten::loader::resolve::resolve(
            &batten::run_cache::ParseCache::off(),
            &root,
            &overrides,
        )
        .expect("the config resolves");
        policy_in_session(
            &resolved,
            batten::config_model::Harness::ClaudeCode,
            &root,
            None,
            &|_| true,
        )
        .expect("the policy loads")
    })
}

/// [`committed_fixture_with_substitution`]'s config, as text.
pub(crate) fn substitution_config() -> String {
    let mut config = protected_config();
    config.push_str(SUBSTITUTION_ROW);
    config
}

/// The exit-code adapter's reading of [`decided`] (CLOUD-2904): a deny, or an
/// ask nothing can answer, is `2` with its cause; anything else `0`.
pub(crate) fn decided_exit(raw: &str) -> (Option<i32>, String) {
    match decided(raw) {
        Some((word, cause)) if word == "deny" || word == "ask" => (Some(2), cause),
        _ => (Some(0), String::new()),
    }
}

/// The committed task `name`'s `run` entries, each as the argv `bash -c` would
/// hand the binary: `{{vars.*}}` resolved as mise resolves them under `env`
/// (a `get_env` default unless `env` names the variable), the leading
/// `{{vars.batten}}` dropped, and the line split into words with its quoting
/// removed.
///
/// THE TASK'S OWN WIRING, READ IN PROCESS (CLOUD-2904): a case hands these to
/// the library's decision rather than spawning mise, so what it proves is the
/// committed argv — its verb, its `--input` rows, its quoting — and not a copy.
pub(crate) fn task_argv(name: &str, env: &[(&str, &str)]) -> Vec<Vec<String>> {
    let block = task_block_template(name).unwrap_or_else(|| panic!("[tasks.{name}] is committed"));
    let parsed: toml::Value = toml::from_str(&block).expect("a task block is a TOML table");
    let run = parsed
        .get("tasks")
        .and_then(toml::Value::as_table)
        .and_then(|tasks| tasks.values().next())
        .and_then(|task| task.get("run"))
        .cloned()
        .unwrap_or_else(|| panic!("[tasks.{name}] has a run"));
    let lines: Vec<String> = match run {
        toml::Value::String(line) => vec![line],
        toml::Value::Array(lines) => lines
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect(),
        other => panic!("[tasks.{name}] run is {other:?}"),
    };
    lines
        .iter()
        .map(|line| {
            let line = mise_vars(line, env);
            let words = shell_words(&line);
            assert_eq!(
                words.first().map(String::as_str),
                Some(BATTEN_VAR),
                "[tasks.{name}] runs the engine: {line}"
            );
            words[1..].to_vec()
        })
        .collect()
}

/// The marker [`mise_vars`] leaves where `{{vars.batten}}` stood.
const BATTEN_VAR: &str = "\u{0}batten";

/// `line` with every `{{vars.NAME}}` resolved from the committed `[vars]`.
fn mise_vars(line: &str, env: &[(&str, &str)]) -> String {
    static VARS: std::sync::LazyLock<toml::Table> = std::sync::LazyLock::new(|| {
        let manifest =
            batten::fsio::stream::source_text(at_root("mise.toml")).expect("the task manifest");
        let parsed: toml::Table = toml::from_str(&manifest).expect("the task manifest is TOML");
        parsed
            .get("vars")
            .and_then(toml::Value::as_table)
            .cloned()
            .unwrap_or_default()
    });
    let getenv =
        regex::Regex::new(r"^\{\{\s*get_env\(name='([A-Z_]+)',\s*default='([^']*)'\)\s*\}\}$")
            .expect("the get_env shape compiles");
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find("{{vars.") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "{{vars.".len()..];
        let end = after.find("}}").expect("a vars reference closes");
        let name = &after[..end];
        if name == "batten" {
            out.push_str(BATTEN_VAR);
        } else {
            let template = VARS
                .get(name)
                .and_then(toml::Value::as_str)
                .unwrap_or_else(|| panic!("[vars] declares {name}"));
            let value = getenv.captures(template).map_or_else(
                || template.to_owned(),
                |found| {
                    env.iter()
                        .find(|(key, _)| *key == &found[1])
                        .map_or_else(|| found[2].to_owned(), |(_, value)| (*value).to_owned())
                },
            );
            out.push_str(&value);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// `line` split into words as a POSIX shell splits it, quotes removed.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    for ch in line.chars() {
        match (quote, ch) {
            (Some(open), close) if open == close => quote = None,
            (None, '\'' | '"') => {
                quote = Some(ch);
                word.get_or_insert_with(String::new);
            }
            (None, space) if space.is_whitespace() => words.extend(word.take()),
            (_, other) => word.get_or_insert_with(String::new).push(other),
        }
    }
    assert!(quote.is_none(), "an unclosed quote: {line}");
    words.extend(word);
    words
}

/// What the committed `record derive` + `check --rule` task `name` answers
/// over `stdin` in `dir`, in process: `(exit, output)` on the task's table —
/// `1` when the reading refuses (the check entry never runs), `2` when the
/// preset refuses the record, `0` otherwise. Each refusal is one
/// `batten deny <rule> at <pointer>` line after the record.
pub(crate) fn record_task(
    dir: &Path,
    name: &str,
    env: &[(&str, &str)],
    stdin: &str,
) -> (Option<i32>, String) {
    use std::fmt::Write as _;
    let argv = task_argv(name, env);
    assert_eq!(
        argv.len(),
        2,
        "[tasks.{name}] records, then checks: {argv:?}"
    );
    let (derive, check) = (&argv[0], &argv[1]);
    assert_eq!(&derive[..2], ["record", "derive"], "{derive:?}");
    assert_eq!(&check[..2], ["check", "--rule"], "{check:?}");
    let family = derive[2].clone();
    let mut inputs = std::collections::BTreeMap::new();
    let mut words = derive[3..].iter();
    while let Some(flag) = words.next() {
        assert_eq!(flag, "--input", "{derive:?}");
        let pair = words.next().expect("an --input carries a value");
        let (key, value) = pair.split_once('=').expect("an --input is key=value");
        inputs.insert(key.to_owned(), value.to_owned());
    }
    // The reading resolves its authority and its history from where the run
    // stands, as the task does under `dir = "{{cwd}}"`.
    let overrides = batten::loader::resolve::Overrides::default();
    let record = match batten::record::derive_reading(
        &standing_in(dir),
        dir,
        &mut batten::input::Input::new(Some(String::new()), None, None),
        &family,
        &inputs,
        &overrides,
        Some(stdin),
    ) {
        Ok(record) => record,
        Err(why) => return (Some(1), format!("{why:#}")),
    };
    let found = batten::board_check::record_refusals(&family, &record).expect("the preset decides");
    let mut text = record;
    for violation in &found {
        let rule = violation.rule.as_deref().unwrap_or_default();
        let pointer = batten::verdict::render_subjects(&violation.subjects);
        let _ = writeln!(text, "batten deny {rule} at {pointer}");
    }
    (Some(if found.is_empty() { 0 } else { 2 }), text)
}

/// A repository written in process with gix (CLOUD-2904): no `git` spawn, so a
/// fixture's history costs microseconds rather than a process per commit.
pub(crate) struct GixRepo {
    /// The repository, opened over `dir`.
    pub repo: gix::Repository,
}

impl GixRepo {
    /// `git init` in `dir`, with a fixed committer.
    pub(crate) fn init(dir: &Path) -> Self {
        Self::layout(dir);
        let repo = gix::open(dir).expect("open the fixture");
        Self { repo }
    }

    /// The layout git reads, and no handle on it: a caller that only needs a
    /// repository ROOT skips `gix::open`, which reads the user's and the
    /// system's git configuration for a handle nothing uses (CLOUD-2904).
    pub(crate) fn layout(dir: &Path) {
        // THE LAYOUT GIT READS, WRITTEN DIRECTLY (CLOUD-2904): `gix::init` also
        // lays down its template set and resolves the configuration it just
        // wrote — 1.9M of a 36M-instruction case (callgrind, 12 Dec) for files
        // no fixture reads.
        let git = dir.join(".git");
        for sub in ["objects", "refs/heads", "refs/tags"] {
            fs::create_dir_all(git.join(sub)).expect("the git layout");
        }
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
        fs::write(
            git.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n",
        )
        .expect("config");
    }

    fn who() -> gix::actor::Signature {
        gix::actor::Signature {
            name: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            time: gix::date::Time::new(1_700_000_000, 0),
        }
    }

    /// A commit of `files` (flat, root-level) over `parent`, with `message`.
    pub(crate) fn commit(
        &self,
        parent: Option<gix::ObjectId>,
        files: &[(&str, &str)],
        message: &str,
    ) -> gix::ObjectId {
        let mut entries: Vec<gix::objs::tree::Entry> = files
            .iter()
            .map(|(name, body)| gix::objs::tree::Entry {
                mode: gix::objs::tree::EntryKind::Blob.into(),
                filename: (*name).into(),
                oid: self
                    .repo
                    .write_blob(body.as_bytes())
                    .expect("blob")
                    .detach(),
            })
            .collect();
        entries.sort_by(|left, right| left.filename.cmp(&right.filename));
        let tree = self
            .repo
            .write_object(&gix::objs::Tree { entries })
            .expect("tree")
            .detach();
        self.repo
            .write_object(&gix::objs::Commit {
                tree,
                parents: parent.into_iter().collect(),
                author: Self::who(),
                committer: Self::who(),
                encoding: None,
                message: message.into(),
                extra_headers: Vec::new(),
            })
            .expect("commit")
            .detach()
    }

    /// Point the full ref `name` at `id`.
    pub(crate) fn point(&self, name: &str, id: gix::ObjectId) {
        // A LOOSE REF WRITTEN AS A FILE, NO REFLOG (CLOUD-2904): gix's ref
        // transaction signs a reflog line, and resolving that signature reads
        // the local time zone — 3.9M of a 56.9M-instruction case (callgrind,
        // 12 Dec). A fixture's history is never read through its reflog.
        let path = self.repo.git_dir().join(name);
        fs::create_dir_all(path.parent().expect("a ref has a parent")).expect("the ref directory");
        fs::write(path, format!("{id}\n")).expect("a ref");
    }

    /// An annotated tag `name` over `target`, its ref written.
    pub(crate) fn annotated(&self, name: &str, target: gix::ObjectId) {
        let tag = self
            .repo
            .write_object(&gix::objs::Tag {
                target,
                target_kind: gix::objs::Kind::Commit,
                name: name.into(),
                tagger: Some(Self::who()),
                message: format!("{name}\n").into(),
                signature: None,
            })
            .expect("tag")
            .detach();
        self.point(&format!("refs/tags/{name}"), tag);
    }

    /// HEAD on `branch`, which points at `id`.
    pub(crate) fn checkout(&self, branch: &str, id: gix::ObjectId) {
        let name = format!("refs/heads/{branch}");
        self.point(&name, id);
        std::fs::write(self.repo.path().join("HEAD"), format!("ref: {name}\n")).expect("HEAD");
    }
}

/// `batten adjudicate --harness exit-code` over `payload` in `dir`, in process
/// (CLOUD-2904): `(exit, stdout, stderr)` as the binary reports them — a deny
/// is its line on stderr and `2`, a usage error `1`, anything else `3`.
pub(crate) fn adjudicate_in(dir: &Path, payload: &str) -> (Option<i32>, String, String) {
    adjudicate_as(dir, &["--harness", "exit-code"], payload)
}

/// [`adjudicate_in`] under the verb's own flags: `--harness <name>` and an
/// optional `--instant <epoch>`, as a spawned `adjudicate` would take them.
pub(crate) fn adjudicate_as(
    dir: &Path,
    flags: &[&str],
    payload: &str,
) -> (Option<i32>, String, String) {
    adjudicate_under(session_env(), dir, flags, payload)
}

/// The variable a Claude Code cloud session exports, and its value: what the
/// `claude-code-cloud` preset's activation detects (18 Dec).
pub(crate) const CLOUD_SESSION: (&str, &str) = ("CLAUDE_CODE_REMOTE", "true");

/// [`spawn_env`] stating the session the hook cases model: a Claude Code
/// cloud session, this repository's own (18 Dec). Sealed first, so the marker
/// is stated, never inherited; a case about a developer's machine sets
/// `CLAUDE_CODE_REMOTE` to anything else, and a case under another harness is
/// out of the cloud preset's reach whatever it says.
pub(crate) fn session_env() -> batten_ambient::host::HostEnv {
    spawn_env().set(CLOUD_SESSION.0, CLOUD_SESSION.1)
}

/// [`batten::hook::Policy::from_resolved`] loaded inside [`session_env`], so a
/// conditional preset's activation reads the stated session, never the
/// machine running the suite.
pub(crate) fn policy_in_session(
    resolved: &batten::loader::resolve::Resolved,
    harness: batten::config_model::Harness,
    root: &Path,
    reference: Option<&str>,
    answers: &dyn Fn(&str) -> bool,
) -> anyhow::Result<batten::hook::Policy> {
    use batten::hook::Policy;
    Policy::from_resolved(
        &batten::run_cache::ParseCache::off().with_host_env(session_env()),
        resolved,
        harness,
        root,
        reference,
        answers,
    )
}

/// This process's directory, moved once to the suite's own scratch, which is in
/// no repository (task 58). A verb's directory is its run's value; a reader left
/// on the process's own finds nothing here and fails its case, where in the
/// runner's directory it read, and once wrote, this checkout.
fn stand_outside_every_repository() {
    static MOVED: std::sync::Once = std::sync::Once::new();
    MOVED.call_once(|| {
        batten_ambient::process::stand_in(&outside_tmp()).expect("the suite's scratch");
    });
}

/// A run standing in `dir`, its parse cache off: what a case hands a library
/// call that reads its repository from where the run is.
pub(crate) fn standing_in(dir: &Path) -> batten::run_cache::ParseCache {
    stand_outside_every_repository();
    batten::run_cache::ParseCache::off()
        .with_cwd(dir)
        .expect("the fixture's directory")
}

/// [`adjudicate_as`] under `env` in place of [`spawn_env`]: a case that means a
/// host variable (`BASH_MAX_TIMEOUT_MS`, say) sets it on the spawn's scope,
/// as a spawned case sets it on the child (CLOUD-2904). The run's parse cache
/// carries `env`, and nothing is installed for the process.
pub(crate) fn adjudicate_under(
    env: batten_ambient::host::HostEnv,
    dir: &Path,
    flags: &[&str],
    payload: &str,
) -> (Option<i32>, String, String) {
    let mut harness = batten::config_model::Harness::ExitCode;
    let mut instant = batten_ambient::clock::real::wall();
    let mut promoted = false;
    let mut words = flags.iter();
    while let Some(flag) = words.next() {
        // `--fail-on-warning` is the one switch, the global flag a spawned
        // census case passed before the verb.
        if *flag == "--fail-on-warning" {
            promoted = true;
            continue;
        }
        let value = words.next().expect("a flag carries its value");
        match *flag {
            "--harness" => {
                harness = batten_facts::json::from_value(batten_facts::json::Value::from(*value))
                    .unwrap_or_else(|_| panic!("a harness named {value}"));
            }
            "--instant" => {
                let seconds: u64 = value.parse().expect("an epoch second");
                instant = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            }
            other => panic!("adjudicate takes no {other} in process"),
        }
    }
    // THE BOUNDARY'S OPEN SCOPE (CLOUD-3129): `enter` holds one over the hook
    // call, so its repository discoveries share one open. Without it each
    // in-process call walked and opened the fixture afresh, ~48 discoveries a
    // call, which is a cost the binary never pays.
    let _opens = batten::git::open_scope();
    let mut out = Vec::new();
    let mut err = Vec::new();
    // THE SPAWN'S ENVIRONMENT, IN PROCESS (CLOUD-2904): what [`batten_as`] pins
    // and removes, answered through the engine's host-environment seam, so
    // this path decides what the spawned hook decides.
    let forge = batten::rest::RunForge::live().with_env(env.clone());
    let cache = standing_in(dir).with_host_env(env);
    let answered = batten::adjudicate_payload_promoted(
        (&cache, &forge),
        harness,
        instant,
        promoted,
        payload,
        &mut out,
        &mut err,
    );
    let code = match answered {
        Ok(code) => code.code(),
        Err(failure) => {
            if let Some(denial) = failure.downcast_ref::<batten::Denial>() {
                batten::output::verdict(&mut err, &denial.to_string())
                    .expect("a Vec takes a write");
                batten::exit::ExitCode::Violation.code()
            } else if failure.downcast_ref::<batten::UsageError>().is_some() {
                err.extend(format!("{failure:#}\n").bytes());
                batten::exit::ExitCode::Usage.code()
            } else {
                err.extend(format!("{failure:#}\n").bytes());
                batten::exit::ExitCode::Internal.code()
            }
        }
    };
    (
        Some(code),
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

/// This repository's committed config (with `extra` appended) and its
/// `policy/*.rego` modules, written to a fresh scratch repository and committed
/// in process with gix, HEAD on `branch` (CLOUD-2904): the fixture the hook
/// cases built with `Fixture::new(..).config(..).git().base_commit()` and a
/// module copy, without a `git` spawn.
pub(crate) fn committed_policy_repo(name: &str, extra: &str, branch: &str) -> PathBuf {
    policy_repo_over(name, &format!("{}{extra}", committed_config()), branch)
}

/// [`committed_policy_repo`] over `config` rather than the committed authority.
pub(crate) fn policy_repo_over(name: &str, config: &str, branch: &str) -> PathBuf {
    policy_repo_with(name, config, branch, &[])
}

/// [`policy_repo_over`] with `extra` files (repo-relative, nested allowed)
/// written and committed beside the config and the modules.
pub(crate) fn policy_repo_with(
    name: &str,
    config: &str,
    branch: &str,
    extra: &[(&str, &str)],
) -> PathBuf {
    let dir = scratch(name);
    // As `Fixture::base_commit` declares it: the pinned base is the trunk.
    let config = if config.contains("must_land_on") {
        config.to_owned()
    } else {
        format!("must_land_on = \"origin/main\"\n{config}")
    };
    let mut files: Vec<(String, String)> = vec![("batten.toml".to_owned(), config)];
    let committed = at_root("policy");
    for entry in std::fs::read_dir(&committed).expect("the committed policy directory is readable")
    {
        let path = entry.expect("a policy directory entry").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "rego")
        {
            let name = path
                .file_name()
                .expect("a file name")
                .to_string_lossy()
                .into_owned();
            let body = batten::fsio::stream::source_text(&path).expect("a policy module");
            files.push((format!("policy/{name}"), body));
        }
    }
    files.extend(
        extra
            .iter()
            .map(|(path, body)| ((*path).to_owned(), (*body).to_owned())),
    );
    for (path, body) in &files {
        write(&dir, path, body);
    }
    let repo = GixRepo::init(&dir);
    let root = repo.nested(&files);
    let init = repo.commit_tree(None, root, "base policy\n");
    repo.point("refs/heads/main", init);
    repo.point("refs/remotes/origin/main", init);
    repo.checkout(branch, init);
    index_head(&dir);
    dir
}

impl GixRepo {
    /// A flat tree of `files`.
    pub(crate) fn tree(&self, files: &[(String, String)]) -> gix::ObjectId {
        self.tree_with(files, &[])
    }

    /// A tree of `files` and the subtrees `dirs`, sorted as git requires.
    pub(crate) fn tree_with(
        &self,
        files: &[(String, String)],
        dirs: &[(&str, gix::ObjectId)],
    ) -> gix::ObjectId {
        let mut entries: Vec<gix::objs::tree::Entry> = files
            .iter()
            .map(|(name, body)| gix::objs::tree::Entry {
                mode: gix::objs::tree::EntryKind::Blob.into(),
                filename: name.as_str().into(),
                oid: self
                    .repo
                    .write_blob(body.as_bytes())
                    .expect("blob")
                    .detach(),
            })
            .chain(dirs.iter().map(|(name, oid)| gix::objs::tree::Entry {
                mode: gix::objs::tree::EntryKind::Tree.into(),
                filename: (*name).into(),
                oid: *oid,
            }))
            .collect();
        entries.sort_by(|left, right| {
            let key = |entry: &gix::objs::tree::Entry| {
                let mut name = entry.filename.to_vec();
                if entry.mode.is_tree() {
                    name.push(b'/');
                }
                name
            };
            key(left).cmp(&key(right))
        });
        self.repo
            .write_object(&gix::objs::Tree { entries })
            .expect("tree")
            .detach()
    }

    /// A commit of the tree `tree` over `parent`.
    pub(crate) fn commit_tree(
        &self,
        parent: Option<gix::ObjectId>,
        tree: gix::ObjectId,
        message: &str,
    ) -> gix::ObjectId {
        self.commit_tree_by(parent, tree, message, None)
    }

    /// [`Self::commit_tree`] authored by `author` (`Name <email>`), the
    /// fixture's own identity where `None` — `git commit --author`, in process.
    pub(crate) fn commit_tree_by(
        &self,
        parent: Option<gix::ObjectId>,
        tree: gix::ObjectId,
        message: &str,
        author: Option<&str>,
    ) -> gix::ObjectId {
        let author = author.map_or_else(Self::who, |author| {
            let (name, email) = author
                .split_once(" <")
                .expect("an author is `Name <email>`");
            gix::actor::Signature {
                name: name.into(),
                email: email.trim_end_matches('>').into(),
                time: gix::date::Time::new(1_700_000_000, 0),
            }
        });
        self.repo
            .write_object(&gix::objs::Commit {
                tree,
                parents: parent.into_iter().collect(),
                author,
                committer: Self::who(),
                encoding: None,
                message: message.into(),
                extra_headers: Vec::new(),
            })
            .expect("commit")
            .detach()
    }
}

/// The environment [`batten_as`] gives a spawned engine, as the host-environment
/// seam's scope: its pinned home, and the host variables it removes.
pub(crate) fn spawn_env() -> batten_ambient::host::HostEnv {
    // MISE'S BANS, NEVER THE MACHINE'S INSTALL TREE (18 Dec): a handler this
    // case's hook spawns (`mise run -q mcp:guard`) saw no install tree under
    // the scratch home and, unbanned, installed rust and node until its 5 s
    // timeout, three times, so `preapprove`'s plan-mode case ran past
    // nextest's 10 s. Banned, it finishes in ~65 ms. The install tree itself
    // stays out: which programs are pinned is what these cases decide over,
    // and a case states its own store (`MISE_DATA_DIR`) where it means one;
    // pinning this machine's made every verdict depend on what it installed.
    let home = scratch_home();
    let home = home.to_string_lossy();
    let mut env = mise_bans()
        .into_iter()
        .fold(
            batten_ambient::host::HostEnv::default(),
            |env, (name, value)| env.set(name, value.to_string_lossy().into_owned()),
        )
        .set("HOME", home.as_ref())
        .set("USERPROFILE", home.as_ref())
        .unset("GIT_CONFIG_GLOBAL");
    for name in case_scrubbed().into_iter().chain([
        "BASH_MAX_TIMEOUT_MS",
        "BASH_DEFAULT_TIMEOUT_MS",
        "BATTEN_TASK_PROGRAM_ROOT",
    ]) {
        env = env.unset(name);
    }
    env
}

/// [`adjudicate_in`] as the [`Output`] a spawned `adjudicate` returns, so a
/// case's assertions over status and stderr read unchanged.
pub(crate) fn adjudicate_output(dir: &Path, flags: &[&str], payload: &str) -> Output {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt as _;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt as _;
    let (code, out, err) = adjudicate_as(dir, flags, payload);
    // A unix wait status carries the exit code in its second byte; a Windows
    // one is the code itself.
    let raw = code.unwrap_or(3);
    #[cfg(unix)]
    let raw = raw << 8;
    #[cfg(windows)]
    let raw = u32::try_from(raw).unwrap_or(3);
    Output {
        status: std::process::ExitStatus::from_raw(raw),
        stdout: out.into_bytes(),
        stderr: err.into_bytes(),
    }
}

impl GixRepo {
    /// The tree of `files`, each a repo-relative path that may nest.
    pub(crate) fn nested(&self, files: &[(String, String)]) -> gix::ObjectId {
        let mut here: Vec<(String, String)> = Vec::new();
        let mut below: std::collections::BTreeMap<String, Vec<(String, String)>> =
            std::collections::BTreeMap::new();
        for (path, body) in files {
            match path.split_once('/') {
                Some((head, rest)) => below
                    .entry(head.to_owned())
                    .or_default()
                    .push((rest.to_owned(), body.clone())),
                None => here.push((path.clone(), body.clone())),
            }
        }
        let dirs: Vec<(String, gix::ObjectId)> = below
            .iter()
            .map(|(name, inner)| (name.clone(), self.nested(inner)))
            .collect();
        let dirs: Vec<(&str, gix::ObjectId)> =
            dirs.iter().map(|(name, id)| (name.as_str(), *id)).collect();
        self.tree_with(&here, &dirs)
    }
}
/// [`decide`] over only the committed rows named by `ids` (CLOUD-2904): a case
/// judges its own rows, so only their modules are compiled, once per process.
/// The full table's load compiles every mediated module, ~0.6 s unoptimised.
pub(crate) fn decide_rows(ids: &[&str], raw: &str) -> Option<String> {
    use batten::hook::Decision;
    static POLICY: std::sync::OnceLock<(Vec<String>, batten::hook::Policy)> =
        std::sync::OnceLock::new();
    let (loaded, policy) = POLICY.get_or_init(|| {
        // The run's shared compiled-policy cache, as [`committed_policy`].
        share_compiled_policy();
        let root = at_root(".");
        // THE ROWS' OWN CONFIG, NOT THE WHOLE AUTHORITY NARROWED (CLOUD-2904):
        // decoding the committed `Config` to keep four rows was 28.4M of a
        // warm case's 47.9M Ir. The named rows, lifted verbatim by
        // [`committed_rows`], resolve over the checkout's modules.
        let selected: Vec<(&str, &str, &str)> = ids.iter().map(|id| ("rule", "id", *id)).collect();
        let dir = scratch_outside_tree("decide-rows", &std::process::id().to_string());
        write(&dir, "batten.toml", &committed_rows(&selected));
        let mut overrides = batten::loader::resolve::Overrides::default();
        overrides.config_in = Some(dir.to_string_lossy().into_owned());
        let resolved = batten::loader::resolve::resolve(
            &batten::run_cache::ParseCache::off(),
            &root,
            &overrides,
        )
        .expect("the rows resolve");
        assert_eq!(
            resolved
                .rules
                .iter()
                .map(|rule| rule.id.as_str())
                .collect::<Vec<_>>()
                .len(),
            ids.len(),
            "every named row is loaded"
        );
        let policy = policy_in_session(
            &resolved,
            batten::config_model::Harness::ClaudeCode,
            &root,
            None,
            &|_| true,
        )
        .expect("the narrowed policy loads");
        (ids.iter().map(|id| (*id).to_owned()).collect(), policy)
    });
    assert_eq!(loaded, ids, "one row set per case process");
    let envelope = batten::hook::decode(batten::config_model::Harness::ClaudeCode, raw)?;
    let stop = batten::stop::StopFacts::default();
    Some(
        match composed(policy, &envelope, &batten::hook::Facts::none(&stop)) {
            Decision::Allow | Decision::Repaired(_) => String::new(),
            Decision::Deny(refusal) => format!(
                "\"deny\"\n{}",
                refusal.render_finding(batten::refusal::Arm::Full)
            ),
            Decision::Ask(refusal) => format!(
                "\"ask\"\n{}",
                refusal.render_finding(batten::refusal::Arm::Full)
            ),
            Decision::Preapproved(refusal) => format!(
                "\"allow\"\n{}",
                refusal.render_finding(batten::refusal::Arm::Full)
            ),
        },
    )
}

/// The committed `batten.toml`'s array-of-tables blocks selected by key, copied
/// byte for byte (CLOUD-2904): each `(table, key, value)` takes every
/// `[[table]]` whose `key = "value"`, with the sub-tables that follow it
/// (`[[table.x]]`, `[table.x]`). A case resolves a config of only the rows it
/// is about, so it pays for those rows and not for the whole authority, while
/// a change to a committed row still changes what the case decides.
pub(crate) fn committed_rows(selected: &[(&str, &str, &str)]) -> String {
    // READ ONCE PER PROCESS, NEVER COMPILED IN (CLOUD-2904): an
    // `include_str!` made the config a build input of this binary, and a step
    // keys the config only through a `step config` tool line (CLOUD-2960), so
    // every step that compiles the suite refused the build's read of it.
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let text = TEXT.get_or_init(|| {
        batten::fsio::stream::source_text(at_root("batten.toml"))
            .expect("the committed config reads")
    });
    // THE LINE SCAN RUNS ONCE PER CONFIG, NOT ONCE PER CASE (CLOUD-2904): any
    // whole-text scan is ~20M instructions at this profile's opt-level 0
    // (callgrind, 12 Dec: `match_indices` 20M, a `read_until` walk 33M), and
    // each case is its own process. The offsets are kept in the target's tmp
    // dir, keyed by the file's length and mtime, and every one is checked
    // against the text before it is used, so a stale index costs a rescan and
    // never a wrong row.
    let wanted: Vec<String> = selected
        .iter()
        .map(|(_, key, value)| format!("{key} = \"{value}\""))
        .collect();
    let lines = line_index(text);
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for (which, want) in wanted.iter().enumerate() {
        // Row lines are sorted by their text, so each wanted line is a binary
        // search and nothing in the index is decoded that the search skips.
        let first = partition(lines.keyed_len(), |at| {
            line_text(text, lines.keyed(at)) < want.as_str()
        });
        for at in first..lines.keyed_len() {
            let offset = lines.keyed(at);
            if line_text(text, offset) != want {
                break;
            }
            if offset == 0 || text.as_bytes()[offset - 1] == b'\n' {
                hits.push((which, offset));
            }
        }
    }
    let line_at = |start: usize| line_text(text, start).trim_end();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (index, (table, key, value)) in selected.iter().enumerate() {
        let header = format!("[[{table}]]");
        let nested_aot = format!("[[{table}.");
        let nested_tab = format!("[{table}.");
        let mut hit = false;
        for (_, row) in hits.iter().filter(|(which, _)| *which == index) {
            // The header this line sits under: the nearest header above it.
            let above = partition(lines.headers_len(), |at| lines.header(at) < *row);
            let Some(start) = above.checked_sub(1).map(|at| lines.header(at)) else {
                continue;
            };
            if line_at(start) != header {
                continue;
            }
            // The block ends at the next header that is not `[[table.` or `[table.`.
            let end = (above..lines.headers_len())
                .map(|at| lines.header(at))
                .find(|next| {
                    let rest = &text[*next..];
                    !(rest.starts_with(&nested_aot) || rest.starts_with(&nested_tab))
                })
                .unwrap_or(text.len());
            ranges.push((start, end));
            hit = true;
        }
        assert!(
            hit,
            "the committed config declares {:?}",
            (table, key, value)
        );
    }
    ranges.sort_unstable();
    ranges.dedup();
    let mut out = String::from("version = 1\nmust_land_on = \"origin/main\"\n\n");
    for (start, end) in ranges {
        for row in text[start..end].lines() {
            // Comments carry no meaning to the loader; the rows do.
            if !row.trim_start().starts_with('#') {
                out.push_str(row);
                out.push('\n');
            }
        }
        out.push('\n');
    }
    out
}

/// The line of `text` starting at byte `start`, without its newline.
fn line_text(text: &str, start: usize) -> &str {
    let rest = &text[start..];
    rest.split_once('\n').map_or(rest, |(line, _)| line)
}

/// Whether `line` opens a `[`-header or is an `ident = "…"` row line: the two
/// shapes [`committed_rows`] selects by.
fn indexed(line: &str) -> bool {
    line.starts_with('[')
        || line.split_once(" = \"").is_some_and(|(key, _)| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        })
}

/// The first position in `0..len` where `before` stops holding.
fn partition(len: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, len);
    while low < high {
        let mid = low + (high - low) / 2;
        if before(mid) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

/// The committed config's line offsets as stored: little-endian `u32`s,
/// header offsets ascending, then row-line offsets sorted by their line's text.
/// Read in place, so a lookup decodes only the entries it touches.
struct LineIndex {
    bytes: Vec<u8>,
    headers: usize,
    keyed: usize,
}

impl LineIndex {
    fn word(&self, at: usize) -> usize {
        let at = 8 + at * 4;
        let mut word = [0; 4];
        word.copy_from_slice(&self.bytes[at..at + 4]);
        u32::from_le_bytes(word) as usize
    }

    fn headers_len(&self) -> usize {
        self.headers
    }

    fn header(&self, at: usize) -> usize {
        self.word(at)
    }

    fn keyed_len(&self) -> usize {
        self.keyed
    }

    fn keyed(&self, at: usize) -> usize {
        self.word(self.headers + at)
    }

    /// `bytes` as an index of `text`, when its counts fit and its entries point
    /// inside the text.
    fn over(bytes: Vec<u8>, text: &str) -> Option<Self> {
        let count = |at: usize| -> Option<usize> {
            Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
        };
        let (headers, keyed) = (count(0)?, count(4)?);
        (bytes.len() == 8 + (headers + keyed) * 4).then_some(())?;
        let index = Self {
            bytes,
            headers,
            keyed,
        };
        let last = index.headers.checked_sub(1).map(|at| index.header(at));
        last.is_none_or(|at| at < text.len()).then_some(index)
    }
}

/// The committed config's index, from the cache when its stamp — the file's
/// length and mtime — still describes the config, else from one scan that
/// rewrites it. The offsets a lookup uses are re-read against the text by the
/// caller, so an index the stamp failed to invalidate cannot select a wrong row.
fn line_index(text: &str) -> LineIndex {
    let config = at_root("batten.toml");
    let stamp = fs::metadata(&config)
        .ok()
        .and_then(|meta| Some((meta.len(), meta.modified().ok()?)))
        .and_then(|(len, modified)| {
            let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some(format!("{len} {}\n", since.as_nanos()))
        });
    // BESIDE THE SCRATCH PARENT, NOT IN IT: the reaper collects every lockless
    // entry under it, so an index kept there lived one run.
    let home = scratch_parent();
    let home = home.parent().unwrap_or(&home).to_path_buf();
    let cache = home.join("committed-rows.idx");
    if let Some(stamp) = &stamp
        && let Ok(body) = batten::fsio::stream::source_bytes(&cache)
        && let Some(rest) = body.strip_prefix(stamp.as_bytes())
        && let Some(index) = LineIndex::over(rest.to_vec(), text)
    {
        return index;
    }
    let mut headers: Vec<u32> = Vec::new();
    let mut keyed: Vec<u32> = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        if line.starts_with('[') {
            headers.push(u32::try_from(at).expect("the config fits a u32"));
        } else if indexed(line) {
            keyed.push(u32::try_from(at).expect("the config fits a u32"));
        }
        at += line.len() + 1;
    }
    keyed.sort_by(|left, right| {
        line_text(text, *left as usize).cmp(line_text(text, *right as usize))
    });
    let mut bytes = Vec::with_capacity(8 + (headers.len() + keyed.len()) * 4);
    bytes.extend_from_slice(&u32::try_from(headers.len()).expect("a count").to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(keyed.len()).expect("a count").to_le_bytes());
    for word in headers.iter().chain(&keyed) {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    if let Some(stamp) = stamp {
        let mut body = stamp.into_bytes();
        body.extend_from_slice(&bytes);
        // Written beside, then renamed: a parallel case reads the old index or
        // the new one, never half of one.
        let partial = cache.with_extension(format!("idx.{}", std::process::id()));
        let _ = fs::create_dir_all(&home);
        if fs::write(&partial, body).is_ok() {
            let _ = fs::rename(&partial, &cache);
        }
    }
    LineIndex::over(bytes, text).expect("a fresh index describes its text")
}

/// The index `git` would hold after checking `HEAD` out, written by gix: a
/// gix-written commit leaves none, so `git` reads every file as untracked and a
/// step reads the tree as dirty (CLOUD-2904).
pub(crate) fn index_head(dir: &Path) {
    let repo = gix::open(dir).expect("open the fixture");
    let tree = repo
        .head_commit()
        .expect("a head commit")
        .tree_id()
        .expect("its tree")
        .detach();
    let state = gix::index::State::from_tree(
        &tree,
        &repo.objects,
        gix::validate::path::component::Options::default(),
    )
    .expect("an index from the tree");
    let mut file = gix::index::File::from_state(state, repo.index_path());
    file.write(
        gix::index::write::Options::default(),
        gix_fs::SharedPermissions::default(),
    )
    .expect("write the index");
}

/// A gix-written repository holding `config` and `files` alone, HEAD on
/// `branch`, `origin/main` pinned at its one commit (CLOUD-2904): the fixture
/// for a case resolving only [`committed_rows`].
pub(crate) fn rows_repo(name: &str, config: &str, branch: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(name);
    let mut all: Vec<(String, String)> = vec![("batten.toml".to_owned(), config.to_owned())];
    all.extend(
        files
            .iter()
            .map(|(path, body)| ((*path).to_owned(), (*body).to_owned())),
    );
    for (path, body) in &all {
        write(&dir, path, body);
    }
    // ONE BUILD PER CONTENT (CLOUD-2904): the `.git` these bytes and this branch
    // produce is built once and kept beside the scratch parent; a later case
    // over the same content links its objects and copies the rest. Measured,
    // building it was 12.1M of a 37.9M-instruction `board_receipts` case
    // (callgrind, 12 Dec), 9.1M of it deflating and hashing the config blob.
    let mut key = blake3::Hasher::new();
    key.update(branch.as_bytes());
    for (path, body) in &all {
        key.update(&(path.len() as u64).to_le_bytes());
        key.update(path.as_bytes());
        key.update(&(body.len() as u64).to_le_bytes());
        key.update(body.as_bytes());
    }
    let home = scratch_parent();
    let home = home.parent().unwrap_or(&home).join("fixture-git");
    let kept = home.join(key.finalize().to_hex().as_str());
    if kept.is_dir() && link_git(&kept, &dir.join(".git")).is_ok() {
        return dir;
    }
    let _ = fs::remove_dir_all(dir.join(".git"));
    let repo = GixRepo::init(&dir);
    let root = repo.nested(&all);
    let init = repo.commit_tree(None, root, "base policy\n");
    repo.point("refs/heads/main", init);
    repo.point("refs/remotes/origin/main", init);
    repo.checkout(branch, init);
    index_head(&dir);
    // KEPT BY RENAME, so a concurrent case sees no `.git` or a whole one.
    let partial = home.join(format!("partial.{}.{name}", std::process::id()));
    if fs::create_dir_all(&home).is_ok()
        && link_git(&dir.join(".git"), &partial).is_ok()
        && fs::rename(&partial, &kept).is_err()
    {
        let _ = fs::remove_dir_all(&partial);
    }
    dir
}

/// `from` copied to `to`, a git directory: every file under `objects/` HARD
/// LINKED, since a loose object is immutable, and every other file COPIED,
/// since a case may rewrite `config`, a ref or the index in place, and a
/// shared inode would carry that write into every later fixture.
fn link_git(from: &Path, to: &Path) -> std::io::Result<()> {
    fn walk(from: &Path, to: &Path, linked: bool) -> std::io::Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let source = entry.path();
            let target = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                walk(&source, &target, linked || entry.file_name() == "objects")?;
            } else if linked {
                fs::hard_link(&source, &target)?;
            } else {
                fs::copy(&source, &target)?;
            }
        }
        Ok(())
    }
    walk(from, to, false)
}

/// What an in-process verb said: its exit and both channels (CLOUD-3129), the
/// answer a spawned binary's [`std::process::Output`] carried.
#[derive(Debug)]
pub(crate) struct Ran {
    pub(crate) code: i32,
    pub(crate) out: String,
    pub(crate) err: String,
    /// `out` as it was written: a decode replaces a byte valid nowhere in
    /// UTF-8, which a spawn's `Output` never did.
    raw: Vec<u8>,
}

impl Ran {
    /// A run that answered `code`, having said `out` and `err`.
    pub(crate) fn said(code: i32, out: String, err: String) -> Self {
        Self {
            code,
            raw: out.clone().into_bytes(),
            out,
            err,
        }
    }

    /// A verb's `Result` and the two channels it wrote, its error mapped to the
    /// exit the binary's boundary maps it to.
    pub(crate) fn of(answered: anyhow::Result<batten::ExitCode>, out: &[u8], err: &[u8]) -> Self {
        Self::of_in(batten::output::Mode::default(), answered, out, err)
    }

    /// [`Ran::of`] under the output mode the run resolved, as `main` reports
    /// a failure under it.
    pub(crate) fn of_in(
        mode: batten::output::Mode,
        answered: anyhow::Result<batten::ExitCode>,
        out: &[u8],
        err: &[u8],
    ) -> Self {
        let mut err = String::from_utf8_lossy(err).into_owned();
        let code = match answered {
            Ok(code) => code.code(),
            Err(failure) => {
                // THE BINARY'S OWN RENDERING: `main` and this door both call
                // `report_failure`, so a classed refusal keeps its
                // `batten deny <class>` head in process (`config_fault_class`).
                let mut said = Vec::new();
                let byte = batten::report_failure(&failure, mode, &mut said);
                err.push_str(&String::from_utf8_lossy(&said));
                i32::from(byte)
            }
        };
        Self {
            code,
            out: String::from_utf8_lossy(out).into_owned(),
            err,
            raw: out.to_vec(),
        }
    }
}

/// A run's exit and its two channels, from a process or from [`Ran`].
pub(crate) trait Said {
    fn exit(&self) -> i32;
    fn channels(&self) -> (String, String);
    /// The exit as `Output::status.code()` answers it.
    fn exit_code(&self) -> Option<i32> {
        Some(self.exit())
    }
}

impl Said for Output {
    fn exit(&self) -> i32 {
        self.status
            .code()
            .expect("the verb exits rather than dying")
    }
    fn channels(&self) -> (String, String) {
        (stdout(self), stderr(self))
    }
}

impl Said for Ran {
    fn exit(&self) -> i32 {
        self.code
    }
    fn channels(&self) -> (String, String) {
        (self.out.clone(), self.err.clone())
    }
}

/// `batten <args>` in `dir`, IN PROCESS (CLOUD-3129): parsed as the binary
/// parses and dispatched through `batten::run` with [`batten::Entry::in_process`],
/// so a case pays no process. A refused parse is the usage error (exit 1),
/// as `real_main` maps it.
///
/// UNLIKE [`run`], it reads THIS process's environment: a case whose verb reads
/// a variable the spawned helpers scrub ([`case_scrubbed`]) stays on [`run`].
pub(crate) fn run_in(dir: &Path, args: &[&str]) -> Ran {
    run_in_entry(dir, args, batten::Entry::in_process())
}

/// [`run_in`] answered as the spawned binary's [`Output`] answered it, so a
/// case moved in-process by the `binary-spawns-in-process` recipe keeps every
/// use of its result (`.status.success()`, [`stdout`], [`stderr`]) unchanged
/// (CLOUD-2904, the testing trophy).
///
/// AN `io::Result`, AS THE SPAWN'S `streamed_output()` WAS: every converted
/// site's `.expect(..)` stays as written.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the spawn it replaces returned io::Result, so every converted site keeps its `.expect`"
)]
pub(crate) fn run_in_output<I>(place: impl Stands, args: I) -> std::io::Result<Output>
where
    I: IntoIterator,
    I::Item: AsRef<std::ffi::OsStr>,
{
    let owned: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_string_lossy().into_owned())
        .collect();
    let borrowed: Vec<&str> = owned.iter().map(String::as_str).collect();
    let ran = place.ran(&borrowed);
    Ok(Output {
        status: exit_status(ran.code),
        stdout: ran.out.into_bytes(),
        stderr: ran.err.into_bytes(),
    })
}

/// The engine called in this process with a spawn's own builder methods
/// (CLOUD-3135, the testing trophy): `in_process().env(..).args(..)
/// .current_dir(..).streamed_output()` is the verb under a stated
/// environment, carried by its run's parse cache, so a case the
/// `binary-spawns-in-process` recipe moves keeps every method it chained.
#[derive(Default)]
pub(crate) struct InProcess {
    env: batten_ambient::host::HostEnv,
    args: Vec<String>,
    dir: Option<PathBuf>,
    /// What the verb reads on stdin, as a spawn piped it ([`Self::stdin_text`]).
    stdin: Option<String>,
    /// The forge the run reads ([`Self::forge`]); the live forge where none.
    forge: Option<batten::rest::RunForge>,
    /// Where the run keeps its unit stores ([`Self::stores`]); disk where none.
    stores: Option<std::sync::Arc<dyn batten_facts::unit_store::Stores>>,
    /// The in-memory run it reads through ([`Held`]); the disk where none.
    run: Option<batten::run_cache::ParseCache>,
}

/// A builder for one in-process call ([`InProcess`]), its scope starting as
/// the environment [`batten`] gives a spawned engine: the same scrubbed
/// variables, temp root, `PATH`, pins and release host, read off the spawn's
/// own builder so the two cannot drift. A case's `.env` calls then override it.
/// The host names a sealed in-process verb still reads (AU14): what a process
/// needs to find its tools and write its scratch, and nothing that changes a
/// verdict.
const RUNS_WITH: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "CARGO",
    "CARGO_MANIFEST_DIR",
    "CARGO_TARGET_DIR",
    "NEXTEST_RUN_ID",
];

/// AN IN-PROCESS VERB READS ONLY ITS CASE (AU14): the verb's environment is
/// sealed, carries no host name outside `RUNS_WITH` that its case did not
/// state, still carries what the case stated, and still finds its tools.
///
/// `CARGO_PKG_NAME` is the sentinel: the runner sets it on every case's
/// process, so the host holds a name the door must not hand on.
#[test]
fn an_in_process_verb_reads_only_its_case_never_the_host() {
    const SENTINEL: &str = "CARGO_PKG_NAME";
    assert!(
        batten_ambient::host::var(SENTINEL).is_some(),
        "the premise: the host holds the sentinel"
    );
    let built = in_process().env("CASE_STATED", "from-the-case").env;
    assert_eq!(
        (
            built.var(SENTINEL),
            built.var("CASE_STATED"),
            built.var("PATH").is_some(),
            built.is_sealed(),
        ),
        (None, Some(String::from("from-the-case")), true, true)
    );
}

/// The sealed environment [`in_process`] runs a verb in, for a case that calls
/// the library directly and must read what the door's verbs read (AU14): a
/// sweep killed in a direct call and relaunched through the door keyed its
/// journal by the host's whole environment, and the relaunch by the case's.
pub(crate) fn case_env() -> batten_ambient::host::HostEnv {
    in_process().env
}

pub(crate) fn in_process() -> InProcess {
    let spawn = batten();
    let env = spawn.0.get_envs().fold(
        batten_ambient::host::HostEnv::default(),
        |env, (name, value)| {
            let name = name.to_string_lossy();
            match value {
                Some(value) => env.set(&name, value.to_string_lossy().into_owned()),
                None => env.unset(&name),
            }
        },
    );
    // SEALED (18 Dec, AU14): the verb reads what the case stated and the few
    // names a process needs to run, never the rest of the host's environment.
    // A deny-list of names kept growing by one leak at a time (this container
    // sets `BATTEN_STATE_REPO`, ~70 `CLAUDE_*`, and `GIT_CONFIG_*`, which
    // injects git config into every git call), and a case answered by host.
    let stated: Vec<String> = spawn
        .0
        .get_envs()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    let env = RUNS_WITH
        .iter()
        .filter(|name| !stated.iter().any(|named| named == *name))
        .fold(env, |env, name| match batten_ambient::host::var(name) {
            Some(value) => env.set(name, value),
            None => env,
        })
        .sealed();
    // THE CASE'S OWN FIXTURE BY DEFAULT, as the spawn's (D3): never the
    // checkout's crate directory this process runs in.
    let dir = spawn.0.get_current_dir().map(Path::to_path_buf);
    InProcess {
        env,
        args: Vec::new(),
        dir,
        stdin: None,
        forge: None,
        stores: None,
        run: None,
    }
}

impl InProcess {
    /// The run keeps its unit stores in `stores`.
    pub(crate) fn stores(
        mut self,
        stores: std::sync::Arc<dyn batten_facts::unit_store::Stores>,
    ) -> Self {
        self.stores = Some(stores);
        self
    }

    /// The run reads `forge`, its own stand-in included ([`batten::Entry::with_forge`],
    /// AU27): a case's remote answers this run, never the process.
    pub(crate) fn forge(mut self, forge: &batten::rest::RunForge) -> Self {
        self.forge = Some(forge.clone());
        self
    }

    /// The run stops as `stops` says, where a spawned one was killed.
    pub(crate) fn stops(mut self, stops: &batten_ambient::stops::Stops) -> Self {
        self.env = self.env.with_stops(stops.clone());
        self
    }

    /// `name` answers `value` for the call.
    pub(crate) fn env(
        mut self,
        name: impl AsRef<std::ffi::OsStr>,
        value: impl AsRef<std::ffi::OsStr>,
    ) -> Self {
        self.env = self.env.set(
            &name.as_ref().to_string_lossy(),
            value.as_ref().to_string_lossy().into_owned(),
        );
        self
    }

    /// `name` is unset for the call.
    pub(crate) fn env_remove(mut self, name: impl AsRef<std::ffi::OsStr>) -> Self {
        self.env = self.env.unset(&name.as_ref().to_string_lossy());
        self
    }

    /// Each pair answers for the call.
    pub(crate) fn envs<I, K, V>(self, vars: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<std::ffi::OsStr>,
        V: AsRef<std::ffi::OsStr>,
    {
        vars.into_iter()
            .fold(self, |call, (name, value)| call.env(name, value))
    }

    /// One more argument.
    pub(crate) fn arg(mut self, arg: impl AsRef<std::ffi::OsStr>) -> Self {
        self.args.push(arg.as_ref().to_string_lossy().into_owned());
        self
    }

    /// More arguments.
    pub(crate) fn args<I>(self, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: AsRef<std::ffi::OsStr>,
    {
        args.into_iter().fold(self, Self::arg)
    }

    /// The state pins under `dir`, as the spawn's [`state_dir`] sets them.
    pub(crate) fn state_dir(self, dir: &Path) -> Self {
        self.envs(batten::testing::state_pins(dir))
            .env("LOCALAPPDATA", dir.join("cache"))
    }

    /// The place the verb runs in: a directory, or a [`Held`] tree, over its
    /// own filesystem and stores.
    pub(crate) fn current_dir(self, place: impl Stands) -> Self {
        place.start(self)
    }

    /// The verb's answer, as the spawn's `streamed_output()` gave it.
    ///
    /// # Errors
    ///
    /// No directory was named and this process's own cannot be read.
    pub(crate) fn streamed_output(self) -> std::io::Result<Output> {
        let dir = match self.dir {
            Some(dir) => dir,
            None => std::env::current_dir()?,
        };
        let args: Vec<&str> = self.args.iter().map(String::as_str).collect();
        // THE ENGINE IS THE WRAPPER, NEVER THIS TEST BINARY (as
        // `wired_in_process`): a sweep or a journaled run in this process would
        // otherwise pin the `it` harness as every case's run-wrapper, which runs
        // libtest, matches nothing and prints no summary.
        batten::own_image::run_as(Path::new(batten_exe()));
        // THE HIDDEN SWEEP VERB IS DISPATCHED BEFORE ARGV PARSES in `main`, so
        // its in-process form is the library entry `main` calls, never the
        // parser, which does not know it.
        if args.first() == Some(&batten::mutate::schema::RUN_ARG) {
            let path = args.get(1).copied().unwrap_or_default();
            let jobs = args.get(2).and_then(|j| j.parse().ok()).unwrap_or(3);
            let floor = args
                .get(3)
                .and_then(|f| f.parse().ok())
                .unwrap_or(batten::mutate::schema::REACH_PUBLISH_FLOOR);
            let mut out = Vec::new();
            let code = batten::mutate::schema::swept_in(
                &standing_in(&dir).with_host_env(self.env),
                &batten::mutate::schema::RunSuite::default(),
                &dir,
                (path, jobs, floor),
                &mut out,
            );
            return Ok(Output {
                status: exit_status(i32::from(code)),
                stdout: out,
                stderr: Vec::new(),
            });
        }
        // THE HIDDEN RECORD VERB, the same way: `main` intercepts it before argv
        // parses, so the parser refused it here as an unknown subcommand.
        if args.first() == Some(&batten::mutate::schema::RECORD_ARG) {
            let mut err = Vec::new();
            let test = self.args.get(1..).unwrap_or_default();
            let code = batten::mutate::schema::record_verb(&self.env, test, &mut err);
            return Ok(Output {
                status: exit_status(i32::from(code)),
                stdout: Vec::new(),
                stderr: err,
            });
        }
        // A WRAPPED COMPILE, the same way: `main` decides it before argv parses.
        if let Some(ran) = compiled(&dir, &self.args, &self.env)? {
            return Ok(ran);
        }
        let mut entry = batten::Entry::in_process();
        if let Some(input) = &self.stdin {
            entry = entry.with_stdin(input);
        }
        if let Some(forge) = self.forge {
            entry = entry.with_forge(forge);
        }
        // THE CASE'S ENVIRONMENT ON ITS RUN (AU30), where every reader reads it.
        let mut cache = match self.run {
            Some(run) => {
                entry = entry.with_files(run.shared_files());
                std::sync::Arc::new(run.with_host_env(self.env))
            }
            None => run_under(self.env),
        };
        if let Some(stores) = self.stores {
            cache = std::sync::Arc::new(cache.as_ref().clone().with_stores(stores));
        }
        entry = entry.with_parse_cache(cache);
        let ran = run_in_entry(&dir, &args, entry);
        Ok(Output {
            status: exit_status(ran.code),
            stdout: ran.raw,
            stderr: ran.err.into_bytes(),
        })
    }

    /// `input` on the verb's stdin, as a spawn's piped stdin carried it.
    pub(crate) fn stdin_text(mut self, input: &str) -> Self {
        self.stdin = Some(input.to_owned());
        self
    }

    /// [`Self::streamed_output`].
    ///
    /// # Errors
    ///
    /// As [`Self::streamed_output`].
    pub(crate) fn output(self) -> std::io::Result<Output> {
        self.streamed_output()
    }
}

/// `batten <args>` as cargo's `RUSTC_WRAPPER`, decided as `main` decides it, or
/// `None` where `args` is no compile. `main` then becomes the compile; this
/// process cannot, so it starts the same argv and answers for it.
fn compiled(
    dir: &Path,
    args: &[String],
    env: &batten_ambient::host::HostEnv,
) -> std::io::Result<Option<Output>> {
    let streams = batten::exec::Streams::collecting();
    let cache = run_under(env.clone())
        .as_ref()
        .clone()
        .with_streams(streams.clone())
        .with_cwd(dir)?;
    let command_line = std::iter::once("batten")
        .chain(args.iter().map(String::as_str))
        .map(std::ffi::OsString::from);
    let Some(decided) = batten::rustc_wrapped(&cache, command_line) else {
        return Ok(None);
    };
    let (through, compiler) = match decided {
        batten::Compile::Answered(code) => {
            let said = streams.collected();
            return Ok(Some(Output {
                status: exit_status(i32::from(code)),
                stdout: said.stdout,
                stderr: said.stderr,
            }));
        }
        batten::Compile::Run { through, compiler } => (through, compiler),
    };
    let start = |argv: &[std::ffi::OsString]| {
        let (program, rest) = argv.split_first().expect("a compile names its compiler");
        batten_ambient::process::declared_in(env, program)
            .args(rest)
            .current_dir(dir)
            .streamed_output()
    };
    // The next wrapper first, and past it where it cannot be started, as
    // `Compile::become_it` goes.
    let mut ran = match through.map(|argv| start(&argv)) {
        Some(Ok(ran)) => ran,
        Some(Err(_)) | None => start(&compiler)?,
    };
    let said = streams.collected();
    ran.stdout.splice(0..0, said.stdout);
    ran.stderr.splice(0..0, said.stderr);
    Ok(Some(ran))
}

/// THE IN-PROCESS BUILDER ANSWERS AS THE SPAWN IT REPLACES (CLOUD-3135): the
/// recipes that swap `batten()` for [`in_process`] are only sound while one
/// chain, run both ways, gives the same exit code and stdout. A verb that
/// reads config, the environment and the directory: `config show` in a
/// fixture repository, with a variable set on the call.
///
/// Fails by: the builder starting from another environment or directory than
/// the spawn (16 Dec: five such differences surfaced one red at a time).
// PROCESS-BOUNDARY: the spawn is the reference the in-process form is held to.
// CONTRACT: in_process
#[test]
fn an_in_process_call_answers_as_the_spawn_it_replaces() {
    let dir = Fixture::new("in-process-equivalence")
        .config("version = 1\n")
        .git()
        .build();
    // PROCESS-BOUNDARY: the in_process contract case's real side
    let spawned = spawned_batten()
        .args(["config", "show"])
        .current_dir(&dir)
        .env("BATTEN_STRICTNESS", "strict")
        .streamed_output()
        .expect("run the spawn");
    let in_process = in_process()
        .args(["config", "show"])
        .current_dir(&dir)
        .env("BATTEN_STRICTNESS", "strict")
        .streamed_output()
        .expect("run in process");
    assert_eq!(in_process.status.code(), spawned.status.code());
    assert_eq!(stdout(&in_process), stdout(&spawned));

    // AND STDIN (16 Dec): a hook payload piped to a spawned `adjudicate` and
    // handed to the in-process one, which `run_with_stdin`'s 270 callers lean on.
    let payload =
        r#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    let args = ["adjudicate", "--harness", "claude-code"];
    // PROCESS-BOUNDARY: the in_process contract case's real side
    let spawned = stdin_run(&mut spawned_batten(), &dir, &args, payload);
    let in_process = run_with_stdin(&dir, &args, payload);
    assert_eq!(
        in_process.status.code(),
        spawned.status.code(),
        "{}\n{}",
        stderr(&spawned),
        stderr(&in_process)
    );
    assert_eq!(stdout(&in_process), stdout(&spawned));
    // THE RECORDED BASE: the spawned engine's own answer, committed as
    // `it__common__an_in_process_call_answers_as_the_spawn_it_replaces.snap`.
    insta::assert_snapshot!(format!(
        "adjudicate a read-only call: exit {:?}\n{}",
        spawned.status.code(),
        stdout(&spawned)
    ));
    // MAIN'S TAIL, for a verb that arms the drainer, is held in
    // `receipt_publish::the_door_prints_what_main_prints_after_its_verb`.
}

/// An [`std::process::ExitStatus`] that exited `code`.
fn exit_status(code: i32) -> std::process::ExitStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        std::process::ExitStatus::from_raw((code & 0xff) << 8)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt as _;
        std::process::ExitStatus::from_raw(u32::try_from(code).unwrap_or(1))
    }
}

/// A place an in-process verb runs in: a directory on the disk, or a [`Held`]
/// one, so one helper serves the case about git and the case about a file.
pub(crate) trait Stands {
    /// `batten <args>` run there.
    fn ran(&self, args: &[&str]) -> Ran;

    /// `batten <args>` run there with `input` on its stdin.
    fn piped(&self, args: &[&str], input: &str) -> Ran;

    /// `batten <args>` run there with `input` on its stdin, under `env` and no
    /// other variables.
    fn ran_under(&self, args: &[&str], env: batten_ambient::host::HostEnv, input: &str) -> Ran;

    /// `call` made to start there.
    fn start(&self, call: InProcess) -> InProcess;
}

impl Stands for Path {
    fn ran(&self, args: &[&str]) -> Ran {
        run_in(self, args)
    }

    fn piped(&self, args: &[&str], input: &str) -> Ran {
        run_in_entry(self, args, batten::Entry::in_process().with_stdin(input))
    }

    fn ran_under(&self, args: &[&str], env: batten_ambient::host::HostEnv, input: &str) -> Ran {
        let entry = batten::Entry::in_process()
            .with_stdin(input)
            .with_parse_cache(run_under(env));
        run_in_entry(self, args, entry)
    }

    fn start(&self, mut call: InProcess) -> InProcess {
        call.dir = Some(self.to_path_buf());
        call
    }
}

impl Stands for PathBuf {
    fn ran(&self, args: &[&str]) -> Ran {
        self.as_path().ran(args)
    }

    fn piped(&self, args: &[&str], input: &str) -> Ran {
        self.as_path().piped(args, input)
    }

    fn ran_under(&self, args: &[&str], env: batten_ambient::host::HostEnv, input: &str) -> Ran {
        self.as_path().ran_under(args, env, input)
    }

    fn start(&self, call: InProcess) -> InProcess {
        self.as_path().start(call)
    }
}

impl Stands for str {
    fn ran(&self, args: &[&str]) -> Ran {
        Path::new(self).ran(args)
    }

    fn piped(&self, args: &[&str], input: &str) -> Ran {
        Path::new(self).piped(args, input)
    }

    fn ran_under(&self, args: &[&str], env: batten_ambient::host::HostEnv, input: &str) -> Ran {
        Path::new(self).ran_under(args, env, input)
    }

    fn start(&self, call: InProcess) -> InProcess {
        Path::new(self).start(call)
    }
}

impl<T: Stands + ?Sized> Stands for &T {
    fn ran(&self, args: &[&str]) -> Ran {
        (**self).ran(args)
    }

    fn piped(&self, args: &[&str], input: &str) -> Ran {
        (**self).piped(args, input)
    }

    fn ran_under(&self, args: &[&str], env: batten_ambient::host::HostEnv, input: &str) -> Ran {
        (**self).ran_under(args, env, input)
    }

    fn start(&self, call: InProcess) -> InProcess {
        (**self).start(call)
    }
}

/// A tree of a case's own IN MEMORY, and the run that reads it (CLOUD-2904
/// AU31): the public entry over the filesystem's contract-proven double, for a
/// case whose subject is what a verb makes of files. It is no git repository;
/// a case about history keeps [`Fixture`].
///
/// It gives its paths out by name ([`Held::path`]) and never as a [`Path`] it
/// dereferences to, so a `std::fs` write into it does not compile.
pub(crate) struct Held {
    run: batten::run_cache::ParseCache,
    dir: PathBuf,
}

impl Held {
    /// An empty tree.
    pub(crate) fn new() -> Self {
        Self::named("held")
    }

    /// An empty tree at `/name`, as [`Fixture::new`] names its directory.
    pub(crate) fn named(name: &str) -> Self {
        let run = batten::run_cache::ParseCache::in_memory();
        let dir = run.scratch(name);
        Self { run, dir }
    }

    /// The finished tree, as [`Fixture::build`].
    pub(crate) fn build(self) -> Self {
        self
    }

    /// The tree with `text` as its `batten.toml`, as [`Fixture::config`].
    pub(crate) fn config(self, text: &str) -> Self {
        self.file("batten.toml", text)
    }

    /// The tree with every one of `files`, as [`Fixture::files`].
    pub(crate) fn files(self, files: &[(&str, &str)]) -> Self {
        files
            .iter()
            .fold(self, |tree, (path, text)| tree.file(path, text))
    }

    /// The tree with `text` at `relative`, over what was there.
    pub(crate) fn file(self, relative: &str, text: &str) -> Self {
        self.write(relative, text);
        self
    }

    /// Put `text` at `relative`, over what was there.
    pub(crate) fn write(&self, relative: &str, text: &str) {
        use batten::fsio::files::FilesAt as _;
        let at = self.dir.join(relative);
        let files = self.run.files();
        if let Some(parent) = at.parent() {
            files
                .create_dir_all(parent)
                .expect("a directory of the case's own tree");
        }
        files
            .write_at(&at, text.as_bytes())
            .expect("a file of the case's own tree");
    }

    /// The forge whose canned answers this tree holds.
    pub(crate) fn forge(&self) -> batten::rest::RunForge {
        batten::rest::RunForge::at((self.dir.clone(), self.run.shared_files()))
    }

    /// Whether the tree holds anything at `relative`.
    pub(crate) fn has(&self, relative: &str) -> bool {
        self.run.files().exists(&self.dir.join(relative))
    }

    /// The path `relative` has in the tree, as an argument names it.
    pub(crate) fn path(&self, relative: &str) -> String {
        self.dir.join(relative).to_string_lossy().into_owned()
    }

    /// A run of its own over the tree: none of an earlier run's memos, so a
    /// file edited between two runs is read again.
    fn entry(&self) -> batten::Entry {
        batten::Entry::in_process()
            .with_files(self.run.shared_files())
            .with_parse_cache(std::sync::Arc::new(self.run.for_one_run()))
    }
}

impl Stands for Held {
    fn ran(&self, args: &[&str]) -> Ran {
        run_in_entry(&self.dir, args, self.entry())
    }

    fn piped(&self, args: &[&str], input: &str) -> Ran {
        run_in_entry(&self.dir, args, self.entry().with_stdin(input))
    }

    fn ran_under(&self, args: &[&str], env: batten_ambient::host::HostEnv, input: &str) -> Ran {
        let run = self.run.for_one_run().with_host_env(env);
        let entry = batten::Entry::in_process()
            .with_files(self.run.shared_files())
            .with_stdin(input)
            .with_parse_cache(std::sync::Arc::new(run));
        run_in_entry(&self.dir, args, entry)
    }

    /// The call reads the tree's filesystem and stores.
    fn start(&self, mut call: InProcess) -> InProcess {
        call.dir = Some(self.dir.clone());
        call.run = Some(self.run.for_one_run());
        call
    }
}

/// One run's parse cache under the environment `env`: what an
/// [`batten::Entry`] carries so its verb reads `env` and no other.
pub(crate) fn run_under(
    env: batten_ambient::host::HostEnv,
) -> std::sync::Arc<batten::run_cache::ParseCache> {
    std::sync::Arc::new(
        batten::run_cache::ParseCache::process()
            .for_one_run()
            .with_host_env(env),
    )
}

/// [`run_in`] under `entry`, its stdin among what it carries.
pub(crate) fn run_in_entry(dir: &Path, args: &[&str], entry: batten::Entry) -> Ran {
    let command_line: Vec<std::ffi::OsString> = std::iter::once("batten")
        .chain(args.iter().copied())
        .map(std::ffi::OsString::from)
        .collect();
    // THE RUN'S ENVIRONMENT fills the environment-backed flags (AU30): the
    // one the case handed, else the process's, as `main` hands its own.
    let parse_env = entry.parse_cache().map_or_else(
        || batten::run_cache::ParseCache::process().env().into_owned(),
        |cache| cache.env().into_owned(),
    );
    let cli = match batten::cli::try_parse(&parse_env, entry.followed(), &command_line) {
        Ok(cli) => cli,
        // `--help` AND `--version` ARE AN ANSWER ON STDOUT, as `main` maps them.
        Err(refused) if !refused.use_stderr() => {
            return Ran::said(
                batten::exit::ExitCode::Success.code(),
                refused.render().to_string(),
                String::new(),
            );
        }
        Err(refused) => {
            // AS `main` RENDERS IT: one classed finding, not clap's own text.
            let mut said = Vec::new();
            batten::report_usage(
                &refused.render().to_string(),
                batten::output::Mode::default(),
                &mut said,
            );
            return Ran::said(
                batten::exit::ExitCode::Usage.code(),
                String::new(),
                String::from_utf8_lossy(&said).into_owned(),
            );
        }
    };
    // REFUSED WHERE A SPAWN IS REFUSED, BEFORE THE VERB RUNS (#1276): a
    // fixture falling through to this checkout, or this checkout itself.
    refuse_fall_through_at(dir);
    refuse_in_checkout(dir);
    // THE RUN STANDS IN `dir`, AS A VALUE (task 58), so two runs in one process
    // may stand in two places; the process itself stands in no repository.
    stand_outside_every_repository();
    let mut entry = entry;
    let standing = entry
        .settle_cache()
        .as_ref()
        .clone()
        .with_cwd(dir)
        .expect("the fixture's directory");
    run_entered(
        &command_line,
        cli,
        entry.with_parse_cache(std::sync::Arc::new(standing)),
    )
}

/// What a killed engine leaves its next run that the run's own scope does
/// not drop (CLOUD-2904, the trophy): the unit store's shared handles, opened
/// by path and cached for the process. The publisher's state is the run's and
/// goes with it, by return or by unwind.
pub(crate) fn fresh_process() {
    batten_facts::unit_store::forget_all_shared();
}

/// [`run_in_entry`] inside the fixture it entered.
fn run_entered(
    command_line: &[std::ffi::OsString],
    cli: batten::cli::Cli,
    entry: batten::Entry,
) -> Ran {
    // THE HOOKS THE BINARY'S `main` INSTALLS (#1276): the shared store's
    // export, the drainer and the in-process node runner. Without them an
    // in-process verb published its branch receipt and never the unit rows
    // a step wrote, which the spawn it replaces always did.
    batten::install_process_hooks();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    // IN PROCESS, AND SAYING SO (#1276): with no lap of its caller's, the
    // engine took itself for the binary and spawned its gate's `batten` by
    // name, which no test PATH carries (CLOUD-1951). The lap is the run's
    // environment's own settings, so nothing it answers changes; it rides on
    // the run's cache (AU30), where a process slot let runs read each other's.
    // THE RUN'S TAIL READS THE CACHE THE RUN SETTLED ON (CLOUD-2904 AU30), as
    // the binary's `main` does.
    let mut entry = entry;
    let run = entry.settle_cache();
    let entry = if run.lap_env().is_some() {
        entry
    } else {
        entry.with_lap_env(batten_base::lap_env::from_env(&run.env()))
    };
    // WHERE THIS RUN STOPS, carried by its environment.
    let stops = run.env().stops().clone();
    // A CHILD'S STREAMS ARE THE VERB'S, as a spawned engine's children wrote
    // into the pipes it inherited (16 Dec): collected per stream and put
    // ahead of what the verb itself said, never into this process's own.
    // THE MODE `main` RESOLVES from the same argv (16 Dec): `Mode::default()`
    // here ignored `--silent`, `-v` and the rest, so a ladder-gated line
    // printed in process that the binary withholds.
    let flags = batten::output::Presentation::from_argv(command_line.iter().skip(1).cloned());
    // A BAD `BATTEN_LOG_LEVEL` IS A USAGE ERROR, as `main` reports it under the
    // default mode; `unwrap_or_default` here answered the verb instead (exit 0).
    // FROM THE RUN'S ENVIRONMENT (CLOUD-2904 AU30), never the process's: a
    // case states `BATTEN_LOG_LEVEL` on its run. Its streams are buffers, so
    // neither is a terminal.
    let mode = match batten::output::resolve_with(&flags, false, false, &|key| run.env().var(key)) {
        Ok(mode) => mode,
        Err(failure) => return Ran::of(Err(failure), &[], &[]),
    };
    // THE RUN'S OWN STREAMS, handed to it as a value: a run beside this one
    // collects its own.
    let streams = batten::exec::Streams::collecting();
    let entry = entry.with_streams(streams.clone());
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let answered = batten::run(cli, entry, mode, &mut out, &mut err);
        // MAIN'S TAIL TOO: what the binary prints after its verb.
        batten::finish_run(
            &run.as_ref().clone().with_streams(streams.clone()),
            &mut err,
        );
        (answered, out, err)
    }));
    // ITS PUSH IN FLIGHT ENDS WITH IT, and no new pass is made: the binary's
    // exit would have cut it off, and here it would race the case's next verb
    // to the store.
    batten::land::receipts::settle(&run);
    let children = streams.collected();
    // A STOP RAISED ON ANY OF THE VERB'S THREADS ENDS THE CALLER (CLOUD-2904,
    // the trophy): a kill took every thread of the spawned engine at once, so
    // a graph worker, the drainer or a reactor task that reached an armed point
    // unwinds here as the verb's own stop.
    let ended = ended.and_then(|collected| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stops.reraise()))
            .map(|()| collected)
    });
    let (answered, out_said, err_said) = match ended {
        Ok(collected) => collected,
        Err(unwound) => {
            // TAKEN HERE, by the run's caller: left recorded, this caller's
            // next run on the same host would raise it again.
            stops.clear();
            fresh_process();
            std::panic::resume_unwind(unwound)
        }
    };
    out.extend(children.stdout);
    out.extend(out_said);
    err.extend(children.stderr);
    err.extend(err_said);
    Ran::of_in(mode, answered, &out, &err)
}

/// [`run_in`] with `stdin` piped to the verb, as [`run_with_stdin`] pipes it:
/// the verb reads it through `batten::input`, scoped to this thread.
/// [`run_in`] with `suite` as the run's suite tool (AU15): a fake answers this
/// run alone, never another in-process run beside it.
pub(crate) fn run_in_with_suite(
    dir: &Path,
    args: &[&str],
    suite: batten::mutate::schema::RunSuite,
) -> Ran {
    run_in_entry(dir, args, batten::Entry::in_process().with_suite(suite))
}

pub(crate) fn run_in_with_stdin(place: impl Stands, args: &[&str], stdin: &str) -> Ran {
    place.piped(args, stdin)
}

/// [`run_in`] with the container's boot time answering `boot`, as
/// `BATTEN_BOOT_TIME` set to `boot` would.
pub(crate) fn run_in_with_boot_time(dir: &Path, args: &[&str], boot: &str) -> Ran {
    run_in_entry(dir, args, batten::Entry::in_process().with_boot_time(boot))
}

/// [`run_in`] with a prune's free-space readings answering `free` and its temp
/// directory `temp`, as `TARGET_PRUNE_FREE_MB` and `TMPDIR` set to them would.
pub(crate) fn run_in_with_disk(dir: &Path, args: &[&str], (free, temp): (&str, &Path)) -> Ran {
    run_in_entry(dir, args, batten::Entry::in_process().with_disk(free, temp))
}

/// Every process below `pid`, read from `/proc`, deepest last.
#[cfg(unix)]
pub(crate) fn descendants(pid: i32) -> Vec<i32> {
    let parent_of = |of: i32| -> Option<i32> {
        let stat = batten::fsio::stream::source_text(format!("/proc/{of}/stat")).ok()?;
        let after = stat.rsplit_once(')')?.1;
        after.split_whitespace().nth(1)?.parse().ok()
    };
    let all: Vec<i32> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    let mut found = vec![pid];
    let mut at = 0;
    while at < found.len() {
        let here = found[at];
        found.extend(all.iter().filter(|child| parent_of(**child) == Some(here)));
        at += 1;
    }
    found.remove(0);
    found
}

/// `SIGKILL` `pid` and every process below it, as a worker restart does, once
/// each is stopped.
///
/// STOPPED UNTIL NONE IS NEW (CLOUD-2904): one snapshot of the tree let a
/// process forked between it and the signal run on past the kill: a case
/// finished and was counted as finished (`mutate_schema`), and a step process
/// between a lap and its held unit closed its record after the kill (X6b K6).
/// A stopped process forks nothing, so the walk ends. Returns the pids killed.
#[cfg(unix)]
pub(crate) fn kill_tree(pid: i32) -> Vec<i32> {
    let mut stopped = std::collections::BTreeSet::new();
    loop {
        let fresh: Vec<i32> = std::iter::once(pid)
            .chain(descendants(pid))
            .filter(|each| !stopped.contains(each))
            .collect();
        if fresh.is_empty() {
            break;
        }
        for each in fresh {
            if let Some(target) = rustix::process::Pid::from_raw(each) {
                let _ = rustix::process::kill_process(target, rustix::process::Signal::STOP);
            }
            stopped.insert(each);
        }
    }
    for each in &stopped {
        if let Some(target) = rustix::process::Pid::from_raw(*each) {
            let _ = rustix::process::kill_process(target, rustix::process::Signal::KILL);
        }
    }
    stopped.into_iter().collect()
}

/// `kill -<SIG> <pid>`, IN PROCESS (CLOUD-3135): a signal is a syscall, so no
/// `kill(1)` child. `.status()` answers as the program's would: success iff
/// the signal was sent (`-0` asks only whether the process exists).
#[cfg(unix)]
pub(crate) fn kill<S: AsRef<str>>(argv: impl IntoIterator<Item = S>) -> Kill {
    let argv: Vec<String> = argv
        .into_iter()
        .map(|arg| arg.as_ref().to_owned())
        .collect();
    Kill(argv)
}

/// The pending `kill`, answered by [`Kill::status`].
#[cfg(unix)]
pub(crate) struct Kill(Vec<String>);

/// Whether the signal was sent, as `ExitStatus::success` reads.
#[cfg(unix)]
pub(crate) struct Sent(bool);

#[cfg(unix)]
impl Sent {
    pub(crate) fn success(&self) -> bool {
        self.0
    }
}

#[cfg(unix)]
impl Kill {
    pub(crate) fn status(&self) -> std::io::Result<Sent> {
        use rustix::process::{Pid, Signal, kill_process, test_kill_process};
        let [signal, pid] = self.0.as_slice() else {
            return Err(std::io::Error::other("kill takes -<SIG> and one pid"));
        };
        let pid = pid
            .trim()
            .parse::<i32>()
            .ok()
            .and_then(Pid::from_raw)
            .ok_or_else(|| std::io::Error::other("not a pid"))?;
        let name = signal.trim_start_matches('-');
        if name == "0" {
            return Ok(Sent(test_kill_process(pid).is_ok()));
        }
        // Numbers only where POSIX fixes them (1, 2, 3, 9, 15); the rest vary
        // by platform, so they are named.
        let signal = match name.trim_start_matches("SIG") {
            "9" | "KILL" => Signal::KILL,
            "15" | "TERM" => Signal::TERM,
            "2" | "INT" => Signal::INT,
            "1" | "HUP" => Signal::HUP,
            "3" | "QUIT" => Signal::QUIT,
            "USR1" => Signal::USR1,
            "USR2" => Signal::USR2,
            "STOP" => Signal::STOP,
            "CONT" => Signal::CONT,
            other => return Err(std::io::Error::other(format!("no signal {other}"))),
        };
        Ok(Sent(kill_process(pid, signal).is_ok()))
    }
}

/// This test binary re-executed into the ignored helper `name` in this
/// module: THE ONE WAY A CASE GETS A CHILD OF A GIVEN SHAPE (a reader, a lock
/// holder, a parent, a session leader, an orphaner), never a helper program or
/// a shell (CLOUD-3135). Its stdout opens with libtest's own lines.
/// What a helper child writes on a stream before its payload, and after it:
/// the child is this test binary, so libtest's own lines surround the
/// payload, and [`framed`] cuts it out exactly.
pub(crate) const PAYLOAD_BEGIN: &[u8] = b"\x1ebatten-helper-payload-begin\x1e";
/// See [`PAYLOAD_BEGIN`].
pub(crate) const PAYLOAD_END: &[u8] = b"\x1ebatten-helper-payload-end\x1e";

/// The bytes a helper child framed on `stream`, exactly: `None` where the
/// frame is missing, so a child that never wrote it is not read as empty.
pub(crate) fn framed(stream: &[u8]) -> Option<&[u8]> {
    let find = |needle: &[u8], from: usize| {
        stream[from..]
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|at| from + at)
    };
    let begin = find(PAYLOAD_BEGIN, 0)? + PAYLOAD_BEGIN.len();
    let end = find(PAYLOAD_END, begin)?;
    Some(&stream[begin..end])
}

/// The name [`a_child_prints_a_host_var`] reads.
const VAR_NAME: &str = "BATTEN_TEST_VAR_NAME";

/// A child that prints, framed, what `host::var` answers for `name` in its own
/// process environment: the real side of the `host_env` contract.
pub(crate) fn env_child(name: &str) -> std::process::Command {
    let mut child = helper_child("a_child_prints_a_host_var");
    let _ = child.env(VAR_NAME, name);
    child
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn a_child_prints_a_host_var() {
    use std::io::Write as _;
    let name = batten_ambient::host::var(VAR_NAME).expect("the name to read");
    let answer = batten_ambient::host::var(&name).unwrap_or_else(|| "<unset>".to_owned());
    let mut out = batten::exec::stdout().lock();
    out.write_all(PAYLOAD_BEGIN).expect("frame stdout");
    out.write_all(answer.as_bytes()).expect("the answer");
    out.write_all(PAYLOAD_END).expect("frame stdout");
    out.flush().expect("flush stdout");
}

// CONTRACT: host_env
/// The stated environment's contract case: a name the value sets, or unsets,
/// answers in process as it does in a real child whose process environment
/// holds it, or lacks it.
#[test]
fn a_scoped_var_answers_as_a_childs_own_environment_does() {
    use batten::capture::Streamed as _;
    let name = "BATTEN_TEST_CONTRACT_VAR";
    let child_says = |set: Option<&str>| {
        let mut child = env_child(name);
        let _ = match set {
            Some(value) => child.env(name, value),
            None => child.env_remove(name),
        };
        let ran = child.streamed_output().expect("the env child runs");
        String::from_utf8(framed(&ran.stdout).expect("framed").to_vec()).expect("utf-8")
    };
    let scoped_says = |set: Option<&str>| {
        let scope = match set {
            Some(value) => batten_ambient::host::HostEnv::default().set(name, value),
            None => batten_ambient::host::HostEnv::default().unset(name),
        };
        scope.var(name).unwrap_or_else(|| "<unset>".to_owned())
    };
    let mut recorded = Vec::new();
    for set in [Some("from the environment"), None] {
        let real = child_says(set);
        assert_eq!(scoped_says(set), real, "{set:?}");
        recorded.push(format!("{set:?}: {real}"));
    }
    // THE RECORDED BASE: what a real child read, committed as
    // `it__common__a_scoped_var_answers_as_a_childs_own_environment_does.snap`.
    insta::assert_snapshot!(recorded.join("\n"));
}

/// Every setting a lap reads through `lap_env`, by name.
const LAP_SETTINGS: [&str; 9] = [
    batten::lap_env::VERIFY,
    batten::lap_env::WORKFLOW,
    batten::lap_env::REPO,
    batten::lap_env::ENTRY_GATES,
    batten::lap_env::BODY_GATES,
    batten::lap_env::BODY_SOURCE,
    batten::lap_env::VERIFY_RECEIPT,
    batten::lap_env::BEAT_NOTE,
    batten::lap_env::STOP_NOTE,
];

/// What `lap_env::var` answers for every lap setting, one `name=value` line
/// each (`<unset>` where none): the answer both sides of the contract give.
fn lap_settings_said(lap: Option<&batten::lap_env::LapEnv>) -> String {
    use std::fmt::Write as _;
    LAP_SETTINGS.iter().fold(String::new(), |mut said, name| {
        // The real side reads its own process environment, which is what a
        // spawned lap's setting is.
        let own = batten_ambient::host::HostEnv::open();
        let value = batten::lap_env::var(lap, &own, name).unwrap_or_else(|| "<unset>".to_owned());
        let _ = writeln!(said, "{name}={value}");
        said
    })
}

/// A child that prints, framed, what `lap_env::var` answers for every lap
/// setting in its own process environment: the real side of the `lap_env`
/// contract.
pub(crate) fn lap_env_child() -> std::process::Command {
    helper_child("a_child_prints_its_lap_settings")
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn a_child_prints_its_lap_settings() {
    use std::io::Write as _;
    let said = lap_settings_said(None);
    let mut out = batten::exec::stdout().lock();
    out.write_all(PAYLOAD_BEGIN).expect("frame stdout");
    out.write_all(said.as_bytes()).expect("the settings");
    out.write_all(PAYLOAD_END).expect("frame stdout");
    out.flush().expect("flush stdout");
}

// CONTRACT: lap_env
/// The `lap_env` fake's contract case: a run's [`batten::lap_env::LapEnv`]
/// answers every lap setting in process as a real child answers it from its
/// own process environment, with all nine set and with all nine unset.
#[test]
fn a_runs_lap_env_answers_as_a_childs_own_environment_does() {
    use batten::capture::Streamed as _;
    let child_says = |set: bool| {
        let mut child = lap_env_child();
        for (index, name) in LAP_SETTINGS.iter().enumerate() {
            let _ = if set {
                child.env(name, format!("value-{index}"))
            } else {
                child.env_remove(name)
            };
        }
        let ran = child.streamed_output().expect("the lap_env child runs");
        String::from_utf8(framed(&ran.stdout).expect("framed").to_vec()).expect("utf-8")
    };
    let scoped_says = |set: bool| {
        let value = |index: usize| set.then(|| format!("value-{index}"));
        let scope = batten::lap_env::LapEnv {
            verify: value(0),
            workflow: value(1),
            repo: value(2),
            entry_gates: value(3),
            body_gates: value(4),
            body_source: value(5),
            verify_receipt: value(6),
            beat_note: value(7),
            stop_note: value(8),
            published: Vec::new(),
        };
        lap_settings_said(Some(&scope))
    };
    let mut recorded = Vec::new();
    for set in [true, false] {
        let real = child_says(set);
        assert_eq!(scoped_says(set), real, "all set: {set}");
        recorded.push(format!("all set: {set}\n{real}"));
    }
    // THE RECORDED BASE: what a real child read, committed as
    // `it__common__a_runs_lap_env_answers_as_a_childs_own_environment_does.snap`.
    insta::assert_snapshot!(recorded.join("\n"));
}

pub(crate) fn helper_child(name: &str) -> std::process::Command {
    let exe = std::env::current_exe().expect("this test binary");
    let mut child =
        batten_ambient::process::command(&batten_ambient::process::Program::Engine(exe));
    let _ = child.args([
        format!("common::{name}").as_str(),
        "--exact",
        "--ignored",
        "--quiet",
        "--nocapture",
    ]);
    child
}

/// The argv a [`parent_of`], [`session_leader_of`] or [`orphaner_of`] child
/// runs, NUL-separated.
const HELPER_ARGV: &str = "BATTEN_TEST_HELPER_ARGV";
/// Where an [`orphaner_of`] child writes the pid it started; stdout without it.
const HELPER_PID_TO: &str = "BATTEN_TEST_HELPER_PID_TO";
/// Set: an [`orphaner_of`] child reads one stdin line before it leaves.
const HELPER_HOLD: &str = "BATTEN_TEST_HELPER_HOLD";

/// `child` carrying `argv` for its helper to run.
/// What joins a helper's argv in [`HELPER_ARGV`].
const HELPER_SEP: &str = "\u{1f}";

fn with_argv(mut child: std::process::Command, argv: &[&std::ffi::OsStr]) -> std::process::Command {
    let mut joined = std::ffi::OsString::new();
    for (at, arg) in argv.iter().enumerate() {
        if at > 0 {
            // THE UNIT SEPARATOR, NEVER NUL: an environment value cannot hold
            // a NUL byte, and the spawn refused it ("nul byte found").
            joined.push(HELPER_SEP);
        }
        joined.push(arg);
    }
    let _ = child.env(HELPER_ARGV, joined);
    child
}

/// The argv its case handed this helper.
fn helper_argv() -> std::process::Command {
    let joined = batten_ambient::host::var(HELPER_ARGV).expect("an argv");
    let mut parts = joined.split(HELPER_SEP);
    let mut command = batten_ambient::process::declared(parts.next().expect("a program"));
    let _ = command.args(parts);
    command
}

/// A NON-BATTEN PARENT running `argv` as its child and waiting for it, then
/// exiting 0, as `sh -c '<argv>; :'` did: killing it orphans the child.
pub(crate) fn parent_of(argv: &[&std::ffi::OsStr]) -> std::process::Command {
    with_argv(helper_child("a_parent_child_runs_its_argv"), argv)
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn a_parent_child_runs_its_argv() {
    let _ = helper_argv().status();
    std::process::exit(0);
}

/// A SESSION LEADER running `argv` and exiting with its status: `setsid(1)
/// --wait`, run as declared. A NEW SESSION IS THE SUBJECT, and only two
/// things make one: the `setsid()` syscall, which this tree bans outright as
/// the daemon's first step (`clippy.toml`), and the `setsid(1)` program. std
/// has no stable way to start a child in a new session.
pub(crate) fn session_leader_of(argv: &[&std::ffi::OsStr]) -> std::process::Command {
    let mut leader = batten_ambient::process::declared("setsid");
    let _ = leader.arg("--wait").args(argv);
    leader
}

/// AN ORPHANER: starts `argv` with its stdio closed, writes the pid it started
/// (to `pid_to`, else stdout), optionally waits for one stdin line, and
/// LEAVES WITHOUT WAITING, so the started process is reparented, as
/// `<argv> & echo $!` in a shell that then exits does.
pub(crate) fn orphaner_of(
    argv: &[&std::ffi::OsStr],
    pid_to: Option<&Path>,
    hold: bool,
) -> std::process::Command {
    let mut child = with_argv(helper_child("an_orphaner_child_starts_then_leaves"), argv);
    if let Some(pid_to) = pid_to {
        let _ = child.env(HELPER_PID_TO, pid_to);
    }
    if hold {
        let _ = child.env(HELPER_HOLD, "1");
    }
    child
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn an_orphaner_child_starts_then_leaves() {
    use std::io::{BufRead as _, Write as _};
    let started = helper_argv()
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start the argv");
    let pid = started.id().to_string();
    if let Some(to) = batten_ambient::host::var_os(HELPER_PID_TO) {
        fs::write(to, &pid).expect("write the pid");
    } else {
        let mut out = batten::exec::stdout().lock();
        writeln!(out, "{pid}").expect("say the pid");
        out.flush().expect("flush the pid");
    }
    if batten_ambient::host::var_os(HELPER_HOLD).is_some() {
        let _ = batten_ambient::stdio::stdin().lock().lines().next();
    }
    // LEFT, NEVER WAITED: the orphan is the subject.
    std::mem::forget(started);
    std::process::exit(0);
}

/// A PRODUCER of a fixed shape: stdin echoed to stdout, then 200,000 `o` on
/// stdout and 200,000 `e` on stderr, exit 3. No newline in the flood, so it is
/// exactly what follows stdout's last newline (libtest's own lines precede).
pub(crate) fn flooding_producer() -> std::process::Command {
    helper_child("a_producer_child_echoes_then_floods")
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn a_producer_child_echoes_then_floods() {
    use std::io::Write as _;
    let mut out = batten::exec::stdout().lock();
    out.write_all(PAYLOAD_BEGIN).expect("frame stdout");
    batten::stream::pump(batten_ambient::stdio::stdin().lock(), &mut [&mut out])
        .expect("echo stdin");
    out.write_all(&vec![b'o'; 200_000]).expect("flood stdout");
    out.write_all(PAYLOAD_END).expect("frame stdout");
    out.flush().expect("flush stdout");
    let mut err = batten::exec::stderr().lock();
    err.write_all(PAYLOAD_BEGIN).expect("frame stderr");
    err.write_all(&vec![b'e'; 200_000]).expect("flood stderr");
    err.write_all(PAYLOAD_END).expect("frame stderr");
    err.flush().expect("flush stderr");
    std::process::exit(3);
}

/// The lock [`lock_child`]'s child takes, and how: `shared`, `exclusive`, or
/// `try-exclusive` (fails at once when held, as `flock -n` does).
const LOCK_AT: &str = "BATTEN_TEST_LOCK_AT";
const LOCK_MODE: &str = "BATTEN_TEST_LOCK_MODE";
/// Under the lock, write a spool's bytes `from..watermark` to a file and exit,
/// in place of holding: `<watermark path>\n<data path>\n<from>\n<out path>`.
/// A file, because the child's stdout also carries libtest's own lines.
const LOCK_SPOOL: &str = "BATTEN_TEST_LOCK_SPOOL";

/// A SECOND PROCESS holding the advisory lock on `lock` in `mode`: the subject
/// of these cases is what the kernel does when a holder dies or unlocks, which
/// no in-process lock can show. This test binary re-executed into
/// [`a_lock_child_holds_then_acts`], never `flock(1)` or a shell (CLOUD-3135).
/// It says `held` once it holds, unlocks on its first stdin line, and exits at
/// stdin's end.
pub(crate) fn lock_child(lock: &Path, mode: &str) -> std::process::Command {
    let mut child = helper_child("a_lock_child_holds_then_acts");
    let _ = child.env(LOCK_AT, lock).env(LOCK_MODE, mode);
    child
}

/// A spawned [`lock_child`]'s stdout, read up to its `held` line and handed
/// back open: libtest writes lines of its own before it, and a reader dropped
/// early would close the pipe on the ones after.
pub(crate) fn until_held(
    child: &mut std::process::Child,
) -> std::io::BufReader<std::process::ChildStdout> {
    use std::io::BufRead as _;
    let mut out = std::io::BufReader::new(child.stdout.take().expect("piped"));
    let mut line = String::new();
    // libtest prints `test <name> ... ` with no newline, so `held` ends a line.
    while !line.trim_end().ends_with("held") {
        line.clear();
        let read = out.read_line(&mut line).expect("the holder's stdout reads");
        assert_ne!(read, 0, "the holder ended before it held the lock");
    }
    out
}

/// [`lock_child`] that, once it holds, writes `data`'s bytes from `from` up to
/// the offset `watermark` names into `out`, and exits: a reader of a live
/// spool.
pub(crate) fn spool_reader(
    lock: &Path,
    mode: &str,
    (watermark, data, from): (&Path, &Path, u64),
    out: &Path,
) -> std::process::Command {
    let mut child = lock_child(lock, mode);
    let _ = child.env(
        LOCK_SPOOL,
        format!(
            "{}\n{}\n{from}\n{}",
            watermark.display(),
            data.display(),
            out.display()
        ),
    );
    child
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn a_lock_child_holds_then_acts() {
    use std::io::{BufRead as _, Write as _};
    let at = batten_ambient::host::var_os(LOCK_AT).expect("a lock path");
    let mode = batten_ambient::host::var(LOCK_MODE).unwrap_or_default();
    // THROUGH THE LOCK DOOR (`lock_wait::acquire`, via [`hold_linked`]): a
    // wait parks on the holder's release, never a bare blocking `flock`.
    let (mode, wait) = match mode.as_str() {
        "shared" => (batten_ambient::lock_wait::Mode::Shared, true),
        "try-exclusive" => (batten_ambient::lock_wait::Mode::Exclusive, false),
        _ => (batten_ambient::lock_wait::Mode::Exclusive, true),
    };
    let held = hold_linked(Path::new(&at), mode, wait)
        .expect("take the lock")
        .expect("the lock is free");
    let mut out = batten::exec::stdout().lock();
    if let Some(spool) = batten_ambient::host::var(LOCK_SPOOL) {
        let mut parts = spool.lines();
        let (watermark, data, from) = (
            parts.next().expect("a watermark path"),
            parts.next().expect("a data path"),
            parts
                .next()
                .and_then(|from| from.parse::<usize>().ok())
                .unwrap_or(0),
        );
        let read_into = parts.next().expect("an out path");
        let upto: usize = batten::fsio::stream::source_text(watermark)
            .expect("read the watermark")
            .trim()
            .parse()
            .expect("a watermark offset");
        let bytes = batten::fsio::stream::source_bytes(data).expect("read the spool");
        fs::write(read_into, bytes.get(from..upto).unwrap_or_default())
            .expect("write what the spool held");
    } else {
        writeln!(out, "held").expect("say it holds");
        out.flush().expect("flush the word");
        let mut lines = batten_ambient::stdio::stdin().lock().lines();
        let _ = lines.next();
        // UNLOCKED ON THE FIRST LINE, the process still alive.
        drop(held);
        for _ in lines {}
    }
}

/// The variable naming the file [`reader_of`]'s child reads in place of stdin.
pub(crate) const READ_FROM: &str = "BATTEN_TEST_READ_FROM";

/// A child that copies its stdin to stdout until the stdin closes or a kill
/// ends it, then exits 0. It is this test binary re-executed into
/// [`a_reader_child_copies_its_input_to_stdout`], never a helper program
/// (CLOUD-3135). Its stdout also carries libtest's own lines.
pub(crate) fn reader() -> std::process::Command {
    helper_child("a_reader_child_copies_its_input_to_stdout")
}

/// [`reader`] over `path` instead of stdin: a fifo blocks it until a writer
/// opens, and a path it cannot open fails it (non-zero).
pub(crate) fn reader_of(path: &Path) -> std::process::Command {
    let mut child = reader();
    let _ = child.env(READ_FROM, path);
    child
}

#[test]
#[ignore = "a helper child, run only as a re-executed process"]
fn a_reader_child_copies_its_input_to_stdout() {
    use std::io::Write as _;
    let mut out = batten::exec::stdout().lock();
    out.write_all(PAYLOAD_BEGIN).expect("frame stdout");
    if let Some(path) = batten_ambient::host::var_os(READ_FROM) {
        let file = std::fs::File::open(path).expect("the file the reader was named");
        batten::stream::pump(file, &mut [&mut out]).expect("copy the file");
    } else {
        batten::stream::pump(batten_ambient::stdio::stdin().lock(), &mut [&mut out])
            .expect("copy stdin");
    }
    out.write_all(PAYLOAD_END).expect("frame stdout");
    out.flush().expect("flush stdout");
}
