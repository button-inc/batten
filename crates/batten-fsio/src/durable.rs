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
    pub fn sync(self, file: &std::fs::File) -> std::io::Result<()> {
        self.on(&Hardware).file(file)
    }

    /// This tier's waits, asked of `disk`.
    fn on(self, disk: &dyn Disk) -> Waits<'_> {
        Waits {
            persist: self,
            disk,
        }
    }
}

/// What a write asks of the disk before it returns. A skipped sync leaves the
/// same bytes in the page cache as one that ran, so the request is the only
/// thing a case can see before a power loss, and a spy here sees it.
trait Disk {
    /// Put `file`'s bytes on the disk.
    fn file(&self, file: &std::fs::File) -> std::io::Result<()>;
    /// Put the names in `directory` on the disk, best-effort.
    fn directory(&self, directory: &Path);
}

/// The machine's own disk.
struct Hardware;

impl Disk for Hardware {
    fn file(&self, file: &std::fs::File) -> std::io::Result<()> {
        file.sync_all()
    }

    fn directory(&self, directory: &Path) {
        sync_directory(directory);
    }
}

/// One write's tier and the disk it waits on.
#[derive(Clone, Copy)]
struct Waits<'a> {
    persist: Persist,
    disk: &'a dyn Disk,
}

impl Waits<'_> {
    /// `fsync` `file` at the `Synced` tier; nothing at `Atomic`.
    fn file(self, file: &std::fs::File) -> std::io::Result<()> {
        match self.persist {
            Persist::Synced => self.disk.file(file),
            Persist::Atomic => Ok(()),
        }
    }

    /// `fsync` `directory` at the `Synced` tier, best-effort, as
    /// [`sync_directory`]; nothing at `Atomic`.
    fn directory(self, directory: &Path) {
        match self.persist {
            Persist::Synced => self.disk.directory(directory),
            Persist::Atomic => {}
        }
    }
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
    append_as(path, text, Persist::Synced)
}

/// [`append`] at a chosen [`Persist`] tier.
///
/// # Errors
///
/// As [`append`].
pub fn append_as(path: &Path, text: &str, persist: Persist) -> std::io::Result<()> {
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
    persist.sync(&file)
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
    persist.sync(&file)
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
    persist.sync(&file)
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
    replace_through(path.as_ref(), persist.on(&Hardware), |file| {
        file.write_all(contents.as_ref())
    })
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
    replace_through(path.as_ref(), Persist::Synced.on(&Hardware), writer)
}

/// Every replace: `writer` fills a temp beside the target, renamed over it, and
/// the file and the name both wait as `waits` says.
fn replace_through(
    path: &Path,
    waits: Waits<'_>,
    writer: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let target = resolve(path);
    let directory = directory_of(&target);
    let temp = temp_beside(&target);
    let written = write_temp_with(&temp, &target, waits, writer)
        .and_then(|()| std::fs::rename(&temp, &target));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    waits.directory(&directory);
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
    create_exclusive_through(path, contents.as_ref(), persist.on(&Hardware))
}

/// Every exclusive creation: the file and the name both wait as `waits` says.
fn create_exclusive_through(
    path: &Path,
    contents: &[u8],
    waits: Waits<'_>,
) -> std::io::Result<bool> {
    let directory = directory_of(path);
    let temp = temp_beside(path);
    let linked = write_temp_with(&temp, path, waits, |file| file.write_all(contents))
        .and_then(|()| std::fs::hard_link(&temp, path));
    let _ = std::fs::remove_file(&temp);
    match linked {
        Ok(()) => {
            waits.directory(&directory);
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

/// Create `temp` with `target`'s permission bits, fill it through `writer`, and
/// wait for it as `waits` says.
fn write_temp_with(
    temp: &Path,
    target: &Path,
    waits: Waits<'_>,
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
    waits.file(&file)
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

    /// A disk that records what it was asked, owned by one case.
    #[derive(Default)]
    struct Asked {
        files: std::cell::Cell<u64>,
        directories: std::cell::RefCell<Vec<PathBuf>>,
    }

    impl Asked {
        /// The files synced, and how often `directory` was.
        fn of(&self, directory: &Path) -> (u64, usize) {
            let asked = self.directories.borrow();
            (
                self.files.get(),
                asked.iter().filter(|dir| *dir == directory).count(),
            )
        }
    }

    impl Disk for Asked {
        fn file(&self, _file: &std::fs::File) -> std::io::Result<()> {
            self.files.set(self.files.get() + 1);
            Ok(())
        }

        fn directory(&self, directory: &Path) {
            self.directories.borrow_mut().push(directory.to_path_buf());
        }
    }

    /// CLOUD-2509: the tier decides which syncs are ASKED FOR, which is all a
    /// case can see of a sync — its effect shows only after power loss. Fails
    /// by: `Synced` skipping the file's or the directory's sync, or `Atomic`
    /// paying for either.
    #[test]
    fn only_the_synced_tier_asks_the_disk() {
        let dir = scratch("tiers");
        let file = std::fs::File::create(dir.join("record")).expect("the record opens");
        let asked = |persist: Persist| {
            let disk = Asked::default();
            persist.on(&disk).file(&file).expect("the file syncs");
            persist.on(&disk).directory(&dir);
            disk.of(&dir)
        };
        assert_eq!(asked(Persist::Atomic), (0, 0), "Atomic waits for no disk");
        assert_eq!(
            asked(Persist::Synced),
            (1, 1),
            "Synced syncs the file and its directory"
        );
    }

    /// Fails by: the public `sync` never reaching the disk, seen by the one
    /// error a real sync gives a handle that cannot be synced: a file of
    /// Linux's procfs, which no other platform has.
    #[test]
    fn the_public_sync_asks_the_machines_own_disk() {
        if cfg!(not(target_os = "linux")) {
            return;
        }
        let unsyncable = std::fs::File::open("/proc/self/stat").expect("procfs opens");
        assert!(Persist::Synced.sync(&unsyncable).is_err());
        Persist::Atomic
            .sync(&unsyncable)
            .expect("Atomic asks nothing");
    }

    /// A PUBLISHED NAME IS DURABLE WHEN ITS WRITE RETURNS (CLOUD-2904): a
    /// replace and an exclusive create each sync the file they wrote and the
    /// directory the name landed in.
    ///
    /// Fails by: either returning before the file reaches the disk, or with a
    /// new name a crash can lose; or a creation that lost the name syncing a
    /// directory it did not change.
    #[test]
    fn a_published_name_syncs_its_file_and_its_directory() {
        let dir = scratch("publish-syncs");
        let replaced = Asked::default();
        replace_through(&dir.join("record"), Persist::Synced.on(&replaced), |file| {
            file.write_all(b"whole")
        })
        .expect("the record publishes");
        assert_eq!(replaced.of(&dir), (1, 1));
        let create = |disk: &Asked| {
            create_exclusive_through(&dir.join("mark"), b"mine", Persist::Synced.on(disk))
                .expect("the creation answers")
        };
        let (won, lost) = (Asked::default(), Asked::default());
        assert_eq!((create(&won), won.of(&dir)), (true, (1, 1)));
        assert_eq!((create(&lost), lost.of(&dir)), (false, (1, 0)));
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
