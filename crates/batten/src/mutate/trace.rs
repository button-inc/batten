//! The one syscall tracer (CLOUD-2784): `strace` on Linux, shared by the
//! mutant schema's reach recorder and `batten step run`'s trace lint.
//!
//! Moved out of `schema.rs` so the two callers cannot drift into two tracers
//! with two argvs. What each KEEPS of a trace is its own rule: the reach
//! recorder gives up on any `.git` read and drops `target/`; the step lint
//! drops the git dir, paths outside the worktree and git-ignored paths. The
//! reading both share is [`touched`].

use std::path::{Path, PathBuf};

/// What a process's tracer offer is decided from ([`Host::tracer`]): the
/// platform, whether a tracer already holds the process, the reach record it
/// runs in, and its `PATH`.
///
/// THE FACTS ARE READ APART FROM THE DECISION (CLOUD-2789), so a case can hand
/// the decision any host: a run under `step run`'s tracer, or a mutants job
/// with no `strace`, could otherwise only ever see `None` from it, and a
/// decision that answered `None` everywhere passed both.
#[derive(Debug, Clone)]
pub struct Host {
    /// Whether this is Linux, the one platform with a tracer here.
    linux: bool,
    /// Whether a tracer already holds the process ([`traced_already`]).
    traced: bool,
    /// The reach record directory the process runs in, if any.
    record: Option<PathBuf>,
    /// The process's `PATH`.
    path: Option<std::ffi::OsString>,
}

impl Host {
    /// This process's own facts.
    #[must_use]
    pub fn here() -> Self {
        Self {
            linux: cfg!(target_os = "linux"),
            traced: traced_already(),
            record: batten_ambient::host::var(super::schema::RECORD)
                .map(std::ffi::OsString::from)
                .map(PathBuf::from),
            path: batten_ambient::host::var("PATH").map(std::ffi::OsString::from),
        }
    }

    /// The syscall tracer a case's file reads are recorded with, where the
    /// host has one: `strace` on Linux. Elsewhere no case is traced, and each
    /// keys on every non-Rust file, which is the sound answer, not a cheaper
    /// one.
    #[must_use]
    pub fn tracer(&self) -> Option<String> {
        if !self.linux {
            return None;
        }
        if refused(self.traced, self.record.as_deref()) {
            return None;
        }
        self.path.as_ref().and_then(|path| {
            std::env::split_paths(path)
                .map(|dir| dir.join("strace"))
                .find(|candidate| candidate.is_file())
                .map(|found| found.to_string_lossy().into_owned())
        })
    }
}

/// The file a case's reach record holds once a process in the case asked for
/// a tracer while the recorder's own held it ([`refused`]).
pub const REFUSED: &str = "tracer-refused";

/// Whether a tracer is refused to a process `traced` already; and when it is
/// and the process runs inside a case the reach recorder traces (`record`,
/// the case's record directory), say so there ([`REFUSED`]).
///
/// THE RECORDER'S TRACE MUST NOT CHANGE THE CASE (U3): a case that traces its
/// own work took its untraced branch under reach and its traced one when
/// judged, so the sites reach recorded for it were not the ones a judging run
/// executes. No second tracer can attach under `-f`, so the recorder runs such
/// a case again untraced, which is the branch judging takes.
pub(crate) fn refused(traced: bool, record: Option<&Path>) -> bool {
    if traced && let Some(record) = record {
        let _ = crate::durable::replace(record.join(REFUSED), "");
    }
    traced
}

/// Whether this process is itself under a tracer, which refuses a second one:
/// a sweep run inside another sweep's reach (the schema's own suite does this)
/// records untraced rather than spawning a tracer that cannot attach.
pub(crate) fn traced_already() -> bool {
    crate::fsio::stream::whole_text("/proc/self/status").is_ok_and(|status| traced_in(&status))
}

/// Whether a `/proc/<pid>/status` text names a tracer: its `TracerPid` is set
/// and is not `0`. Apart from the read so a case can hand it either answer,
/// whether or not the suite itself runs under one (CLOUD-2789).
fn traced_in(status: &str) -> bool {
    status
        .lines()
        .find_map(|line| line.strip_prefix("TracerPid:"))
        .is_some_and(|pid| pid.trim() != "0")
}

/// The tracer's argv around one case: every syscall that names a path, in the
/// case and every process it spawns, with each descriptor printed as the path
/// it resolves to. `--seccomp-bpf` stops the case only at those syscalls.
///
/// `-DDD` RUNS THE TRACER DETACHED, in its own session (which is how a tracer
/// that has already exited is known, [`adopted_tracers`]): the case keeps the
/// pid the recorder spawned it with and leads its own group, as it does
/// untraced. Attached, strace led the group and the case was its child, so a
/// case signalling its own group signalled the tracer, and one asserting it
/// leads its group failed (seven baseline failures, #1276). `-q` rather than
/// `-qq` keeps the case's own exit line, which is how the reader knows the
/// detached tracer finished writing ([`trace_whole`]).
///
/// THE PROCESS TREE AND `fchdir` ARE TRACED TOO (CLOUD-2789), so each pid's
/// working directory is known ([`Cwds`]): every process cargo starts runs
/// `chdir` to its package before it execs, and when one `chdir` anywhere
/// disabled the start directory for every pid, one relative probe
/// (`access("libgcc_s.so.1")`) left every cargo step's trace unreadable, so
/// `cross-check`, `darwin-link`, `semver` and `enforce-tree` never recorded.
pub(crate) fn trace_args(trace: &Path, program: &str, rest: &[String]) -> Vec<String> {
    let mut args: Vec<String> = [
        "-DDD",
        "--seccomp-bpf",
        "-f",
        "-q",
        "-y",
        "-e",
        "trace=%file,openat2,getdents64,fchdir,clone,clone3,fork,vfork",
        "-o",
    ]
    .map(String::from)
    .to_vec();
    args.push(trace.to_string_lossy().into_owned());
    args.push(String::from("--"));
    args.push(program.to_owned());
    args.extend(rest.iter().cloned());
    args
}

/// Every path a whole trace shows touched, absolute and with `.`/`..` folded,
/// or `None` when the trace cannot be read whole: unfinished, a relative path
/// with no directory to resolve it against, or an escape this reader does not
/// decode. Both the path argument of each syscall and the descriptor it
/// returned (`-y`) count, so a probe that found nothing (`ENOENT`) is a touch.
/// What a caller keeps of them is its own rule.
///
/// A RELATIVE PATH WITH NO DIRECTORY ARGUMENT (`stat("c")`, a shell's `test -e
/// c`) resolves against the working directory of the process that named it, as
/// [`Cwds`] reads it: `cwd` for the traced command, then each `chdir` and
/// `fchdir` a pid made, and a forked pid inheriting its parent's at the fork.
/// Where that cannot be known the path is unresolvable, and with `cwd` absent
/// the root's is, the reach recorder's reading.
pub(crate) fn touched(trace: &str, cwd: Option<&Path>) -> Option<Vec<PathBuf>> {
    Some(
        walk(trace, cwd, false)?
            .into_iter()
            .map(|(path, _)| path)
            .collect(),
    )
}

/// How a traced syscall used a path (CLOUD-2786).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// Opened read-only, executed, a link read: the bytes were judged, not
    /// moved.
    Read,
    /// Asked whether it is there, or a directory listed for its names
    /// ([`PROBES`], an `O_DIRECTORY` open): no file's bytes were read
    /// (CLOUD-2835).
    Probe,
    /// Created, truncated, opened for writing, removed or renamed over.
    Write,
}

/// Every path a whole trace shows touched, as [`touched`] reads them, each with
/// how it was used — and, for the two-path syscalls ([`TWO_PATHS`]), the second
/// path too, which [`touched`] does not read: the source of a rename is
/// removed and its destination created, so both are writes.
///
/// A LINE IS A WRITE iff its syscall is in [`WRITES`], is in [`TWO_PATHS`], or
/// is an `open`/`openat`/`openat2` naming `O_WRONLY`, `O_RDWR`, `O_CREAT` or
/// `O_TRUNC`. A call strace split across two lines (`<unfinished ...>` and
/// `<... resumed>`) is read line by line: the half holding the flags marks the
/// path or descriptor that half holds, and an open whose flags sit only in the
/// resumed half wrote through the descriptor that half returns.
pub(crate) fn accesses(trace: &str, cwd: Option<&Path>) -> Option<Vec<(PathBuf, Access)>> {
    walk(trace, cwd, true)
}

/// The syscalls that write the one path they name.
const WRITES: [&str; 7] = [
    "creat", "truncate", "unlink", "unlinkat", "mkdir", "mkdirat", "rmdir",
];

/// The syscalls that name two paths and write both.
const TWO_PATHS: [&str; 7] = [
    "rename",
    "renameat",
    "renameat2",
    "link",
    "linkat",
    "symlink",
    "symlinkat",
];

/// The syscalls whose FIRST quoted argument is a link's content, not a path
/// (CLOUD-2789): `symlink(target, linkpath)` stores `target` as text and never
/// resolves it, so only `linkpath` is touched. Read as a path, gix's capability
/// probe, `symlink("dangling", "<git dir>/__file_link…")`, wrote `dangling`
/// against the prober's working directory, a file in no tree, and refused
/// `test-replay` and `perf-gate` (#1276).
const LINK_CONTENT: [&str; 2] = ["symlink", "symlinkat"];

/// The open flags that make an open a write.
const WRITE_FLAGS: [&str; 4] = ["O_WRONLY", "O_RDWR", "O_CREAT", "O_TRUNC"];

/// The syscalls that ask whether a path is there, or what it is, and read none
/// of its bytes (CLOUD-2835).
const PROBES: [&str; 13] = [
    "getdents64",
    "stat",
    "stat64",
    "lstat",
    "lstat64",
    "newfstatat",
    "fstatat64",
    "statx",
    "statfs",
    "statfs64",
    "access",
    "faccessat",
    "faccessat2",
];

/// The syscall a trace line reports: the word before its `(`, or the name a
/// `<... name resumed>` line carries.
fn syscall(line: &str) -> &str {
    let rest = line
        .split_once(' ')
        .map_or(line, |(_, rest)| rest.trim_start());
    rest.strip_prefix("<... ").map_or_else(
        || rest.split('(').next().unwrap_or_default(),
        |resumed| resumed.split(' ').next().unwrap_or_default(),
    )
}

/// How the syscall on `line` uses the paths it names.
fn access_of(line: &str) -> Access {
    let name = syscall(line);
    let opens = matches!(name, "open" | "openat" | "openat2")
        && WRITE_FLAGS.iter().any(|flag| line.contains(flag));
    if opens || WRITES.contains(&name) || TWO_PATHS.contains(&name) {
        Access::Write
    } else if PROBES.contains(&name)
        || (matches!(name, "open" | "openat" | "openat2") && line.contains("O_DIRECTORY"))
    {
        Access::Probe
    } else {
        Access::Read
    }
}

/// The directory a `getdents64` line lists: the path `-y` prints after its
/// descriptor, `getdents64(3</dir>, ...`.
fn listed_dir(line: &str) -> Option<&str> {
    let (_, args) = line.split_once("getdents64(")?;
    let (_, rest) = args.split_once('<')?;
    let (dir, _) = rest.split_once(">,")?;
    Some(dir)
}

/// The walk [`touched`] and [`accesses`] share; `second` reads the second path
/// of a [`TWO_PATHS`] syscall.
fn walk(trace: &str, cwd: Option<&Path>, second: bool) -> Option<Vec<(PathBuf, Access)>> {
    if !trace_whole(trace) {
        return None;
    }
    let cwds = Cwds::read(trace, cwd);
    let resumed = resumptions(trace);
    let mut out = Vec::new();
    for (index, line) in trace.lines().enumerate() {
        if trace_event(line).is_some() {
            continue;
        }
        let outcome = resumed.get(&index).copied().unwrap_or(line);
        let pid = line.split(' ').next().unwrap_or_default();
        let cwd = cwds.at(pid, index);
        let cwd = cwd.as_deref();
        let access = access_of(line);
        // A LISTED DIRECTORY (CLOUD-2784): `getdents64` names no path, only
        // the descriptor `-y` resolves, `3</dir>`, so the directory is read
        // from there and enters as a probe of its names.
        if syscall(line) == "getdents64" {
            if let Some(dir) = listed_dir(line) {
                out.push((lexical(Path::new(dir)), Access::Probe));
            }
            continue;
        }
        if let Some(resolved) = result_of(line)
            .and_then(|result| result.split_once('<'))
            .and_then(|(_, rest)| rest.strip_suffix('>'))
        {
            out.push((lexical(Path::new(resolved)), access));
        }
        if let Some(open) = line.find('(')
            && !line[..open].contains("<...")
            && let Some(quote) = line[open..].find('"')
        {
            let (argument, after) = quoted_arg(&line[open + quote + 1..])?;
            if library_lookup(&argument, line, outcome) || url_lookup(&argument, line, outcome) {
                continue;
            }
            if !LINK_CONTENT.contains(&syscall(line)) {
                out.push((
                    resolve(&argument, &line[open + 1..open + quote], cwd)?,
                    access,
                ));
            }
            if second
                && TWO_PATHS.contains(&syscall(line))
                && let Some(next) = after.find('"')
            {
                let (argument, _) = quoted_arg(&after[next + 1..])?;
                out.push((resolve(&argument, &after[..next], cwd)?, Access::Write));
            }
        }
    }
    Some(out)
}

/// Whether `line` is a linker or loader looking a shared library up by its
/// bare name (CLOUD-2870): a path argument with no `/` that is a soname
/// (`libgcc_s.so.1`, `libz.so`), named by a read-only `open`/`openat`/`openat2`,
/// or by a probe ([`PROBES`]) that found nothing (`= -1 ENOENT`).
///
/// MEASURED, a link through rustup's `gcc-ld/ld.lld` (`rust-lld`): asked for
/// the input `libgcc_s.so.1`, it first tries the name against its working
/// directory, `access("libgcc_s.so.1", F_OK) = -1 ENOENT`, and the walk read
/// that as a path in the step's tree. A build script links only when it
/// rebuilds, which is why the refusal was intermittent. The runtime loader
/// searches the same way when a search-path entry is the working directory.
///
/// The ARGUMENT names a search, not a file, so it is dropped, and only where
/// dropping it loses nothing: an open that found a file still yields the
/// descriptor `-y` printed for it, so a library really loaded from the tree
/// stays a read, and a probe is dropped only when it found nothing. Never an
/// absolute or slashed path, never a write, never a name that is no soname. A
/// probe strace split across two lines carries its result, and an open any flag
/// past the split, on the resumed half, `outcome` ([`resumptions`]): judged off
/// the first half alone, a cold `lint:clippy` refused on `libgcc_s.so.1`
/// (CLOUD-2789).
fn library_lookup(argument: &str, line: &str, outcome: &str) -> bool {
    let searched = match (access_of(line), access_of(outcome)) {
        (_, Access::Write) | (Access::Write, _) => false,
        (Access::Read, _) => matches!(syscall(line), "open" | "openat" | "openat2"),
        (Access::Probe, _) => {
            PROBES.contains(&syscall(line))
                && result_of(outcome).is_some_and(|result| result.starts_with("-1 ENOENT"))
        }
    };
    searched && !argument.contains('/') && soname(argument)
}

/// Whether `line` is a tool asking whether a URL is a local path, and finding
/// it is not (CLOUD-2789): a path argument spelled `scheme://…` (an RFC 3986
/// scheme, then `://` as written, before the walk folds the `//`), named by a
/// read-only open or a probe ([`PROBES`]) that returned `-1 ENOENT`.
///
/// MEASURED, `cargo deny check` on a cold advisory cache: gix, handed the
/// advisory database's URL to clone, first stats it as a path against the
/// working directory, `newfstatat(AT_FDCWD</repo>,
/// "https://github.com/RustSec/advisory-db.git", …) = -1 ENOENT`, with its
/// `/.git`, `.git/.git` and `.bundle` variants. The walk read those as five
/// files under `https:/` in the step's tree, and `deny` refused on every cold
/// container — CI's every run — and passed warm, where the clone is opened,
/// not looked up.
///
/// The ARGUMENT names a remote, not a file, so it is dropped, and only where
/// dropping it loses nothing: a lookup that found something is kept (a tree
/// really holding `https:/…` reads it), and a write is never dropped.
///
/// A CALL STRACE SPLIT ACROSS TWO LINES is judged on both: the argument sits on
/// the `<unfinished ...>` half and the result, and any flag past the split, on
/// the `<... resumed>` half, `outcome` ([`resumptions`]). Read off the first
/// half alone, three of the five probes of one cold `deny` run still refused.
fn url_lookup(argument: &str, line: &str, outcome: &str) -> bool {
    let missed = access_of(line) != Access::Write
        && access_of(outcome) != Access::Write
        && result_of(outcome).is_some_and(|result| result.starts_with("-1 ENOENT"));
    missed
        && argument.split_once("://").is_some_and(|(scheme, _)| {
            scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

/// Each `<unfinished ...>` line's index, mapped to the same pid's next
/// `<... resumed>` line: the half that carries the call's result.
fn resumptions(trace: &str) -> std::collections::HashMap<usize, &str> {
    let mut pending = std::collections::HashMap::new();
    let mut out = std::collections::HashMap::new();
    for (index, line) in trace.lines().enumerate() {
        let Some((pid, rest)) = line.split_once(' ') else {
            continue;
        };
        let rest = rest.trim_start();
        if rest.starts_with("<... ") {
            if let Some(began) = pending.remove(pid) {
                out.insert(began, line);
            }
        } else if rest.ends_with("<unfinished ...>") {
            pending.insert(pid, index);
        }
    }
    out
}

/// Whether `name` is a shared object's name: a nonempty stem, `.so`, then
/// nothing or a dotted numeric version.
fn soname(name: &str) -> bool {
    name.split_once(".so").is_some_and(|(stem, version)| {
        !stem.is_empty()
            && (version.is_empty()
                || version.strip_prefix('.').is_some_and(|digits| {
                    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
                }))
    })
}

/// Each traced pid's working directory over the trace (CLOUD-2789), read from
/// the lines the tracer writes: the root pid starts in `start`; a pid's own
/// successful `chdir` or `fchdir` moves it; a pid a `clone`, `clone3`, `fork`
/// or `vfork` returned starts where its parent was when that call began.
///
/// A pid none of those account for (a trace written before the process tree
/// was traced) inherits `start` only while no pid in the trace changed
/// directory, the earlier reading; otherwise its directory is unknown. A
/// thread sharing its parent's directory (`CLONE_FS`) and moving it later is
/// not followed, a stated gap: the processes a step starts move their own.
struct Cwds {
    /// The traced command's pid.
    root: String,
    start: Option<PathBuf>,
    /// Each forked pid's parent and the line its fork began on.
    parent: std::collections::HashMap<String, (String, usize)>,
    /// Each pid's directory changes, in order: the line and the target, a
    /// `chdir` argument as written or an `fchdir` descriptor's path.
    moves: std::collections::HashMap<String, Vec<(usize, String)>>,
    /// Each link of a walk resolved so far, with the levels it took below
    /// it ([`Cwds::chain`]).
    kept: std::cell::RefCell<std::collections::HashMap<(String, usize), (PathBuf, usize)>>,
}

impl Cwds {
    /// The working directories `trace` shows, the root starting in `start`.
    fn read(trace: &str, start: Option<&Path>) -> Self {
        let mut cwds = Cwds {
            root: trace
                .lines()
                .next()
                .and_then(|line| line.split(' ').next())
                .unwrap_or_default()
                .to_owned(),
            start: start.map(Path::to_path_buf),
            parent: std::collections::HashMap::new(),
            moves: std::collections::HashMap::new(),
            kept: std::cell::RefCell::default(),
        };
        // A CALL SPLIT ACROSS TWO LINES begins on the first: its argument (a
        // `chdir` target) or its start (a fork) is held until the resumed half
        // says it succeeded.
        let mut pending: std::collections::HashMap<&str, (usize, Option<String>)> =
            std::collections::HashMap::new();
        for (index, line) in trace.lines().enumerate() {
            let Some((pid, rest)) = line.split_once(' ') else {
                continue;
            };
            let rest = rest.trim_start();
            let name = syscall(line);
            let (began, target) = if rest.starts_with("<... ") {
                match pending.remove(pid) {
                    Some(held) => held,
                    None => continue,
                }
            } else {
                let target = match name {
                    "chdir" => rest
                        .split_once('"')
                        .and_then(|(_, arg)| quoted_arg(arg))
                        .map(|(arg, _)| arg),
                    "fchdir" => rest
                        .split_once('<')
                        .and_then(|(_, fd)| fd.split_once(">)"))
                        .map(|(path, _)| path.to_owned()),
                    _ => None,
                };
                if rest.ends_with("<unfinished ...>") {
                    if matches!(
                        name,
                        "chdir" | "fchdir" | "clone" | "clone3" | "fork" | "vfork"
                    ) {
                        pending.insert(pid, (index, target));
                    }
                    continue;
                }
                (index, target)
            };
            let Some(result) = result_of(line) else {
                continue;
            };
            let result = result.split_whitespace().next().unwrap_or_default();
            match name {
                "chdir" | "fchdir" if result == "0" => {
                    if let Some(target) = target {
                        cwds.moves
                            .entry(pid.to_owned())
                            .or_default()
                            .push((began, target));
                    }
                }
                "clone" | "clone3" | "fork" | "vfork"
                    if result.parse::<u32>().is_ok_and(|child| child > 0) =>
                {
                    cwds.parent
                        .insert(result.to_owned(), (pid.to_owned(), began));
                }
                _ => {}
            }
        }
        cwds
    }

    /// `pid`'s working directory as of line `index`, or `None` where unknown.
    ///
    /// NORMALIZED ONCE, AT THE END (CLOUD-2904): a lexical normalization over
    /// an absolute base composes, so the walk joins raw and this normalizes
    /// the whole; normalized at each level, a chain of n relative moves cost
    /// n normalizations of a path n deep, on every line that asked.
    fn at(&self, pid: &str, index: usize) -> Option<PathBuf> {
        self.walk_back(pid, index, 0).map(|path| lexical(&path))
    }

    fn walk_back(&self, pid: &str, index: usize, depth: usize) -> Option<PathBuf> {
        self.chain(pid, index, depth).map(|(path, _)| path)
    }

    /// [`Cwds::walk_back`] with the levels the walk took below this one.
    ///
    /// EACH LINK RESOLVED ONCE (CLOUD-2904): every line's directory walked the
    /// whole chain of relative moves again, quadratic in its length. A link's
    /// answer is kept with the levels it took, and read back only where the
    /// depth it is reached at plus those levels stays inside the bound, so
    /// the bound answers exactly as it did unkept.
    fn chain(&self, pid: &str, index: usize, depth: usize) -> Option<(PathBuf, usize)> {
        // A cycle needs a reused pid; a bound answers it as unknown.
        if depth > 256 {
            return None;
        }
        let key = (pid.to_owned(), index);
        if let Some((path, below)) = self.kept.borrow().get(&key) {
            return (depth + below <= 256).then(|| (path.clone(), *below));
        }
        // THE LAST MOVE BEFORE `index` BY BINARY SEARCH (CLOUD-2904): a pid's
        // moves are pushed in line order, and a linear scan back made a chain
        // of n relative moves quadratic, 144 ms for this module's bound case.
        let answer = if let Some((at, target)) = self.moves.get(pid).and_then(|moves| {
            moves
                .partition_point(|(at, _)| *at < index)
                .checked_sub(1)
                .and_then(|last| moves.get(last))
        }) {
            let target = Path::new(target);
            if target.is_absolute() {
                Some((target.to_path_buf(), 0))
            } else {
                self.chain(pid, *at, depth + 1)
                    .map(|(base, below)| (base.join(target), below + 1))
            }
        } else if pid == self.root {
            self.start.clone().map(|start| (start, 0))
        } else if let Some((parent, at)) = self.parent.get(pid) {
            self.chain(parent, *at, depth + 1)
                .map(|(base, below)| (base, below + 1))
        } else {
            self.moves
                .is_empty()
                .then(|| self.start.clone())
                .flatten()
                .map(|start| (start, 0))
        };
        if let Some(found) = &answer {
            self.kept.borrow_mut().insert(key, found.clone());
        }
        answer
    }
}

/// What a syscall line returned: the text after its closing `)` and `= `.
///
/// STRACE PADS THE RESULT COLUMN (CLOUD-2789): a short call is followed by
/// spaces up to a fixed column (`<... vfork resumed>)              = 6111`),
/// so the literal `") = "` this read before missed every padded line — a
/// fork's child pid, and the descriptor path `-y` printed for a padded open.
fn result_of(line: &str) -> Option<&str> {
    let (head, result) = line.rsplit_once(" = ")?;
    head.trim_end().ends_with(')').then_some(result)
}

/// A traced path argument made absolute: as it is, against the directory
/// descriptor `-y` printed in `before` (the text between the previous argument
/// and this one), or against `cwd`. `None` where none answers.
fn resolve(argument: &str, before: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let path = Path::new(argument);
    if path.is_absolute() {
        return Some(lexical(path));
    }
    let base = before
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map(|(dir, _)| PathBuf::from(dir))
        .or_else(|| cwd.map(Path::to_path_buf))?;
    Some(lexical(&base.join(path)))
}

/// The pid a trace line is from and the event it reports, when the line is an
/// exit or signal report (`+++ ... +++`, `--- ... ---`) rather than a syscall.
///
/// THE PID COLUMN IS PADDED: strace prints a short pid left-aligned in a
/// five-wide field (`8638  execve`), so the event starts after however many
/// spaces follow it. Read as one space, no pid under five digits ever matched
/// its exit, every trace read as unfinished, and every case keyed on every file.
pub(crate) fn trace_event(line: &str) -> Option<(&str, &str)> {
    let (pid, rest) = line.split_once(' ')?;
    let rest = rest.trim_start();
    (rest.starts_with("+++ ") || rest.starts_with("--- ")).then_some((pid, rest))
}

/// Whether a trace is whole: its first line is the case's own `execve`, and
/// the same pid's exit is reported. The tracer runs detached ([`trace_args`]),
/// so the case can exit before the tracer has written its last line; and a
/// tracer that could not attach — under another trace, where ptrace is refused
/// — writes no such line while the case runs untraced. Either way the reader
/// has no whole picture, and the case keys on every file.
pub(crate) fn trace_whole(trace: &str) -> bool {
    let Some((root, _)) = trace.lines().next().and_then(|line| line.split_once(' ')) else {
        return false;
    };
    trace.lines().filter_map(trace_event).any(|(pid, event)| {
        pid == root
            && (event.starts_with("+++ exited with ") || event.starts_with("+++ killed by "))
    })
}

/// How long a recorder waits for the detached tracer to finish a case's trace
/// once the case exited. A trace still unfinished at this bound is read as no
/// trace, which keys the case on every file: slower, never unsound.
#[cfg(target_os = "linux")]
pub(crate) const TRACE_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// The trace at `path` once whole, or whatever it holds at [`TRACE_GRACE`].
///
/// WOKEN BY THE TRACER'S CLOSE, NEVER BY A POLL: the watch is placed before the
/// first read, so a close after that read is an event and one before it left a
/// whole trace to read. A wait that could not be set up reads once — a partial
/// trace keys the case on every file, slower and never unsound.
#[cfg(target_os = "linux")]
pub(crate) fn await_trace(path: &Path) -> Option<String> {
    // NOTHING IS STARTED FOR A TRACE ALREADY WHOLE (CLOUD-2936): the runtime
    // starts only for a first read that found the trace unfinished.
    let (watch, first) = match watched(path) {
        Watched::Answered(text) => return text,
        Watched::Waiting(watch, first) => (watch, first),
    };
    let Ok(runtime) = batten_ambient::runtime::shared() else {
        return first;
    };
    runtime.block_on(whole_after(path, watch))
}

/// [`await_trace`] on the caller's runtime: a step's lint awaits it rather
/// than nesting a `block_on` inside the step's own (CLOUD-3135).
#[cfg(target_os = "linux")]
pub(crate) async fn await_trace_on(path: &Path) -> Option<String> {
    match watched(path) {
        Watched::Answered(text) => text,
        Watched::Waiting(watch, _) => whole_after(path, watch).await,
    }
}

/// The trace as it stands; unreadable is no trace.
fn read_trace(path: &Path) -> Option<String> {
    crate::fsio::stream::source_text(path).ok()
}

/// The watch placed, then the first read: a whole or unwatchable trace is
/// the answer, any other read waits on the watch.
#[cfg(target_os = "linux")]
enum Watched {
    Answered(Option<String>),
    Waiting(std::os::fd::OwnedFd, Option<String>),
}

/// WATCH BEFORE THE FIRST READ: a close after that read is an event, and one
/// before it left a whole trace to read.
#[cfg(target_os = "linux")]
fn watched(path: &Path) -> Watched {
    use rustix::fs::inotify;
    let Ok(watch) = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)
    else {
        return Watched::Answered(read_trace(path));
    };
    if inotify::add_watch(&watch, path, inotify::WatchFlags::CLOSE_WRITE).is_err() {
        return Watched::Answered(read_trace(path));
    }
    let text = read_trace(path);
    if text.as_deref().is_some_and(trace_whole) {
        return Watched::Answered(text);
    }
    Watched::Waiting(watch, text)
}

/// The wait after an unfinished first read: each pass awaits the watch
/// reading ready within what is left of the grace (CLOUD-2789), never a
/// thread forwarding closes onto a channel, then reads again.
#[cfg(target_os = "linux")]
async fn whole_after(path: &Path, watch: std::os::fd::OwnedFd) -> Option<String> {
    let Ok(ready) = compio::runtime::fd::PollFd::new(watch) else {
        return read_trace(path);
    };
    // THE HOST'S CLOCK: the grace bounds a live tracer's last write.
    let until = batten_ambient::clock::Clock::host().deadline(TRACE_GRACE);
    wait_whole(
        || read_trace(path),
        async || {
            let woke = batten_ambient::clock::within(until.left(), ready.read_ready()).await;
            let mut events = [0_u8; 1024];
            while rustix::io::read(&ready, &mut events).is_ok_and(|read| read > 0) {}
            woke_by_a_close(woke.as_ref())
        },
    )
    .await
}

/// Make this process the subreaper of the tracer it is about to start.
///
/// `-DDD` DOUBLE-FORKS THE TRACER ([`trace_args`]): its first parent exits at
/// once, so it is an orphan from the start and climbs to the nearest child
/// subreaper — the lap's step process, which never reaps one. One zombie per
/// traced case piled up there, 8422 in one `mutate cargo` (CLOUD-2904).
/// Adopted here instead, [`reap_tracers`] takes it with the case's trace.
#[cfg(target_os = "linux")]
pub(crate) fn adopt_tracer() {
    let _ = rustix::process::set_child_subreaper(Some(rustix::process::getpid()));
}

/// No tracer runs off Linux, so there is nothing to adopt.
#[cfg(not(target_os = "linux"))]
pub(crate) fn adopt_tracer() {}

/// Reap every tracer [`adopt_tracer`] adopted, once its trace is read: each
/// waited at most [`TRACER_REAP`]. `-f` keeps a tracer alive while any traced
/// descendant is, so a case that left a process running holds its tracer;
/// that one climbs on when this process exits, as every tracer did before.
#[cfg(target_os = "linux")]
pub(crate) fn reap_tracers(trace: &Path) {
    for pid in adopted_tracers(trace) {
        if let Ok(exit) = rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()) {
            let timeout = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: i64::from(TRACER_REAP.subsec_nanos()),
            };
            let mut fds = [rustix::event::PollFd::new(
                &exit,
                rustix::event::PollFlags::IN,
            )];
            let _ = rustix::event::poll(&mut fds, Some(&timeout));
        }
        let _ = rustix::process::waitpid(Some(pid), rustix::process::WaitOptions::NOHANG);
    }
}

/// No tracer runs off Linux, so there is nothing to reap.
#[cfg(not(target_os = "linux"))]
pub(crate) fn reap_tracers(_trace: &Path) {}

/// The longest [`reap_tracers`] waits for one tracer to exit after its trace
/// is whole: it writes the case's exit line, then exits.
#[cfg(target_os = "linux")]
const TRACER_REAP: std::time::Duration = std::time::Duration::from_millis(500);

/// This process's children whose command is the tracer writing `trace`.
///
/// ONE RUN'S TRACER, NEVER ANY (F5, 17 Dec): a run in process shares this
/// process with every other node of its graph, and another node's DIRECT
/// child is also named `strace` until it execs its command (`-DDD` leaves the
/// tracee as the spawned process). Matched by name alone, that child was
/// reaped here, and its own waiter read `No child processes`. The trace file
/// is the run's own, so only its tracer carries it in its argv; the run's own
/// tracee is already waited when this is called.
///
/// A TRACER THAT HAS EXITED HAS NO ARGV (28 Dec): the kernel empties a dead
/// process's `cmdline`, so matched by argv alone every tracer that finished
/// before it was looked for was left dead, 13,664 in one container, and each
/// walk of the process table read them all. A dead one is known by leading
/// its own session, which no child batten starts does; whichever run's it was,
/// nothing else waits for it.
#[cfg(target_os = "linux")]
fn adopted_tracers(trace: &Path) -> Vec<rustix::process::Pid> {
    let file = trace.to_string_lossy().into_owned();
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    tasks
        .flatten()
        .filter_map(|task| crate::fsio::stream::whole_text(task.path().join("children")).ok())
        .flat_map(|children| {
            children
                .split_whitespace()
                .filter_map(|pid| pid.parse::<i32>().ok())
                .collect::<Vec<_>>()
        })
        .filter(|pid| {
            crate::fsio::stream::whole_text(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                stat.contains("(strace)")
                    && (dead_session_leader(&stat, *pid)
                        || crate::fsio::stream::whole_text(format!("/proc/{pid}/cmdline"))
                            .is_ok_and(|argv| argv.split('\0').any(|arg| arg == file)))
            })
        })
        .filter_map(rustix::process::Pid::from_raw)
        .collect()
}

/// Whether `stat`, `pid`'s `/proc/<pid>/stat` line, is of a process that has
/// exited unreaped and leads its own session: the state and the session, the
/// first and fourth fields after the parenthesised command.
#[cfg(target_os = "linux")]
fn dead_session_leader(stat: &str, pid: i32) -> bool {
    let mut fields = stat
        .rsplit_once(')')
        .map_or("", |(_, after)| after)
        .split_whitespace();
    fields.next() == Some("Z") && fields.nth(2).and_then(|sid| sid.parse().ok()) == Some(pid)
}

/// Whether a wake was a close: the grace running out is `None` and a failed
/// wait is an error, and neither is one (CLOUD-2789). Apart from the watch so
/// a case reads each wake on every target.
#[cfg(any(target_os = "linux", test))]
fn woke_by_a_close(wake: Option<&std::io::Result<()>>) -> bool {
    matches!(wake, Some(Ok(())))
}

/// [`await_trace`]'s wait, apart from what wakes it (CLOUD-2789): read; a whole
/// trace is the answer; otherwise wait for the next event, and once it is the
/// grace or nothing more will close, answer one final read. `woken` blocks for
/// the next event and says whether it was a close. Platform-free, so a case
/// drives it with a fake reader on every target.
#[cfg(any(target_os = "linux", test))]
async fn wait_whole(
    mut read: impl FnMut() -> Option<String>,
    mut woken: impl AsyncFnMut() -> bool,
) -> Option<String> {
    loop {
        let text = read();
        if text.as_deref().is_some_and(trace_whole) {
            return text;
        }
        if !woken().await {
            return read();
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) use off_linux::{await_trace, await_trace_on};

/// The off-Linux arm, in a module of its own so its compiled-out mutants are
/// named apart from the Linux arm's (`.cargo/mutants.toml`, CLOUD-2902), as
/// `batten_core::lease`'s `off_proc` is.
#[cfg(not(target_os = "linux"))]
mod off_linux {
    use std::path::Path;

    /// No tracer off Linux, so nothing wakes the wait: no grace, and the
    /// trace is whatever a read finds.
    pub(crate) fn await_trace(path: &Path) -> Option<String> {
        super::read_trace(path)
    }

    /// [`await_trace`], for the async caller: the one read.
    #[expect(clippy::unused_async, reason = "the Linux arm awaits the watch")]
    pub(crate) async fn await_trace_on(path: &Path) -> Option<String> {
        await_trace(path)
    }
}

/// A strace string argument up to its closing quote, with the text after it,
/// or `None` for a string strace cut short, an escape it never writes, or
/// bytes that are not UTF-8.
///
/// STRACE'S C ESCAPES DECODE (CLOUD-2835): `\"`, `\\`, the named controls
/// (`\n`, `\t`, `\r`, `\v`, `\f`, `\a`, `\b`), `\xHH` and up to three octal
/// digits. Refusing all but the first two left `darwin-link` unrecorded on
/// every lap: Python probes `python3.13\n._pth`, and one such line made the
/// whole trace unreadable.
fn quoted_arg(text: &str) -> Option<(String, &str)> {
    let bytes = text.as_bytes();
    let octal = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|byte| (b'0'..b'8').contains(byte))
    };
    let mut out: Vec<u8> = Vec::new();
    let mut at = 0;
    // BOUNDED BY THE TEXT'S LENGTH (CLOUD-2789), as `item_index::paths_in` is:
    // every pass moves `at` forward by at least one byte, so `bytes.len()`
    // passes reach the end. A change that stops it advancing, or steps it back
    // onto an escape's backslash, ends the walk unread rather than spinning.
    for _ in 0..bytes.len() {
        let &byte = bytes.get(at)?;
        at += 1;
        match byte {
            b'"' => {
                let rest = text.get(at..)?;
                if rest.starts_with("...") {
                    return None;
                }
                return String::from_utf8(out).ok().map(|out| (out, rest));
            }
            b'\\' => {
                let escaped = *bytes.get(at)?;
                at += 1;
                match escaped {
                    b'"' | b'\\' => out.push(escaped),
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'r' => out.push(b'\r'),
                    b'v' => out.push(0x0b),
                    b'f' => out.push(0x0c),
                    b'a' => out.push(0x07),
                    b'b' => out.push(0x08),
                    b'x' => {
                        out.push(u8::from_str_radix(text.get(at..at + 2)?, 16).ok()?);
                        at += 2;
                    }
                    b'0'..=b'7' => {
                        let start = at - 1;
                        // UP TO TWO DIGITS MORE, three in all, as a pass
                        // count rather than a cursor test (CLOUD-2789): a
                        // change that stops `at` advancing reads a shorter
                        // escape instead of spinning on the same digit.
                        for _ in 0..2 {
                            if !octal(at) {
                                break;
                            }
                            at += 1;
                        }
                        out.push(u8::from_str_radix(text.get(start..at)?, 8).ok()?);
                    }
                    _ => return None,
                }
            }
            other => out.push(other),
        }
    }
    None
}

/// `path` with `.` and `..` folded away, without touching the filesystem.
pub(crate) fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::{Path, PathBuf};

    /// A whole trace for pid 7: its `execve`, the given syscall lines, its exit.
    fn whole(lines: &[&str]) -> String {
        let mut out = String::from("7     execve(\"/bin/sh\", [\"sh\"], 0x0 /* 0 vars */) = 0\n");
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("7     +++ exited with 0 +++\n");
        out
    }

    // Fails by: a Linux host with `strace` on `PATH` answered no tracer (the
    // platform test inverted), or a host without one answered one. The answer
    // is computed from what this host has, never skipped, so a host with no
    // `strace` or a run already under a tracer still asserts it (CLOUD-2789).
    #[test]
    fn a_linux_host_untraced_with_strace_on_path_has_a_tracer() {
        let cache = crate::run_cache::ParseCache::off();
        let on_path = batten_ambient::host::var("PATH")
            .map(std::ffi::OsString::from)
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join("strace"))
                    .find(|candidate| candidate.is_file())
                    .map(|found| found.to_string_lossy().into_owned())
            });
        let expected = if cfg!(target_os = "linux") && !super::traced_already() {
            on_path
        } else {
            None
        };
        traceable_where_required(&cache, expected.is_some());
        assert_eq!(super::Host::here().tracer(), expected);
    }

    /// The `test:traced` task sets `BATTEN_TEST_TRACED_REQUIRED` on the one
    /// lane that runs these cases untraced with `strace` present, so each takes
    /// the arm that expects a tracer there; a host that cannot is a
    /// misprovisioned lane, never a pass on the `None` arm (CLOUD-2789).
    fn traceable_where_required(cache: &crate::run_cache::ParseCache, traceable: bool) {
        assert!(
            traceable || cache.env().var("BATTEN_TEST_TRACED_REQUIRED").is_none(),
            "this lane must trace: Linux, `strace` on PATH, no tracer attached"
        );
    }

    /// A Linux host, untraced and outside any reach record, whose `PATH` is
    /// `path`: the facts a case hands [`super::Host::tracer`] whatever host it
    /// runs on (CLOUD-2789).
    fn linux_untraced(path: &[&Path]) -> super::Host {
        super::Host {
            linux: true,
            traced: false,
            record: None,
            path: Some(std::env::join_paths(path).unwrap()),
        }
    }

    /// Two `PATH` entries in a fresh scratch directory: the first holds a
    /// DIRECTORY named `strace`, the second a file of that name, which is the
    /// one a tracer offer finds.
    fn planted(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = crate::scratch::scratch(name);
        let decoy = dir.join("decoy");
        std::fs::create_dir_all(decoy.join("strace")).unwrap();
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("strace"), "").unwrap();
        (dir, decoy, bin)
    }

    // Fails by: an untraced Linux host with a `strace` file on its `PATH`
    // offered no tracer (`tracer` answering `None`, or its platform test
    // inverted), offered something other than that file, or offered a
    // DIRECTORY named `strace`. Planted, never read from this host, so it
    // asserts the offer under `step run`'s tracer and in a mutants job with no
    // `strace` alike (CLOUD-2789).
    #[test]
    fn an_untraced_linux_host_is_offered_the_strace_file_on_its_path() {
        let (_dir, decoy, bin) = planted("trace-offer");
        let expected = bin.join("strace").to_string_lossy().into_owned();
        assert_eq!(linux_untraced(&[&decoy, &bin]).tracer(), Some(expected));
    }

    // Fails by: a host off Linux offered the `strace` on its path, which only
    // Linux traces with.
    #[test]
    fn a_host_off_linux_is_offered_no_tracer() {
        let (_dir, decoy, bin) = planted("trace-off-linux");
        let host = super::Host {
            linux: false,
            ..linux_untraced(&[&decoy, &bin])
        };
        assert_eq!(host.tracer(), None);
    }

    // Fails by: a process a tracer already holds offered a second, which
    // cannot attach; or, inside a reach record, the refusal not said there.
    #[test]
    fn a_traced_host_is_refused_a_tracer_and_its_record_says_so() {
        let (dir, decoy, bin) = planted("trace-refused");
        let record = dir.join("record");
        std::fs::create_dir_all(&record).unwrap();
        let host = super::Host {
            traced: true,
            record: Some(record.clone()),
            ..linux_untraced(&[&decoy, &bin])
        };
        assert_eq!(host.tracer(), None);
        assert!(record.join(super::REFUSED).is_file());
    }

    // Fails by: a `PATH` with no `strace` file, or no `PATH` at all, offered
    // a tracer.
    #[test]
    fn a_path_with_no_strace_file_offers_no_tracer() {
        let (_dir, decoy, _bin) = planted("trace-none");
        assert_eq!(linux_untraced(&[&decoy]).tracer(), None);
        let host = super::Host {
            path: None,
            ..linux_untraced(&[])
        };
        assert_eq!(host.tracer(), None);
    }

    // Fails by: a zero `TracerPid` read as a tracer, a set one read as none,
    // or a status with no such line read as traced.
    #[test]
    fn a_tracer_is_one_whose_pid_is_set() {
        assert!(!super::traced_in("Name:\tcase\nTracerPid:\t0\n"));
        assert!(super::traced_in("Name:\tcase\nTracerPid:\t4242\n"));
        assert!(!super::traced_in("Name:\tcase\n"));
    }

    /// Fails by: no tracer offered to an untraced process on Linux whose
    /// `PATH` holds `strace`, which leaves every case untraced and keyed on
    /// every file (CLOUD-2789). Off Linux, or already traced, it is `None`.
    #[test]
    fn an_untraced_process_is_offered_the_strace_on_its_path() {
        let cache = crate::run_cache::ParseCache::off();
        let refused = super::traced_already();
        let on_path = batten_ambient::host::var("PATH")
            .map(std::ffi::OsString::from)
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join("strace"))
                    .find(|candidate| candidate.is_file())
                    .map(|found| found.to_string_lossy().into_owned())
            });
        let expected = if cfg!(target_os = "linux") && !refused {
            on_path
        } else {
            None
        };
        traceable_where_required(&cache, expected.is_some());
        assert_eq!(super::Host::here().tracer(), expected);
    }

    // Fails by: this process's own status not the one read (`traced_already`
    // answering a constant), so a run under no tracer reads as traced and
    // records every case untraced. Compared with `traced_in` over the same
    // file rather than with `false`, so it holds under a reach run's tracer
    // too (CLOUD-2789). Off Linux there is no `/proc`, so nothing reads as
    // traced: `cfg!` keeps both arms compiled on every target.
    #[test]
    fn traced_already_reads_this_process_status() {
        if cfg!(target_os = "linux") {
            let status = crate::fsio::stream::source_text("/proc/self/status").unwrap();
            assert_eq!(super::traced_already(), super::traced_in(&status));
        } else {
            assert!(!super::traced_already());
        }
    }

    /// Set by [`a_process_a_tracer_holds_reads_as_traced`] on the run of
    /// [`traced_probe`] it puts under `strace`.
    const TRACED_PROBE: &str = "BATTEN_TEST_TRACED_PROBE";

    // Fails by: `traced_already` answering `false` under a tracer, so a sweep
    // run inside another sweep's reach spawns a second tracer that cannot
    // attach. The comparison above holds that constant on an untraced run, so
    // this case runs its own binary's probe under `strace`, whose process a
    // tracer then holds. Off Linux, with no `strace`, or already traced (a
    // second tracer cannot attach), the probe cannot be traced: the
    // `test:traced` lane refuses such a host (CLOUD-2789).
    //
    // Through the sweep's own spawner (`Program::Tracer`), which is how a
    // reach case is put under `strace`: no spawn of the case's own.
    #[test]
    fn a_process_a_tracer_holds_reads_as_traced() {
        let cache = crate::run_cache::ParseCache::off();
        let strace = batten_ambient::host::var("PATH")
            .map(std::ffi::OsString::from)
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join("strace"))
                    .find(|candidate| candidate.is_file())
            })
            .filter(|_| cfg!(target_os = "linux") && !super::traced_already());
        traceable_where_required(&cache, strace.is_some());
        match strace {
            Some(strace) => {
                let strace = strace.to_string_lossy().into_owned();
                let args: Vec<String> = [
                    "-f",
                    "-o",
                    "/dev/null",
                    &std::env::current_exe().unwrap().to_string_lossy(),
                    "--exact",
                    "mutate::trace::tests::traced_probe",
                    "--nocapture",
                ]
                .map(ToOwned::to_owned)
                .to_vec();
                let probe = crate::mutate::spawn(
                    &batten_ambient::host::HostEnv::open(),
                    &std::env::current_dir().unwrap(),
                    crate::mutate::Program::Tracer(&strace),
                    &args,
                    &[(TRACED_PROBE.to_owned(), String::from("1"))],
                    crate::mutate::runner_bound(&batten_ambient::host::HostEnv::default()),
                )
                .unwrap();
                assert!(
                    probe.passed(),
                    "a probe under `strace` did not read as traced"
                );
                // A renamed probe matches no case and exits 0 having asserted nothing.
                assert!(
                    probe.stdout.contains("1 passed"),
                    "the probe under `strace` did not run"
                );
            }
            // No tracer can be put on the probe here, so this process's own
            // answer is the one checked: untraced on a host without `/proc`.
            None => assert!(
                cfg!(target_os = "linux") || !super::traced_already(),
                "a host without `/proc` read as traced"
            ),
        }
    }

    // Fails by: a process a tracer holds read as untraced. Under
    // [`TRACED_PROBE`] a tracer holds it by construction; otherwise it
    // answers as its own status says, so a plain run still asserts.
    #[test]
    fn traced_probe() {
        let expected = batten_ambient::host::var(TRACED_PROBE).is_some()
            || (cfg!(target_os = "linux")
                && super::traced_in(
                    &crate::fsio::stream::source_text("/proc/self/status").unwrap(),
                ));
        assert_eq!(super::traced_already(), expected);
    }

    // Fails by: the detached tracer left a zombie under this process once its
    // trace was read (`reap_tracers` a no-op), or never adopted here, climbing
    // to the step's subreaper as 8422 did in one `mutate cargo`. A host with no
    // tracer, or one already traced, abstains: nothing is started.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_read_trace_leaves_no_tracer_behind() {
        match super::Host::here().tracer() {
            Some(strace) => reaps_its_dead_tracer(&strace),
            // Only a tracer already on this process keeps it from starting one.
            None => assert!(super::traced_already(), "no `strace` on an untraced host"),
        }
    }

    #[cfg(target_os = "linux")]
    fn reaps_its_dead_tracer(strace: &str) {
        let dir = crate::scratch::scratch("trace-reap");
        let trace = dir.join("t");
        super::adopt_tracer();
        let status = batten_ambient::process::command(&batten_ambient::process::Program::Declared(
            strace.into(),
        ))
        .args(super::trace_args(&trace, "true", &[]))
        .status()
        .expect("start the traced case");
        assert!(status.success());
        assert!(super::await_trace(&trace).is_some_and(|text| super::trace_whole(&text)));
        // DEAD BEFORE IT IS LOOKED FOR: the pid from the tracer itself, waited
        // to its exit without being reaped.
        let tracer = *super::adopted_tracers(&trace).first().expect("the tracer");
        if let Ok(exit) = rustix::process::pidfd_open(tracer, rustix::process::PidfdFlags::empty())
        {
            let mut fds = [rustix::event::PollFd::new(
                &exit,
                rustix::event::PollFlags::IN,
            )];
            rustix::event::poll(&mut fds, None).expect("wait for the tracer's exit");
        }
        super::reap_tracers(&trace);
        assert!(
            !std::path::Path::new(&format!("/proc/{}", tracer.as_raw_nonzero())).exists(),
            "a tracer that had exited was left unreaped"
        );
    }

    // Fails by: a live process, or another session's dead child (a tracee that
    // never reached its command), read as a dead tracer and reaped from under
    // its own waiter.
    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_dead_leader_of_its_own_session_is_a_dead_tracer() {
        assert!(super::dead_session_leader("7 (strace) Z 1 7 7 0 -1", 7));
        assert!(!super::dead_session_leader("7 (strace) S 1 7 7 0 -1", 7));
        assert!(!super::dead_session_leader("7 (strace) Z 1 7 3 0 -1", 7));
        assert!(!super::dead_session_leader("", 7));
    }

    // Fails by: an escaped quote or backslash refused (the path cut short as
    // unreadable), or kept with its backslash.
    #[test]
    fn a_quoted_argument_unescapes_a_quote_and_a_backslash() {
        assert_eq!(
            super::quoted_arg(r#"a\"b\\c", rest"#),
            Some((String::from("a\"b\\c"), ", rest"))
        );
        assert_eq!(super::quoted_arg(r#"cut"..."#), None);
    }

    // Fails by: an escape's second byte not stepped past (`at += 1` read as
    // `at -= 1`), so the walk reads its backslash again. A hex escape then
    // reads `\x` as its digits and refuses at once, where a quote or a
    // backslash escape would spin; so this case alone can fail inside its
    // own run, beside the cases that hang (CLOUD-2789).
    #[test]
    fn a_hex_escape_is_stepped_past_whole() {
        assert_eq!(
            super::quoted_arg("a\\x41b\", 0"),
            Some((String::from("aAb"), ", 0"))
        );
    }

    // Fails by: the grace or a channel every sender left read as a close, so
    // the wait reads again for a trace that never finishes, or a close read as
    // the end of the wait, so a trace closed twice is answered half-written
    // (CLOUD-2789).
    #[test]
    fn only_a_close_is_a_close() {
        assert!(super::woke_by_a_close(Some(&Ok(()))));
        assert!(!super::woke_by_a_close(None), "the grace");
        assert!(
            !super::woke_by_a_close(Some(&Err(std::io::Error::other("gone")))),
            "the watch failed"
        );
    }

    // Fails by: an absent trace read as an empty one (every case keyed on
    // nothing rather than on every file), or a whole one not read back.
    #[test]
    fn an_absent_trace_is_none_and_a_whole_one_is_read() {
        let dir = crate::scratch::scratch("trace-await");
        assert_eq!(super::await_trace(&dir.join("absent")), None);
        let file = dir.join("whole");
        let text = whole(&[]);
        std::fs::write(&file, &text).unwrap();
        assert_eq!(super::await_trace(&file), Some(text));
    }

    /// A fake trace file: each read answers the next text, then nothing.
    fn reads(texts: &[&str]) -> impl FnMut() -> Option<String> + use<> {
        let mut texts = texts
            .iter()
            .map(|text| (*text).to_owned())
            .collect::<Vec<_>>()
            .into_iter();
        move || texts.next()
    }

    /// [`super::wait_whole`] driven to its answer, every wake answering `close`.
    fn waited(read: impl FnMut() -> Option<String>, close: bool) -> Option<String> {
        batten_ambient::runtime::shared()
            .expect("the shared runtime starts")
            .block_on(super::wait_whole(read, async || close))
    }

    const PARTIAL: &str = "7     execve(\"/bin/sh\", [\"sh\"], 0x0 /* 0 vars */) = 0\n";

    // Fails by: a close read as no close (`!` dropped), so the wait answers the
    // first partial text rather than reading on to the whole one (CLOUD-2789).
    #[test]
    fn a_trace_finished_after_a_partial_read_is_waited_for() {
        let text = whole(&[]);
        let read = reads(&[PARTIAL, PARTIAL, &text]);
        let answer = waited(read, true);
        assert_eq!(answer, Some(text));
    }

    // Fails by: the grace read as a close, so the wait reads on past its one
    // final read; or that final read skipped, answering the first partial text.
    // The grace is the event `woken` answers `false` for (CLOUD-2789).
    #[test]
    fn a_spent_grace_answers_one_final_read() {
        let text = whole(&[]);
        let second = format!("{PARTIAL}{PARTIAL}");
        let read = reads(&[PARTIAL, &second, &text]);
        assert_eq!(waited(read, false), Some(second));
    }

    // Fails by: a whole first read not answered at once, so the wait reads
    // again and answers what comes after it.
    #[test]
    fn a_whole_first_read_is_the_answer() {
        let text = whole(&[]);
        let read = reads(&[&text, PARTIAL]);
        let answer = waited(read, true);
        assert_eq!(answer, Some(text));
    }

    // A SHELL PROBE NAMES NO DIRECTORY (CLOUD-2784): `test -e c` is `stat("c")`.
    // With the step's directory it resolves; without one it is unresolvable,
    // the reach recorder's reading.
    #[test]
    fn a_bare_relative_path_resolves_against_the_start_directory() {
        let trace = whole(&["7     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)"]);
        assert_eq!(
            super::touched(&trace, Some(Path::new("/repo"))),
            Some(vec![PathBuf::from("/bin/sh"), PathBuf::from("/repo/c")])
        );
        assert_eq!(super::touched(&trace, None), None);
    }

    // A `chdir` moves only the pid that made it (CLOUD-2789): the bare path after
    // it resolves in the new directory, never the start one.
    #[test]
    fn a_changed_directory_moves_its_own_pid() {
        let trace = whole(&[
            "7     chdir(\"sub\") = 0",
            "7     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)",
        ]);
        assert_eq!(
            super::touched(&trace, Some(Path::new("/repo"))),
            Some(vec![
                PathBuf::from("/bin/sh"),
                PathBuf::from("/repo/sub"),
                PathBuf::from("/repo/sub/c"),
            ])
        );
    }

    // The walk back through relative moves is bounded (CLOUD-2789): a chain
    // deeper than the bound answers the directory as unknown, so a bare path
    // after it cannot resolve and the trace is unreadable. Fails by: the depth
    // never growing along the chain (`+` for `*`), so no bound is ever met.
    #[test]
    fn a_relative_move_chain_past_the_bound_is_unknown() {
        let chain = |moves: usize| {
            let mut lines = vec!["7     chdir(\"d\") = 0"; moves];
            lines.push("7     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)");
            super::touched(&whole(&lines), Some(Path::new("/repo")))
        };
        assert!(chain(200).is_some(), "a chain under the bound resolves");
        assert_eq!(chain(300), None);
        // THE BOUND ITSELF (CLOUD-2789): 256 relative moves reach the start
        // directory at depth 256, which the bound admits; one more does not.
        // Fails by: the bound read as `>=`, refusing a chain it admits.
        assert!(chain(256).is_some(), "a chain at the bound resolves");
        assert_eq!(chain(257), None, "a chain one past the bound is unknown");
    }

    // A FORK CYCLE IS BOUNDED TOO (CLOUD-2789): a reused pid can make two pids
    // each other's parent, and the walk up through them must count each hop,
    // so it ends unknown instead of recursing without end. Fails by: the
    // parent hop's depth never growing (`+` for `*`), so the walk overflows
    // its stack.
    #[test]
    fn a_fork_cycle_through_a_reused_pid_is_unknown() {
        let trace = whole(&[
            "7     chdir(\"/x\") = 0",
            "9     clone(child_stack=NULL, flags=SIGCHLD) = 8",
            "8     clone(child_stack=NULL, flags=SIGCHLD) = 9",
            "8     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)",
        ]);
        assert_eq!(super::touched(&trace, Some(Path::new("/repo"))), None);
    }

    // THE CARGO SHAPE (CLOUD-2789): the root forks a child that `chdir`s to its
    // package before exec, and that child probes a bare name. Read as
    // one `chdir` anywhere disabling every pid's start directory, this trace
    // was unreadable, so no cargo step ever recorded. Now the child's probe
    // resolves in its package, the root's after it in the start directory,
    // and a grandchild inherits the child's directory at its fork.
    #[test]
    fn a_forked_child_keeps_its_own_directory_and_the_root_its_own() {
        let trace = whole(&[
            "7     clone3({flags=CLONE_VM|CLONE_VFORK, exit_signal=SIGCHLD}, 88 <unfinished ...>",
            "8     chdir(\"/pkg\" <unfinished ...>",
            // strace pads a short call's result column, as it printed these.
            "7     <... clone3 resumed>)             = 8",
            "8     <... chdir resumed>)              = 0",
            "8     access(\"build.rs\", F_OK) = -1 ENOENT (No such file or directory)",
            "8     clone(child_stack=NULL, flags=SIGCHLD) = 9",
            "9     stat(\"out\", 0x1) = -1 ENOENT (No such file or directory)",
            "7     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)",
            "8     +++ exited with 0 +++",
        ]);
        let touched = super::touched(&trace, Some(Path::new("/repo"))).expect("readable");
        for path in ["/pkg/build.rs", "/pkg/out", "/repo/c"] {
            assert!(
                touched.contains(&PathBuf::from(path)),
                "{path}: {touched:?}"
            );
        }
    }

    // A pid nothing accounts for, once some pid moved, is unknown: its bare path
    // stays unresolvable rather than attributed to the start directory.
    #[test]
    fn an_unaccounted_pid_after_a_move_is_unresolvable() {
        let trace = whole(&[
            "8     chdir(\"/pkg\") = 0",
            "9     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)",
        ]);
        assert_eq!(super::touched(&trace, Some(Path::new("/repo"))), None);
    }

    // A `chdir` the kernel refused moves nothing (CLOUD-2789): the bare path
    // after it still resolves in the start directory. Fails by: the result
    // guard dropped, so a failed `chdir` reads as a move.
    #[test]
    fn a_refused_chdir_moves_nothing() {
        let trace = whole(&[
            "7     chdir(\"gone\") = -1 ENOENT (No such file or directory)",
            "7     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)",
        ]);
        let touched = super::touched(&trace, Some(Path::new("/repo"))).expect("readable");
        assert!(touched.contains(&PathBuf::from("/repo/c")), "{touched:?}");
        assert!(
            !touched.contains(&PathBuf::from("/repo/gone/c")),
            "{touched:?}"
        );
    }

    // `fchdir` moves its pid to the path `-y` printed for the descriptor.
    #[test]
    fn an_fchdir_moves_to_its_descriptors_path() {
        let trace = whole(&[
            "7     fchdir(3</pkg>) = 0",
            "7     stat(\"c\", 0x1) = -1 ENOENT (No such file or directory)",
        ]);
        let touched = super::touched(&trace, Some(Path::new("/repo"))).expect("readable");
        assert!(touched.contains(&PathBuf::from("/pkg/c")), "{touched:?}");
    }

    /// The accesses of a whole trace of `lines`, run from `/repo`, without the
    /// shell's own `execve`.
    fn accessed(lines: &[&str]) -> Vec<(PathBuf, super::Access)> {
        let mut found = super::accesses(&whole(lines), Some(Path::new("/repo"))).unwrap();
        found.retain(|(path, _)| path != Path::new("/bin/sh"));
        found
    }

    /// Fails by: `getdents64` untraced or its descriptor's path unread, so a
    /// directory listing never enters the read set and a file added to it
    /// leaves a key that read that listing unmoved (CLOUD-2784).
    #[test]
    fn a_listed_directory_enters_the_read_set_as_its_sorted_names() {
        assert!(
            super::trace_args(Path::new("t"), "p", &[])
                .iter()
                .any(|arg| {
                    arg.starts_with("trace=") && arg.split(',').any(|call| call == "getdents64")
                })
        );
        assert_eq!(
            accessed(&["7     getdents64(3</repo/cases>, 0x5581 /* 4 entries */, 32768) = 112"]),
            vec![(PathBuf::from("/repo/cases"), super::Access::Probe)]
        );
    }

    // THE WRITE HAZARD (CLOUD-2786): an open's flags say whether it wrote, on
    // the path it named and on the descriptor it returned.
    #[test]
    fn an_open_for_write_is_a_write() {
        use super::Access::Write;
        for flags in ["O_WRONLY|O_CREAT|O_TRUNC", "O_RDWR", "O_WRONLY|O_APPEND"] {
            assert_eq!(
                accessed(&[&format!(
                    "7     openat(AT_FDCWD</repo>, \"a\", {flags}, 0666) = 3</repo/a>"
                )]),
                vec![
                    (PathBuf::from("/repo/a"), Write),
                    (PathBuf::from("/repo/a"), Write)
                ],
                "{flags}"
            );
        }
        // A call split by another thread's syscall: the flags in the resumed
        // half mark the descriptor that half returns.
        assert!(
            accessed(&[
                "7     openat(AT_FDCWD</repo>, \"b\" <unfinished ...>",
                "7     <... openat resumed>, O_CREAT|O_WRONLY, 0644) = 4</repo/b>",
            ])
            .contains(&(PathBuf::from("/repo/b"), Write))
        );
    }

    #[test]
    fn an_open_read_only_is_a_read() {
        use super::Access::Read;
        assert_eq!(
            accessed(&["7     openat(AT_FDCWD</repo>, \"a\", O_RDONLY|O_CLOEXEC) = 3</repo/a>"]),
            vec![
                (PathBuf::from("/repo/a"), Read),
                (PathBuf::from("/repo/a"), Read)
            ]
        );
        assert_eq!(
            accessed(&["7     readlink(\"c\", \"x\", 4095) = 1"]),
            vec![(PathBuf::from("/repo/c"), Read)],
            "a link's target is its bytes"
        );
    }

    /// A BARE-NAME LIBRARY LOOKUP IS NO TOUCH (CLOUD-2870): `rust-lld`, linking
    /// a build script, tried the input `libgcc_s.so.1` against its working
    /// directory (the first line below, as a link here traced it), and the walk
    /// read it as a file in the tree.
    ///
    /// Fails by: dropping the `library_lookup` skip (the bare name resolves to
    /// `/repo/libgcc_s.so.1`); dropping its no-`/`, soname, ENOENT or
    /// not-a-write clause (the slashed, the non-library, the found or the
    /// written path vanishes); dropping the descriptor read (a library found
    /// in the tree vanishes); reading a split probe's result off its first half
    /// (the split lookup stays); or judging write flags on the first half alone
    /// (the split create vanishes).
    #[test]
    fn a_bare_library_lookup_is_no_touch() {
        use super::Access::{Probe, Read, Write};
        let lookups = [
            String::from("7     access(\"libgcc_s.so.1\", F_OK)     = -1 ENOENT (No such file or directory)"),
            String::from("7     newfstatat(AT_FDCWD</repo>, \"libz.so\", 0x1, 0) = -1 ENOENT (No such file or directory)"),
        ]
        .into_iter()
        .chain(["libgcc_s.so.1", "libz.so", "libstdc++.so.6.0.33"].map(|name| {
            format!(
                "7     openat(AT_FDCWD</repo>, \"{name}\", O_RDONLY|O_CLOEXEC) = -1 ENOENT (No \
                 such file or directory)"
            )
        }));
        for line in lookups {
            assert_eq!(accessed(&[&line]), vec![], "{line}");
        }
        assert_eq!(
            accessed(&[
                "7     openat(AT_FDCWD</repo>, \"libgcc_s.so.1\", O_RDONLY|O_CLOEXEC) = \
                 3</repo/libgcc_s.so.1>"
            ]),
            vec![(PathBuf::from("/repo/libgcc_s.so.1"), Read)],
            "a library found in the tree is still read, through its descriptor"
        );
        for (line, want) in [
            (
                "7     openat(AT_FDCWD</repo>, \"lib/libz.so\", O_RDONLY) = -1 ENOENT (No such \
                 file or directory)",
                (PathBuf::from("/repo/lib/libz.so"), Read),
            ),
            (
                "7     openat(AT_FDCWD</repo>, \"notes.so.txt\", O_RDONLY) = -1 ENOENT (No such \
                 file or directory)",
                (PathBuf::from("/repo/notes.so.txt"), Read),
            ),
            (
                "7     openat(AT_FDCWD</repo>, \".so\", O_RDONLY) = -1 ENOENT (No such file or \
                 directory)",
                (PathBuf::from("/repo/.so"), Read),
            ),
            (
                "7     access(\"libgcc_s.so.1\", F_OK) = 0",
                (PathBuf::from("/repo/libgcc_s.so.1"), Probe),
            ),
            (
                "7     access(\"libgcc_s.so.1\", F_OK <unfinished ...>",
                (PathBuf::from("/repo/libgcc_s.so.1"), Probe),
            ),
            (
                "7     openat(AT_FDCWD</repo>, \"libz.so\", O_WRONLY|O_CREAT, 0644) = -1 EACCES \
                 (Permission denied)",
                (PathBuf::from("/repo/libz.so"), Write),
            ),
        ] {
            assert_eq!(accessed(&[line]), vec![want], "{line}");
        }
        // A split probe is judged on its resumed half (CLOUD-2789), and a split
        // open whose write flags sit past the split stays.
        assert_eq!(
            accessed(&[
                "7     access(\"libgcc_s.so.1\", F_OK <unfinished ...>",
                "7     <... access resumed>) = -1 ENOENT (No such file or directory)",
            ]),
            vec![],
            "a split lookup that found nothing"
        );
        assert_eq!(
            accessed(&[
                "7     openat(AT_FDCWD</repo>, \"libz.so\", <unfinished ...>",
                "7     <... openat resumed>O_WRONLY|O_CREAT, 0644) = -1 EACCES (Permission \
                 denied)",
            ]),
            vec![(PathBuf::from("/repo/libz.so"), Read)],
            "a split create is never dropped"
        );
    }

    // STRACE'S C ESCAPES DECODE (CLOUD-2835): `darwin-link`'s trace never read
    // whole because Python probes `python3.13\n._pth`, a path holding a
    // newline, and any escape but `\"` and `\\` refused the whole trace.
    #[test]
    fn a_path_spelled_with_a_c_escape_decodes() {
        use super::Access::Read;
        assert_eq!(
            accessed(&[
                "7     openat(AT_FDCWD</repo>, \"/bin/py3\\n._pth\", O_RDONLY) = -1 ENOENT (No such \
                 file or directory)"
            ]),
            vec![(PathBuf::from("/bin/py3\n._pth"), Read)]
        );
        for (spelled, meant) in [
            ("a\\tb", "a\tb"),
            ("a\\x41b", "aAb"),
            ("a\\101b", "aAb"),
            ("a\\0", "a\0"),
            ("a\\1011", "aA1"),
            ("a\\rb", "a\rb"),
            ("a\\vb", "a\u{b}b"),
            ("a\\fb", "a\u{c}b"),
            ("a\\ab", "a\u{7}b"),
            ("a\\bb", "a\u{8}b"),
            ("q\\\"\\\\", "q\"\\"),
        ] {
            assert_eq!(
                super::quoted_arg(&format!("{spelled}\", 0")).map(|(arg, _)| arg),
                Some(meant.to_owned()),
                "{spelled}"
            );
        }
        // NOT UTF-8 IS STILL UNREAD: a path that cannot be held as text is not
        // guessed at.
        assert_eq!(super::quoted_arg("\\377\", 0"), None);
        assert_eq!(
            super::quoted_arg("\\q\", 0"),
            None,
            "an escape strace never writes"
        );
    }

    // A PROBE (CLOUD-2835): a call that asks whether a path is there, or lists a
    // directory's names, and reads no file's bytes. Cargo's target discovery
    // probes every member's `src/lib.rs`, `build.rs` and the rest this way.
    #[test]
    fn a_stat_an_access_or_a_listing_is_a_probe() {
        use super::Access::Probe;
        for line in [
            "7     newfstatat(AT_FDCWD</repo>, \"c\", 0x1, 0) = 0",
            "7     statx(AT_FDCWD</repo>, \"c\", AT_STATX_SYNC_AS_STAT, STATX_ALL, 0x1) = 0",
            "7     stat(\"c\", 0x1) = 0",
            "7     lstat(\"c\", 0x1) = 0",
            "7     access(\"c\", F_OK) = -1 ENOENT (No such file or directory)",
            "7     faccessat2(AT_FDCWD</repo>, \"c\", R_OK, 0) = 0",
        ] {
            assert_eq!(
                accessed(&[line]),
                vec![(PathBuf::from("/repo/c"), Probe)],
                "{line}"
            );
        }
        assert_eq!(
            accessed(&[
                "7     openat(AT_FDCWD</repo>, \"d\", O_RDONLY|O_NONBLOCK|O_CLOEXEC|O_DIRECTORY) = \
                 3</repo/d>"
            ]),
            vec![
                (PathBuf::from("/repo/d"), Probe),
                (PathBuf::from("/repo/d"), Probe)
            ],
            "a directory opened to list its names"
        );
    }

    #[test]
    fn an_unlink_is_a_write() {
        use super::Access::Write;
        for line in [
            "7     unlink(\"a\") = 0",
            "7     unlinkat(AT_FDCWD</repo>, \"a\", 0) = 0",
            "7     truncate(\"/repo/a\", 0) = 0",
            "7     mkdir(\"a\", 0777) = 0",
            "7     rmdir(\"a\") = 0",
        ] {
            assert_eq!(
                accessed(&[line]),
                vec![(PathBuf::from("/repo/a"), Write)],
                "{line}"
            );
        }
    }

    /// A URL LOOKED UP AS A PATH IS NO TOUCH (CLOUD-2789): gix, cloning the
    /// advisory database on a cold `cargo deny`, stats the URL against its
    /// working directory first (the first line below, as that run traced it),
    /// and the walk read `/repo/https:/github.com/…` as a file in the tree.
    ///
    /// Fails by: dropping the `url_lookup` skip (the URL resolves under
    /// `/repo/https:`); dropping its ENOENT clause (the found lookup vanishes);
    /// dropping its not-a-write clause (the failed create vanishes); or
    /// loosening the scheme to any text before `://` (the digit-led, the
    /// slashed and the spaced paths vanish) or to `:/` (the single-slash path
    /// vanishes); reading a split call's result off its first half (the missed
    /// half stays); pairing halves across pids (the found half vanishes); or
    /// judging write flags on the first half alone (the split create vanishes).
    #[test]
    fn a_url_looked_up_as_a_path_is_no_touch() {
        use super::Access::{Probe, Read, Write};
        for line in [
            "7     newfstatat(AT_FDCWD</repo>, \"https://github.com/RustSec/advisory-db.git\", \
             0x1, 0) = -1 ENOENT (No such file or directory)",
            "7     stat(\"git+ssh://host/a.bundle\", 0x1) = -1 ENOENT (No such file or directory)",
            "7     openat(AT_FDCWD</repo>, \"file://x/y\", O_RDONLY) = -1 ENOENT (No such file or \
             directory)",
        ] {
            assert_eq!(accessed(&[line]), vec![], "{line}");
        }
        let kept = [
            (
                "7     newfstatat(AT_FDCWD</repo>, \"https://h/x\", 0x1, 0) = 0",
                "/repo/https:/h/x",
                Probe,
            ),
            (
                "7     openat(AT_FDCWD</repo>, \"https://h/x\", O_WRONLY|O_CREAT, 0644) = -1 \
                 ENOENT (No such file or directory)",
                "/repo/https:/h/x",
                Write,
            ),
            (
                "7     stat(\"1x://h\", 0x1) = -1 ENOENT (No such file or directory)",
                "/repo/1x:/h",
                Probe,
            ),
            (
                "7     stat(\"d/https://h\", 0x1) = -1 ENOENT (No such file or directory)",
                "/repo/d/https:/h",
                Probe,
            ),
            (
                "7     stat(\"a b://h\", 0x1) = -1 ENOENT (No such file or directory)",
                "/repo/a b:/h",
                Probe,
            ),
            (
                "7     openat(AT_FDCWD</repo>, \"https:/h\", O_RDONLY) = -1 ENOENT (No such file \
                 or directory)",
                "/repo/https:/h",
                Read,
            ),
        ];
        for (line, path, access) in kept {
            assert_eq!(
                accessed(&[line]),
                vec![(PathBuf::from(path), access)],
                "{line}"
            );
        }
        // Split calls, interleaved across two pids: each half pairs with its
        // own pid's resumed half, never the next line's.
        assert_eq!(
            accessed(&[
                "7     newfstatat(AT_FDCWD</repo>, \"https://h/a\", <unfinished ...>",
                "8     newfstatat(AT_FDCWD</repo>, \"https://h/b\", <unfinished ...>",
                "8     <... newfstatat resumed>0x1, 0) = 0",
                "7     <... newfstatat resumed>0x1, 0) = -1 ENOENT (No such file or directory)",
                "8     +++ exited with 0 +++",
            ]),
            vec![(PathBuf::from("/repo/https:/h/b"), Probe)],
            "the missed half drops, the found half stays"
        );
        assert_eq!(
            accessed(&[
                "7     openat(AT_FDCWD</repo>, \"https://h/c\", <unfinished ...>",
                "7     <... openat resumed>O_WRONLY|O_CREAT, 0644) = -1 ENOENT (No such file or \
                 directory)",
            ]),
            vec![(PathBuf::from("/repo/https:/h/c"), Read)],
            "a create whose flags sit past the split is never dropped"
        );
    }

    // Fails by: a symlink's target text read as a path (CLOUD-2789) — gix's
    // probe `symlink("dangling", …)` then writes `/repo/dangling`, which no
    // process touched — or its link path no longer read as the one write.
    #[test]
    fn a_symlinks_target_is_its_content_not_a_path() {
        use super::Access::Write;
        for line in [
            "7     symlink(\"dangling\", \"/repo/.git/__file_link1\") = 0",
            "7     symlinkat(\"dangling\", AT_FDCWD</repo>, \".git/__file_link1\") = 0",
        ] {
            assert_eq!(
                accessed(&[line]),
                vec![(PathBuf::from("/repo/.git/__file_link1"), Write)],
                "{line}"
            );
            assert_eq!(
                super::touched(&whole(&[line]), None).unwrap(),
                vec![PathBuf::from("/bin/sh")],
                "the target text is no path the reach reader keys on: {line}"
            );
        }
    }

    // `touched` reads only the first path, so the second is `accesses`' own.
    #[test]
    fn both_paths_of_a_rename_are_writes() {
        use super::Access::Write;
        let rename = "7     renameat2(AT_FDCWD</repo>, \"g\", AT_FDCWD</repo/sub>, \"h\", \
                      RENAME_NOREPLACE) = 0";
        assert_eq!(
            accessed(&[rename]),
            vec![
                (PathBuf::from("/repo/g"), Write),
                (PathBuf::from("/repo/sub/h"), Write)
            ]
        );
        assert_eq!(
            accessed(&["7     rename(\"/repo/g\", \"h\") = 0"]),
            vec![
                (PathBuf::from("/repo/g"), Write),
                (PathBuf::from("/repo/h"), Write)
            ]
        );
        assert_eq!(
            super::touched(&whole(&[rename]), None).unwrap(),
            vec![PathBuf::from("/bin/sh"), PathBuf::from("/repo/g")],
            "the reach reader's reading is unchanged"
        );
    }
}
