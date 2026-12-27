//! Crash-only file writes: the one place this crate mutates a file (CLOUD-1919).
//!
//! # The property
//!
//! A write interrupted at ANY point — a crash, a kill, a reboot, a second writer
//! arriving mid-record — leaves either the previous state or the new one, and
//! never a torn one. A reader that then refuses a torn record is doing its job,
//! so the defect is always the writer's, and this module is where writers stop
//! being able to commit it.
//!
//! Measured on 2026-09-27, in a host's session transcript: two of 21,179 lines
//! each held one record cut mid-string with a second record spliced into it —
//! two appenders interleaving between the `write(2)` calls of one line. The host
//! wrote that file, but this crate had the same shape in its own appenders.
//!
//! # The operations
//!
//! * [`append`] — the complete record in ONE `write(2)` on an `O_APPEND` handle,
//!   then `fsync`. On a local filesystem the kernel positions and writes a single
//!   append as one unit, so a concurrent appender lands before or after it, never
//!   inside. `writeln!` on an unbuffered [`std::fs::File`] is NOT that: it may
//!   issue one write per format piece.
//! * [`replace`] — write a sibling temp file, `fsync` it, `rename` it over the
//!   target, then `fsync` the directory so the rename itself survives a crash.
//!   `rename` within one directory is atomic, so a reader sees the old file or
//!   the new one. `fs::write` truncates first and is neither.
//!
//! Both are synced before returning: persist-before-emit, so a caller that reports
//! a record as written has it on disk rather than in a page cache a reboot drops.
//!
//! Beside them, two crate-private, unsynced ones: `create_empty` makes a zero-byte
//! mark whose time is its meaning, and `open_handle` opens a file or directory
//! for its lock or its times.
//!
//! # Enforced, not remembered
//!
//! `path write unsafe` (`policy/durable-write.rego`) refuses `fs::write(`,
//! `File::create(` and `.append(true)` anywhere in this crate's source outside
//! this file, unless the line is marked `// stream:` — a child process's output
//! sink, which is a stream being captured rather than state being committed.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Whether a write waits for the disk before returning (CLOUD-2315).
///
/// **BOTH TIERS ARE CRASH-ONLY AGAINST A PROCESS.** A temp file published by
/// `rename` or `link` is complete before it has a name, so a killed writer
/// leaves the old state or the new one whatever this says. `Synced` adds the one
/// thing `Atomic` lacks: the record survives the MACHINE going down, because
/// `fsync` put it on the disk rather than in a page cache.
///
/// **`Atomic` IS FOR A RECORD WHOSE LOSS ON POWER FAILURE COSTS NOTHING**, and
/// only on the per-call hook path, where `fsync` is a latency lottery: measured
/// 2026-10-15 on one container, the same capture's sync took 0.09 ms on one call
/// and 211 ms on the next, depending on what else the disk was flushing. A
/// sighting marker that is lost re-explains a class once; a hook's copy of a
/// tool response is lost only with the session whose transcript holds it.
/// Neither is reported to anyone as written, so persist-before-emit has nothing
/// to protect there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Persist {
    /// `fsync` the file (and a published name's directory) before returning.
    Synced,
    /// Publish atomically and return without waiting for the disk.
    Atomic,
}

impl Persist {
    /// `fsync` `file` at the `Synced` tier; nothing at `Atomic`. The one
    /// spelling of the tier for a file, so a third tier changes one place.
    ///
    /// # Errors
    ///
    /// The I/O error a sync returns.
    pub fn sync(self, file: &std::fs::File, path: &Path) -> std::io::Result<()> {
        match self.effective() {
            Persist::Synced => {
                let answer = file.sync_all();
                synced::file(&directory_of(path));
                answer
            }
            Persist::Atomic => Ok(()),
        }
    }

    /// `fsync` `directory` at the `Synced` tier, best-effort, as
    /// [`sync_directory`]; nothing at `Atomic`.
    fn sync_dir(self, directory: &Path) {
        if self.effective() == Persist::Synced {
            sync_directory(directory);
        }
    }
}

impl Persist {
    /// This tier as this process writes it: [`Persist::Atomic`] for every
    /// write once [`unsynced_in_this_process`] has run, else itself.
    fn effective(self) -> Self {
        if UNSYNCED.load(std::sync::atomic::Ordering::Relaxed) {
            Persist::Atomic
        } else {
            self
        }
    }
}

/// Whether [`unsynced_in_this_process`] has run.
static UNSYNCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Every write this process makes from now on publishes at the
/// [`Persist::Atomic`] tier: still never torn, never waiting for the disk.
///
/// FOR AN IN-PROCESS TEST FIXTURE ONLY (CLOUD-2904): a scratch tree that
/// dies with its test has no machine crash to survive, and its fsyncs were
/// half of a 32 ms judgement the 10 ms trophy limit refused. No production
/// path calls it, and a process cannot undo it.
pub fn unsynced_in_this_process() {
    UNSYNCED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Append whole lines to `path` as ONE write, then sync.
///
/// `text` is one or more lines; a missing trailing newline is supplied, so a
/// caller cannot leave the next append glued to its last line. The file is
/// created if absent; its directory must exist.
///
/// # Errors
///
/// Returns the I/O error when the file cannot be opened, written, or synced.
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    let mut buffer = String::with_capacity(text.len() + 1);
    buffer.push_str(text);
    if !buffer.ends_with('\n') {
        buffer.push('\n');
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(buffer.as_bytes())?;
    file.sync_all()
}

/// [`append`] to a LINE store, first dropping a torn tail the file ends with.
///
/// **A torn tail survives only until the next append, unless something drops
/// it** (CLOUD-843, round-2 review). A process killed mid-`write` leaves a final
/// fragment with no newline, and a line reader drops it — but `O_APPEND` writes
/// the next record straight after it, so the two become ONE terminated line: a
/// torn `x … land-stopped` glued to the next container's `h …` reads back as a
/// whole `x` under the old boot, and swallows the new record too. Truncating to
/// the last newline first makes the disk agree with what every reader already
/// discards, so a fragment can never be promoted into a record.
///
/// Only a store with ONE writer per file may use it: the truncation and the
/// append are two operations, and a second writer landing between them would
/// lose its record. The tail is read only when the last byte is not a newline, so
/// the common case costs one one-byte read.
///
/// # Errors
///
/// Returns the I/O error when the file cannot be opened, read, truncated,
/// written, or synced.
pub fn append_whole_lines(path: &Path, text: &str) -> std::io::Result<()> {
    append_whole_lines_as(path, text, Persist::Synced)
}

/// [`append_whole_lines`] at a chosen [`Persist`] tier: the torn tail is still
/// truncated and the lines still land as one write; `Atomic` only skips the
/// wait for the disk.
///
/// # Errors
///
/// As [`append_whole_lines`].
pub fn append_whole_lines_as(path: &Path, text: &str, persist: Persist) -> std::io::Result<()> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut buffer = String::with_capacity(text.len() + 1);
    buffer.push_str(text);
    if !buffer.ends_with('\n') {
        buffer.push('\n');
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    let len = file.metadata()?.len();
    if len > 0 {
        let mut last = [0_u8; 1];
        file.seek(SeekFrom::Start(len - 1))?;
        file.read_exact(&mut last)?;
        if last[0] != b'\n' {
            let mut bytes = Vec::new();
            file.seek(SeekFrom::Start(0))?;
            file.read_to_end(&mut bytes)?;
            let whole = bytes
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |at| at + 1);
            // THROUGH A WRITE HANDLE OF ITS OWN: Windows grants an append-only
            // handle FILE_APPEND_DATA and not FILE_WRITE_DATA, so truncating
            // through `file` is access-denied there. The append itself stays on
            // `file`, so every write still lands at the end. `tests/it/truncate_handle.rs`
            // holds every `set_len` in the crates to this shape (CLOUD-2055).
            std::fs::OpenOptions::new()
                .write(true)
                .open(path)?
                .set_len(u64::try_from(whole).unwrap_or(0))?;
        }
    }
    file.write_all(buffer.as_bytes())?;
    persist.sync(&file, path)
}

/// [`append`], creating the file with `mode` on unix when it does not exist.
///
/// For a ledger whose first byte must already be private: a file created at the
/// umask's default and narrowed afterwards is readable in between.
///
/// # Errors
///
/// Returns the I/O error when the file cannot be opened, written, or synced.
pub fn append_with_mode(path: &Path, text: &str, mode: u32) -> std::io::Result<()> {
    append_with_mode_as(path, text, mode, Persist::Synced)
}

/// [`append_with_mode`] at a chosen [`Persist`] tier. The record is still ONE
/// `write(2)` on an `O_APPEND` handle, so concurrent appenders never interleave;
/// `Atomic` only skips the wait for the disk.
///
/// # Errors
///
/// Returns the I/O error when the file cannot be opened, written, or synced.
pub fn append_with_mode_as(
    path: &Path,
    text: &str,
    mode: u32,
    persist: Persist,
) -> std::io::Result<()> {
    let mut buffer = String::with_capacity(text.len() + 1);
    buffer.push_str(text);
    if !buffer.ends_with('\n') {
        buffer.push('\n');
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path)?;
    file.write_all(buffer.as_bytes())?;
    persist.sync(&file, path)
}

/// Replace `path`'s contents atomically: temp, sync, rename, sync the directory.
///
/// **A symlinked target is resolved first**, so the link survives and its target
/// is what changes — renaming over the link itself would silently replace a link
/// with a file. **An existing file's permission bits are kept**, so a `0600`
/// secret or an executable hook does not come back with the umask's defaults.
///
/// # Errors
///
/// Returns the I/O error when the temp file cannot be created, written, synced
/// or renamed into place. The temp file is removed on every failure path.
pub fn replace(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    replace_as(path, contents, Persist::Synced)
}

/// [`replace`] at a chosen [`Persist`] tier: a reader still sees the old file or
/// the new one, never a torn one; `Atomic` only skips the wait for the disk.
///
/// # Errors
///
/// As [`replace`].
pub fn replace_as(
    path: impl AsRef<Path>,
    contents: impl AsRef<[u8]>,
    persist: Persist,
) -> std::io::Result<()> {
    let target = resolve(path.as_ref());
    let directory = directory_of(&target);
    let temp = temp_beside(&target);
    let written = write_temp_as(&temp, &target, contents.as_ref(), persist)
        .and_then(|()| std::fs::rename(&temp, &target));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    persist.sync_dir(&directory);
    Ok(())
}

/// [`replace`] whose new contents `writer` writes into the temp file, so a caller
/// can stream them in and never hold them whole (CLOUD-3134).
///
/// # Errors
///
/// As [`replace`], and any error `writer` returns.
pub fn replace_with(
    path: impl AsRef<Path>,
    writer: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let target = resolve(path.as_ref());
    let directory = directory_of(&target);
    let temp = temp_beside(&target);
    let written = write_temp_with(&temp, &target, Persist::Synced, writer)
        .and_then(|()| std::fs::rename(&temp, &target));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    Persist::Synced.sync_dir(&directory);
    Ok(())
}

/// Create `path` holding `contents` only if nothing is there yet: `true` when
/// this call created it, `false` when it already existed (CLOUD-2145).
///
/// THE EXISTENCE TEST AND THE WRITE ARE ONE OPERATION, which is the whole point:
/// a check-then-write lets two concurrent callers both see "absent" and both
/// claim the first. The contents go to a synced temp beside the target, and a
/// hard link publishes it — `link(2)` fails with `AlreadyExists` when the name
/// is taken, so exactly one caller wins, and the winner's file is never torn
/// because it was complete before it had a name.
///
/// # Errors
///
/// Any I/O error other than the target already existing; the temp file is
/// removed on every path.
pub fn create_exclusive(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<bool> {
    create_exclusive_as(path, contents, Persist::Synced)
}

/// [`create_exclusive`] at a chosen [`Persist`] tier: exactly one concurrent
/// caller still wins, and the winner's file is still complete before it has a
/// name; `Atomic` only skips the wait for the disk.
///
/// # Errors
///
/// Any I/O error other than the target already existing; the temp file is
/// removed on every path.
pub fn create_exclusive_as(
    path: &Path,
    contents: impl AsRef<[u8]>,
    persist: Persist,
) -> std::io::Result<bool> {
    let directory = directory_of(path);
    let temp = temp_beside(path);
    let linked = write_temp_as(&temp, path, contents.as_ref(), persist)
        .and_then(|()| std::fs::hard_link(&temp, path));
    let _ = std::fs::remove_file(&temp);
    match linked {
        Ok(()) => {
            persist.sync_dir(&directory);
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err),
    }
}

/// Create `path` empty, failing when anything already has the name.
///
/// For a zero-byte MARK whose time carries its meaning: with no contents there
/// is nothing to tear, so it needs neither [`create_exclusive`]'s temp nor its
/// hard link, and works on a filesystem without links.
///
/// # Errors
///
/// `AlreadyExists` when the name is taken, else any I/O error.
pub fn create_empty(path: &Path) -> std::io::Result<()> {
    std::fs::File::create_new(path).map(drop)
}

/// `path`, file or directory, opened for its lock or its times.
///
/// WINDOWS OPENS A DIRECTORY ONLY WITH BACKUP SEMANTICS and writes times only
/// through a handle opened for writing; measured on #1132's `windows` job, a
/// plain `File::open` locked no directory and set no time (the rule `perf.rs`'s
/// sibling stamp records). Elsewhere a read-only handle does both, and is the
/// only handle a directory takes.
///
/// # Errors
///
/// The path cannot be opened (missing, or not permitted).
pub fn open_handle(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(path)
    }
}

/// The directory whose entry a write to `path` creates: its parent, or `.` for a
/// bare name, whose parent is the empty path no directory handle opens.
fn directory_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// The file a write should land on: a symlink's target, else the path itself.
fn resolve(path: &Path) -> PathBuf {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

/// A temp name in the target's own directory, unique to this process and moment,
/// so a rename never crosses a filesystem and two writers never share a temp.
///
/// The per-process sequence is what makes it unique within a process. The clock
/// alone did not: macOS `SystemTime` ticks in microseconds, so two threads of one
/// process drew the same name, and one writer's `create_new` or cleanup hit the
/// other's temp — `exactly_one_of_many_concurrent_creators_wins` red on macOS CI.
/// The draw beside it is std's own per-process random seed, never a clock: it
/// keeps a recycled pid from drawing a name a killed process left behind.
fn temp_beside(target: &Path) -> PathBuf {
    // PROCESS-WIDE: unique temp names within the process, beside its pid
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let draw = {
        use std::hash::{BuildHasher as _, Hasher as _};
        std::hash::RandomState::new().build_hasher().finish()
    };
    let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    temp_name(target, std::process::id(), draw, sequence)
}

/// The temp name for one draw: process, random draw and sequence, so a name repeats
/// only if all three do.
fn temp_name(target: &Path, pid: u32, draw: u64, sequence: u64) -> PathBuf {
    let name = target
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
    target.with_file_name(format!(".{name}.{pid}.{draw}.{sequence}.tmp"))
}

/// Whether a file name is one of [`temp_name`]'s: a write in flight, or one a
/// kill stranded between its sync and its rename, never the target itself. A
/// reader listing a directory these writes land in skips it. The leading dot is
/// the mark: `temp_name` always draws one, and a target named with one is not a
/// target these writes serve.
#[must_use]
pub fn is_temp(name: &str) -> bool {
    name.starts_with('.')
}

fn write_temp_as(
    temp: &Path,
    target: &Path,
    contents: &[u8],
    persist: Persist,
) -> std::io::Result<()> {
    write_temp_with(temp, target, persist, |file| file.write_all(contents))
}

/// Create `temp` with `target`'s permission bits, fill it through `writer`, and
/// sync it at `persist`.
fn write_temp_with(
    temp: &Path,
    target: &Path,
    persist: Persist,
    writer: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)?;
    if let Ok(existing) = std::fs::metadata(target) {
        file.set_permissions(existing.permissions())?;
    }
    writer(&mut file)?;
    persist.sync(&file, temp)
}

/// Sync the directory entry a rename created, so the rename survives a crash.
///
/// Best-effort and unix-only: Windows has no directory handle to sync, and a
/// failure here leaves a fully written file whose NAME may not yet be durable —
/// strictly better than the torn file this module exists to prevent.
fn sync_directory(directory: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = std::fs::File::open(directory) {
        let _ = handle.sync_all();
        synced::directory(directory);
    }
    #[cfg(not(unix))]
    let _ = directory;
}

/// Mark the file at `path` executable (`0o755`); a no-op off unix, where the
/// extension carries it (CLOUD-2789).
///
/// The one copy: `engine` and `provision` each carried their own, and a test in
/// `git` reached up into `engine` for its.
///
/// # Errors
///
/// The permissions cannot be set.
#[cfg(unix)]
pub fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Mark the file at `path` executable; off unix the extension carries it.
///
/// # Errors
///
/// None off unix.
#[cfg(not(unix))]
pub fn make_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// What was asked of the disk, per directory, for a case to read (CLOUD-2509):
/// a skipped sync leaves the same bytes in the page cache as one that ran, so
/// the call, counted, is the only observable before a power loss.
///
/// KEYED BY DIRECTORY, NEVER BY THREAD (CLOUD-2904): a case asks about its own
/// scratch directory, which isolates concurrent cases without a thread-scoped
/// cell (banned: an async task resumes on another thread), and a case outside
/// the crate can ask too. A counted sync is already a disk wait, so the count
/// costs nothing it adds to.
#[doc(hidden)]
pub mod synced {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    static SYNCS: std::sync::Mutex<BTreeMap<PathBuf, (u64, u64)>> =
        std::sync::Mutex::new(BTreeMap::new());

    fn add(directory: &Path, file: u64, dir: u64) {
        if let Ok(mut syncs) = SYNCS.lock() {
            let entry = syncs.entry(directory.to_path_buf()).or_default();
            entry.0 += file;
            entry.1 += dir;
        }
    }

    pub(super) fn file(directory: &Path) {
        add(directory, 1, 0);
    }

    #[cfg(unix)]
    pub(super) fn directory(directory: &Path) {
        add(directory, 0, 1);
    }

    /// `(files, directories)` synced in `directory` so far.
    #[must_use]
    pub fn under(directory: &Path) -> (u64, u64) {
        SYNCS
            .lock()
            .ok()
            .and_then(|syncs| syncs.get(directory).copied())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[expect(
    clippy::expect_used,
    reason = "a fixture that cannot be written is a broken test, not a reachable path"
)]
mod tests {
    use super::*;

    /// A fresh directory for this case under the temp dir, named by this process.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("durable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        assert!(dir.is_dir(), "scratch");
        dir
    }

    /// CLOUD-2509: the tier decides which syncs are ASKED FOR, which is all a
    /// case can see of a sync — its effect shows only after power loss. Fails
    /// by: `Synced` skipping the file's or the directory's sync, or `Atomic`
    /// paying for either.
    #[test]
    fn only_the_synced_tier_asks_the_disk() {
        let dir = scratch("tiers");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(dir.join("record"))
            .expect("the record opens");
        let record = dir.join("record");
        let before = synced::under(&dir);
        Persist::Atomic
            .sync(&file, &record)
            .expect("an atomic sync is nothing");
        Persist::Atomic.sync_dir(&dir);
        assert_eq!(synced::under(&dir), before, "Atomic waits for no disk");
        Persist::Synced
            .sync(&file, &record)
            .expect("the file syncs");
        Persist::Synced.sync_dir(&dir);
        // A directory has a handle to sync only on unix.
        let directories = u64::from(cfg!(unix));
        assert_eq!(
            synced::under(&dir),
            (before.0 + 1, before.1 + directories),
            "Synced syncs the file and its directory"
        );
    }

    /// A REPLACE IS DURABLE WHEN IT RETURNS (CLOUD-2904): it syncs the file it
    /// wrote and the directory its rename published the name in. The trophy
    /// runs its fixtures on tmpfs, where an fsync costs nothing and proves
    /// nothing, so this is where a replace's syncs are asserted.
    ///
    /// Fails by: a replace that returns before the file reaches the disk, or
    /// whose new name can be lost to a crash.
    #[test]
    fn a_replace_syncs_its_file_and_its_directory() {
        let dir = scratch("replace-syncs");
        let before = synced::under(&dir);
        replace(dir.join("record"), "whole").expect("the record publishes");
        let directories = u64::from(cfg!(unix));
        assert_eq!(
            synced::under(&dir),
            (before.0 + 1, before.1 + directories),
            "the file and its directory synced"
        );
    }

    /// Fails by: a bare name synced through the empty path, which opens nothing.
    #[test]
    fn a_bare_name_lives_in_the_current_directory() {
        assert_eq!(directory_of(Path::new("file")), PathBuf::from("."));
        assert_eq!(directory_of(Path::new("dir/file")), PathBuf::from("dir"));
    }

    /// Fails by: a regular file resolved as a link would be, so a write lands
    /// on its canonical spelling rather than the path the caller named.
    #[test]
    fn only_a_symlink_is_resolved() {
        let dir = scratch("resolve");
        std::fs::create_dir_all(dir.join("sub")).expect("sub");
        std::fs::write(dir.join("file"), "x").expect("file");
        let named = dir.join("sub").join("..").join("file");
        assert_eq!(resolve(&named), named);
    }

    /// The macOS case, made deterministic: one process, one clock reading, two
    /// draws. Only the sequence can tell them apart.
    #[test]
    fn two_draws_in_one_instant_get_two_names() {
        let target = Path::new("dir/mark");
        assert_ne!(
            temp_name(target, 7, 1_000, 0),
            temp_name(target, 7, 1_000, 1),
            "same process, same instant, different draw"
        );
    }

    /// `is_temp` recognises every name `temp_name` draws, and not the target.
    #[test]
    fn a_drawn_temp_is_recognised_and_its_target_is_not() {
        let target = Path::new("dir/4242");
        let temp = temp_name(target, 7, 1_000, 0);
        let drawn = temp.file_name().and_then(std::ffi::OsStr::to_str);
        assert_eq!(drawn.map(is_temp), Some(true));
        assert!(!is_temp("4242"));
    }
}
