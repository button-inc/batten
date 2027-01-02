//! The disk collector (CLOUD-2197): unreachable, then least-recently-used, cargo
//! units, whenever free space falls below `[prune] min_free_mb`, until
//! `max_free_mb` is free.
//!
//! **The shape is Nix's automatic GC during builds; the eviction is
//! cargo-sweep's.** A unit is a fingerprint hash; its last use is the newest
//! atime of its `.fingerprint/<unit>/` files; units go oldest first across every
//! `.fingerprint` directory under every tree, the checkout's `target/` and each
//! linked worktree's. cargo-sweep's algorithm rather than its binary, because it
//! has no idea a build might be holding a tree: here a profile whose
//! `.cargo-lock` is held is never touched ([`crate::prune::claim`]).
//!
//! **Superseded first.** The existing retention pass removes what no build can
//! reach any more before a live unit is ranked at all.
//!
//! **Freed bytes count an inode once.** cargo uplifts by hardlink, so unlinking
//! one name of a two-name file frees nothing; a removal counts a file's
//! allocated blocks only when its last name goes. Otherwise the stop would halt
//! short of `max_free_mb` on bytes that are still on disk.
//!
//! **`relatime` is re-armed** after every pass: each surviving fingerprint file's
//! atime is set to its mtime, so the next read by cargo records a fresh one.
//! Without it a unit read all morning keeps the atime of its first read for a
//! day and can rank older than a tree touched once an hour ago.

use crate::config_model::{PruneClass, PruneReader};
use crate::fsio::files::FilesAt as _;
use crate::prune::PruneExt as _;
use batten_ambient::clock::Deadline;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What one collection did, pointer-only: numbers, never paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collected {
    /// Bytes the collection freed, each inode counted once.
    pub freed_bytes: u64,
    /// Units removed, superseded and live together.
    pub units: usize,
    /// Free space after the collection, in MiB.
    pub free_after_mb: u64,
    /// Wall time the unlinks took, in milliseconds.
    pub wall_ms: u64,
    /// Why units were passed over: the locks a running build held, and whether
    /// the pass stopped at the working set (CLOUD-2225).
    pub held: Held,
}

/// What stopped a pass short, named so a report never guesses (CLOUD-2225):
/// measured on #1132, a pass passed over 1,026 units whose profile a running
/// build held and stopped at the working set, and reported only that it freed
/// nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// Each `.cargo-lock` or collector lock that declined, once, in order.
    pub locks: Vec<PathBuf>,
    /// The pass reached a unit a live build has used and stopped there.
    pub live: bool,
    /// The pass ended on its stop flag before it met its need (CLOUD-2789):
    /// the run its watcher watched returned, so it reports what it did by then.
    pub stopped: bool,
    /// How many units each reason passed over (CLOUD-2782).
    pub skipped: Skips,
    /// The units it removed, by fingerprint path, at most [`TAKEN_NAMED`].
    /// NAMED, NOT COUNTED (#1276, 10 Dec): a pass logged
    /// `disk-collected 9 7 17170` inside the window in which a build lost
    /// `build/parking_lot_core/<hash>/out`, and nothing said which 7 it took.
    pub taken: Vec<PathBuf>,
}

/// How many removed units a pass names ([`Held::taken`]).
pub const TAKEN_NAMED: usize = 64;

/// Units a pass passed over, counted per reason (CLOUD-2782), in the order the
/// pass checks them. Only the units visited before the pass had freed its need
/// are counted; units after that break are under no reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Skips {
    /// A unit whose profile lock a running build held.
    pub held: usize,
    /// A unit with a kept artifact, or one the OS refused to remove.
    pub kept: usize,
    /// A unit a live run may still read.
    pub live: usize,
    /// A unit in the current build graph, counted before its lock is claimed.
    pub graph: usize,
}

/// What one [`collect`] pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pass {
    /// Bytes freed, each inode counted once.
    pub freed_bytes: u64,
    /// Units removed, superseded and live together.
    pub removed: usize,
    /// What it passed over, and why.
    pub held: Held,
}

impl Collected {
    /// The lap-record lines: `disk-collected <freed_mb> <units> <free_after_mb>`,
    /// the unlink cost (CLOUD-1945's figure), then one `disk-held <lock>` per
    /// lock that declined and `disk-live` where a live build stopped the pass.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let freed_mb = self.freed_bytes / (1024 * 1024);
        // A STOPPED PASS SAYS SO rather than vanishing (CLOUD-2789): it reports
        // what it freed before its watcher's run returned, and no reading after.
        let first = if self.held.stopped {
            format!("disk-stopped {freed_mb} {}", self.units)
        } else {
            format!(
                "disk-collected {freed_mb} {} {}",
                self.units, self.free_after_mb
            )
        };
        let mut lines = vec![first, format!("disk-unlink-ms {}", self.wall_ms)];
        lines.extend(
            self.held
                .locks
                .iter()
                .map(|lock| format!("disk-held {}", lock.display())),
        );
        // ONE LINE PER NON-ZERO REASON, numbers only (CLOUD-2782).
        let skips = self.held.skipped;
        for (reason, units) in [
            ("held", skips.held),
            ("kept", skips.kept),
            ("live", skips.live),
            ("graph", skips.graph),
        ] {
            if units > 0 {
                lines.push(format!("disk-skipped {reason} {units}"));
            }
        }
        if self.held.live {
            lines.push("disk-live".to_owned());
        }
        lines.extend(
            self.held
                .taken
                .iter()
                .map(|unit| format!("disk-took {}", unit.display())),
        );
        lines
    }
}

/// What a collection reads from the run it serves (CLOUD-2904 AU30), read once
/// from the run's environment and handed down as a value: a pass, its tree
/// locks and the disk watcher's background passes never read the process's.
/// Here rather than in [`crate::disk_watch`], which reaches this module: the
/// collector is the lower of the two and never reaches its watcher.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// `BATTEN_DISK_TRACE=1` asks for the sample trace ([`asks_trace`]).
    pub trace: bool,
    /// `CARGO_TARGET_DIR`: where the checkout's own release build lives, a
    /// root no pass collects ([`crate::engine::own_build_in`]).
    pub target: Option<std::ffi::OsString>,
    /// The run's environment, which every pass's git reads and state-root
    /// lookups are made under: never the process's.
    pub env: batten_ambient::host::HostEnv,
    /// The run's clock, which the disk watcher's period is held on: never the
    /// host's when the run hands its own.
    pub clock: batten_ambient::clock::Clock,
    /// Where the run writes: the trace and a pass's notes go there, never to
    /// this process's stderr behind the run's back.
    pub streams: batten_ambient::stdio::Streams,
    /// The run's low-water mark, which its watcher records each reading in.
    pub low_water: crate::low_water::LowWater,
}

impl Settings {
    /// The settings the run's environment states.
    #[must_use]
    pub fn of(cache: &crate::run_cache::ParseCache) -> Self {
        let env = cache.env();
        Self {
            trace: asks_trace(env.var_os("BATTEN_DISK_TRACE").as_deref()),
            target: env.var_os("CARGO_TARGET_DIR"),
            env: env.into_owned(),
            clock: cache.clock(),
            streams: cache.streams().clone(),
            low_water: cache.low_water().clone(),
        }
    }
}

/// Whether a `BATTEN_DISK_TRACE` value asks for the trace: exactly `1`.
fn asks_trace(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// One trace line, the one spelling the watcher, the collector and the hook
/// share.
#[must_use]
pub fn trace_line(kind: &str, fields: &[u64]) -> String {
    let mut line = String::from(kind);
    for field in fields {
        line.push(' ');
        line.push_str(&field.to_string());
    }
    line
}

/// A file that must never be collected: the installed engine, the running
/// executable, and every name hardlinked to them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kept {
    /// A file, by device and inode, which names it across its hardlinks.
    File {
        /// The device.
        dev: u64,
        /// The inode.
        ino: u64,
    },
    /// A running program the process table names only by its kernel name
    /// (macOS's `p_comm`, the executable's file name cut to 16 bytes): every
    /// file whose name begins with it. Wider than the one file, never narrower.
    Named(String),
}

/// The files no collection removes: the running executable, the `batten` on
/// `PATH`, and every program running on this host, canonicalised (CLOUD-2197 §5).
///
/// EVERY RUNNING PROGRAM, not only this one. A test runner holds no
/// `.cargo-lock` while it executes the binary it built, so its tree reads as
/// idle: measured on #1132, a hook collecting toward `max_free_mb` during a
/// nextest run removed every `it-*` test binary, and the run failed to exec
/// thousands of cases. A unit carrying an executable a process is running is
/// in use, whatever the lock says.
///
/// A PROGRAM THE TABLE NAMES ONLY BY NAME IS KEPT BY NAME. macOS gives each
/// process's path only through `kern.procargs2`, which no safe crate reaches
/// (see [`processes`]), so there a running program is [`Kept::Named`].
#[must_use]
pub fn engine_kept(cache: &crate::run_cache::ParseCache) -> Vec<Kept> {
    let table = processes().unwrap_or_default();
    let running = std::env::current_exe().ok();
    let installed = cache
        .env()
        .var("PATH")
        .map(std::ffi::OsString::from)
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(crate::surface::BINARY))
                .find(|candidate| candidate.is_file())
        });
    let paths: Vec<PathBuf> = running
        .into_iter()
        .chain(installed)
        .chain(table.iter().filter_map(|process| process.exe.clone()))
        .filter(|path| path.exists())
        .map(|path| crate::git::canonical(&path))
        .collect();
    let mut kept = kept(&paths);
    kept.extend(kept_by_name(table));
    kept
}

/// The [`Kept::Named`] of each process `table` names only by its name: one with
/// no executable, and a name to match files by.
fn kept_by_name(table: Vec<Process>) -> impl Iterator<Item = Kept> {
    table
        .into_iter()
        .filter(|process| process.exe.is_none() && !process.name.is_empty())
        .map(|process| Kept::Named(process.name))
}

/// A running process: the program it executes and when it started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// Its executable, where the table names one: Linux's `/proc/<pid>/exe`,
    /// Windows' `Path`. macOS's table names none.
    pub exe: Option<PathBuf>,
    /// Its program's name: the executable's file name, or on macOS the
    /// kernel's `p_comm`, that name cut to 16 bytes.
    pub name: String,
    /// When it started.
    pub started: SystemTime,
}

/// The file name of `path`, on either separator: a Windows listing is parsed on
/// every platform's suite.
#[cfg(any(target_os = "linux", target_os = "android", windows, test))]
fn program_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Every process this user can see, from each platform's own process table, or
/// `None` where the table itself could not be read. A process whose executable
/// or start cannot be read (another user's, or one that exited mid-scan)
/// contributes nothing; the other roots still hold.
///
/// Linux and Android read `/proc/<pid>/exe` and field 22 of `/proc/<pid>/stat`,
/// clock ticks since boot, against `/proc/stat`'s `btime`.
///
/// macOS reads `kern.proc.all`: every process's start and its `p_comm`.
/// BY NAME, AND NOTHING ELSE (measured on #1132's macOS run, which collected a
/// running binary and read every unit live). XNU declares `kern.proc.all` and
/// `kern.procargs2` with no format string (`bsd/kern/kern_sysctl.c`), and
/// `sysctl.oidfmt` answers `ENOENT` for such an oid (`kern_newsysctl.c`); the
/// `sysctl` crate asks `oidfmt` before every read by oid, so both reads failed
/// and the table read as `None`. Its by-name read goes through `sysctlbyname`
/// and asks nothing first, which reaches `kern.proc.all`. It cannot reach
/// `kern.procargs2 <pid>`, the only path source: XNU's name lookup stops at a
/// handler node, so the pid cannot be named (the crate's issue #51), and the
/// FFI that would read it `unsafe_code = "forbid"` puts out of reach. So a
/// process here is its `p_comm`, which [`Kept::Named`] keeps wide.
///
/// Windows reads the table through `sysinfo`, the safe wrapper over the Win32
/// calls that `unsafe_code = "forbid"` puts out of reach: each process's
/// executable and its start in Unix seconds. It replaces a `powershell
/// -Command` listing (CLOUD-2770): engine source spawning a shell is refused,
/// and no external contract forced this one.
///
/// Elsewhere no process table is read.
///
/// Only each platform's read is under `cfg`; the layouts are [`darwin`]'s and
/// [`windows_table`]'s pure parsers, which every leg tests (CLOUD-2509).
/// The extraction directories a killed nextest run left in `tmp` (plan G2/D3),
/// removed: `nextest-archive-*`, which nextest makes and removes itself, so one
/// standing while no nextest lives is a kill's leftover (996 MB on #1276, 8
/// Dec). Nothing is removed where the process table can't be read, or while
/// any nextest runs: its extraction carries no owner to check.
pub(crate) fn reap_orphan_extractions(tmp: &Path) -> Vec<PathBuf> {
    let nextest_alive =
        processes().map(|table| table.iter().any(|process| process.name.contains("nextest")));
    match nextest_alive {
        Some(false) => reap_extractions(tmp),
        _ => Vec::new(),
    }
}

/// [`reap_orphan_extractions`]'s removal, once no nextest is known to run.
fn reap_extractions(tmp: &Path) -> Vec<PathBuf> {
    let Ok(listing) = std::fs::read_dir(tmp) else {
        return Vec::new();
    };
    listing
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("nextest-archive-"))
        })
        .filter(|path| std::fs::remove_dir_all(path).is_ok())
        .collect()
}

fn processes() -> Option<Vec<Process>> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let (boot, ticks, pids) = proc_table()?;
        let table = pids
            .filter_map(|dir| {
                let exe = std::fs::read_link(dir.join("exe")).ok()?;
                let stat = crate::fsio::stream::source_text(dir.join("stat")).ok()?;
                let since_boot = proc_stat::start_ticks(&stat)?;
                Some(Process {
                    name: program_name(&exe.to_string_lossy()),
                    exe: Some(exe),
                    started: proc_stat::started(boot, since_boot, ticks),
                })
            })
            .collect();
        Some(table)
    }
    #[cfg(target_os = "macos")]
    {
        use sysctl::Sysctl as _;
        let ctl = sysctl::Ctl::new_with_type("kern.proc.all", sysctl::CtlType::Node, "").ok()?;
        let (sysctl::CtlValue::Node(raw) | sysctl::CtlValue::Struct(raw)) = ctl.value().ok()?
        else {
            return None;
        };
        Some(darwin::processes(&raw))
    }
    #[cfg(windows)]
    {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        // A SYSTEM THAT COULD NOT BE OPENED WAS NOT READ: could-not-look, `None`.
        let mut system = System::new().ok()?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        let table: Vec<Process> = system
            .processes()
            .values()
            .filter_map(|process| windows_table::process(process.exe()?, process.start_time()))
            .collect();
        // A TABLE WITH NO PROCESS WAS NOT READ: this process is always in it,
        // so an empty listing is could-not-look, the other legs' `None`.
        (!table.is_empty()).then_some(table)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        windows
    )))]
    {
        None
    }
}

/// The process table both readers walk: `/proc/stat`'s `btime`, the clock rate
/// `starttime` counts in (never zero), and each pid's directory, or `None` where
/// either could not be read.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn proc_table() -> Option<(u64, u64, impl Iterator<Item = PathBuf>)> {
    let boot = proc_stat::boot_seconds(&crate::fsio::stream::source_text("/proc/stat").ok()?)?;
    let ticks = rustix::param::clock_ticks_per_second().max(1);
    let pids = std::fs::read_dir("/proc")
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .map(|entry| entry.path());
    Some((boot, ticks, pids))
}

/// The `/proc` layouts [`processes`] and [`group_orphaned`] read, as pure
/// functions so every platform's suite checks them.
#[cfg(any(target_os = "linux", target_os = "android", test))]
mod proc_stat {
    /// Field 22 of a `/proc/<pid>/stat` line, `starttime`: read after the LAST
    /// `)`, since the command name in field 2 may itself hold spaces and parens.
    pub(super) fn start_ticks(stat: &str) -> Option<u64> {
        let (_, rest) = stat.rsplit_once(')')?;
        rest.split_whitespace().nth(19)?.parse().ok()
    }

    /// The instant a process began: `since_boot` clock ticks at `ticks` per
    /// second (never zero) after the boot second.
    pub(super) fn started(boot: u64, since_boot: u64, ticks: u64) -> std::time::SystemTime {
        std::time::SystemTime::UNIX_EPOCH
            + std::time::Duration::from_secs(boot)
            + std::time::Duration::from_millis(since_boot.saturating_mul(1000) / ticks)
    }

    /// Field 1 of a `/proc/<pid>/stat` line, the pid, which precedes the
    /// command name and so is read before it.
    pub(super) fn process_id(stat: &str) -> Option<i64> {
        stat.split_once(' ')?.0.parse().ok()
    }

    /// Field 5 of a `/proc/<pid>/stat` line, `pgrp`, read after the last `)`
    /// for [`start_ticks`]'s reason.
    pub(super) fn process_group(stat: &str) -> Option<i64> {
        let (_, rest) = stat.rsplit_once(')')?;
        rest.split_whitespace().nth(2)?.parse().ok()
    }

    /// Whether a `/proc/<pid>/stat` line's process began strictly before second
    /// `alive_at`, against the boot instant and the (non-zero) clock rate. One
    /// second of slack absorbs `btime`'s own rounding, so a tie is no.
    pub(super) fn began_before(stat: &str, boot: u64, ticks: u64, alive_at: u64) -> bool {
        start_ticks(stat).is_some_and(|since| boot + since / ticks + 1 < alive_at)
    }

    /// The pure core of [`super::group_orphaned`], over `stats` lines.
    pub(super) fn orphaned<S: AsRef<str>>(
        stats: impl IntoIterator<Item = S>,
        group: i64,
        registrant: i64,
        boot: u64,
        ticks: u64,
        alive_at: u64,
    ) -> bool {
        let mut predates = false;
        for stat in stats {
            let stat = stat.as_ref();
            if process_group(stat) != Some(group) {
                continue;
            }
            // A member whose pid cannot be read might be either: no proof.
            let Some(pid) = process_id(stat) else {
                return false;
            };
            if pid == group || pid == registrant {
                return false;
            }
            predates |= began_before(stat, boot, ticks, alive_at);
        }
        predates
    }

    /// `/proc/stat`'s `btime`: the boot instant, in seconds since the epoch.
    pub(super) fn boot_seconds(stat: &str) -> Option<u64> {
        stat.lines()
            .find_map(|line| line.strip_prefix("btime "))?
            .trim()
            .parse()
            .ok()
    }
}

/// Whether a recorded group is the orphan its registrant left: the group the
/// record names, with its leader and its registrant both gone from it, and a
/// member left that began before second `alive_at`.
///
/// **AGE PROVES IT IS THE SAME GROUP** (CLOUD-2366). Linux keeps a pid number
/// reserved while any live process still uses it as a process-group id, so the
/// number is reusable only once the group is EMPTY. The registrant was a member
/// and was alive at `alive_at`, its latest stamp, so the original group was not
/// empty then: every member of a reused group began after that second. A member
/// that began before it can only be the original's. Across a reboot every
/// process began after `btime`, so a stale record never qualifies.
///
/// **ABSENCE PROVES NOBODY STILL OWNS IT.** The same group can hold a live
/// launching shell (its leader) or a registrant whose cmdline merely failed to
/// corroborate; signalling either would end work somebody is running. Absence
/// alone is not enough either — a reused group loses its leader as easily as an
/// orphan does (`setsid sh -c 'server &'`) — so it takes both. A zombie leader
/// still has its `/proc` entry and reads as present.
///
/// It does not know who is asking: excluding the caller's own group is the
/// reaper's half (`reapable`). What it misses is safe: an orphan whose every
/// survivor was spawned after the last stamp is not signalled. `false` for a
/// pgid `exec` could not signal (unparseable, or not a positive `i32`), an
/// unparseable registrant, and wherever `/proc` cannot be read: a reap may only
/// proceed on proof.
///
/// Where there is no `/proc` to read a group's members from, none is ever proven
/// the orphan's and nothing is reaped. Only the read is under `cfg` (CLOUD-2509).
pub(crate) fn group_orphaned(
    files: &dyn crate::fsio::files::Files,
    pgid: &str,
    registrant: &str,
    alive_at: u64,
) -> bool {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let Some((boot, ticks, pids)) = proc_table() else {
            return false;
        };
        let stats = pids.filter_map(|dir| files.source_text_at(dir.join("stat")).ok());
        orphaned_in(stats, pgid, registrant, boot, ticks, alive_at)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = (pgid, registrant, alive_at);
        false
    }
}

/// [`group_orphaned`], public so a suite can prove it over a REAL orphan.
///
/// The decision is [`orphaned_in`]'s and its cases pin it over tables they
/// write; what they cannot pin is that the live table is the one read. Only a
/// separate process can leave a group whose leader and registrant are gone, so
/// only a suite that spawns one can show this ever answers `true`.
#[must_use]
pub fn is_orphaned_group(
    files: &dyn crate::fsio::files::Files,
    pgid: &str,
    registrant: &str,
    alive_at: u64,
) -> bool {
    group_orphaned(files, pgid, registrant, alive_at)
}

/// [`group_orphaned`] over a given process table: the record's strings parsed
/// as `exec` would signal them, then [`proc_stat::orphaned`].
#[cfg(any(target_os = "linux", target_os = "android", test))]
fn orphaned_in<S: AsRef<str>>(
    stats: impl IntoIterator<Item = S>,
    pgid: &str,
    registrant: &str,
    boot: u64,
    ticks: u64,
    alive_at: u64,
) -> bool {
    let Some(group) = pgid.parse::<i32>().ok().filter(|group| *group > 0) else {
        return false;
    };
    let Ok(registrant) = registrant.parse::<i32>() else {
        return false;
    };
    proc_stat::orphaned(
        stats,
        i64::from(group),
        i64::from(registrant),
        boot,
        ticks,
        alive_at,
    )
}

/// The Darwin layout [`processes`] reads, as a pure function so every
/// platform's suite checks it; only the `sysctl` call is macOS's own.
#[cfg(any(target_os = "macos", test))]
mod darwin {
    use super::Process;
    use std::time::{Duration, SystemTime};

    /// `sizeof(struct kinfo_proc)`, and the offsets in its `kp_proc` (an
    /// `extern_proc`, `<sys/proc.h>`) of `p_starttime` (a `timeval`: `i64`
    /// seconds, `i32` microseconds), `p_pid` and `p_comm`, on both Apple
    /// triples, as Go's `ztypes_darwin_{amd64,arm64}.go` lay them out.
    const KINFO_PROC: usize = 648;
    const P_STARTTIME: usize = 0;
    const P_PID: usize = 40;
    const P_COMM: usize = 243;
    /// `MAXCOMLEN`: `p_comm` is this many bytes and a NUL.
    const MAXCOMLEN: usize = 16;

    /// Every live process in a `kern.proc.all` table, by its `p_comm` and
    /// start; pid 0 is the kernel.
    pub(super) fn processes(table: &[u8]) -> Vec<Process> {
        table
            .as_chunks::<KINFO_PROC>()
            .0
            .iter()
            .filter_map(|entry| {
                let pid = i32::from_le_bytes(entry.get(P_PID..P_PID + 4)?.try_into().ok()?);
                let secs =
                    i64::from_le_bytes(entry.get(P_STARTTIME..P_STARTTIME + 8)?.try_into().ok()?);
                let micros = i32::from_le_bytes(
                    entry
                        .get(P_STARTTIME + 8..P_STARTTIME + 12)?
                        .try_into()
                        .ok()?,
                );
                let started = SystemTime::UNIX_EPOCH
                    + Duration::from_secs(u64::try_from(secs).ok()?)
                    + Duration::from_micros(u64::try_from(micros).ok()?);
                let comm = entry.get(P_COMM..P_COMM + MAXCOMLEN)?;
                let comm = comm.split(|byte| *byte == 0).next()?;
                let name = String::from_utf8_lossy(comm).into_owned();
                (pid > 0).then_some(Process {
                    exe: None,
                    name,
                    started,
                })
            })
            .collect()
    }
}

/// One row of the Windows table, as a pure function so every platform's suite
/// checks it: an executable with an empty path (a system process) is skipped,
/// and the start is Unix seconds.
#[cfg(any(windows, test))]
mod windows_table {
    use super::Process;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    pub(super) fn process(exe: &Path, started: u64) -> Option<Process> {
        let path = exe.to_string_lossy();
        if path.is_empty() {
            return None;
        }
        Some(Process {
            exe: Some(exe.to_path_buf()),
            name: super::program_name(&path),
            started: SystemTime::UNIX_EPOCH + Duration::from_secs(started),
        })
    }
}

/// The programs whose process is a build: cargo and what it runs.
const BUILD_PROGRAMS: [&str; 7] = [
    "cargo",
    // A SWEEP IS A BUILD for as long as it runs: it stages a copy (see
    // [`mutant_copies`]) and builds and tests in it, and its copy is live from
    // the moment it is made.
    "cargo-mutants",
    "cargo-nextest",
    "cargo-clippy",
    "clippy-driver",
    "rustc",
    "rustdoc",
];

/// The instant from which every unit used is live: the start of the earliest
/// live build (CLOUD-2197). `None` where no build is running.
///
/// A PROCESS TABLE THAT COULD NOT BE READ IS NOT "NO BUILD": every unit is then
/// live, so a pass takes only what no build can reach (the superseded pass) and
/// says a live build stopped it. Could-not-look is never clean.
///
/// NIX'S RULE, NOT AN AGE. Nix never deletes a live path, and liveness is
/// reachability from roots, with no time window. Here the root is a running
/// build: a run's fresh check reads every fingerprint it depends on, so what it
/// used since it started is exactly what it may still need, for exactly as long
/// as it lives. Measured on #1132, the 10-minute window this replaces was wrong
/// both ways: a hook collection during a nextest run removed the
/// `policy_modules` binary built for it (a guess too short for a long run), and
/// under pressure every recent unit was protected, so a pass freed 0 MB with
/// free space below `min_free_mb`.
#[must_use]
pub fn live_since(trees: &[PathBuf]) -> Option<SystemTime> {
    // A LIVE BUILD LEASE IS A LIVE BUILD (CLOUD-2907): its holder is batten,
    // not a build program, and between two of its stage's cargo calls no build
    // program runs, so the process table alone let a pass take the units the
    // stage's next call reads.
    let leased = trees
        .iter()
        .filter_map(|tree| crate::build_lease::held_since(&crate::fsio::disk::Disk, tree))
        .min();
    let building = match processes() {
        Some(table) => earliest_build_start(&table, trees),
        None => Some(SystemTime::UNIX_EPOCH),
    };
    building.into_iter().chain(leased).min()
}

/// The earliest start among `processes` that are builds: a [`BUILD_PROGRAMS`]
/// program, or an executable under one of `trees` (a test binary it runs).
#[must_use]
pub fn earliest_build_start(processes: &[Process], trees: &[PathBuf]) -> Option<SystemTime> {
    let trees: Vec<PathBuf> = trees
        .iter()
        .map(|tree| crate::git::canonical(tree))
        .collect();
    processes
        .iter()
        .filter(|process| is_build(process, &trees))
        .map(|process| process.started)
        .min()
}

/// The earliest start among running TEST BINARIES under `trees`: what a
/// scratch fixture's liveness is rooted in (#1276).
///
/// MEASURED ON #1276: a `land` lap's passes each logged `disk-live` and freed
/// nothing while 6.8GB of fixtures that a FINISHED suite wrote sat in
/// `target/tmp`, until the mutation stage filled the volume. Every one of them
/// was written after the lap's own `cargo run` started, and that process lives
/// as long as the lap. A fixture is written by a suite, so a suite still running
/// is what keeps it — never a cargo, and never the engine's own build, which
/// runs from the same tree for the whole lap and is no test harness.
///
/// A RUNNING SUITE IS NEVER EXCLUDED FOR BEING KEPT (CLOUD-2789). The pass's
/// kept set is [`engine_kept`]: every program running on the host, so every
/// running test binary is in it. Excluding kept executables here excluded
/// every suite a fresh kept set saw, the window opened at the scan, and a
/// hook's or a compile's pass took a running case's fixture whole: a
/// hand-back's mirror and target under `target/tmp/state-<pid>` went mid-run,
/// and the case failed on `classic/src/lib.rs does not exist`.
#[must_use]
pub fn fixtures_since(trees: &[PathBuf]) -> Option<SystemTime> {
    match processes() {
        Some(table) => earliest_fixture_writer(&table, trees),
        None => Some(SystemTime::UNIX_EPOCH),
    }
}

/// A liveness window that never opens after `scanned`: whatever a pass finds
/// written since it began is in use, with or without a live writer named.
#[must_use]
pub fn no_later_than(window: Option<SystemTime>, scanned: SystemTime) -> SystemTime {
    window.map_or(scanned, |since| since.min(scanned))
}

/// The earliest start among `processes` whose executable is a test harness under one of
/// `trees`, kept or not ([`fixtures_since`]).
#[must_use]
pub fn earliest_fixture_writer(processes: &[Process], trees: &[PathBuf]) -> Option<SystemTime> {
    let trees: Vec<PathBuf> = trees
        .iter()
        .map(|tree| crate::git::canonical(tree))
        .collect();
    // A TABLE THAT NAMES NO EXECUTABLE (macOS's) CANNOT TELL A SUITE FROM A
    // BUILD, so it falls back to the build window: wider, never narrower.
    if processes.iter().all(|process| process.exe.is_none()) {
        return earliest_build_start(processes, &trees);
    }
    processes
        .iter()
        .filter(|process| {
            process.exe.as_ref().is_some_and(|exe| {
                is_test_harness(exe) && trees.iter().any(|tree| exe.starts_with(tree))
            })
        })
        .map(|process| process.started)
        .min()
}

/// A test harness: cargo links every one into its profile's `deps/`, where a
/// `cargo run` binary sits at the profile's top. MEASURED ON #1276: the lap's
/// own `target/debug/batten land lap`, unkept and alive for hours, rooted 6.8GB
/// of finished suites' fixtures until the volume filled.
///
/// CARGO 1.100 LINKS IT UNDER `build/<package>/<hash>/out/` (CLOUD-3018): read
/// only as `deps/`, a fresh build's running suite rooted none of its fixtures.
fn is_test_harness(exe: &Path) -> bool {
    let dir = |up: usize| exe.ancestors().nth(up).and_then(Path::file_name);
    dir(1).is_some_and(|name| name == "deps")
        || (dir(1).is_some_and(|name| name == "out") && dir(4).is_some_and(|name| name == "build"))
}

/// A build: a [`BUILD_PROGRAMS`] name (each under `p_comm`'s 16 bytes, so macOS
/// names them whole), or an executable under one of `trees`.
fn is_build(process: &Process, trees: &[PathBuf]) -> bool {
    let named = Path::new(&process.name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| BUILD_PROGRAMS.contains(&stem));
    named
        || process
            .exe
            .as_ref()
            .is_some_and(|exe| trees.iter().any(|tree| exe.starts_with(tree)))
}

/// The [`Kept`] identities of `paths` that exist.
#[must_use]
pub fn kept(paths: &[PathBuf]) -> Vec<Kept> {
    paths.iter().filter_map(|path| identity(path)).collect()
}

/// A file's `(dev, ino)`, which names it across its hardlinks.
///
/// On Windows, volume serial and file index: the same pair, which `std` keeps
/// unstable there. Only each platform's read is under `cfg` (CLOUD-2509).
fn identity(path: &Path) -> Option<Kept> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let meta = std::fs::metadata(path).ok()?;
        Some(Kept::File {
            dev: meta.dev(),
            ino: meta.ino(),
        })
    }
    #[cfg(windows)]
    {
        let file = std::fs::File::open(path).ok()?;
        let info = winapi_util::file::information(&file).ok()?;
        Some(Kept::File {
            dev: info.volume_serial_number(),
            ino: info.file_index(),
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

/// One cargo unit: its fingerprint directory, the artifacts that carry its hash,
/// and when it was last used.
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct Unit {
    /// The build tree the unit is under.
    pub tree: PathBuf,
    /// Its profile, whose newest unit ranks it ([`plan_collect`]).
    pub profile: PathBuf,
    /// Its fingerprint, removed first.
    pub fingerprint: PathBuf,
    /// Its artifacts.
    pub artifacts: Vec<PathBuf>,
    /// When it was last used.
    pub last_use: SystemTime,
    /// What the unit is: a cargo unit, or scratch taken whole.
    pub scope: Scope,
    /// A unit its profile's current build graph still references
    /// ([`crate::prune::live_units`]): never collected, however old (CLOUD-2789).
    pub in_graph: bool,
    /// Whether a run may read it with no lock held ([`read_by_a_run`]): set by
    /// the scan, so the plan reads it as data.
    pub read: bool,
    /// Whether an artifact is one the caller keeps ([`is_kept`]): set by the
    /// scan, so the plan reads it as data.
    pub kept: bool,
}

/// What a [`Unit`] is, which decides its ranking and its live window.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// A cargo unit: ranked with its profile, judged live by
    /// [`Request::live_since`].
    Cargo,
    /// A scratch entry or the staged copy, taken whole: a live run reads it
    /// with no build lock held.
    Whole,
    /// A test suite's scratch fixture, taken whole, whose writer is a test
    /// binary rather than a build: judged live by [`Request::fixtures_since`].
    Fixture,
}

/// What [`plan_collect`] decides for one unit it lists.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// In its profile's current build graph: passed over, and below the
    /// minimum reconsidered.
    Graph,
    /// Used inside the live window and read by a run with no lock: skipped.
    Warm,
    /// An artifact the caller keeps: skipped.
    Kept,
    /// Taken, if its profile's lock can be claimed.
    Take,
}

/// One unit in the order a pass attempts it, with its verdict.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    /// The unit's index in the listing.
    pub unit: usize,
    /// What the plan decided for it.
    pub verdict: Verdict,
    /// Whether it was used inside its live window.
    pub warm: bool,
}

/// [`plan_collect`]'s answer: the attempts in order, then the graph units a
/// pass below the minimum takes after them.
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Every unit, ranked.
    pub first: Vec<Attempt>,
    /// The graph units a pass below `min_free_mb` reaches, in the same order.
    pub below_min: Vec<Attempt>,
}

/// The collect pass's decision over a listing, PURE (CLOUD-2904): `pass_of`
/// scans the trees once, then applies this plan. Applying it claims each
/// unit's lock, stops at the need or the deadline, and removes. A case asserts
/// the plan over a listing.
///
/// THE ORDER is [`ranked`]'s: every unit of the least recently built profile
/// before the next, oldest first within one, and each scratch unit by its own
/// time. `live_since` and `fixtures_since` are the live windows
/// ([`Request::live_since`]): the process table read as data, never stubbed.
/// `foreign` holds the trees of other worktrees, whose warm graph yields below
/// the minimum.
#[doc(hidden)]
#[must_use]
pub fn plan_collect(
    units: &[Unit],
    live_since: Option<SystemTime>,
    fixtures_since: Option<SystemTime>,
    below_min: bool,
    foreign: &[PathBuf],
) -> Plan {
    let warm = |unit: &Unit| {
        if unit.scope == Scope::Fixture {
            fixtures_since
        } else {
            live_since
        }
        .is_some_and(|since| unit.last_use >= since)
    };
    let taken = |index: usize, unit: &Unit| Attempt {
        unit: index,
        warm: warm(unit),
        verdict: if warm(unit) && unit.read {
            Verdict::Warm
        } else if unit.kept {
            Verdict::Kept
        } else {
            Verdict::Take
        },
    };
    let order = ranked(units);
    let first: Vec<Attempt> = order
        .iter()
        .map(|&index| {
            let unit = &units[index];
            if unit.in_graph {
                Attempt {
                    unit: index,
                    verdict: Verdict::Graph,
                    warm: warm(unit),
                }
            } else {
                taken(index, unit)
            }
        })
        .collect();
    let below_min = if below_min {
        order
            .iter()
            .filter(|&&index| units[index].in_graph)
            .filter(|&&index| {
                let unit = &units[index];
                // A FOREIGN TREE'S WARM GRAPH YIELDS (#1276, 11 Dec); this
                // pass's own stays warm.
                let foreign = foreign
                    .iter()
                    .any(|tree| unit.tree.starts_with(tree) || tree.starts_with(&unit.tree));
                foreign || !warm(unit)
            })
            .map(|&index| taken(index, &units[index]))
            .collect()
    } else {
        Vec::new()
    };
    Plan { first, below_min }
}

/// Every unit under `tree`, at any depth: every `.fingerprint` directory, nested
/// target triples and build trees included.
fn units_in(tree: &Path, fingerprints: Vec<PathBuf>, wholes: &[PathBuf]) -> Vec<Unit> {
    let mut units = Vec::new();
    // SCRATCH IS ONE UNIT EACH, RANKED BY [`whole_units`]: a test suite builds
    // whole trees under `tmp/`, and ranking their units one by one reached past
    // the working set that keeps a running suite's fixture whole. Measured on
    // #1132, the session's hook collected a running case's aged fixture unit
    // and the case failed three runs in five. The staged copy is one unit for
    // the same reason.
    for fingerprints in fingerprints
        .into_iter()
        .filter(|fingerprints| !wholes.iter().any(|whole| fingerprints.starts_with(whole)))
    {
        let Some(profile) = fingerprints.parent().map(Path::to_path_buf) else {
            continue;
        };
        // ONE LISTING PER PROFILE, NOT PER UNIT. Measured on #1132: re-reading
        // `deps/` for each unit was thousands of units times ~7,000 entries,
        // which spent the hook's whole deadline before the first removal, so the
        // collector freed nothing at 6MB free while every call waited on it.
        // EVERY UNIT'S LAST USE IS TAKEN BEFORE THIS PASS READS ANYTHING
        // (#1276, 8 Dec): the pass's own reads below (the graph, the index)
        // moved access times to now, so every unit read as just used and no
        // unit was ever old enough to go under the floor.
        let dated: Vec<(String, String, PathBuf, SystemTime)> =
            crate::prune::fingerprint_dirs(&fingerprints)
                .into_iter()
                .map(|(package, hash, fingerprint)| {
                    let used = last_use(&fingerprint);
                    (package, hash, fingerprint, used)
                })
                .collect();
        let index = artifact_index(&profile);
        let live = crate::prune::live_units(&fingerprints);
        units.extend(caches_in(tree, &profile));
        for (package, hash, fingerprint, used) in dated {
            let hash = hash.as_str();
            // A UNIT UNDER `build/<package>/<hash>/` IS ITS OWN DIRECTORY
            // (CLOUD-3018): its artifacts are in its `out/`, so the directory is
            // the one artifact, removed after its fingerprint.
            let artifacts = if fingerprint.starts_with(&fingerprints) {
                artifacts_of(&index, &profile, &format!("{package}-{hash}"), hash)
            } else {
                fingerprint
                    .parent()
                    .map(Path::to_path_buf)
                    .into_iter()
                    .collect()
            };
            units.push(Unit {
                tree: tree.to_path_buf(),
                artifacts,
                in_graph: live.contains(hash),
                last_use: used,
                profile: profile.clone(),
                fingerprint,
                scope: Scope::Cargo,
                read: false,
                kept: false,
            });
        }
    }
    units
}

/// The regrowable caches a profile holds, one unit each: every
/// `incremental/<crate>-<hash>` directory (CLOUD-2197).
///
/// MEASURED ON #1132, THE BYTES WERE HERE: a pass removed 865 units and freed
/// 159MB while `incremental` held 8.1GB across three profiles — a unit took its
/// `deps` artifacts, fingerprint and `build/` directory and never its
/// incremental cache, so the collector could not reach the volume's largest
/// class. Ranked with the units by last use, behind the same profile lock and
/// the same working set, so the edit loop's own cache is never the one taken —
/// the defect the retired escalation had, dropping `incremental` first.
fn caches_in(tree: &Path, profile: &Path) -> Vec<Unit> {
    let Ok(entries) = std::fs::read_dir(profile.join("incremental")) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| Unit {
            tree: tree.to_path_buf(),
            profile: profile.to_path_buf(),
            last_use: newest_write(&entry.path()),
            fingerprint: entry.path(),
            artifacts: Vec::new(),
            scope: Scope::Cargo,
            read: false,
            kept: false,
            in_graph: false,
        })
        .collect()
}

/// Does a live run read this unit with no build lock held: the test scratch it
/// writes, or an executable it may launch (a file with no extension, or `.exe`)?
/// Libraries, metadata and caches are read only by a compile, under the lock.
fn read_by_a_run(unit: &Unit) -> bool {
    unit.scope != Scope::Cargo
        || linked_files(unit)
            .iter()
            .any(|file| file.extension().is_none_or(|ext| ext == "exe"))
}

/// The files a unit's build linked: its artifacts that are files, and what a
/// unit that is its own directory holds in its `out/`.
///
/// A UNIT CARGO 1.100 BUILT IS ONE DIRECTORY (CLOUD-3018), so asked only
/// whether an artifact is a file, neither guard on a running suite saw its
/// binary: a pass on 29 Dec took a suite's two test binaries three seconds into
/// its run, and 192 of its 205 cases failed to start.
fn linked_files(unit: &Unit) -> Vec<PathBuf> {
    unit.artifacts
        .iter()
        .flat_map(|artifact| {
            if artifact.is_file() {
                vec![artifact.clone()]
            } else {
                files_in(&artifact.join("out"))
            }
        })
        .collect()
}

/// The regular files directly under `dir`; none where it cannot be listed.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .collect()
}

/// The name cargo's `CARGO_TARGET_TMPDIR` takes inside a build tree.
const SCRATCH: &str = "tmp";

/// The staged repository copy `batten mutate` keeps under the build root
/// ([`crate::mutate::work_dir`]): the engine's own path, never a consumer's.
const STAGED: &str = "mutate";

/// The directories a pass takes whole rather than unit by unit (CLOUD-2286):
/// the `tmp/` of `tree` and of every build tree nested in it, outermost only,
/// and the staged copy.
///
/// MEASURED ON #1132, NEITHER WAS RANKED: `target/mutate` held 511 MB idle
/// since the day before and `target/replay/tmp` 555 MB, and neither carries a
/// `.fingerprint` of its own, so no pass could reach them while it removed the
/// dependencies of the profiles the next lap built. A build tree is a
/// fingerprint directory's grandparent — `replay` for `replay/debug` — and its
/// `tmp/` is the scratch cargo gave that build's suites.
fn wholes_in(tree: &Path, fingerprints: &[PathBuf]) -> Vec<PathBuf> {
    let mut scratch: Vec<PathBuf> = std::iter::once(tree.join(SCRATCH))
        .chain(
            fingerprints
                .iter()
                .filter_map(|found| Some(found.parent()?.parent()?.join(SCRATCH))),
        )
        .filter(|dir| dir.is_dir())
        .collect();
    scratch.sort();
    scratch.dedup();
    let mut wholes: Vec<PathBuf> = scratch
        .iter()
        .filter(|dir| {
            !scratch
                .iter()
                .any(|outer| outer != *dir && dir.starts_with(outer))
        })
        .cloned()
        .collect();
    let staged = tree.join(STAGED);
    if staged.is_dir() {
        wholes.push(staged);
    }
    wholes
}

/// One unit per entry of each scratch directory, and the staged copy as one:
/// cargo's `CARGO_TARGET_TMPDIR`, which integration suites fill with fixtures
/// and nothing removes until the next run's setup — measured at 4.1GB on
/// #1132. No build lock covers either; the working set keeps a running suite's
/// fixtures, and a running sweep's staged copy, whole.
///
/// THE STAGED COPY IS DATED BY ITS NEWEST WRITE AT ANY DEPTH, because a sweep
/// writes it deep: each row corrupts and restores one source, and a shallow
/// read would date a running sweep's copy by the day it was first staged.
fn whole_units(tree: &Path, wholes: &[PathBuf]) -> Vec<Unit> {
    let mut units = Vec::new();
    for whole in wholes {
        if whole.file_name().is_some_and(|name| name == STAGED) {
            // Unhalted, so always read whole; a copy no read finished is no unit.
            let Some(last_use) = newest_write_within(whole, None) else {
                continue;
            };
            units.push(Unit {
                tree: tree.to_path_buf(),
                profile: whole.clone(),
                last_use,
                fingerprint: whole.clone(),
                artifacts: Vec::new(),
                scope: Scope::Whole,
                read: false,
                kept: false,
                in_graph: false,
            });
            continue;
        }
        let Ok(entries) = std::fs::read_dir(whole) else {
            continue;
        };
        units.extend(
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_symlink()))
                .map(|entry| Unit {
                    tree: tree.to_path_buf(),
                    // EACH ENTRY IS ITS OWN PROFILE: one fresh fixture does not
                    // shield every stale one beside it.
                    profile: entry.path(),
                    last_use: newest_write(&entry.path()),
                    fingerprint: entry.path(),
                    artifacts: Vec::new(),
                    scope: Scope::Fixture,
                    read: false,
                    kept: false,
                    in_graph: false,
                }),
        );
    }
    units
}

/// How cargo-mutants names the copy it stages a sweep in, inside the temp
/// directory: `cargo-mutants-<crate>-<random>.tmp`. The engine's own runner's
/// spelling, never a consumer's (rule 1).
const MUTANT_COPY: (&str, &str) = ("cargo-mutants-", ".tmp");

/// Whether `repo` IS a cargo-mutants copy: its own directory named as
/// [`MUTANT_COPY`] names.
///
/// A COPY IS COLLECTED WHOLE OR NOT AT ALL. It carries `.git`, so a hook or a
/// compile inside it resolved the copy as a repository and collected its
/// `target/` unit by unit between two mutants, when no cargo lock is held.
/// MEASURED ON #1276: 28 of 83 mutants rebuilt every dependency (341-370
/// crates, ~5 min each) where the other 55 rebuilt one crate in ~18 s.
///
/// THE ROOT ALONE, NEVER AN ANCESTOR: a suite run inside the copy makes its
/// fixture repositories under the copy's `target/tmp`, and reading any
/// ancestor refused their passes too, so a case asserting a pass ran failed
/// the copy's baseline and no mutant was tested.
fn within_mutant_copy(repo: &Path) -> bool {
    let (prefix, suffix) = MUTANT_COPY;
    repo.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(prefix) && name.ends_with(suffix))
}

/// Each copy cargo-mutants staged in `dir`, as one unit taken whole.
///
/// MEASURED ON #1276: a sweep that is killed leaves its copy behind — the copy
/// is a temporary directory cargo-mutants removes only on a clean exit — and the
/// next lap began 4.5GB down, beside its own live 12GB copy, on a volume the
/// collector measured and could not reach: every tree it ranked was under the
/// checkout. A copy is dated by its newest write at ANY depth, the staged copy's
/// rule: a live sweep writes deep, and so does nothing else.
///
/// A LIVE SWEEP'S COPY IS ITS ROOT: cargo-mutants is a [`BUILD_PROGRAMS`] entry,
/// so a running sweep's start is at or before [`live_since`] and every write to
/// its copy is after it.
///
/// NEVER THE COPY THIS PROCESS RUNS FROM (CLOUD-3137): a case cargo-mutants
/// judges runs from its copy, and `target prune` in that case reclaimed it, so
/// every later mutant had no `Cargo.toml` and was counted unviable. A copy
/// holding any of `own` (the process's executable and working directory,
/// [`running_from`]) is in use, whatever its age.
fn mutant_copies(dir: &Path, halt: Halt<'_>, own: &[PathBuf]) -> Vec<Unit> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let (prefix, suffix) = MUTANT_COPY;
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(suffix))
        })
        .filter(|entry| {
            let copy = entry.path();
            !own.iter().any(|path| path.starts_with(&copy))
        })
        .take_while(|_| !halted(halt))
        .filter_map(|entry| {
            Some(Unit {
                tree: dir.to_path_buf(),
                profile: entry.path(),
                last_use: newest_write_within(&entry.path(), halt)?,
                fingerprint: entry.path(),
                artifacts: Vec::new(),
                scope: Scope::Whole,
                read: false,
                kept: false,
                in_graph: false,
            })
        })
        .collect()
}

/// Where this process runs from: its executable and its working directory,
/// each as found (CLOUD-3137).
fn running_from() -> Vec<PathBuf> {
    [std::env::current_exe().ok(), std::env::current_dir().ok()]
        .into_iter()
        .flatten()
        .collect()
}

/// The newest mtime anywhere under `path`, never following a link.
///
/// `None` FOR A WALK STOPPED BY `halt` (CLOUD-2789): what it has not read may be
/// newer, so a copy it could not finish reading has no date and is no candidate,
/// rather than one dated by a clock.
fn newest_write_within(path: &Path, halt: Halt<'_>) -> Option<SystemTime> {
    let mut newest = std::fs::symlink_metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if halted(halt) {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if let Ok(written) = meta.modified() {
                newest = newest.max(written);
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(entry.path());
            }
        }
    }
    Some(newest)
}

/// The newest mtime of `path` and its immediate children: when a cache or a
/// fixture was last written. Shallow on purpose — a session or fixture writes
/// its own directory, and a full walk would spend the hook's deadline.
fn newest_write(path: &Path) -> SystemTime {
    let own = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.metadata().ok()?.modified().ok())
        .fold(own, std::cmp::max)
}

/// The newest atime OR mtime among a fingerprint directory's files: the last
/// time cargo read this unit's fingerprint, or rewrote it.
///
/// BOTH, BECAUSE A REBUILD WRITES WITHOUT READING. [`rearm`] pushes a
/// survivor's atime behind its mtime so the next read refreshes it, and cargo
/// rebuilding a unit under the same hash rewrites the fingerprint files, which
/// moves their mtime and leaves that old atime. Read by atime alone, the
/// freshest build ranked least recently used: measured on #1132, a collection
/// right after `cargo test` built removed the test binary nextest was about to
/// run, and 2,087 cases failed to exec it.
fn last_use(fingerprint: &Path) -> SystemTime {
    std::fs::read_dir(fingerprint)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            let read = meta.accessed().ok()?;
            Some(meta.modified().map_or(read, |written| read.max(written)))
        })
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// A profile's files, keyed by each `-`-separated token of their names (up to
/// the first `.`), so a unit's hash is one lookup.
type ArtifactIndex = std::collections::HashMap<String, Vec<PathBuf>>;

/// List a profile's `deps/`, `examples/` and top-level files once.
fn artifact_index(profile: &Path) -> ArtifactIndex {
    let mut index = ArtifactIndex::new();
    for dir in [
        profile.join("deps"),
        profile.join("examples"),
        profile.to_path_buf(),
    ] {
        for path in files_in(&dir) {
            let file = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            let mut seen = std::collections::HashSet::new();
            for token in file.split('-').skip(1) {
                let token = token.split('.').next().unwrap_or(token);
                if seen.insert(token) {
                    index
                        .entry(token.to_owned())
                        .or_default()
                        .push(path.clone());
                }
            }
        }
    }
    index
}

/// A unit's artifacts: the indexed files whose names carry `-<hash>`, and its
/// `build/<name>` directory.
fn artifacts_of(index: &ArtifactIndex, profile: &Path, name: &str, hash: &str) -> Vec<PathBuf> {
    let mut artifacts = index.get(hash).cloned().unwrap_or_default();
    let build = profile.join("build").join(name);
    if build.is_dir() {
        artifacts.push(build);
    }
    artifacts
}

/// Remove `path`, file or tree, counting a file's blocks only when this was its
/// last name. Returns the bytes actually freed.
fn remove_counted(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        let mut freed = 0;
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.filter_map(Result::ok) {
                freed += remove_counted(&entry.path());
            }
        }
        let _ = std::fs::remove_dir(path);
        return freed;
    }
    let (links, allocated) = allocation(path, &meta);
    if std::fs::remove_file(path).is_err() {
        return 0;
    }
    if links == 1 { allocated } else { 0 }
}

/// A file's link count and the bytes its removal frees once the count is one.
///
/// On Windows, the link count comes from the same file information [`identity`]
/// reads (`std` keeps it unstable there). Measured on #1132's `windows` job:
/// read as a constant 1, a hardlinked file counted as freed and the pass stopped
/// short. The handle is dropped before the caller removes the file, which
/// Windows refuses while one is open; a count that cannot be read is the old 1.
/// Only each platform's read is under `cfg` (CLOUD-2509).
fn allocation(path: &Path, meta: &std::fs::Metadata) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let _ = path;
        (meta.nlink(), meta.blocks() * 512)
    }
    #[cfg(windows)]
    {
        let links = std::fs::File::open(path)
            .ok()
            .and_then(|file| winapi_util::file::information(&file).ok())
            .map_or(1, |info| info.number_of_links());
        (links, meta.len())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        (1, meta.len())
    }
}

/// Whether `path` is one of the kept files: by device and inode, or by a
/// [`Kept::Named`] its file name begins with.
fn is_kept(path: &Path, kept: &[Kept]) -> bool {
    let named = kept.iter().any(|kept| match kept {
        Kept::Named(name) => path
            .file_name()
            .and_then(|file| file.to_str())
            .is_some_and(|file| file.starts_with(name.as_str())),
        Kept::File { .. } => false,
    });
    // No identity is read when no file is kept: on Windows each read opens the
    // file, and a pass ranks thousands of artifacts.
    named
        || (kept.iter().any(|kept| matches!(kept, Kept::File { .. }))
            && identity(path).is_some_and(|id| kept.contains(&id)))
}

/// The stop a pass ends on (CLOUD-2789): the disk watcher's, raised when the
/// run it watches returns, and the one its lock waits wake on. `None` is a
/// pass no one stops.
pub(crate) type Halt<'a> = Option<&'a batten_ambient::lock_wait::Stop>;

/// Whether `halt` has been raised.
fn halted(halt: Halt<'_>) -> bool {
    halt.is_some_and(batten_ambient::lock_wait::Stop::is_raised)
}

impl crate::prune::Raised for batten_ambient::lock_wait::Stop {
    fn raised(&self) -> bool {
        self.is_raised()
    }
}

/// `halt` as the walks in [`crate::prune`] read it.
fn walk(halt: Halt<'_>) -> crate::prune::Halt<'_> {
    halt.map(|stop| stop as &dyn crate::prune::Raised)
}

/// One tree's collector lock as a pass holds it: the lock itself, or `None`
/// where the platform could not lock the directory and the pass collects it
/// without exclusion.
type TreeLock = Option<batten_ambient::lock_wait::Held>;

/// Take the collector's lock on `tree`: an exclusive `flock` on the directory
/// itself, an existing inode, so taking it writes nothing at 0 bytes free.
/// The outer `None` when another collector holds it — or, for a waiting pass,
/// still holds it when `stop` is raised.
///
/// A LOCK THE PLATFORM REFUSES IS NOT ANOTHER COLLECTOR'S. Only contention
/// says a collector holds the tree; an error from the lock call itself (a
/// filesystem that cannot lock a directory) collects without exclusion, which
/// [`remove_counted`] tolerates, rather than reading every tree as held and
/// freeing nothing.
///
/// NEVER A BLOCKING `flock` (CLOUD-2789). A blocked call has no way back: the
/// watcher's pass waited on a second handle to a tree it already held, and on
/// any other holder, and the step it watched printed its result and never
/// exited. A waiting pass waits through [`batten_ambient::lock_wait`], on the holder's
/// release or its `stop`, and a tree this process already holds is
/// [`batten_ambient::lock_wait::Taken::Reentrant`] — held, never waited on. Each park is
/// traced `disk-wait <tree>`, the event a case releases its holder on.
fn lock_tree(
    tree: &Path,
    (wait, trace): (bool, Option<&batten_ambient::stdio::Streams>),
    stop: Halt<'_>,
) -> Option<TreeLock> {
    use batten_ambient::lock_wait::{Mode, Taken};
    let dir = crate::durable::open_handle(tree).ok()?;
    let taken = if wait {
        let mut parked = || {
            if let Some(streams) = trace {
                let _ = std::io::Write::write_all(
                    &mut streams.stderr(),
                    format!("disk-wait {}\n", tree.display()).as_bytes(),
                );
            }
        };
        batten_ambient::lock_wait::acquire_announced(dir, tree, Mode::Exclusive, stop, &mut parked)
            .map(|taken| match taken {
                Taken::Held(held) => Some(held),
                Taken::Stopped | Taken::Reentrant => None,
            })
    } else {
        batten_ambient::lock_wait::try_acquire(dir, Mode::Exclusive)
    };
    match taken {
        Ok(Some(held)) => Some(Some(held)),
        Ok(None) => None,
        Err(_) => Some(None),
    }
}

/// Lock each of `trees` ([`lock_tree`]) in ONE GLOBAL ORDER, their identities
/// sorted, and hand them back in `trees`' own order with the ones that stayed
/// held.
///
/// NO HOLD-AND-WAIT CYCLE (CLOUD-2789): two collectors whose tree lists differ
/// in order — one run from the main checkout, one from a linked worktree —
/// each holding the tree the other waits for would wait for each other, and
/// the order every collector takes is the same one.
fn lock_trees(
    trees: &[PathBuf],
    wait_and_trace: (bool, Option<&batten_ambient::stdio::Streams>),
    stop: Halt<'_>,
) -> (Vec<(PathBuf, TreeLock)>, Vec<PathBuf>) {
    let mut order: Vec<usize> = (0..trees.len()).collect();
    order.sort_by_cached_key(|&at| (identity(&trees[at]), trees[at].clone()));
    let mut taken: Vec<Option<TreeLock>> = (0..trees.len()).map(|_| None).collect();
    for at in order {
        taken[at] = lock_tree(&trees[at], wait_and_trace, stop);
    }
    let mut locks = Vec::new();
    let mut held = Vec::new();
    for (tree, lock) in trees.iter().zip(taken) {
        match lock {
            Some(lock) => locks.push((tree.clone(), lock)),
            // Another collector holds this tree; its own pass reports it.
            None => held.push(tree.clone()),
        }
    }
    (locks, held)
}

/// Set every fingerprint file's atime to its mtime under `tree`, so the next
/// read by cargo records a fresh atime despite `relatime`.
pub fn rearm(tree: &Path) {
    rearm_until(tree, None);
}

/// [`rearm`], ending at the next unit once `halt` is set (CLOUD-2789).
pub(crate) fn rearm_until(tree: &Path, halt: Halt<'_>) {
    for fingerprints in crate::prune::directories_named(tree, ".fingerprint", walk(halt)) {
        let Ok(units) = std::fs::read_dir(&fingerprints) else {
            continue;
        };
        for unit in units.filter_map(Result::ok) {
            if halted(halt) {
                return;
            }
            let Ok(files) = std::fs::read_dir(unit.path()) else {
                continue;
            };
            // A REGULAR FILE ONLY: opening a FIFO a fixture left blocks until a
            // writer comes, which no writer ever does (CLOUD-2789).
            for entry in files
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            {
                let _ = rearm_file(&entry.path());
            }
        }
    }
}

fn rearm_file(path: &Path) -> std::io::Result<()> {
    let modified = std::fs::metadata(path)?.modified()?;
    crate::durable::open_handle(path)?.set_times(std::fs::FileTimes::new().set_accessed(modified))
}

/// How a collection is asked for.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    /// The run's environment: the state root a pass reads the suite
    /// archives under is the one it names.
    pub env: batten_ambient::host::HostEnv,
    /// Every tree to rank, the checkout's `target/` first.
    pub trees: &'a [PathBuf],
    /// `[prune] keep`: the superseded pass's retention.
    pub keep_generations: usize,
    /// Files never collected.
    pub kept: &'a [Kept],
    /// Bytes to free before stopping.
    pub need_bytes: u64,
    /// Stop at the first unit boundary past this bound, on the clock it was
    /// taken on.
    pub deadline: Option<Deadline>,
    /// Wait for another collector's lock rather than skipping the tree: until
    /// its holder releases it, or `stop` is raised.
    pub wait: bool,
    /// The flag that ends the pass at its next unit (CLOUD-2789): the disk
    /// watcher's, set when the run it watches returns. A pass no one stops
    /// passes `None`.
    pub stop: Halt<'a>,
    /// Every unit used at or after this instant is live: [`live_since`].
    pub live_since: Option<SystemTime>,
    /// The directory cargo-mutants stages its copies in — the temp directory, its
    /// own default — whose copies a pass takes whole: [`mutant_copies`]. `None`
    /// reads no such directory, which every bounded pass and every case asks for:
    /// a case run INSIDE a sweep would otherwise collect that sweep's own copy.
    pub copies: Option<&'a Path>,
    /// Every scratch FIXTURE written at or after this instant is live: the
    /// earliest test binary still running ([`fixtures_since`]). A fixture's
    /// writer is a suite, never cargo, so [`Request::live_since`] — rooted by
    /// any live cargo, the `cargo run` that hosts a whole lap included — kept
    /// every fixture a lap's finished suites wrote until the lap ended.
    pub fixtures_since: Option<SystemTime>,
    /// The git directory whose killed steps' traces a pass sweeps first
    /// (CLOUD-2783), or `None` to sweep none. THE REPOSITORY THE PASS IS FOR,
    /// NEVER THE PROCESS'S CWD (CLOUD-2789): read off `.`, a pass over a
    /// scratch repository reached the checkout it ran in, counted that
    /// checkout's orphaned trace as freed, met its need from it and removed
    /// none of the units it was asked about.
    pub traces: Option<&'a Path>,
    /// `[prune] caches`, resolved: compiler-cache directories a pass empties,
    /// oldest file first, before it touches any cargo unit ([`reclaim_caches`]).
    pub caches: &'a [PathBuf],
    /// Free space is below `[prune] min_free_mb` (CLOUD-3018): the current
    /// build graph of every profile but the checkout's own `debug` may go, in
    /// a second loop, once the first ends short of `need_bytes`.
    pub below_min: bool,
    /// The temp directory whose dead test scratch roots the pass reaps first
    /// ([`batten_facts::scratch::reap_dead_roots_in`]), or `None` to reap
    /// none. A watcher's pass names the process's own; a case names its own
    /// or none, or it counted every sibling test that had just exited as its
    /// own removal (10 Dec: the `collect` cases failed 2 runs in 3 in
    /// parallel, `removed` 1 to 2 over).
    pub dead_scratch: Option<&'a Path>,
    /// The trees of OTHER worktrees than the one this pass runs for: below the
    /// floor their current graph yields, where the pass's own stays warm
    /// (CLOUD-2789) (#1276, 11 Dec). Run for a lap, the checkout's `target` is
    /// one: the developer's recent builds held the lap's floor for an hour.
    pub foreign: &'a [PathBuf],
    /// `[[prune.class]]` (CLOUD-3129): the only output a pass may take. Empty,
    /// a pass takes nothing and says so.
    pub classes: &'a [crate::config_model::PruneClass],
    /// The repository a path class's glob is relative to, or `None` to read
    /// no path class.
    pub repo: Option<&'a Path>,
    /// Where the sample trace goes, if the run asked for one
    /// ([`Settings::trace`]).
    pub trace: Option<batten_ambient::stdio::Streams>,
}

/// The live units and scratch, in the order a pass takes them.
///
/// A PROFILE IS RANKED BY ITS LAST BUILD BEFORE ITS UNITS BY THEIRS
/// (2026-10-14). A unit's own last use is its fingerprint's atime or mtime, and
/// under `relatime` a read moves neither once the file has been read since it
/// was written: a dependency every build reads looks as old as the day it was
/// built. Measured on #1132, a land lap removed 1,308 of 1,482 units to free
/// 4.1 GB, most of them the stable dependencies of the profiles the next lap
/// built, while `mutate-cargo`, idle for two hours, kept 2 GB. A profile whose
/// newest unit is recent is being built; its units go after every unit of an
/// idle profile, and within a profile the oldest still go first.
///
/// Scratch is not a profile: each fixture keeps its own time, so one fresh
/// fixture does not shield every stale one beside it.
///
/// The indices of `units` in that order, stably: a profile's time is its newest
/// non-scratch unit's.
fn ranked(units: &[Unit]) -> Vec<usize> {
    let mut built: std::collections::HashMap<&Path, SystemTime> = std::collections::HashMap::new();
    for unit in units.iter().filter(|unit| unit.scope == Scope::Cargo) {
        let newest = built.entry(&unit.profile).or_insert(unit.last_use);
        *newest = (*newest).max(unit.last_use);
    }
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|&index| {
        let unit = &units[index];
        (
            built
                .get(unit.profile.as_path())
                .copied()
                .unwrap_or(unit.last_use),
            unit.last_use,
        )
    });
    order
}

/// Collect: superseded units first, then live units oldest first, until
/// `need_bytes` are freed or the deadline passes; then re-arm the survivors.
/// Returns what it freed and removed, and what stopped it short.
#[must_use]
pub fn collect(request: &Request<'_>) -> Pass {
    let (pass, traced) = pass_of(request);
    if let Some(streams) = &request.trace {
        let _ = std::io::Write::write_all(&mut streams.stderr(), format!("{traced}\n").as_bytes());
    }
    pass
}

/// The units a path class names (CLOUD-3129): every match of `pattern` under
/// `repo`, one unit each, dated by its newest write. `newest-n` keeps the newest
/// `keep` live; `pid-owner` keeps a match live while the pid its name spells
/// runs, and a name that is no pid is no unit. PURE over the listing and `alive`.
fn path_units(
    repo: &Path,
    pattern: &str,
    class: &PruneClass,
    alive: &dyn Fn(u32) -> bool,
) -> Vec<Unit> {
    // A LIVE MATCH IS KEPT, NEVER GRAPH: below the floor a pass takes graph
    // units in its second loop, and a live run's directory is no cache.
    let unit = |path: PathBuf, live: bool| Unit {
        tree: repo.to_path_buf(),
        profile: path.clone(),
        last_use: newest_write(&path),
        fingerprint: path,
        artifacts: Vec::new(),
        scope: Scope::Whole,
        read: false,
        kept: live,
        in_graph: false,
    };
    let matched = matches_of(repo, pattern);
    match class.reader {
        PruneReader::NewestN => {
            let mut dated: Vec<(SystemTime, PathBuf)> = matched
                .into_iter()
                .map(|path| (newest_write(&path), path))
                .collect();
            dated.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
            let keep = class.keep.unwrap_or(1);
            dated
                .into_iter()
                .enumerate()
                .map(|(at, (_, path))| unit(path, at < keep))
                .collect()
        }
        PruneReader::PidOwner => matched
            .into_iter()
            .filter_map(|path| {
                let pid = path.file_name()?.to_str()?.parse::<u32>().ok()?;
                Some(unit(path, alive(pid)))
            })
            .collect(),
        PruneReader::CargoGraph | PruneReader::CargoMutantsCopy => Vec::new(),
    }
}

/// The newest suite archives a pass keeps: the lap's rows share one build key,
/// and a second covers a row mid-build on another.
const ARCHIVES_KEPT: usize = 2;

/// The suite archive store `step` writes (`test-archive` in the repository's
/// state directory), when it exists.
fn archive_store(env: &batten_ambient::host::HostEnv, repo: &Path) -> Option<PathBuf> {
    archive_store_at(env, repo).filter(|store| store.is_dir())
}

/// Where [`archive_store`] is, whether or not it exists yet.
fn archive_store_at(env: &batten_ambient::host::HostEnv, repo: &Path) -> Option<PathBuf> {
    crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, repo))
        .ok()
        .map(|state| state.join(crate::state::ARCHIVE_STORE))
}

/// Every path under `repo` that `pattern` names, one `/`-separated segment at a
/// time: a segment with a wildcard matches the entries of each directory
/// reached so far, any other names one.
fn matches_of(repo: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut reached = vec![repo.to_path_buf()];
    for segment in pattern.split('/').filter(|segment| !segment.is_empty()) {
        let Ok(glob) = globset::Glob::new(segment).map(|glob| glob.compile_matcher()) else {
            return Vec::new();
        };
        reached = reached
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| glob.is_match(name))
            })
            .map(|entry| entry.path())
            .collect();
    }
    reached
}

/// Whether `pid` names a process that has not exited: its `/proc` entry, or
/// off Linux whether it can be signalled.
pub(crate) fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// Every unit a pass may collect, ranked: each locked tree's units and whole
/// scratch, and the mutant copies under `copies`.
///
/// ONE WALK PER TREE: the fingerprint directories both name the nested build
/// trees whose scratch is taken whole and are the units themselves.
///
/// A STOPPED PASS RANKS WHAT IT HAS WALKED (CLOUD-2789): each walk ends at its
/// next directory once `halt` is set, and the loop below it at its next unit.
fn candidates(
    env: &batten_ambient::host::HostEnv,
    locks: &[(PathBuf, TreeLock)],
    (copies, classes, repo): (Option<&Path>, &[PruneClass], Option<&Path>),
    halt: Halt<'_>,
) -> Vec<Unit> {
    let declared = |reader: PruneReader| classes.iter().any(|class| class.reader == reader);
    let mut units = Vec::new();
    let mut scratch = Vec::new();
    for class in classes {
        if let (Some(repo), Some(pattern)) = (repo, class.path.as_deref()) {
            scratch.extend(path_units(repo, pattern, class, &process_alive));
        }
    }
    // BATTEN'S OWN SUITE ARCHIVES (CLOUD-2907): one directory per nextest
    // build key in the state directory, read only by the run that built it, so
    // all but the newest two are dead. No class path reaches the state
    // directory, and the store is this engine's layout, not a toolchain's
    // guessed at: measured 16 Dec, sixteen held 2.4 GB that no pass could see.
    if let Some(store) = repo.and_then(|repo| archive_store(env, repo)) {
        let class = PruneClass::of(PruneReader::NewestN, None, Some(ARCHIVES_KEPT));
        scratch.extend(path_units(&store, "*", &class, &process_alive));
    }
    for (tree, _) in locks.iter().filter(|_| declared(PruneReader::CargoGraph)) {
        if halted(halt) {
            break;
        }
        let mut fingerprints = crate::prune::directories_named(tree, ".fingerprint", walk(halt));
        // A PROFILE CARGO 1.100 BUILT HAS NO `.fingerprint/` (CLOUD-3018): its
        // units are `build/<package>/<hash>/fingerprint/`, four levels below
        // the profile. It is named here by the `.fingerprint` path it would
        // have, which `units_in` and `prune::fingerprint_dirs` key on.
        for unit in crate::prune::directories_named(tree, "fingerprint", walk(halt)) {
            let Some(profile) = unit.ancestors().nth(4) else {
                continue;
            };
            let named = profile.join(".fingerprint");
            if unit
                .ancestors()
                .nth(3)
                .is_some_and(|build| build.ends_with("build"))
                && !fingerprints.contains(&named)
            {
                fingerprints.push(named);
            }
        }
        let wholes = wholes_in(tree, &fingerprints);
        scratch.extend(whole_units(tree, &wholes));
        units.extend(units_in(tree, fingerprints, &wholes));
    }
    if let Some(dir) = copies.filter(|_| declared(PruneReader::CargoMutantsCopy)) {
        scratch.extend(mutant_copies(dir, halt, &running_from()));
    }
    units.extend(scratch);
    units
}

/// [`collect`]'s pass and its `disk-pass` trace line, composed whether or not
/// the trace is asked for, so a case reads the counts the trace reports.
fn pass_of(request: &Request<'_>) -> (Pass, String) {
    let halt = request.stop;
    // THE PASS ENDS ON ITS DEADLINE OR ITS STOP FLAG, whichever comes first
    // (CLOUD-2789): the watcher's pass has no deadline, and a deadline alone
    // let it outlive the run it watched.
    let past = || halted(halt) || request.deadline.as_ref().is_some_and(Deadline::passed);
    let mut held = Held::default();
    let (locks, waited) = lock_trees(request.trees, (request.wait, request.trace.as_ref()), halt);
    held.locks = waited;
    let (mut removed, mut freed) = reclaim_before_units(request);
    for (tree, _) in &locks {
        if freed >= request.need_bytes || halted(halt) {
            break;
        }
        let (units, bytes) =
            crate::prune::reclaim_superseded(tree, request.keep_generations, walk(halt));
        removed += units;
        freed += bytes;
    }
    // SCAN, PLAN, APPLY (CLOUD-2904): the scan lists every unit and the disk
    // facts the plan reads, `plan_collect` decides, and only the loops below
    // touch a lock or a file.
    let mut live = candidates(
        &request.env,
        &locks,
        (request.copies, request.classes, request.repo),
        halt,
    );
    for unit in &mut live {
        unit.read = read_by_a_run(unit);
        // OR, NEVER ASSIGN: a path class's live match comes in kept
        // (CLOUD-3129), and the kept-file list only adds to it.
        let linked = linked_files(unit);
        unit.kept |= unit
            .artifacts
            .iter()
            .chain(&linked)
            .any(|artifact| is_kept(artifact, request.kept));
    }
    let plan = plan_collect(
        &live,
        request.live_since,
        request.fixtures_since,
        request.below_min,
        request.foreign,
    );
    // WHY A PASS REMOVED WHAT IT DID, counted (CLOUD-2197's trace): measured on
    // #1132, a pass over hundreds of units older than the working set removed
    // none, and nothing said which guard stopped it.
    let mut why = Skipped {
        candidates: live.len(),
        ..Skipped::default()
    };
    for attempt in &plan.first {
        if freed >= request.need_bytes || past() {
            break;
        }
        let unit = &live[attempt.unit];
        // THE CURRENT BUILD GRAPH IS NEVER EVICTED (CLOUD-2789): a pass that
        // cannot reach its need without it stops short and says so
        // (`disk-live`) rather than costing the next build a recompile.
        if attempt.verdict == Verdict::Graph {
            why.live = true;
            why.graph += 1;
            continue;
        }
        // NOTHING GOES PAST A HELD LOCK, EVEN BELOW THE FLOOR (#1276, 11 Dec).
        // Taken past it, a unit outside every graph was one cargo was writing
        // (`build/tiktoken-rs`, no fingerprint yet), an incremental session
        // rustc was writing (`incremental/batten-…`, a `.dwo` copy failed), or
        // an old unit the build had not reached yet (`build/typenum`, its
        // `invoked.timestamp` write failed): each a 101 that read as a test
        // red. Below the floor with every profile held, the pass frees nothing
        // and the lap's disk floor stops it, which a restart recovers from.
        let (bytes, units) = take(unit, *attempt, &mut why, &mut held);
        freed += bytes;
        removed += units;
    }
    // BELOW THE MINIMUM, A RECOMPILE COSTS LESS THAN A FAILED RUN (CLOUD-3018):
    // with every profile's current graph live, ten profiles held 46G and the
    // pass freed nothing while the run beside it died on a full disk. The units
    // the first loop passed over go in `ranked`'s order — every unit of the
    // least recently built profile before the next — until the need is met.
    // The checkout's own `debug` profile is never one of them: it is the build
    // the current call runs.
    //
    // THE SHARED TARGET IS NOT EXEMPT (#1276, 8 Dec): with every build in one
    // `target/debug`, skipping "the checkout's own debug" skipped all 1,217
    // graph units, every pass logged `disk-collected 0 0`, and the lap's disk
    // ran to 0 MB. What the running build needs is what it has used since it
    // started (`live_window`); a kind it has not touched goes, lock or not.
    if request.below_min {
        // A FOREIGN TREE'S WARM GRAPH YIELDS (#1276, 11 Dec): the live window
        // is one time for the whole pass, the earliest start of any build on
        // the host, so the lap's own hour-long suite kept the checkout's
        // recently used graph warm; the `18c542b` lap's passes each skipped
        // `graph 2037` down to the floor stop, and 5,662 MB went once its
        // builds ended. Another worktree's graph goes unless its lock is held
        // (`take` refuses that below); this pass's own stays warm — the plan
        // leaves it out of `below_min`.
        for attempt in &plan.below_min {
            if freed >= request.need_bytes || past() {
                break;
            }
            let unit = &live[attempt.unit];
            // ONE REASON PER UNIT (CLOUD-2782): a graph unit the live build
            // used is already counted under `graph`, and one this loop takes
            // is no longer skipped at all.
            // A HELD LOCK STILL PROTECTS ITS GRAPH (10 Dec, lap on `d50ed32`):
            // taken past `debug/.cargo-lock`, 3,058 graph units went, one of
            // them `batten-core`'s while cargo compiled into it, and
            // `test:traced:lib` failed writing its `.rmeta`. A unit cargo is
            // compiling dates from its last build, so no clock tells it from
            // an unused one; past the lock, only a unit outside every graph
            // goes (the first loop below the floor).
            let (bytes, units) = take(unit, *attempt, &mut why, &mut held);
            if units > 0 {
                why.graph = why.graph.saturating_sub(1);
            }
            freed += bytes;
            removed += units;
        }
    }
    // A HELD PROFILE IS REPORTED WHETHER OR NOT A UNIT LED HERE (#1276, 11 Dec):
    // a held lock was only ever noted where a unit's claim failed, so once a
    // pass below the floor had taken the last unit past it, the next pass saw
    // no unit, reported no lock, and `land verify` refused beside its own
    // background build instead of waiting for it (`prune_watch::
    // a_lap_below_the_floor_waits_for_its_own_background_build`, red since
    // `5e9cb08`: traced `below_min=true … live=0`).
    for (tree, _) in &locks {
        if let Err(lock) = crate::prune::claim(tree, tree)
            && !held.locks.contains(&lock)
        {
            held.locks.push(lock);
        }
    }
    for (tree, _) in &locks {
        rearm_until(tree, halt);
    }
    let traced = trace_line(
        "disk-pass",
        &[
            u64::try_from(locks.len()).unwrap_or(u64::MAX),
            u64::try_from(why.candidates).unwrap_or(u64::MAX),
            u64::try_from(why.held).unwrap_or(u64::MAX),
            u64::try_from(why.kept).unwrap_or(u64::MAX),
            u64::from(why.live),
            u64::try_from(removed).unwrap_or(u64::MAX),
            request.need_bytes / (1024 * 1024),
        ],
    );
    held.live = why.live;
    held.skipped = skips_of(&why);
    held.stopped = halted(halt) && freed < request.need_bytes;
    let done = Pass {
        freed_bytes: freed,
        removed,
        held,
    };
    (done, traced)
}

/// Collect one unit under every guard but the graph's: its profile's lock, a
/// live run's window and the kept files. Returns the bytes freed and the units
/// removed (`0` or `1`).
fn take(unit: &Unit, attempt: Attempt, why: &mut Skipped, held: &mut Held) -> (u64, usize) {
    let mut freed: u64 = 0;

    // A LIVE BUILD'S UNITS ARE NEVER COLLECTED, AND THE ROOT IS CARGO'S OWN
    // LOCK: a build holds its profile's `.cargo-lock` for exactly as long as
    // it may read or write the profile, so a held profile is skipped whole.
    //
    // THE CLOCK ROOTS ONLY WHAT A RUN READS WITH NO LOCK HELD (2026-10-13).
    // "Used since the earliest live cargo started" protected every unit an
    // hour-long `verify` had touched in every tree — `target/clippy` long
    // after clippy exited, the mutate and cross trees — and the pass ended
    // at the first: `land` logged `disk-collected 0 0 0` until the volume
    // was full. A library is read only while a compile holds the lock, so
    // the lock is its root; what a live run still reads unlocked is an
    // executable it may launch (a suite's queued test binary, the measured
    // case) and the scratch it writes.
    let _building = match crate::prune::claim(&unit.tree, &unit.profile) {
        Ok(guards) => guards,
        Err(lock) => {
            why.held += 1;
            why.live |= attempt.warm;
            if !held.locks.contains(&lock) {
                held.locks.push(lock);
            }
            return (0, 0);
        }
    };
    match attempt.verdict {
        Verdict::Warm => {
            why.live = true;
            why.live_units += 1;
            return (0, 0);
        }
        Verdict::Kept => {
            why.kept += 1;
            return (0, 0);
        }
        Verdict::Graph | Verdict::Take => {}
    }
    // THE FINGERPRINT FIRST: a collection cut off mid-unit leaves a unit with
    // no fingerprint, which cargo rebuilds rather than trusts.
    freed += remove_counted(&unit.fingerprint);
    for artifact in &unit.artifacts {
        freed += remove_counted(artifact);
    }
    // AN ARTIFACT THE OS REFUSED TO REMOVE is in use: Windows will not unlink
    // a running image. The unit is counted kept, not removed.
    if unit.artifacts.iter().any(|artifact| artifact.exists()) {
        why.kept += 1;
    } else {
        if held.taken.len() < TAKEN_NAMED {
            held.taken.push(unit.fingerprint.clone());
        }
        return (freed, 1);
    }
    (freed, 0)
}

/// What a pass takes before any cargo unit: a killed step's orphaned traces,
/// then the declared caches. Returns what it removed and the bytes it freed.
fn reclaim_before_units(request: &Request<'_>) -> (usize, u64) {
    let mut freed: u64 = 0;
    let mut removed = 0usize;
    // A KILLED STEP'S TRACE FIRST (CLOUD-2783): it is no build output, so no
    // tree walk below reaches it, and it can be the largest thing on the disk.
    if let Some(git_dir) = request.traces {
        let (traces, bytes) =
            crate::step_state::sweep_orphaned_traces(&crate::fsio::disk::Disk, git_dir);
        removed += traces;
        freed += bytes;
    }
    // A DEAD TEST'S SCRATCH NEXT (9 Dec): proven dead by pid, it costs nothing
    // to remove, and a stopped suite left 17 GB of it under the lap's floor.
    if let Some(temp) = request.dead_scratch {
        let (roots, bytes) = batten_facts::scratch::reap_dead_roots_in(temp);
        removed += roots;
        freed += bytes;
    }
    // THE CACHES BEFORE ANY CARGO UNIT (CLOUD-2907): a cache entry costs the
    // next build one compile at most, where a unit the next build needs costs
    // the same compile and every unit downstream of it.
    let (entries, bytes) = reclaim_caches(
        request.caches,
        request.need_bytes.saturating_sub(freed),
        request.deadline.as_ref(),
    );
    removed += entries;
    freed += bytes;
    (removed, freed)
}

/// Empty `caches` oldest file first until `need_bytes` are freed, the deadline
/// passes, or every cache is empty; returns the files removed and the bytes.
///
/// A FILE IS A CACHE ENTRY, AND ITS MTIME IS ITS LAST USE: a compiler cache
/// touches an entry on every hit (sccache's disk cache does, CLOUD-2907), so
/// the oldest file is the least recently used one. No lock is taken and no
/// cache server is stopped: an entry removed under a running cache reads as a
/// miss, which compiles, whereas a server killed mid-compile fails that compile.
fn reclaim_caches(
    caches: &[PathBuf],
    need_bytes: u64,
    deadline: Option<&Deadline>,
) -> (usize, u64) {
    if need_bytes == 0 {
        return (0, 0);
    }
    let mut entries: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut pending: Vec<PathBuf> = caches.to_vec();
    while let Some(dir) = pending.pop() {
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in listing.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                let used = entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                entries.push((used, entry.path()));
            }
        }
    }
    entries.sort();
    let mut freed = 0_u64;
    let mut removed = 0_usize;
    for (_, path) in entries {
        if freed >= need_bytes || deadline.is_some_and(Deadline::passed) {
            break;
        }
        let bytes = remove_counted(&path);
        if !path.exists() {
            removed += 1;
            freed += bytes;
        }
    }
    (removed, freed)
}

/// What a pass passed over, for the trace: `disk-pass <trees> <candidates>
/// <held> <kept> <stopped_at_live_build> <removed> <need_mb>`.
#[derive(Debug, Default)]
struct Skipped {
    candidates: usize,
    held: usize,
    kept: usize,
    live: bool,
    live_units: usize,
    graph: usize,
}

fn skips_of(why: &Skipped) -> Skips {
    Skips {
        held: why.held,
        kept: why.kept,
        live: why.live_units,
        graph: why.graph,
    }
}

/// Collect if free space is below the declared minimum (CLOUD-2197).
///
/// One free-space read, and `None` at once above `min_free_mb` or where the
/// band is undeclared: that is the whole cost on the hook path. Below it, the
/// trees are the checkout's `[prune] root` and each linked worktree's.
///
/// `kept` is asked only below the minimum: the files no collection removes are
/// read off the whole process table, and the hook used to pay that scan — 230
/// system calls on every pre-tool call — before the one read that says nothing
/// will be collected (2026-11-16).
pub fn collect_if_pressed(
    settings: &Settings,
    repo: &Path,
    prune: &crate::config_model::Prune,
    kept_files: impl FnOnce() -> Vec<Kept>,
    free_mb: &mut dyn FnMut() -> anyhow::Result<u64>,
    deadline: Option<Deadline>,
    wait: bool,
) -> Option<Collected> {
    let (min, _) = prune.free_band()?;
    let free = free_mb().ok()?;
    if free >= min {
        return None;
    }
    let kept = kept_files();
    collect_toward_max(
        settings,
        repo,
        prune,
        &kept,
        free,
        free_mb,
        (deadline, wait),
    )
}

/// The trees a collection ranks together: the checkout's `[prune] root`, each
/// linked worktree's, and the mutant schema mirror's two builds, the schema's
/// and the hand-backs'. Measured 2026-10-11:
/// a sibling worktree's `target/` filled the volume, and nothing the main
/// checkout collected could see it. The mirror is the same case, measured on
/// #1276 (`step_state::mirror_target`).
///
/// A RUNNING LAP'S OWN TARGET COMES FIRST (CLOUD-3018). The lap builds into
/// `lap_tree::lap_target`, outside every checkout, which no tree here named, so
/// the build filling the disk was the one thing no pass could see; and the
/// first tree's `debug` is the build a pass never takes below the minimum,
/// which held the checkout's while nothing built there. Measured: a lap's
/// target grew 15 GB beside a held 19 GB checkout target, every pass freed
/// nothing, and the lap died on a full disk.
#[must_use]
pub fn trees(
    env: &batten_ambient::host::HostEnv,
    repo: &Path,
    prune: &crate::config_model::Prune,
) -> Vec<PathBuf> {
    distinct(
        crate::lap_tree::live_target(env, repo)
            .into_iter()
            .chain(worktree_trees(
                env,
                &crate::lap_tree::owner_of(env, repo),
                &prune.root,
            ))
            .chain(crate::step_state::mirror_target(env, repo).ok())
            .chain(crate::step_state::handback_mirror_target(env, repo).ok())
            .filter(|tree| tree.is_dir()),
    )
}

/// The checkout's `root` and each linked worktree's, each directory ONCE.
///
/// FROM INSIDE A LINKED WORKTREE git lists that worktree among the linked ones,
/// so its tree came twice (CLOUD-2789): a pass locked the first name and then
/// waited, forever, on a second handle to the same directory.
#[must_use]
pub fn worktree_trees(
    env: &batten_ambient::host::HostEnv,
    repo: &Path,
    root: &str,
) -> Vec<PathBuf> {
    distinct(
        std::iter::once(repo.to_path_buf())
            .chain(crate::git::linked_worktree_dirs(env, repo))
            .map(|dir| dir.join(root))
            .filter(|tree| tree.is_dir()),
    )
}

/// `dirs` with every directory after its first name dropped: one identity
/// ([`identity`]) is one directory, however it is spelled. A directory whose
/// identity cannot be read is compared by its path.
fn distinct(dirs: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    dirs.filter(|dir| seen.insert(identity(dir).ok_or_else(|| dir.clone())))
        .collect()
}

/// Collect until `[prune] max_free_mb` is free, from a reading of `free` MiB.
///
/// The watcher ([`crate::disk_watch::watch`]) calls this below the minimum, on
/// its own collection thread; the hook calls it through [`collect_if_pressed`].
/// `None` where the band is undeclared.
pub fn collect_toward_max(
    settings: &Settings,
    repo: &Path,
    prune: &crate::config_model::Prune,
    kept: &[Kept],
    free: u64,
    free_mb: &mut dyn FnMut() -> anyhow::Result<u64>,
    (deadline, wait): (Option<Deadline>, bool),
) -> Option<Collected> {
    collect_toward_max_in(
        settings,
        repo,
        prune,
        kept,
        (free, free_mb),
        (deadline, wait, None),
        &settings.env.temp_dir(),
    )
}

/// [`collect_toward_max`] with the directory an unbounded pass reads mutant
/// copies from named, rather than the process's temp directory: a case drives
/// the unbounded pass over a directory of its own, where no copy another
/// suite's sweep left can be freed first (CLOUD-2789).
pub(crate) fn collect_toward_max_in(
    settings: &Settings,
    repo: &Path,
    prune: &crate::config_model::Prune,
    kept: &[Kept],
    (free, free_mb): (u64, &mut dyn FnMut() -> anyhow::Result<u64>),
    (deadline, wait, stop): (Option<Deadline>, bool, Halt<'_>),
    temp: &Path,
) -> Option<Collected> {
    if within_mutant_copy(repo) {
        return None;
    }
    let (min, max) = prune.free_band()?;
    // NOTHING DECLARED IS NOTHING TAKEN, AND SAID (CLOUD-3129): the core
    // guesses no toolchain's layout, so a repository with no `[[prune.class]]`
    // is told where to declare one instead of a pass that silently frees 0.
    if prune.classes.is_empty() {
        let _ = std::io::Write::write_all(
            &mut settings.streams.stderr(),
            b"batten note prune class missing at batten.toml; read [[prune.class]] -- no build output is declared reclaimable, so the collector frees nothing.\n",
        );
        return None;
    }
    let started = settings.clock.mark();
    let trees = trees(&settings.env, repo, prune);
    // OTHER WORKTREES' TREES ARE FOREIGN TO THIS PASS (#1276, 11 Dec): run for a
    // lap, the checkout's `target` is one, and its warm graph yields below the
    // floor rather than stopping the lap.
    let own = crate::git::canonical(&repo.join(&prune.root));
    let foreign: Vec<PathBuf> = worktree_trees(
        &settings.env,
        &crate::lap_tree::owner_of(&settings.env, repo),
        &prune.root,
    )
    .into_iter()
    .filter(|tree| crate::git::canonical(tree) != own)
    .collect();
    let caches: Vec<PathBuf> = prune.caches.iter().map(|cache| repo.join(cache)).collect();
    let need_bytes = max.saturating_sub(free).saturating_mul(1024 * 1024);
    // THE CHECKOUT'S OWN BUILD IS A ROOT (CLOUD-2232): the installed engine
    // hands every call to it, so collecting it while nothing runs it would leave
    // the hook refusing until a rebuild.
    //
    // BOTH NAMERS, because the hook reaches the engine by two routes and they
    // are not the same file (CLOUD-2376). The load-fault hand-off asks
    // `checkout_build`, which reads no environment; the follow asks
    // `own_build`, which honours `CARGO_TARGET_DIR` because for that caller the
    // redirect is true. With the variable set to a directory inside the
    // repository, the pruner walked `repo/target`, found the redirected unit,
    // and could reclaim the very binary the follow was about to exec. Sparing
    // only one of the two was a root that moved when the environment did.
    let mut kept = kept.to_vec();
    kept.extend(crate::engine::checkout_build(repo).and_then(|build| identity(&build)));
    kept.extend(
        crate::engine::own_build_in(repo, settings.target.as_deref())
            .and_then(|build| identity(&build)),
    );
    // THE COPIES ARE READ BY AN UNBOUNDED PASS ONLY: dating a copy walks it
    // whole, and a hook or a compile is bounded by a deadline that walk would
    // spend before a single unit went.
    // ANYTHING WRITTEN SINCE THIS PASS BEGAN IS IN USE, whatever the process
    // table said: a window of `None` (no writer alive at the scan) let a pass
    // remove a fixture a suite created after it looked.
    let scanned = settings.clock.wall();
    let git_dir = crate::git::store_git_dir(&settings.env, repo).ok();
    let pass = collect(&Request {
        env: settings.env.clone(),
        traces: git_dir.as_deref(),
        copies: deadline.is_none().then_some(temp),
        trees: &trees,
        keep_generations: prune.keep,
        kept: &kept,
        need_bytes,
        deadline,
        wait,
        stop,
        live_since: Some(no_later_than(live_since(&trees), scanned)),
        fixtures_since: Some(no_later_than(fixtures_since(&trees), scanned)),
        caches: &caches,
        below_min: free < min,
        dead_scratch: Some(temp),
        foreign: &foreign,
        classes: &prune.classes,
        repo: Some(repo),
        trace: settings.trace.then(|| settings.streams.clone()),
    });
    Some(Collected {
        freed_bytes: pass.freed_bytes,
        units: pass.removed,
        free_after_mb: free_mb().unwrap_or(free),
        wall_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        held: pass.held,
    })
}

/// Wait until each build lock among `held` has been free once (CLOUD-2286).
/// `true` when every one was: the build that held it finished, so a second
/// pass may reach what the first passed over.
///
/// THE WAIT IS THE LOCK ITSELF, NEVER A TIMER (CLOUD-1177, CLOUD-2789): it
/// waits through [`batten_ambient::lock_wait`] on each holder's release, on the
/// caller's thread, and lets go at once. A collector lock among `held` is
/// another pass, not a build, and is not waited on.
#[must_use]
pub fn await_builds(held: &[PathBuf]) -> bool {
    await_locks(
        held,
        |lock| {
            lock.file_name()
                .is_some_and(|name| crate::prune::BUILD_LOCKS.iter().any(|build| name == *build))
        },
        &mut || {},
    )
}

/// Wait until every TREE in `held` is released by the collector holding it;
/// `false` when none is held.
///
/// A held tree is another collector's pass ([`lock_tree`]), never a build, so
/// waiting is always right: that pass is freeing space, and it ends on its own
/// run's stop. Measured on #1276: `land replay` refused at 3,864 MB free
/// against 4,096 because the lap's own disk watcher held both trees, and that
/// same pass then freed 4,746 MB.
#[must_use]
pub fn await_collectors(held: &[PathBuf]) -> bool {
    await_locks(held, Path::is_dir, &mut || {})
}

/// Wait on the lock of each of `held` that `which` selects, calling `parked`
/// before each park; `false` when none is selected, or one is this process's
/// own, which a wait would never see released.
///
/// NO THREAD AND NO CLOCK (CLOUD-2789): the detached thread this replaced was
/// left blocked in a `flock` past its caller's bound.
fn await_locks(held: &[PathBuf], which: impl Fn(&Path) -> bool, parked: &mut dyn FnMut()) -> bool {
    let locks: Vec<&PathBuf> = held.iter().filter(|lock| which(lock)).collect();
    if locks.is_empty() {
        return false;
    }
    locks.into_iter().all(|lock| {
        crate::durable::open_handle(lock).is_ok_and(|file| {
            matches!(
                batten_ambient::lock_wait::acquire_announced(
                    file,
                    lock,
                    batten_ambient::lock_wait::Mode::Exclusive,
                    None,
                    &mut *parked
                ),
                Ok(batten_ambient::lock_wait::Taken::Held(_))
            )
        })
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{Kept, Process, Settings, darwin, earliest_build_start, proc_stat};
    #[cfg(test)]
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// Fails by: the stop dropped on its way to `prune`'s walks (`walk`
    /// answering no halt, a mutant missed at 34c6e4d1f, CLOUD-2789), so a pass
    /// told to stop walks every directory of a tree first.
    #[test]
    fn a_walk_is_handed_the_passs_own_stop() {
        let stop = batten_ambient::lock_wait::Stop::new().expect("a stop");
        assert!(
            !crate::prune::halted(super::walk(Some(&stop))),
            "not yet raised"
        );
        stop.raise();
        assert!(
            crate::prune::halted(super::walk(Some(&stop))),
            "raised, it halts the walk"
        );
        assert!(!crate::prune::halted(super::walk(None)), "no stop, no halt");
    }

    /// One `kinfo_proc`: `p_starttime` at offset 0, `p_pid` at 40, `p_comm` at
    /// 243, the rest filler that must never be read; `p_nice`, the byte before
    /// `p_comm`, is filler too.
    fn kinfo(pid: i32, started: i64, comm: &str) -> Vec<u8> {
        let mut entry = vec![0xAA; 648];
        entry[0..8].copy_from_slice(&started.to_le_bytes());
        entry[8..12].copy_from_slice(&250_000_i32.to_le_bytes());
        entry[40..44].copy_from_slice(&pid.to_le_bytes());
        entry[243..260].fill(0);
        entry[243..243 + comm.len()].copy_from_slice(comm.as_bytes());
        entry
    }

    #[test]
    fn a_kinfo_table_yields_each_process() {
        let table: Vec<u8> = [(0, "kernel_task"), (1, "launchd"), (4242, "cargo-nextest")]
            .into_iter()
            .flat_map(|(pid, comm)| kinfo(pid, 1_700_000_000, comm))
            .collect();
        let names: Vec<String> = darwin::processes(&table)
            .into_iter()
            .map(|process| process.name)
            .collect();
        assert_eq!(
            names,
            vec!["launchd", "cargo-nextest"],
            "pid 0 is the kernel"
        );
        assert!(
            darwin::processes(&table[..647]).is_empty(),
            "a short entry is no process"
        );
        let full = kinfo(9, 1_700_000_000, "runner-555555555");
        assert_eq!(
            darwin::processes(&full)[0].name,
            "runner-555555555",
            "a name of all 16 bytes has no NUL inside the field"
        );
    }

    #[test]
    fn a_kinfo_table_yields_each_start() {
        let table = kinfo(7, 1_700_000_123, "rustc");
        assert_eq!(
            darwin::processes(&table),
            vec![Process {
                exe: None,
                name: "rustc".to_owned(),
                started: at(1_700_000_123) + Duration::from_millis(250),
            }]
        );
    }

    #[test]
    fn a_stat_line_yields_its_start_ticks() {
        // A command name holding a space and a paren, as `(cargo nextest)` and
        // worse can: the fields are read after the LAST `)`.
        let stat =
            "4242 (a) b) S 1 4242 4242 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 1 0 987654 1000 100";
        assert_eq!(proc_stat::start_ticks(stat), Some(987_654));
        assert_eq!(proc_stat::start_ticks("4242 (cut"), None);
        assert_eq!(
            proc_stat::boot_seconds("cpu  1 2 3\nbtime 1700000000\nprocesses 9\n"),
            Some(1_700_000_000)
        );
    }

    /// CLOUD-2366: started at `1_700_009_876` (9876 s after boot at 100 Hz); a
    /// process began before only a second it began strictly before.
    #[test]
    fn a_stat_line_began_before_only_strictly_before() {
        let stat =
            "4243 (a) b) S 1 4242 4242 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 1 0 987654 1000 100";
        assert_eq!(proc_stat::process_id(stat), Some(4243));
        assert_eq!(proc_stat::process_group(stat), Some(4242));
        let began_before = |at| proc_stat::began_before(stat, 1_700_000_000, 100, at);
        assert!(began_before(1_700_009_878));
        assert!(!began_before(1_700_009_877));
    }

    /// A `/proc/<pid>/stat` line for `pid` in `group`, begun `ticks` after boot.
    fn stat_line(pid: &str, group: u32, ticks: u64) -> String {
        format!(
            "{pid} (x) S 1 {group} {group} 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 1 0 {ticks} 1000 100"
        )
    }

    /// CLOUD-2366: the record's strings reach the predicate as `exec` would
    /// signal them. A synthetic orphan (group 42, registrant 43 gone, a member
    /// at second `1_700_000_001` before a stamp at `1_700_000_100`) is proven
    /// only through a positive group and a readable registrant.
    #[test]
    fn a_record_is_read_as_exec_would_signal_it() {
        let survivor = [stat_line("44", 42, 100)];
        let orphaned = |pgid, registrant| {
            super::orphaned_in(
                &survivor,
                pgid,
                registrant,
                1_700_000_000,
                100,
                1_700_000_100,
            )
        };
        assert!(orphaned("42", "43"));
        assert!(orphaned("+42", "43"), "the number exec would signal");
        assert!(!orphaned("42", "not-a-number"), "an unreadable registrant");
        assert!(!orphaned("42", ""), "a record with no pid");
        for nonsense in ["0", "-42", "not-a-number"] {
            assert!(!orphaned(nonsense, "43"), "{nonsense}");
        }
    }

    /// CLOUD-2509: a process began `since_boot` ticks after the boot second.
    /// Fails by: either sum subtracting, or the rate taken as a remainder.
    #[test]
    fn a_start_is_its_ticks_after_boot() {
        let at = |millis| SystemTime::UNIX_EPOCH + Duration::from_millis(millis);
        assert_eq!(proc_stat::started(100, 250, 100), at(102_500));
        assert_eq!(proc_stat::started(0, 0, 100), at(0));
    }

    /// CLOUD-2366: wherever `/proc` is read live, a group its registrant still
    /// runs in is never the orphan.
    #[test]
    fn a_group_its_registrant_runs_in_is_never_orphaned() {
        let me = std::process::id().to_string();
        let own = crate::task::process_group(&me);
        assert!(!super::group_orphaned(
            &batten_fsio::disk::Disk,
            &own,
            &me,
            u64::MAX
        ));
    }

    /// CLOUD-2366: at 100 Hz from boot `1_700_000_000`, a member at 100 ticks
    /// began at second `1_700_000_001`, before a stamp at `1_700_000_100`. The
    /// group (42) is the orphan only with its leader and registrant (43) gone.
    #[test]
    fn an_orphan_needs_its_leader_and_registrant_gone() {
        let line = |pid: u32, group: u32, ticks: u64| stat_line(&pid.to_string(), group, ticks);
        let orphaned = |stats: &[String]| {
            proc_stat::orphaned(stats, 42, 43, 1_700_000_000, 100, 1_700_000_100)
        };
        let survivor = line(44, 42, 100);
        assert!(orphaned(std::slice::from_ref(&survivor)));
        assert!(
            !orphaned(&[survivor.clone(), line(42, 42, 50)]),
            "its leader lives"
        );
        assert!(
            !orphaned(&[survivor, line(43, 42, 50)]),
            "its registrant lives"
        );
        assert!(
            !orphaned(&[line(44, 42, 10_000)]),
            "every member began after the stamp"
        );
        assert!(!orphaned(&[line(44, 41, 100)]), "another group's member");
        let unread = stat_line("x", 42, 100);
        assert!(
            !orphaned(&[line(44, 42, 100), unread]),
            "a member whose pid cannot be read"
        );
    }

    #[test]
    fn a_windows_process_keeps_its_path_and_start() {
        // 2023-11-14T22:13:20Z, then a pathless system process, skipped.
        assert_eq!(
            super::windows_table::process(
                Path::new("C:\\Users\\u\\.cargo\\bin\\cargo.exe"),
                1_700_000_000
            ),
            Some(Process {
                exe: Some(PathBuf::from("C:\\Users\\u\\.cargo\\bin\\cargo.exe")),
                name: "cargo.exe".to_owned(),
                started: at(1_700_000_000),
            })
        );
        assert_eq!(super::windows_table::process(Path::new(""), 1), None);
    }

    #[test]
    fn the_earliest_build_is_the_root() {
        let tree = PathBuf::from("/nonexistent/repo/target");
        let process = |exe: &str, secs| Process {
            exe: Some(PathBuf::from(exe)),
            name: super::program_name(exe),
            started: at(secs),
        };
        let named = |name: &str, secs| Process {
            exe: None,
            name: name.to_owned(),
            started: at(secs),
        };
        let table = [
            process("/bin/bash", 100),
            process("/home/u/.rustup/toolchains/x/bin/cargo", 300),
            process("/nonexistent/repo/target/debug/deps/it-0123", 200),
            process("/usr/bin/batten", 50),
        ];
        assert_eq!(
            earliest_build_start(&table, std::slice::from_ref(&tree)),
            Some(at(200)),
            "a test binary under the tree is a build; a shell and the engine are not"
        );
        assert_eq!(
            earliest_build_start(&table[..1], std::slice::from_ref(&tree)),
            None
        );
        let macos = [
            named("bash", 100),
            named("cargo-nextest", 400),
            named("batten", 50),
        ];
        assert_eq!(
            earliest_build_start(&macos, &[tree]),
            Some(at(400)),
            "a process the table names only by name is a build by that name"
        );
    }

    /// A COPY IS NEVER COLLECTED FROM INSIDE (#1276): the copy's own root is
    /// one; a fixture repository under it, a sibling whose name only begins like
    /// one, or the temp directory itself, is not.
    ///
    /// Fails by: a pass inside a copy evicting the dependencies the next
    /// mutant rebuilds from scratch; a lookalike name refused.
    #[test]
    fn a_pass_rooted_in_a_mutant_copy_collects_nothing() {
        let copy = Path::new("/tmp/cargo-mutants-batten-cwEUjS.tmp");
        assert!(super::within_mutant_copy(copy));
        // A fixture repository the copy's own suite made is its own tree.
        assert!(!super::within_mutant_copy(&copy.join("target/tmp/fixture")));
        assert!(!super::within_mutant_copy(Path::new("/tmp")));
        assert!(!super::within_mutant_copy(Path::new(
            "/tmp/cargo-mutants-notes"
        )));
        assert!(!super::within_mutant_copy(Path::new("/home/u/repo.tmp")));
    }

    /// THE COPY A PROCESS RUNS FROM IS NEVER LISTED (CLOUD-3137): a case run
    /// from deep inside a copy (its executable or its working directory) keeps
    /// that copy, and a sibling copy is still listed.
    ///
    /// Fails by: the suite under cargo-mutants reclaiming its own copy, so every
    /// later mutant is unviable; or every copy kept once any one is in use.
    #[test]
    fn the_copy_this_process_runs_from_is_never_listed() {
        let dir =
            crate::fixture_root::fixture_root("the_copy_this_process_runs_from_is_never_listed");
        let ours = dir.join("cargo-mutants-batten-ours.tmp");
        let other = dir.join("cargo-mutants-batten-other.tmp");
        // A lookalike: the prefix without the suffix is not a copy.
        let lookalike = dir.join("cargo-mutants-notes");
        for copy in [&ours, &other, &lookalike] {
            std::fs::create_dir_all(copy.join("target/tmp/fixture")).unwrap();
        }
        let own = [ours.join("target/tmp/fixture")];
        let listed: Vec<PathBuf> = super::mutant_copies(&dir, None, &own)
            .into_iter()
            .map(|unit| unit.profile)
            .collect();
        assert_eq!(listed, [other]);
    }

    /// Fails by: a process reading as running from nowhere, which leaves its
    /// own copy unprotected.
    #[test]
    fn a_process_runs_from_its_executable_and_its_working_directory() {
        let own = super::running_from();
        for path in [std::env::current_exe(), std::env::current_dir()] {
            let path = path.expect("this process has both");
            assert!(own.contains(&path), "{} is missing", path.display());
        }
    }

    /// A WINDOW NEVER OPENS AFTER THE SCAN (#1276): with no writer alive it is
    /// the scan itself, and an earlier writer's start stays earlier.
    ///
    /// Fails by: `None` reading as "nothing is live", which removed a state
    /// root a suite created after the pass looked; a later writer pushing the
    /// window past the scan.
    #[test]
    fn a_window_never_opens_after_the_scan() {
        let scanned = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(100);
        let earlier = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(40);
        let later = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(160);
        assert_eq!(super::no_later_than(None, scanned), scanned);
        assert_eq!(super::no_later_than(Some(earlier), scanned), earlier);
        assert_eq!(super::no_later_than(Some(later), scanned), scanned);
    }

    /// A FIXTURE'S WRITER IS A SUITE (#1276): a test binary under a tree roots
    /// the fixture window; a cargo — the `cargo run` hosting a whole lap — and
    /// the engine's own build, running from the same tree all lap, do not. A
    /// table that names no executable falls back to the build window.
    ///
    /// Fails by: a cargo or the engine's own build rooting fixtures, which keeps
    /// every fixture a lap's finished suites wrote; no fallback where no
    /// executable is named, which leaves a running suite's fixtures unprotected.
    #[test]
    fn a_fixture_is_rooted_by_a_running_suite_alone() {
        let tree = scratch("fixture-writers").join("target");
        let engine = tree.join("debug").join("batten");
        let suite = tree.join("debug").join("deps").join("it-0123");
        std::fs::create_dir_all(suite.parent().expect("deps")).expect("mkdir");
        std::fs::write(&engine, b"engine").expect("write the engine");
        std::fs::write(&suite, b"suite").expect("write the suite");
        let tree = crate::git::canonical(&tree);
        let process = |exe: &Path, secs| Process {
            exe: Some(exe.to_path_buf()),
            name: super::program_name(&exe.to_string_lossy()),
            started: at(secs),
        };
        let cargo = Path::new("/home/u/.rustup/toolchains/x/bin/cargo");
        // The lap's host: under the tree, unkept, and not a test harness.
        let host = process(&tree.join("release/host"), 40);
        let lap = [
            process(cargo, 50),
            process(&tree.join("debug/batten"), 60),
            host.clone(),
        ];
        assert_eq!(
            super::earliest_fixture_writer(&lap, std::slice::from_ref(&tree)),
            None,
            "a lap with no suite running roots no fixture"
        );
        let running = [
            process(cargo, 50),
            process(&tree.join("debug/batten"), 60),
            process(&tree.join("debug/deps/it-0123"), 300),
            host,
        ];
        assert_eq!(
            super::earliest_fixture_writer(&running, std::slice::from_ref(&tree)),
            Some(at(300)),
            "a running suite roots what it writes from its start"
        );
        let named = |name: &str, secs| Process {
            exe: None,
            name: name.to_owned(),
            started: at(secs),
        };
        let macos = [named("cargo", 70), named("batten", 50)];
        assert_eq!(
            super::earliest_fixture_writer(&macos, &[tree]),
            Some(at(70)),
            "with no executable named, the build window stands"
        );
    }

    /// A PROGRAM KNOWN ONLY BY NAME KEEPS EVERY FILE ITS NAME BEGINS (macOS's
    /// `p_comm`, cut to 16 bytes), and nothing else.
    #[test]
    fn a_program_named_only_keeps_every_file_its_name_begins() {
        let kept = [Kept::Named("runner-555555555".to_owned())];
        assert!(super::is_kept(
            Path::new("/t/debug/deps/runner-5555555555555555"),
            &kept
        ));
        assert!(!super::is_kept(
            Path::new("/t/debug/deps/runner-4444444444444444"),
            &kept
        ));
        assert!(!super::is_kept(
            Path::new("/t/debug/deps/runner-5555555555555555"),
            &[]
        ));
    }

    /// THE HOST'S OWN TABLE, READ (CLOUD-2197). Every case above feeds a layout
    /// by hand; this one reads the real table. Measured on #1132's macOS run:
    /// every read of it failed, the collector kept no running binary and read
    /// every unit live, and no case had read the table.
    #[test]
    fn the_host_table_holds_this_process() {
        let Some(table) = super::processes() else {
            panic!("the host's process table did not read");
        };
        let Ok(me) = std::env::current_exe().and_then(std::fs::canonicalize) else {
            panic!("this test binary has no path");
        };
        let file = me
            .file_name()
            .and_then(|file| file.to_str())
            .unwrap_or_default();
        assert!(
            table.iter().any(|process| match &process.exe {
                Some(exe) => std::fs::canonicalize(exe).is_ok_and(|exe| exe == me),
                None => !process.name.is_empty() && file.starts_with(process.name.as_str()),
            }),
            "{} processes, none running {}",
            table.len(),
            me.display()
        );
    }

    /// A fresh directory for one case under the crate's shared scratch root,
    /// which a later run reaps once this process is gone.
    fn scratch(case: &str) -> PathBuf {
        let dir = crate::scratch::scratch(&format!("collect-{case}"));
        assert!(dir.is_dir(), "scratch");
        dir
    }

    /// Date a file: read `read` and written `written` seconds ago.
    fn aged(path: &Path, read: u64, written: u64) {
        let now = batten_ambient::clock::real::wall();
        crate::durable::open_handle(path)
            .expect("open the file to date")
            .set_times(
                std::fs::FileTimes::new()
                    .set_accessed(now - Duration::from_secs(read))
                    .set_modified(now - Duration::from_secs(written)),
            )
            .expect("date the file");
    }

    /// An age `age` seconds before the earliest build alive on the box, or before
    /// now where none is: what a fixture must be dated by for a pass over the real
    /// process table to read it as unused (CLOUD-2789). The clock is the case's
    /// input here, as in [`aged`], never what it asserts.
    fn before_builds(age: u64) -> u64 {
        let builds = super::live_since(&[]).unwrap_or_else(batten_ambient::clock::real::wall);
        let back = batten_ambient::clock::real::wall()
            .duration_since(builds)
            .unwrap_or_default()
            .as_secs();
        back + age
    }

    /// One cargo unit in `profile`: a fingerprint file read `age` seconds ago and
    /// a `deps/<file>` artifact of `bytes` bytes, whose path it returns.
    fn unit(profile: &Path, name: &str, hash: &str, age: u64, file: &str, bytes: usize) -> PathBuf {
        let fingerprint = profile.join(".fingerprint").join(format!("{name}-{hash}"));
        std::fs::create_dir_all(&fingerprint).expect("create the fingerprint");
        let stamp = fingerprint.join(format!("lib-{name}"));
        std::fs::write(&stamp, b"fingerprint").expect("write the fingerprint");
        aged(&stamp, age, age + 10);
        let deps = profile.join("deps");
        std::fs::create_dir_all(&deps).expect("create deps");
        let artifact = deps.join(file);
        std::fs::write(&artifact, vec![7_u8; bytes]).expect("write the artifact");
        artifact
    }

    /// The bytes the one name of `path` holds on disk.
    fn allocated(path: &Path) -> u64 {
        let meta = std::fs::symlink_metadata(path).expect("read the file");
        super::allocation(path, &meta).1
    }

    /// A request over `trees` asking for `need` bytes, with no deadline and no
    /// live build.
    fn ask<'a>(trees: &'a [PathBuf], kept: &'a [Kept], need: u64) -> super::Request<'a> {
        super::Request {
            env: batten_ambient::host::HostEnv::default(),
            trees,
            keep_generations: 2,
            kept,
            need_bytes: need,
            deadline: None,
            wait: false,
            stop: None,
            live_since: None,
            copies: None,
            fixtures_since: None,
            traces: None,
            caches: &[],
            below_min: false,
            dead_scratch: None,
            foreign: &[],
            classes: CARGO,
            repo: None,
            trace: None,
        }
    }

    /// The cargo class alone: what every case over a cargo tree declares.
    const CARGO: &[crate::config_model::PruneClass] = &[crate::config_model::PruneClass::of(
        crate::config_model::PruneReader::CargoGraph,
        None,
        None,
    )];

    /// [`unit`], in its profile's current build graph: the `lib-<name>.json`
    /// document `prune::live_units` reads, with the identity fields and no
    /// dependency, makes it the newest root of its kind, so it is live.
    fn graph_unit(profile: &Path, name: &str, hash: &str, age: u64) -> PathBuf {
        let artifact = unit(
            profile,
            name,
            hash,
            age,
            &format!("lib{name}-{hash}.rlib"),
            4096,
        );
        let document = format!(
            r#"{{"target": 1, "path": "{name}", "profile": 3, "features": "[]", "compile_kind": 0, "deps": []}}"#
        );
        std::fs::write(
            profile
                .join(".fingerprint")
                .join(format!("{name}-{hash}"))
                .join(format!("lib-{name}.json")),
            document,
        )
        .expect("write the fingerprint document");
        artifact
    }

    /// BELOW THE MINIMUM, THE LEAST RECENTLY BUILT PROFILE'S GRAPH GOES FIRST
    /// (CLOUD-3018): with every profile's current graph live, a pass freed
    /// nothing while the run beside it died on a full disk.
    ///
    /// Fails by: the graph still never evicted below the minimum (nothing
    /// collected), or the newer profile taken before the older.
    #[test]
    fn below_the_minimum_the_oldest_profiles_graph_goes() {
        let tree = scratch("graph-below-min");
        let old = graph_unit(&tree.join("old"), "aaa", "1111111111111111", 7200);
        let new = graph_unit(&tree.join("new"), "bbb", "2222222222222222", 60);
        let trees = vec![tree];
        let mut request = ask(&trees, &[], 1);
        request.below_min = true;
        let pass = super::collect(&request);
        assert!(!old.exists(), "the older profile's graph went: {pass:?}");
        assert!(new.exists(), "the newer one was not needed: {pass:?}");
        assert_eq!(pass.removed, 1, "{pass:?}");
    }

    /// THE SHARED `debug` IS NOT EXEMPT BELOW THE FLOOR (#1276, 8 Dec): every
    /// build shares one `target/debug`, and exempting it whole left all 1,217
    /// graph units uncollectable while the lap's disk ran to 0 MB. What the
    /// live build has used since it started stays; a kind it has not touched
    /// goes.
    ///
    /// Fails by: `debug` exempted whole again (the stale unit stands), or the
    /// live window ignored (the unit the build is using goes).
    #[test]
    fn below_the_floor_the_shared_debug_keeps_only_what_the_live_build_used() {
        let tree = scratch("graph-own-debug");
        let stale = graph_unit(&tree.join("debug"), "ccc", "3333333333333333", 7200);
        let used = graph_unit(&tree.join("debug"), "ddd", "4444444444444444", 60);
        // The graph document is written after the stamp is dated, so date it
        // too: a unit's last use is its fingerprint directory's newest file.
        for (name, hash, age) in [
            ("ccc", "3333333333333333", 7200),
            ("ddd", "4444444444444444", 60),
        ] {
            aged(
                &tree
                    .join("debug/.fingerprint")
                    .join(format!("{name}-{hash}"))
                    .join(format!("lib-{name}.json")),
                age,
                age + 10,
            );
        }
        let trees = vec![tree.clone()];
        let mut request = ask(&trees, &[], u64::MAX);
        request.below_min = true;
        request.live_since =
            Some(batten_ambient::clock::real::wall() - std::time::Duration::from_secs(600));
        let fp = |name: &str, hash: &str| {
            tree.join("debug/.fingerprint")
                .join(format!("{name}-{hash}"))
        };
        let before = (
            super::last_use(&fp("ccc", "3333333333333333")),
            super::last_use(&fp("ddd", "4444444444444444")),
        );
        let pass = super::collect(&request);
        assert!(
            !stale.exists(),
            "the kind the live build never used went: {pass:?} last_use before {before:?} since {:?}",
            request.live_since
        );
        assert!(
            used.exists(),
            "the unit the live build used stood: {pass:?}"
        );
    }

    /// A HELD LOCK PROTECTS ITS PROFILE'S GRAPH EVEN BELOW THE FLOOR (10 Dec,
    /// lap on `d50ed32`): the pass took 3,058 graph units past the held
    /// `debug/.cargo-lock`, among them `batten-core`'s, which cargo was
    /// compiling into at that moment, and `test:traced:lib` failed writing its
    /// `.rmeta` (101). A unit cargo is compiling still dates from its last
    /// build, so "not used since the build started" cannot tell it apart; the
    /// lock can.
    ///
    /// Fails by: taking a graph unit past a held `.cargo-lock`, or keeping a
    /// unit outside the graph behind it.
    #[test]
    fn below_the_floor_a_held_profiles_graph_stands() {
        let tree = scratch("graph-held-below-min");
        let compiling = graph_unit(&tree.join("debug"), "eee", "5555555555555555", 7200);
        aged(
            &tree
                .join("debug/.fingerprint")
                .join("eee-5555555555555555")
                .join("lib-eee.json"),
            7200,
            7210,
        );
        let stale = unit(
            &tree.join("debug"),
            "fff",
            "6666666666666666",
            7200,
            "libfff-6666666666666666.rlib",
            4096,
        );
        let lock = std::fs::File::create(tree.join("debug/.cargo-lock")).expect("create the lock");
        lock.try_lock().expect("hold the build lock");
        let trees = vec![tree];
        let mut request = ask(&trees, &[], u64::MAX);
        request.below_min = true;
        request.live_since =
            Some(batten_ambient::clock::real::wall() - std::time::Duration::from_secs(600));
        let pass = super::collect(&request);
        drop(lock);
        assert!(
            compiling.exists(),
            "the held profile's graph unit stood: {pass:?}"
        );
        // NOR DOES A UNIT OUTSIDE THE GRAPH GO (#1276, 11 Dec): cargo rewrites
        // an old unit's fingerprint as its build reaches it, so "outside the
        // graph" is only "not reached yet".
        assert!(stale.exists(), "the unit outside the graph stood: {pass:?}");
    }

    /// BELOW THE FLOOR, NOTHING GOES PAST A HELD LOCK (#1276, 11 Dec). A unit
    /// cargo is compiling has no fingerprint document yet, so it is outside
    /// every graph: the `f5d5e5a` lap's pass took
    /// `lap-target/debug/build/tiktoken-rs/bbeea1156614d123` while rustc wrote
    /// it. And an old unit is only one the build has not reached yet: under
    /// `03a9e33`'s "untouched since the build started", the `ae42ca7` lap's
    /// passes took `build/typenum/ad2b7ce9a9383c6e` and the checkout's
    /// `build/batten/*` units, and cargo failed writing their
    /// `fingerprint/invoked.timestamp` (`test:cargo`, `test:traced`, clippy:
    /// 101). No clock tells a unit a live build will read from one it will
    /// not; the lock does.
    ///
    /// Fails by: any unit of a held profile taken, fresh or old.
    #[test]
    fn below_the_floor_nothing_goes_past_a_held_lock() {
        let tree = scratch("writing-held-below-min");
        let writing = unit(
            &tree.join("debug"),
            "www",
            "aaaaaaaaaaaaaaaa",
            5,
            "libwww-aaaaaaaaaaaaaaaa.rlib",
            4096,
        );
        let stale = unit(
            &tree.join("debug"),
            "sss",
            "bbbbbbbbbbbbbbbb",
            7200,
            "libsss-bbbbbbbbbbbbbbbb.rlib",
            4096,
        );
        let lock = std::fs::File::create(tree.join("debug/.cargo-lock")).expect("create the lock");
        lock.try_lock().expect("hold the build lock");
        let trees = vec![tree];
        let mut request = ask(&trees, &[], u64::MAX);
        request.below_min = true;
        request.live_since =
            Some(batten_ambient::clock::real::wall() - std::time::Duration::from_secs(600));
        let pass = super::collect(&request);
        drop(lock);
        assert!(writing.exists(), "the unit being written stood: {pass:?}");
        assert!(
            stale.exists(),
            "the old unit the build has not reached yet stood: {pass:?}"
        );
    }

    /// BELOW THE FLOOR, A FOREIGN TREE'S WARM GRAPH YIELDS AND THE PASS'S OWN
    /// STAYS (#1276, 11 Dec): run for a lap, the `18c542b` lap's passes each
    /// skipped `graph 2037` down to the floor stop because the checkout's
    /// recently built graph counted as warm, and 5,662 MB went once the builds
    /// ended. Another worktree's graph goes; the pass's own keeps CLOUD-2789.
    ///
    /// Fails by: a foreign tree's recent graph kept below the floor, or the
    /// pass's own recent graph taken.
    #[test]
    fn below_the_floor_a_foreign_trees_warm_graph_yields_and_its_own_stays() {
        let root = scratch("graph-foreign-below-min");
        let (own, other) = (root.join("lap"), root.join("checkout"));
        let mut units = Vec::new();
        for (tree, name, hash) in [
            (&own, "ooo", "8888888888888888"),
            (&other, "fff", "9999999999999999"),
        ] {
            units.push(graph_unit(&tree.join("debug"), name, hash, 60));
            aged(
                &tree
                    .join("debug/.fingerprint")
                    .join(format!("{name}-{hash}"))
                    .join(format!("lib-{name}.json")),
                60,
                70,
            );
        }
        let trees = vec![own, other.clone()];
        let foreign = vec![other];
        let mut request = ask(&trees, &[], u64::MAX);
        request.below_min = true;
        request.foreign = &foreign;
        request.live_since =
            Some(batten_ambient::clock::real::wall() - std::time::Duration::from_secs(600));
        let pass = super::collect(&request);
        assert!(
            units[0].exists(),
            "the pass's own warm graph stood: {pass:?}"
        );
        assert!(!units[1].exists(), "the foreign warm graph went: {pass:?}");
    }

    /// BELOW THE FLOOR, A HELD PROFILE'S INCREMENTAL CACHE STANDS (10 Dec, lap on
    /// `f46c3d7`): `incremental/batten-…` went past the held lock while rustc
    /// wrote its session there, and `test:traced:lib` failed copying a `.dwo`.
    /// With the lock free, the same cache goes.
    ///
    /// Fails by: an incremental cache taken past a held `.cargo-lock`, or one
    /// kept with the lock free.
    #[test]
    fn below_the_floor_a_held_profiles_incremental_cache_stands() {
        let tree = scratch("cache-held-below-min");
        let _stale = unit(
            &tree.join("debug"),
            "fff",
            "6666666666666666",
            7200,
            "libfff-6666666666666666.rlib",
            4096,
        );
        let cache = tree.join("debug/incremental/eee-1ug2nq7oosdrr");
        let session = cache.join("s-hoynlr1wxk").join("query-cache.bin");
        std::fs::create_dir_all(session.parent().expect("a session dir"))
            .expect("make the session");
        std::fs::write(&session, vec![0u8; 4096]).expect("write the session");
        aged(&session, 7200, 7210);
        let trees = vec![tree.clone()];
        let pass = |held: bool| {
            let lock =
                std::fs::File::create(tree.join("debug/.cargo-lock")).expect("create the lock");
            if held {
                lock.try_lock().expect("hold the build lock");
            }
            let mut request = ask(&trees, &[], u64::MAX);
            request.below_min = true;
            request.live_since =
                Some(batten_ambient::clock::real::wall() - std::time::Duration::from_secs(600));
            let pass = super::collect(&request);
            drop(lock);
            pass
        };
        let held = pass(true);
        assert!(cache.exists(), "the held profile's cache stood: {held:?}");
        let free = pass(false);
        assert!(
            !cache.exists(),
            "with the lock free the cache went: {free:?}"
        );
        assert!(
            free.held.taken.contains(&cache),
            "the pass names the unit it took: {free:?}"
        );
    }

    /// A KILLED RUN'S EXTRACTION IS REAPED (plan G2/D3), and nothing else in
    /// the temp directory is touched.
    ///
    /// Fails by: an extraction left standing, or a neighbour removed.
    #[test]
    fn a_killed_runs_extraction_is_reaped_and_nothing_else() {
        let tmp = scratch("reap-extractions");
        let left = tmp.join("nextest-archive-81CrMv");
        std::fs::create_dir_all(left.join("target")).expect("make the extraction");
        let other = tmp.join("batten-git-tests");
        std::fs::create_dir_all(&other).expect("make a neighbour");
        assert_eq!(super::reap_extractions(&tmp), vec![left.clone()]);
        assert!(!left.exists());
        assert!(other.exists(), "a neighbour stands");
    }

    /// AT OR ABOVE THE MINIMUM THE GRAPH STILL STANDS (CLOUD-2789, kept by
    /// CLOUD-3018): only a pass below the minimum lifts the rule.
    ///
    /// Fails by: the `below_min` condition dropped, so a pass above the
    /// minimum recompiles the next build.
    #[test]
    fn above_the_minimum_the_graph_still_stands() {
        let tree = scratch("graph-above-min");
        let old = graph_unit(&tree.join("old"), "eee", "5555555555555555", 7200);
        let new = graph_unit(&tree.join("new"), "fff", "6666666666666666", 60);
        let trees = vec![tree];
        let pass = super::collect(&ask(&trees, &[], 1));
        assert!(old.exists() && new.exists(), "{pass:?}");
        assert_eq!(pass.removed, 0, "{pass:?}");
    }

    /// A PASS TAKES ONLY WHAT IS DECLARED (CLOUD-3129): over a cargo tree whose
    /// units are all dead, a request naming no cargo class removes none, and a
    /// `newest-n` class over a non-cargo layout takes all but its newest.
    ///
    /// Fails by: the cargo walk run whatever `classes` says, or a path class
    /// read as nothing, or its newest match taken.
    #[test]
    fn a_pass_takes_only_the_declared_classes() {
        let tree = scratch("declared-classes");
        let stale = unit(
            &tree.join("debug"),
            "aaa",
            "1111111111111111",
            7200,
            "libaaa.rlib",
            4096,
        );
        let trees = vec![tree.clone()];
        let mut undeclared = ask(&trees, &[], u64::MAX);
        undeclared.classes = &[];
        let pass = super::collect(&undeclared);
        assert!(stale.exists(), "{pass:?}");
        assert_eq!(pass.removed, 0, "{pass:?}");

        let repo = scratch("declared-node");
        let builds = repo.join("dist");
        for (name, age) in [("a", 300), ("b", 200), ("c", 100)] {
            let build = builds.join(name);
            std::fs::create_dir_all(&build).expect("make the build");
            let file = build.join("out.js");
            std::fs::write(&file, vec![0_u8; 4096]).expect("write the output");
            aged(&file, age, age);
            aged(&build, age, age);
        }
        let classes = [crate::config_model::PruneClass::of(
            crate::config_model::PruneReader::NewestN,
            Some(String::from("dist/*")),
            Some(1),
        )];
        let none: Vec<PathBuf> = Vec::new();
        let mut declared = ask(&none, &[], u64::MAX);
        declared.classes = &classes;
        declared.repo = Some(&repo);
        let pass = super::collect(&declared);
        assert!(builds.join("c").exists(), "the newest is live: {pass:?}");
        assert!(
            !builds.join("a").exists() && !builds.join("b").exists(),
            "{pass:?}"
        );
    }

    /// THE SUITE ARCHIVE STORE IS UNDER THE RUN'S STATE ROOT (26 Dec,
    /// CLOUD-2904): a pass sweeps the archives its own run wrote.
    ///
    /// Fails by: `archive_store_at` reading the process's state root (or the
    /// process slot) instead of the environment it is handed — the pass then
    /// sweeps another run's archives and leaves its own.
    #[test]
    fn the_archive_store_is_under_the_runs_state_root() {
        let repo = scratch("archive-store-state-root");
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let store_under = |env: &batten_ambient::host::HostEnv| super::archive_store_at(env, &repo);
        let store = store_under(&run).unwrap();
        assert!(
            store.starts_with("/run/data"),
            "the store is under the run's state root: {}",
            store.display()
        );
    }

    /// Every suite archive the store holds is a unit of a pass, the newest
    /// [`super::ARCHIVES_KEPT`] kept, with no class declared for them.
    ///
    /// Fails by: the store left out of the sweep (sixteen archives, 2.4 GB,
    /// that no pass could see), or a recent build's archive not kept.
    #[test]
    fn the_suite_archive_store_is_swept_but_its_newest() {
        let repo = scratch("archive-store");
        crate::gitwrite::init_on_main(&repo).expect("make the repository");
        let store = super::archive_store_at(&batten_ambient::host::HostEnv::default(), &repo)
            .expect("the state directory");
        let now = batten_ambient::clock::real::wall();
        for (name, age) in [("old", 300), ("mid", 200), ("new", 100)] {
            let dir = store.join(name);
            std::fs::create_dir_all(&dir).expect("make the archive");
            std::fs::File::open(&dir)
                .and_then(|file| file.set_modified(now - std::time::Duration::from_secs(age)))
                .expect("date the archive");
        }
        let units = super::candidates(
            &batten_ambient::host::HostEnv::default(),
            &[],
            (None, &[], Some(&repo)),
            None,
        );
        let kept: Vec<bool> = ["old", "mid", "new"]
            .iter()
            .map(|name| {
                units
                    .iter()
                    .find(|unit| unit.fingerprint == store.join(name))
                    .map(|unit| unit.kept)
                    .expect("the archive is a unit")
            })
            .collect();
        assert_eq!(kept, [false, true, true]);
    }

    /// `pid-owner` keeps a match while its pid runs; a name that is no pid is
    /// no unit at all.
    ///
    /// Fails by: liveness inverted, or a non-pid name collected.
    #[test]
    fn a_pid_owned_match_lives_with_its_process() {
        let repo = scratch("pid-owner");
        for name in ["10", "11", "keep"] {
            std::fs::create_dir_all(repo.join("runs").join(name)).expect("make the run");
        }
        let class = crate::config_model::PruneClass::of(
            crate::config_model::PruneReader::PidOwner,
            Some(String::from("runs/*")),
            None,
        );
        let mut units: Vec<(String, bool)> =
            super::path_units(&repo, "runs/*", &class, &|pid| pid == 11)
                .into_iter()
                .filter_map(|unit| {
                    Some((
                        unit.fingerprint.file_name()?.to_str()?.to_owned(),
                        unit.kept,
                    ))
                })
                .collect();
        units.sort();
        assert_eq!(
            units,
            vec![(String::from("10"), false), (String::from("11"), true)]
        );
    }

    /// A STOPPED PASS IS ONE THAT FELL SHORT (CLOUD-2789): a pass whose stop
    /// flag is set but that needed nothing more reports `disk-collected`, and
    /// one that still needed bytes reports `disk-stopped`.
    ///
    /// Fails by: `stopped` set on a pass that met its need, or never set.
    #[test]
    fn a_pass_stopped_short_of_its_need_says_so() {
        let tree = scratch("stopped-short");
        let trees = vec![tree];
        let flag = batten_ambient::lock_wait::Stop::new().expect("a stop");
        flag.raise();
        let mut met = ask(&trees, &[], 0);
        met.stop = Some(&flag);
        assert!(
            !super::collect(&met).held.stopped,
            "a met need is not stopped"
        );
        let mut short = ask(&trees, &[], 1);
        short.stop = Some(&flag);
        assert!(
            super::collect(&short).held.stopped,
            "a short pass is stopped"
        );
    }

    /// A `[prune]` table rooted at `target`, with the band `band`.
    fn band(band: Option<(u64, u64)>) -> crate::config_model::Prune {
        crate::config_model::Prune {
            root: "target".to_owned(),
            keep: 2,
            warm: None,
            cold: None,
            regrowable: None,
            min_free_mb: band.map(|(min, _)| min),
            max_free_mb: band.map(|(_, max)| max),
            caches: Vec::new(),
            classes: CARGO.to_vec(),
        }
    }

    /// Fails by: a lap-record line dropped, blanked, or spelled otherwise.
    #[test]
    fn a_collection_records_every_line() {
        let done = super::Collected {
            freed_bytes: 3 * 1024 * 1024 + 5,
            units: 4,
            free_after_mb: 900,
            wall_ms: 12,
            held: super::Held {
                locks: vec![PathBuf::from("/t/debug/.cargo-lock")],
                live: true,
                stopped: false,
                skipped: super::Skips {
                    held: 2,
                    kept: 0,
                    live: 1,
                    graph: 3,
                },
                taken: vec![PathBuf::from("/t/debug/.fingerprint/a-1")],
            },
        };
        assert_eq!(
            done.lines(),
            vec![
                "disk-collected 3 4 900".to_owned(),
                "disk-unlink-ms 12".to_owned(),
                format!("disk-held {}", Path::new("/t/debug/.cargo-lock").display()),
                "disk-skipped held 2".to_owned(),
                "disk-skipped live 1".to_owned(),
                "disk-skipped graph 3".to_owned(),
                "disk-live".to_owned(),
                format!(
                    "disk-took {}",
                    Path::new("/t/debug/.fingerprint/a-1").display()
                ),
            ]
        );
    }

    /// Fails by: a trace line blanked, or a value other than exactly `1` read as
    /// asking for it.
    #[test]
    fn a_trace_is_asked_for_by_exactly_one() {
        assert_eq!(super::trace_line("disk-pass", &[1, 22]), "disk-pass 1 22");
        assert_eq!(super::trace_line("disk-sample", &[]), "disk-sample");
        let asks = |value: &str| super::asks_trace(Some(std::ffi::OsStr::new(value)));
        assert!(asks("1"));
        assert!(!asks("0"));
        assert!(!asks("11"));
        assert!(!super::asks_trace(None));
    }

    /// A collection's settings are the RUN'S (CLOUD-2904 AU30): the trace and
    /// the target its own build lives in, stated only on the run's
    /// environment, are what [`Settings::of`] hands every pass; a run stating
    /// neither asks for no trace and names no target.
    /// Fails by: either read from the process's environment.
    #[test]
    fn a_collections_settings_are_the_runs() {
        let of = |env: batten_ambient::host::HostEnv| {
            Settings::of(&crate::run_cache::ParseCache::off().with_host_env(env))
        };
        let stated = of(batten_ambient::host::HostEnv::default()
            .set("BATTEN_DISK_TRACE", "1")
            .set("CARGO_TARGET_DIR", "/au30/target"));
        assert!(stated.trace, "the run's trace");
        assert_eq!(
            stated.target.as_deref(),
            Some(std::ffi::OsStr::new("/au30/target"))
        );
        let unstated = of(batten_ambient::host::HostEnv::default()
            .unset("BATTEN_DISK_TRACE")
            .unset("CARGO_TARGET_DIR"));
        assert!(!unstated.trace, "no trace the run did not ask for");
        assert_eq!(unstated.target, None);
    }

    /// Fails by: a process with a path, or with no name, kept by name.
    #[test]
    fn only_a_pathless_named_process_is_kept_by_name() {
        let process = |exe: Option<&str>, name: &str| Process {
            exe: exe.map(PathBuf::from),
            name: name.to_owned(),
            started: at(1),
        };
        let table = vec![
            process(None, "cargo-nextest"),
            process(Some("/usr/bin/rustc"), "rustc"),
            process(None, ""),
        ];
        assert_eq!(
            super::kept_by_name(table).collect::<Vec<_>>(),
            vec![Kept::Named("cargo-nextest".to_owned())]
        );
    }

    /// CLOUD-2366: group 0 is no group `exec` signals, even with a member in it.
    /// Fails by: a pgid of `0` admitted.
    #[test]
    fn a_record_of_group_zero_is_never_orphaned() {
        let member = [stat_line("44", 0, 100)];
        assert!(proc_stat::orphaned(
            &member,
            0,
            43,
            1_700_000_000,
            100,
            1_700_000_100
        ));
        assert!(!super::orphaned_in(
            &member,
            "0",
            "43",
            1_700_000_000,
            100,
            1_700_000_100
        ));
    }

    /// Fails by: an existing file given no identity, or a file kept that only
    /// shares a directory with the kept one.
    #[test]
    fn a_kept_file_is_kept_by_every_name_and_no_other_file() {
        let dir = scratch("identity");
        let (engine, other, alias) = (dir.join("engine"), dir.join("other"), dir.join("alias"));
        std::fs::write(&engine, b"engine").expect("write");
        std::fs::write(&other, b"other").expect("write");
        std::fs::hard_link(&engine, &alias).expect("link");
        let kept = super::kept(&[engine.clone(), dir.join("absent")]);
        let identified = cfg!(any(unix, windows));
        assert_eq!(kept.len(), usize::from(identified), "{kept:?}");
        assert_eq!(super::is_kept(&engine, &kept), identified);
        assert_eq!(super::is_kept(&alias, &kept), identified);
        assert!(!super::is_kept(&other, &kept));
    }

    /// Fails by: a link count or allocation read as a constant, or a removal
    /// counted as freeing nothing, one byte, or a name that is not the last.
    #[test]
    fn a_removal_counts_a_files_blocks_once_its_last_name_goes() {
        let dir = scratch("remove-counted");
        let file = dir.join("file");
        std::fs::write(&file, vec![7_u8; 8192]).expect("write");
        let meta = std::fs::symlink_metadata(&file).expect("stat");
        let (links, bytes) = super::allocation(&file, &meta);
        assert_eq!(links, 1);
        assert!(bytes >= 8192, "{bytes}");
        let alias = dir.join("alias");
        std::fs::hard_link(&file, &alias).expect("link");
        let meta = std::fs::symlink_metadata(&file).expect("stat");
        assert_eq!(super::allocation(&file, &meta).0, 2);
        assert_eq!(
            super::remove_counted(&alias),
            0,
            "a name that is not the last"
        );
        assert!(!alias.exists());
        assert_eq!(super::remove_counted(&file), bytes, "the last name");
        assert!(!file.exists());
        let tree = dir.join("tree");
        std::fs::create_dir_all(tree.join("inner")).expect("mkdir");
        std::fs::write(tree.join("inner/one"), vec![7_u8; 8192]).expect("write");
        let one = allocated(&tree.join("inner/one"));
        assert_eq!(super::remove_counted(&tree), one, "a tree is its files");
        assert!(!tree.exists());
        assert_eq!(super::remove_counted(&tree), 0, "nothing left to remove");
    }

    /// Fails by: a profile's units dropped, or only the units under a whole
    /// ranked one by one.
    #[test]
    fn a_profiles_units_are_ranked_unless_taken_whole() {
        let tree = scratch("units-in").join("target");
        let profile = tree.join("debug");
        let artifact = unit(
            &profile,
            "alpha",
            "1111111111111111",
            60,
            "libalpha-1111111111111111.rlib",
            8,
        );
        let fingerprints = vec![profile.join(".fingerprint")];
        let units = super::units_in(&tree, fingerprints.clone(), &[]);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].artifacts, vec![artifact]);
        assert_eq!(
            units[0].fingerprint,
            profile.join(".fingerprint/alpha-1111111111111111")
        );
        assert!(
            super::units_in(&tree, fingerprints, std::slice::from_ref(&tree)).is_empty(),
            "a fingerprint under a whole is not its own unit"
        );
    }

    /// Fails by: a whole named where the tree has no scratch and no staged copy.
    #[test]
    fn a_tree_with_no_scratch_has_no_wholes() {
        let tree = scratch("wholes-in").join("target");
        std::fs::create_dir_all(&tree).expect("mkdir");
        assert!(super::wholes_in(&tree, &[]).is_empty());
        std::fs::create_dir_all(tree.join("tmp")).expect("mkdir");
        assert_eq!(super::wholes_in(&tree, &[]), vec![tree.join("tmp")]);
    }

    /// Fails by: a wait reported finished with no build lock to wait on.
    #[test]
    fn only_a_build_lock_is_awaited() {
        assert!(!super::await_builds(&[]));
        let dir = scratch("await-builds");
        let collector = dir.join("target");
        std::fs::create_dir_all(&collector).expect("mkdir");
        assert!(!super::await_builds(&[collector]));
        let free = dir.join(".cargo-lock");
        std::fs::write(&free, b"").expect("write");
        assert!(super::await_builds(&[free]));
    }

    /// A pass counts each reason it passed a unit over apart (CLOUD-2782): two
    /// units under one held profile and one kept unit read as two `held` and
    /// one `kept`, and nothing under `live` or `graph`.
    ///
    /// Fails by: one reason's count added into another's, or a reason's
    /// count dropped on the way from the pass to [`Held`].
    #[test]
    fn a_pass_counts_each_skip_reason_apart() {
        let tree = scratch("pass-skips").join("target");
        let debug = tree.join("debug");
        let engine = unit(
            &debug,
            "engine",
            "2222222222222222",
            3600,
            "libengine-2222222222222222.rlib",
            4096,
        );
        let held = tree.join("held");
        for (name, hash) in [("busy", "3333333333333333"), ("idle", "4444444444444444")] {
            unit(
                &held,
                name,
                hash,
                1800,
                &format!("lib{name}-{hash}.rlib"),
                4096,
            );
        }
        let lock = std::fs::File::create(held.join(".cargo-lock")).expect("create the lock");
        lock.try_lock().expect("hold the build lock");
        let kept = super::kept(std::slice::from_ref(&engine));
        let trees = [tree.clone()];
        let (pass, _) = super::pass_of(&ask(&trees, &kept, u64::MAX));
        drop(lock);
        let kept_count = usize::from(cfg!(any(unix, windows)));
        assert_eq!(
            pass.held.skipped,
            super::Skips {
                held: 2,
                kept: kept_count,
                live: 0,
                graph: 0,
            }
        );
    }

    /// Fails by: a pass's counts, freed bytes or trace misreported, or either
    /// stop (bytes freed) read the wrong way round. Superseded generation, the
    /// oldest live unit, a kept unit and a held profile, asked for everything.
    #[test]
    fn a_pass_counts_what_it_took_and_what_it_passed_over() {
        let tree = scratch("pass-counts").join("target");
        let debug = tree.join("debug");
        let deps = debug.join("deps");
        std::fs::create_dir_all(&deps).expect("mkdir");
        // An artifact no fingerprint names: the superseded pass's.
        let unreachable = deps.join("libgone-aaaaaaaaaaaa.rlib");
        std::fs::write(&unreachable, b"artifact").expect("write");
        aged(&unreachable, 60, 60);
        let old = unit(
            &debug,
            "old",
            "1111111111111111",
            7200,
            "libold-1111111111111111.rlib",
            4096,
        );
        let engine = unit(
            &debug,
            "engine",
            "2222222222222222",
            3600,
            "libengine-2222222222222222.rlib",
            4096,
        );
        let held = tree.join("held");
        let busy = unit(
            &held,
            "busy",
            "3333333333333333",
            1800,
            "libbusy-3333333333333333.rlib",
            4096,
        );
        let lock = std::fs::File::create(held.join(".cargo-lock")).expect("create the lock");
        lock.try_lock().expect("hold the build lock");
        let stamp = debug.join(".fingerprint/old-1111111111111111/lib-old");
        let expected = 8 + allocated(&stamp) + allocated(&old);
        let kept = super::kept(std::slice::from_ref(&engine));
        let trees = [tree.clone()];
        let (pass, traced) = super::pass_of(&ask(&trees, &kept, u64::MAX));
        drop(lock);
        assert!(!unreachable.exists(), "superseded");
        assert!(!old.exists(), "the oldest live unit");
        assert!(busy.exists(), "held");
        let kept_count = if cfg!(any(unix, windows)) {
            assert!(engine.exists(), "kept");
            1
        } else {
            0
        };
        assert_eq!(pass.removed, 3 - kept_count);
        assert_eq!(
            pass.held,
            super::Held {
                locks: vec![held.join(".cargo-lock")],
                live: false,
                stopped: false,
                skipped: super::Skips {
                    held: 1,
                    kept: kept_count,
                    live: 0,
                    graph: 0,
                },
                taken: pass.held.taken.clone(),
            }
        );
        assert!(
            pass.held.taken.len() <= pass.removed,
            "every unit taken is named; superseded files are counted only"
        );
        if kept_count == 1 {
            assert_eq!(pass.freed_bytes, expected);
        }
        assert_eq!(
            traced,
            format!(
                "disk-pass 1 3 1 {kept_count} 0 {} {}",
                pass.removed,
                u64::MAX / (1024 * 1024)
            )
        );

        // Asked for nothing, a pass takes nothing, superseded or live.
        let tree = scratch("pass-nothing").join("target");
        let deps = tree.join("debug/deps");
        std::fs::create_dir_all(&deps).expect("mkdir");
        let unreachable = deps.join("libgone-aaaaaaaaaaaa.rlib");
        std::fs::write(&unreachable, b"artifact").expect("write");
        aged(&unreachable, 60, 60);
        let idle = unit(
            &tree.join("debug"),
            "idle",
            "4444444444444444",
            7200,
            "libidle-4444444444444444.rlib",
            4096,
        );
        let trees = [tree.clone()];
        let (pass, _) = super::pass_of(&ask(&trees, &[], 0));
        assert_eq!(pass.removed, 0);
        assert!(unreachable.exists());
        assert!(idle.exists());
    }

    /// Fails by: a killed step's swept trace subtracted from the bytes freed
    /// rather than added. The fixture repository's git directory is HANDED to
    /// the pass, as `collect_toward_max_in` hands its repository's (CLOUD-2789).
    #[test]
    fn a_swept_trace_counts_toward_the_bytes_freed() {
        let repo = scratch("pass-trace").join("repo");
        std::fs::create_dir_all(&repo).expect("mkdir");
        std::fs::write(repo.join("f"), b"f").expect("write");
        crate::gitwrite::commit_paths(&repo, &["f".to_owned()], "fixture").expect("commit");
        let git_dir = crate::git::git_dir(&batten_ambient::host::HostEnv::default(), &repo)
            .expect("the fixture's git dir");
        std::fs::write(git_dir.join("batten-step-trace-killed.trace"), b"orphaned")
            .expect("write the trace");
        let mut request = ask(&[], &[], u64::MAX);
        request.traces = Some(&git_dir);
        let (pass, _) = super::pass_of(&request);
        assert_eq!((pass.removed, pass.freed_bytes), (1, 8));
    }

    /// Fails by: the deadline read the wrong way round. Time is the input here:
    /// a deadline an hour off stops nothing, one already reached stops all.
    #[test]
    fn a_pass_stops_at_a_reached_deadline_only() {
        fn removed(case: &str, moved: Duration) -> usize {
            let tree = scratch(case).join("target");
            unit(
                &tree.join("debug"),
                "due",
                "5555555555555555",
                3600,
                "libdue-5555555555555555.rlib",
                4096,
            );
            let trees = [tree];
            let mut request = ask(&trees, &[], u64::MAX);
            // A FAKE MOVED PAST ITS BOUND, so the pass reads the clock the bound
            // was taken on and never the host's.
            let clock = batten_ambient::clock::Clock::fake_at(SystemTime::UNIX_EPOCH);
            request.deadline = Some(clock.deadline(Duration::from_secs(60)));
            assert!(clock.advance(moved), "a fake moves");
            super::pass_of(&request).0.removed
        }
        assert_eq!(removed("deadline-ahead", Duration::from_secs(59)), 1);
        assert_eq!(removed("deadline-reached", Duration::from_secs(60)), 0);
    }

    /// Fails by: a held unit a live build used not reported as the live build
    /// stopping the pass, or one it did not use reported so.
    #[test]
    fn a_held_unit_reports_a_live_build_only_when_one_used_it() {
        fn live(case: &str, since: fn(SystemTime) -> SystemTime) -> bool {
            let tree = scratch(case).join("target");
            let profile = tree.join("debug");
            unit(
                &profile,
                "busy",
                "6666666666666666",
                1800,
                "libbusy-6666666666666666.rlib",
                4096,
            );
            let lock = std::fs::File::create(profile.join(".cargo-lock")).expect("create");
            lock.try_lock().expect("hold the build lock");
            let trees = [tree];
            let mut request = ask(&trees, &[], u64::MAX);
            request.live_since = Some(since(batten_ambient::clock::real::wall()));
            let (pass, _) = super::pass_of(&request);
            drop(lock);
            assert_eq!(pass.removed, 0, "{case}: held");
            pass.held.live
        }
        assert!(live("held-used", |at| at - Duration::from_secs(7200)));
        assert!(!live("held-unused", |at| at + Duration::from_secs(3600)));
    }

    /// Fails by: an executable a live run may launch collected, or one no live
    /// run used kept.
    #[test]
    fn an_executable_a_live_run_used_is_kept_and_one_it_did_not_is_not() {
        fn removed(case: &str, since: fn(SystemTime) -> SystemTime) -> (usize, bool) {
            let tree = scratch(case).join("target");
            unit(
                &tree.join("debug"),
                "runner",
                "7777777777777777",
                3600,
                "runner-7777777777777777",
                4096,
            );
            let trees = [tree];
            let mut request = ask(&trees, &[], u64::MAX);
            request.live_since = Some(since(batten_ambient::clock::real::wall()));
            let (pass, _) = super::pass_of(&request);
            (pass.removed, pass.held.live)
        }
        assert_eq!(
            removed("run-used", |at| at - Duration::from_secs(7200)),
            (0, true)
        );
        assert_eq!(
            removed("run-unused", |at| at + Duration::from_secs(3600)),
            (1, false)
        );
    }

    /// Fails by: the checkout's build tree not ranked, or a tree named that is
    /// not there.
    #[test]
    fn the_trees_are_the_build_roots_that_exist() {
        let repo = scratch("trees");
        assert!(
            super::trees(
                &batten_ambient::host::HostEnv::default(),
                &repo,
                &band(None)
            )
            .is_empty()
        );
        std::fs::create_dir_all(repo.join("target")).expect("mkdir");
        assert_eq!(
            super::trees(
                &batten_ambient::host::HostEnv::default(),
                &repo,
                &band(None)
            ),
            vec![repo.join("target")]
        );
    }

    /// Fails by: a tree another collector holds not waited for, a wait reported
    /// with nothing held, or one that returns before the holder lets go.
    #[test]
    fn a_tree_another_collector_holds_is_waited_for_until_it_is_released() {
        let tree = scratch("await-collector");
        std::fs::create_dir_all(&tree).expect("mkdir");
        let build = tree.join(".cargo-lock");
        std::fs::write(&build, "").expect("lock file");
        assert!(!super::await_collectors(&[build]));
        assert!(!super::await_collectors(&[]));
        // ANOTHER PROCESS'S HOLD, as a plain `flock` the waiter does not know
        // is its own: a `lock_wait` hold would be refused as re-entry.
        let held = crate::durable::open_handle(&tree).expect("open the tree");
        held.try_lock().expect("first holder");
        let mut holder = Some(held);
        // RELEASED ON THE WAITER'S OWN PARK, the event: no clock decides it.
        let waited = super::await_locks(std::slice::from_ref(&tree), Path::is_dir, &mut || {
            drop(holder.take());
        });
        assert!(holder.is_none(), "the waiter parked on the held tree");
        assert!(waited, "and took it once it was released");
        assert!(
            super::await_collectors(&[tree]),
            "a free tree is taken at once"
        );
    }

    /// THE SWEEP MIRROR IS UNDER THE RUN'S STATE ROOT (26 Dec, CLOUD-2904).
    ///
    /// Fails by: `step_state::mirror_state` placing the mirror under the
    /// process's state root instead of the environment it is handed — the
    /// collector then ranks a tree no run of this repository builds.
    #[test]
    fn the_sweep_mirror_is_under_the_runs_state_root() {
        let repo = scratch("mirror-state-root");
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let mirror_under =
            |env: &batten_ambient::host::HostEnv| crate::step_state::mirror_target(env, &repo);
        let mirror = mirror_under(&run).unwrap();
        assert!(
            mirror.starts_with("/run/data"),
            "the mirror is under the run's state root: {}",
            mirror.display()
        );
    }

    /// Fails by: the schema mirror's build, or its hand-backs' (CLOUD-2904),
    /// left out of the ranking, so a lap's builds fill the volume beside 6 GB
    /// the collector never sees (#1276).
    #[test]
    fn the_schema_mirror_build_is_a_tree_the_collector_ranks() {
        let repo = scratch("trees-mirror");
        let mirror =
            crate::step_state::mirror_target(&batten_ambient::host::HostEnv::default(), &repo)
                .expect("state dir");
        let handback = crate::step_state::handback_mirror_target(
            &batten_ambient::host::HostEnv::default(),
            &repo,
        )
        .expect("state dir");
        std::fs::create_dir_all(&mirror).expect("mkdir");
        std::fs::create_dir_all(&handback).expect("mkdir");
        let trees = super::trees(
            &batten_ambient::host::HostEnv::default(),
            &repo,
            &band(None),
        );
        let _ = std::fs::remove_dir_all(&mirror);
        let _ = std::fs::remove_dir_all(&handback);
        assert_eq!(trees, vec![mirror, handback]);
    }

    /// Fails by: a reading at the minimum collected, or one below it not.
    #[test]
    fn a_collection_runs_only_below_the_minimum() {
        let repo = scratch("pressed");
        let config = band(Some((10, 20)));
        let pressed = |free: u64| {
            // BOUNDED, SO NO MUTANT COPY IN THE SHARED TEMP DIRECTORY IS READ
            // ([`a_collection_frees_toward_max_in_mebibytes`], CLOUD-2789).
            let bound = batten_ambient::clock::Clock::default().deadline(Duration::from_secs(3600));
            super::collect_if_pressed(
                &Settings::default(),
                &repo,
                &config,
                Vec::new,
                &mut || Ok(free),
                Some(bound),
                false,
            )
        };
        assert!(pressed(10).is_none(), "at the minimum");
        assert!(pressed(9).is_some(), "below it");
    }

    /// Fails by: the kept files — a whole process-table scan — read on a call
    /// that the one free-space read already said collects nothing.
    #[test]
    fn a_collection_above_the_minimum_reads_no_process_table() {
        let repo = scratch("unpressed-kept");
        let config = band(Some((10, 20)));
        let asked = std::cell::Cell::new(0_u32);
        let kept = || {
            asked.set(asked.get() + 1);
            Vec::new()
        };
        assert!(
            super::collect_if_pressed(
                &Settings::default(),
                &repo,
                &config,
                kept,
                &mut || Ok(10),
                None,
                false
            )
            .is_none()
        );
        assert_eq!(
            asked.get(),
            0,
            "above the minimum, nothing is kept because nothing is collected"
        );
        let kept = || {
            asked.set(asked.get() + 1);
            Vec::new()
        };
        let _ = super::collect_if_pressed(
            &Settings::default(),
            &repo,
            &config,
            kept,
            &mut || Ok(9),
            None,
            false,
        );
        assert_eq!(asked.get(), 1, "below it, the kept files are read once");
    }

    /// Fails by: the bytes to free misread from the band's MiB. 1 MiB is asked
    /// for, and two 600 KiB units are needed to free it.
    ///
    /// OVER A TEMP DIRECTORY OF ITS OWN (CLOUD-2789). An unbounded pass also
    /// takes every `cargo-mutants-*.tmp` copy in the temp directory whole, and
    /// the suite's temp directory is shared: a stale copy a nested sweep left
    /// there was freed first, met the 1 MiB alone, and the case read one unit
    /// where two were needed, deleting a directory it never made. Its own empty
    /// directory holds no copy, so the arithmetic under test is all the pass
    /// sees — without a deadline read off the clock, which `wall_clock`
    /// refuses in anything an assertion reads.
    ///
    /// Fails by: a pass sweeping a git directory it was not handed — the CWD's,
    /// as it did — or ignoring the one it was (CLOUD-2789, CLOUD-2783).
    #[test]
    fn a_pass_sweeps_only_the_traces_it_is_handed() {
        let git = scratch("traces-handed");
        // `step`'s own spelling of a killed step's trace: no runner holds its
        // lock, so a sweep over `git` takes it.
        let trace = git.join("batten-step-trace-killed.trace");
        std::fs::write(&trace, vec![0_u8; 4096]).expect("write the trace");
        let trees: Vec<PathBuf> = Vec::new();

        let unhanded = super::collect(&ask(&trees, &[], 1));
        assert!(trace.exists(), "a pass handed no git directory sweeps none");
        assert_eq!(unhanded.removed, 0, "nothing else was there to remove");

        let mut handed = ask(&trees, &[], 1);
        handed.traces = Some(&git);
        let swept = super::collect(&handed);
        assert!(
            !trace.exists(),
            "the handed directory's killed trace is swept"
        );
        assert_eq!((swept.removed, swept.freed_bytes), (1, 4096));
    }

    /// DATED BEFORE THE BOX'S EARLIEST LIVE BUILD, NOT BEFORE NOW (CLOUD-2789).
    /// The pass reads the real process table, and a unit read since the earliest
    /// running `cargo` or `rustc` anywhere is live, so a build older than the
    /// fixture's dates would keep one of them.
    ///
    /// AND OVER NO CHECKOUT'S TRACES. Measured twice during `test:cargo`, each
    /// time after a step was killed: the pass swept the CWD's `.git` — the
    /// checkout the suite ran in — met its 1 MiB from that killed step's trace,
    /// and stopped with one removal and both units in place. The scratch repo
    /// has no git directory, so its pass now sweeps none.
    #[test]
    fn a_collection_frees_toward_max_in_mebibytes() {
        let repo = scratch("toward-max");
        let profile = repo.join("target/debug");
        let older = unit(
            &profile,
            "older",
            "8888888888888888",
            before_builds(7200),
            "libolder-8888888888888888.rlib",
            600 * 1024,
        );
        let newer = unit(
            &profile,
            "newer",
            "9999999999999999",
            before_builds(3600),
            "libnewer-9999999999999999.rlib",
            600 * 1024,
        );
        let temp = scratch("toward-max-temp");
        let done = super::collect_toward_max_in(
            &Settings::default(),
            &repo,
            &band(Some((0, 1))),
            &[],
            (0, &mut || Ok(5)),
            (None, false, None),
            &temp,
        )
        .expect("a declared band collects");
        assert_eq!(done.units, 2);
        assert_eq!(done.free_after_mb, 5);
        assert!(!older.exists());
        assert!(!newer.exists());
    }

    /// A PASS'S WALL TIME IS MEASURED ON THE RUN'S CLOCK (CLOUD-2904 AU30): the
    /// free-space read inside the pass moves a fake clock seven seconds, and
    /// the report says so.
    ///
    /// Fails by: the pass measured on the host's monotonic clock, which no case
    /// moves (it reports a few milliseconds).
    #[test]
    fn a_passs_wall_time_is_measured_on_the_runs_clock() {
        let repo = scratch("wall-on-clock");
        unit(
            &repo.join("target/debug"),
            "older",
            "7777777777777777",
            before_builds(7200),
            "libolder-7777777777777777.rlib",
            4096,
        );
        let clock = batten_ambient::clock::Clock::fake_at(
            std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000),
        );
        let settings = Settings {
            clock: clock.clone(),
            ..Settings::default()
        };
        let temp = scratch("wall-on-clock-temp");
        let done = super::collect_toward_max_in(
            &settings,
            &repo,
            &band(Some((0, 1))),
            &[],
            (0, &mut || {
                assert!(clock.advance(Duration::from_secs(7)), "a fake moves");
                Ok(5)
            }),
            (None, false, None),
            &temp,
        )
        .expect("a declared band collects");
        assert!(
            done.wall_ms >= 7_000,
            "the pass's wall time is the run clock's: {} ms",
            done.wall_ms
        );
    }

    /// One cache entry of `bytes` bytes at `path`, last used `age` seconds ago.
    fn entry(path: &Path, age: u64, bytes: usize) {
        std::fs::create_dir_all(path.parent().expect("an entry has a parent"))
            .expect("create the cache dir");
        std::fs::write(path, vec![3_u8; bytes]).expect("write the entry");
        aged(path, age, age);
    }

    /// Fails by: a cargo unit taken while a declared cache still holds an entry,
    /// a newer entry taken before an older one, or the cache emptied past what
    /// the pass needed (CLOUD-2907). The unit is OLDER than every entry, so
    /// least-recently-used order alone would take it first.
    #[test]
    fn a_pass_empties_the_declared_caches_oldest_first_before_any_unit() {
        let tree = scratch("cache-first").join("target");
        let live = unit(
            &tree.join("debug"),
            "live",
            "4444444444444444",
            7200,
            "liblive-4444444444444444.rlib",
            4096,
        );
        let cache = tree.join("sccache");
        let oldest = cache.join("a/b/oldest");
        let newest = cache.join("c/newest");
        entry(&oldest, 600, 4096);
        entry(&newest, 60, 4096);
        let trees = [tree.clone()];
        let caches = [cache.clone()];
        let mut one = ask(&trees, &[], 1);
        one.caches = &caches;
        let (pass, _) = super::pass_of(&one);
        assert!(!oldest.exists(), "the least recently used entry goes first");
        assert!(newest.exists(), "one entry met the need");
        assert!(live.exists(), "no unit goes while a cache entry could");
        assert_eq!(pass.removed, 1);
        let mut every = ask(&trees, &[], u64::MAX);
        every.caches = &caches;
        let (pass, _) = super::pass_of(&every);
        assert!(!newest.exists(), "the cache is emptied");
        assert!(!live.exists(), "then the units are reached");
        assert_eq!(pass.removed, 2);
    }

    /// Fails by: `[prune] caches` read from anywhere but the repository root,
    /// or a declared cache touched while free space is above the band.
    #[test]
    fn the_declared_caches_resolve_under_the_repository_and_wait_for_the_band() {
        let repo = scratch("cache-band");
        let held = repo.join("target/sccache/entry");
        entry(&held, 600, 4096);
        let mut config = band(Some((10, 11)));
        config.caches = vec!["target/sccache".to_owned()];
        assert!(
            super::collect_if_pressed(
                &Settings::default(),
                &repo,
                &config,
                Vec::new,
                &mut || Ok(100),
                None,
                false
            )
            .is_none()
        );
        assert!(held.exists(), "above the band nothing is touched");
        let temp = scratch("cache-band-temp");
        let done = super::collect_toward_max_in(
            &Settings::default(),
            &repo,
            &config,
            &[],
            (10, &mut || Ok(10)),
            (None, false, None),
            &temp,
        )
        .expect("a declared band collects");
        assert!(!held.exists(), "below it the declared cache is reclaimed");
        assert_eq!(done.units, 1);
    }

    /// This very test binary is a running harness under its own profile
    /// directory, so the fixtures it writes are live: a window is answered,
    /// never `None`, which would let a collector take them.
    #[test]
    fn a_running_suite_holds_its_fixtures_live() {
        // A process table names executables on Linux; elsewhere the window is
        // the build's, which this case does not assert.
        if !cfg!(any(target_os = "linux", target_os = "android")) {
            return;
        }
        let exe = std::env::current_exe().unwrap();
        // `deps/<exe>`, or cargo 1.100's `build/<package>/<hash>/out/<exe>`.
        let profile = exe
            .ancestors()
            .find(|dir| {
                dir.file_name()
                    .is_some_and(|name| name == "deps" || name == "build")
            })
            .and_then(Path::parent)
            .unwrap()
            .to_path_buf();
        assert!(
            super::fixtures_since(&[profile]).is_some(),
            "this suite is running"
        );
    }
}
