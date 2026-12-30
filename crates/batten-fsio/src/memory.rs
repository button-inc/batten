//! An in-memory [`Files`], one per case: the ecosystem's `vfs::MemoryFS`,
//! held to the disk's answers by
//! `the_memory_files_answer_what_the_disk_answers`. Only test builds turn the
//! `memory` feature on.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::files::{Files, Held, Kind, Meta};

/// An in-memory filesystem, one per case: `vfs`'s `MemoryFS`. Cloning it
/// shares the same files, so a factory hands a run and its assertions one
/// filesystem.
#[derive(Debug, Clone)]
pub struct Memory {
    root: vfs::VfsPath,
    /// The paths whose lock is held: sharing IS the subject here, so a
    /// mutex, shared by every clone as the files are.
    held: std::sync::Arc<LockTable>,
    /// The mode each path was given ([`Files::restrict`],
    /// [`Files::make_executable`]): what the disk would record, shared by
    /// every clone as the files are.
    modes: Modes,
    /// Which file each path holds ([`Files::file_id`]): numbered when
    /// first asked, the number dropped by a replace or a removal and
    /// carried by a rename, as the disk's inode is.
    ids: Ids,
    /// How many writes asked to wait for the disk ([`Memory::waited`]),
    /// shared by every clone as the files are.
    waited: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

/// The file numbers a filesystem and its clones share: the next number,
/// and each numbered path's.
type Ids = std::sync::Arc<std::sync::Mutex<Numbers>>;

/// The next file number, and each numbered path's.
type Numbers = (u64, std::collections::BTreeMap<Vec<String>, u64>);

/// The mode table a filesystem and its clones share.
type Modes = std::sync::Arc<std::sync::Mutex<ModeOf>>;

/// Each path given a mode, with that mode; an absent path has the default.
type ModeOf = std::collections::BTreeMap<Vec<String>, Mode>;

/// The parts of a disk mode the seam can ask about.
#[derive(Debug, Clone, Copy, Default)]
struct Mode {
    private: bool,
    executable: bool,
}

/// The paths locked now, each with the thread that took it.
type Holders = std::collections::BTreeMap<Vec<String>, std::thread::ThreadId>;

/// The lock table a filesystem and its clones share.
#[derive(Debug, Default)]
struct LockTable {
    holders: std::sync::Mutex<Holders>,
    /// Told at every release, so a waiter in [`Files::lock`] looks again.
    freed: std::sync::Condvar,
}

/// Why the lock table answers nothing: a case's thread panicked holding it.
const POISONED: &str = "the held-lock table is poisoned";

impl LockTable {
    /// The table, locked for one change.
    fn table(&self) -> io::Result<std::sync::MutexGuard<'_, Holders>> {
        self.holders.lock().map_err(|_| io::Error::other(POISONED))
    }
}

/// A held lock's release: its path leaves the table when it drops.
struct Release {
    held: std::sync::Arc<LockTable>,
    path: Vec<String>,
}

impl Drop for Release {
    fn drop(&mut self) {
        if let Ok(mut held) = self.held.table() {
            held.remove(&self.path);
        }
        self.held.freed.notify_all();
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

impl Memory {
    /// An empty filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self::rooted(vfs::VfsPath::new(vfs::MemoryFS::new()))
    }

    /// A filesystem over `root`, its tables empty.
    fn rooted(root: vfs::VfsPath) -> Self {
        Self {
            root,
            held: std::sync::Arc::default(),
            modes: Modes::default(),
            ids: Ids::default(),
            waited: std::sync::Arc::default(),
        }
    }

    /// How many writes so far asked to wait for the disk
    /// ([`Persist::Synced`](crate::durable::Persist::Synced)): what a case
    /// reads to hold a writer to its tier.
    #[must_use]
    pub fn waited(&self) -> usize {
        self.waited.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Count a write's tier. Memory holds nothing a power failure could lose,
    /// so every tier is otherwise the same operation.
    fn asked(&self, persist: crate::durable::Persist) {
        if persist == crate::durable::Persist::Synced {
            self.waited
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// The guard on the lock just taken at `path`.
    fn release(&self, path: Vec<String>) -> Held {
        Held::while_alive(Release {
            held: self.held.clone(),
            path,
        })
    }

    /// The file-number table, locked for one change.
    fn numbered(&self) -> io::Result<std::sync::MutexGuard<'_, Numbers>> {
        self.ids
            .lock()
            .map_err(|_| io::Error::other("the file-number table is poisoned"))
    }

    /// The mode table, locked for one change.
    fn marked(&self) -> io::Result<std::sync::MutexGuard<'_, ModeOf>> {
        self.modes
            .lock()
            .map_err(|_| io::Error::other("the mode table is poisoned"))
    }

    /// The mode of what is at `path`.
    fn mode(&self, path: &Path) -> io::Result<Mode> {
        self.meta(path)?;
        Ok(self
            .marked()?
            .get(&Self::parts(path))
            .copied()
            .unwrap_or_default())
    }

    /// THE FACTORY: a fresh filesystem whose `/` is the recorded tree at
    /// `recorded` (on disk, committed: a case's whole world — repository,
    /// data directory, home). `vfs`'s own `OverlayFS`, as the crate
    /// documents it: the recording is the read-only lower layer, a
    /// `MemoryFS` the upper, so a case's overrides (a write, a removal)
    /// land in its own memory and the recording is never written. Every
    /// case calls it for its own copy.
    #[must_use]
    pub fn seeded(recorded: &Path) -> Self {
        let upper = vfs::VfsPath::new(vfs::MemoryFS::new());
        let lower = vfs::VfsPath::new(vfs::PhysicalFS::new(recorded));
        Self::rooted(vfs::VfsPath::new(vfs::OverlayFS::new(&[upper, lower])))
    }

    /// A fresh directory `/name` in this filesystem, made and returned:
    /// the in-memory counterpart of a case's scratch directory, owned by
    /// the case that owns this filesystem.
    ///
    /// # Panics
    ///
    /// When the directory cannot be made, which an empty in-memory
    /// filesystem never refuses.
    #[must_use]
    pub fn scratch(&self, name: &str) -> PathBuf {
        let dir = Path::new("/").join(name);
        fixture(self.create_dir_all(&dir));
        dir
    }

    /// `text` at `path` under `root`, its directories made: one line of a
    /// case's fixture.
    ///
    /// # Panics
    ///
    /// The path cannot be written, which is a broken case.
    pub fn put(&self, root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fixture(
            self.create_dir_all(file.parent().unwrap_or(root))
                .and_then(|()| crate::files::FilesAt::write_at(self, &file, text)),
        );
    }

    /// THE RECORDER'S HALF: the tree a real run left at `produced` (on
    /// disk) copied to a new directory `into`, by `vfs`'s own `copy_dir`
    /// between two `PhysicalFS` roots, so [`Memory::seeded`] reads back
    /// exactly what the run wrote. Returns the number of files copied.
    ///
    /// # Errors
    ///
    /// When `into` already exists, or a file cannot be read or written.
    pub fn record(produced: &Path, into: &Path) -> io::Result<u64> {
        let parent = into.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a recording needs a parent")
        })?;
        let name = into.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a recording needs a name")
        })?;
        std::fs::create_dir_all(parent)?;
        let from = vfs::VfsPath::new(vfs::PhysicalFS::new(produced));
        let to = vfs::VfsPath::new(vfs::PhysicalFS::new(parent))
            .join(name.to_string_lossy())
            .map_err(|error| io::Error::other(error.to_string()))?;
        from.copy_dir(&to)
            .map_err(|error| io::Error::other(error.to_string()))
    }

    /// The names along the absolute `path`, `.` dropped and `..` taking
    /// its parent away, as the kernel resolves them where no link is.
    fn parts(path: &Path) -> Vec<String> {
        let mut parts = Vec::new();
        for part in path.components() {
            match part {
                std::path::Component::Normal(name) => {
                    parts.push(name.to_string_lossy().into_owned());
                }
                std::path::Component::ParentDir => {
                    parts.pop();
                }
                _ => {}
            }
        }
        parts
    }

    /// The `vfs` path for the absolute `path`.
    fn at(&self, path: &Path) -> io::Result<vfs::VfsPath> {
        let relative = Self::parts(path);
        if relative.is_empty() {
            return Ok(self.root.clone());
        }
        // A FILE ALONG THE WAY IS NOT ABSENCE: the kernel answers a path
        // under a file `NotADirectory` (Windows `NotFound`), and a caller
        // reading it as "nothing there" reports a store missing that it
        // could not look into.
        let mut walk = self.root.clone();
        for part in &relative[..relative.len() - 1] {
            walk = walk.join(part).map_err(io_error)?;
            if walk.is_file().map_err(io_error)? {
                let kind = if cfg!(windows) {
                    io::ErrorKind::NotFound
                } else {
                    io::ErrorKind::NotADirectory
                };
                return Err(io::Error::new(kind, "not a directory"));
            }
        }
        self.root.join(relative.join("/")).map_err(io_error)
    }
}

/// A `vfs` error as the `io::Error` the disk would have answered.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the shape `map_err` hands every vfs error to"
)]
fn io_error(error: vfs::VfsError) -> io::Error {
    let kind = match error.kind() {
        vfs::error::VfsErrorKind::FileNotFound => io::ErrorKind::NotFound,
        vfs::error::VfsErrorKind::DirectoryExists | vfs::error::VfsErrorKind::FileExists => {
            io::ErrorKind::AlreadyExists
        }
        vfs::error::VfsErrorKind::IoError(error) => error.kind(),
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, error.to_string())
}

/// `NotFound` unless the directory holding `path` exists, as the disk
/// refuses a write into a missing directory.
fn parent_must_exist(path: &vfs::VfsPath) -> io::Result<()> {
    if path.parent().is_dir().map_err(io_error)? {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"))
    }
}

/// One line of a case's fixture, laid down.
///
/// # Panics
///
/// When it was refused: a case's own empty store refusing its fixture is a
/// broken test.
#[expect(
    clippy::expect_used,
    reason = "a case's own empty store refusing its fixture is a broken test"
)]
fn fixture(laid: io::Result<()>) {
    laid.expect("the case's own store takes its fixture");
}

/// `IsADirectory` where `path` is one, as the disk refuses bytes written
/// there: a writer told "written" would report a record nothing holds.
fn no_directory(path: &vfs::VfsPath) -> io::Result<()> {
    if path.is_dir().map_err(io_error)? {
        Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "is a directory",
        ))
    } else {
        Ok(())
    }
}

/// The directory at `path`, or the disk's refusal to remove what is not one:
/// `NotADirectory` over a file, which "already gone" would hide, and
/// `NotFound` where nothing is.
fn only_directory(path: &vfs::VfsPath) -> io::Result<()> {
    if path.is_dir().map_err(io_error)? {
        Ok(())
    } else if path.exists().map_err(io_error)? {
        Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "not a directory",
        ))
    } else {
        Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"))
    }
}

/// `DirectoryNotEmpty` unless the directory at `path` holds nothing.
fn only_empty(path: &vfs::VfsPath) -> io::Result<()> {
    if path.read_dir().map_err(io_error)?.next().is_some() {
        Err(io::Error::new(
            io::ErrorKind::DirectoryNotEmpty,
            "directory not empty",
        ))
    } else {
        Ok(())
    }
}

impl Memory {
    /// vfs's own seekable reader for the file at `path`.
    fn opened(&self, path: &Path) -> io::Result<Box<dyn vfs::SeekAndRead + Send>> {
        let at = self.at(path)?;
        // A DIRECTORY IS NOT ABSENT: the disk fails its read with
        // `IsADirectory`, and a loader that took it for `NotFound` would
        // answer an unreadable authority with defaults.
        if at.is_dir().map_err(io_error)? {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "is a directory",
            ));
        }
        if !at.is_file().map_err(io_error)? {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such file"));
        }
        at.open_file().map_err(io_error)
    }
}

impl Files for Memory {
    fn absolute(&self, path: &Path) -> PathBuf {
        Path::new("/").join(path)
    }

    fn open(&self, path: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        Ok(Box::new(self.opened(path)?))
    }

    fn open_from(&self, path: &Path, offset: u64) -> io::Result<Box<dyn io::Read + Send>> {
        use io::Seek as _;
        let mut file = self.opened(path)?;
        // CLAMPED TO THE END: vfs 0.13's reader subtracts its position from
        // its length and panics past the end, where the disk reads nothing.
        let len = self.meta(path)?.len;
        file.seek(io::SeekFrom::Start(offset.min(len)))?;
        Ok(Box::new(file))
    }

    fn open_ranged(&self, path: &Path) -> io::Result<Box<dyn crate::files::Ranged>> {
        Ok(Box::new(self.opened(path)?))
    }

    fn replace_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: crate::durable::Persist,
    ) -> io::Result<()> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        no_directory(&at)?;
        self.asked(persist);
        // ATOMIC BY CONSTRUCTION: the bytes are in place before the
        // writer is dropped, and nothing else reads this filesystem.
        let mut file = at.create_file().map_err(io_error)?;
        file.write_all(contents)?;
        file.flush()?;
        // A NEW FILE UNDER THE OLD ONE'S MODE, as the disk's replace gives the
        // new inode it renames into place the target's permission bits: the
        // number is gone, the mode stays.
        self.numbered()?.1.remove(&Self::parts(path));
        Ok(())
    }

    fn restrict(&self, path: &Path) -> io::Result<()> {
        self.meta(path)?;
        self.marked()?.entry(Self::parts(path)).or_default().private = true;
        Ok(())
    }

    fn is_private(&self, path: &Path) -> io::Result<bool> {
        Ok(self.mode(path)?.private)
    }

    fn make_executable(&self, path: &Path) -> io::Result<()> {
        self.meta(path)?;
        // `0755` WHATEVER IT WAS, as the disk sets it: no longer owner-only.
        self.marked()?.insert(
            Self::parts(path),
            Mode {
                private: false,
                executable: true,
            },
        );
        Ok(())
    }

    fn is_executable(&self, path: &Path) -> io::Result<bool> {
        Ok(self.mode(path)?.executable)
    }

    // Every tier is already met once the path is there.
    fn persist(&self, path: &Path, persist: crate::durable::Persist) -> io::Result<()> {
        self.meta(path)?;
        self.asked(persist);
        Ok(())
    }

    // vfs's own writer: its bytes land on flush and on drop, as a
    // buffered disk file's do.
    fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        no_directory(&at)?;
        Ok(Box::new(at.create_file().map_err(io_error)?))
    }

    fn extend(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        no_directory(&at)?;
        let end = if at.exists().map_err(io_error)? {
            at.append_file()
        } else {
            at.create_file()
        };
        Ok(Box::new(end.map_err(io_error)?))
    }

    fn append_as(
        &self,
        path: &Path,
        text: &str,
        persist: crate::durable::Persist,
    ) -> io::Result<()> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        no_directory(&at)?;
        self.asked(persist);
        let mut line = String::with_capacity(text.len() + 1);
        line.push_str(text);
        if !line.ends_with('\n') {
            line.push('\n');
        }
        let mut file = if at.exists().map_err(io_error)? {
            at.append_file().map_err(io_error)?
        } else {
            at.create_file().map_err(io_error)?
        };
        file.write_all(line.as_bytes())?;
        file.flush()
    }

    fn append_whole_lines_as(
        &self,
        path: &Path,
        text: &str,
        persist: crate::durable::Persist,
    ) -> io::Result<()> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        if at.exists().map_err(io_error)? {
            let mut bytes = Vec::new();
            io::Read::read_to_end(&mut self.open(path)?, &mut bytes)?;
            if bytes.last().is_some_and(|last| *last != b'\n') {
                let whole = bytes
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .map_or(0, |at| at + 1);
                self.replace_as(path, &bytes[..whole], crate::durable::Persist::Atomic)?;
            }
        }
        self.append_as(path, text, persist)
    }

    fn create_exclusive_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: crate::durable::Persist,
    ) -> io::Result<bool> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        if at.exists().map_err(io_error)? {
            return Ok(false);
        }
        self.replace_as(path, contents, persist)?;
        Ok(true)
    }

    fn try_lock(&self, path: &Path) -> io::Result<Option<Held>> {
        // The lock file is created as the disk creates it: its directory
        // must exist, and a file already there is kept.
        self.create_exclusive(path, b"")?;
        let key = Self::parts(path);
        let mut held = self.held.table()?;
        if held.contains_key(&key) {
            return Ok(None);
        }
        held.insert(key.clone(), std::thread::current().id());
        Ok(Some(self.release(key)))
    }

    fn lock(&self, path: &Path, parked: &mut dyn FnMut()) -> io::Result<Held> {
        self.create_exclusive(path, b"")?;
        let key = Self::parts(path);
        let own = std::thread::current().id();
        let mut held = self.held.table()?;
        while let Some(holder) = held.get(&key) {
            if *holder == own {
                return Err(crate::files::own_lock(path));
            }
            parked();
            held = self
                .held
                .freed
                .wait(held)
                .map_err(|_| io::Error::other(POISONED))?;
        }
        held.insert(key.clone(), own);
        Ok(self.release(key))
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.at(path)?.create_dir_all().map_err(io_error)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        let at = self.at(path)?;
        parent_must_exist(&at)?;
        // The overlay asks only its writable layer, so a directory the
        // recording holds is refused here; between callers vfs's own map
        // entry decides which one made it.
        if at.exists().map_err(io_error)? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        at.create_dir().map_err(io_error)
    }

    fn list(&self, path: &Path) -> io::Result<Vec<String>> {
        let at = self.at(path)?;
        if !at.is_dir().map_err(io_error)? {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"));
        }
        // THE OVERLAY'S BOOKKEEPING IS NOT A FILE: `OverlayFS` marks a
        // removal from the recording in `.whiteout` at its writable root
        // (vfs documents it), which the disk never holds.
        let root = Self::parts(path).is_empty();
        let mut names: Vec<String> = at
            .read_dir()
            .map_err(io_error)?
            .map(|entry| entry.filename())
            .filter(|name| !(root && name == ".whiteout"))
            .collect();
        names.sort();
        Ok(names)
    }

    fn meta(&self, path: &Path) -> io::Result<Meta> {
        let meta = self.at(path)?.metadata().map_err(io_error)?;
        Ok(match meta.file_type {
            vfs::VfsFileType::Directory => Meta {
                len: 0,
                kind: Kind::Dir,
            },
            vfs::VfsFileType::File => Meta {
                len: meta.len,
                kind: Kind::File,
            },
        })
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (from_key, to_key) = (Self::parts(from), Self::parts(to));
        let (from, to) = (self.at(from)?, self.at(to)?);
        if !from.exists().map_err(io_error)? {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such file"));
        }
        parent_must_exist(&to)?;
        // A RENAME REPLACES, as POSIX's does, a file by a file and an EMPTY
        // directory by a directory; `vfs` refuses an existing destination, so
        // it goes first.
        if from.is_dir().map_err(io_error)? {
            if to.exists().map_err(io_error)? {
                only_directory(&to)?;
                only_empty(&to)?;
                to.remove_dir().map_err(io_error)?;
            }
            from.move_dir(&to).map_err(io_error)?;
        } else {
            no_directory(&to)?;
            if to.exists().map_err(io_error)? {
                to.remove_file().map_err(io_error)?;
            }
            from.move_file(&to).map_err(io_error)?;
        }
        // What moved keeps its mode and its number, with everything under a
        // directory; the replaced one's are gone.
        let moved = |key: &Vec<String>| {
            key.strip_prefix(from_key.as_slice())
                .map(|under| [to_key.as_slice(), under].concat())
        };
        let mut marked = self.marked()?;
        *marked = std::mem::take(&mut *marked)
            .into_iter()
            .filter(|(key, _)| !key.starts_with(&to_key))
            .map(|(key, mode)| (moved(&key).unwrap_or(key), mode))
            .collect();
        drop(marked);
        let mut numbered = self.numbered()?;
        numbered.1 = std::mem::take(&mut numbered.1)
            .into_iter()
            .filter(|(key, _)| !key.starts_with(&to_key))
            .map(|(key, number)| (moved(&key).unwrap_or(key), number))
            .collect();
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let at = self.at(path)?;
        // A DIRECTORY IS REFUSED, NOT ABSENT, as the disk refuses it: a
        // caller reading `NotFound` as "already gone" would report a
        // removal that never happened.
        if at.is_dir().map_err(io_error)? {
            return Err(io::Error::new(io::ErrorKind::IsADirectory, "a directory"));
        }
        if !at.is_file().map_err(io_error)? {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such file"));
        }
        at.remove_file().map_err(io_error)?;
        self.marked()?.remove(&Self::parts(path));
        self.numbered()?.1.remove(&Self::parts(path));
        Ok(())
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        let at = self.at(path)?;
        only_directory(&at)?;
        at.remove_dir_all().map_err(io_error)?;
        let gone = Self::parts(path);
        self.marked()?
            .retain(|marked, _| !marked.starts_with(&gone));
        self.numbered()?
            .1
            .retain(|numbered, _| !numbered.starts_with(&gone));
        Ok(())
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        let at = self.at(path)?;
        only_directory(&at)?;
        only_empty(&at)?;
        at.remove_dir().map_err(io_error)?;
        self.marked()?.remove(&Self::parts(path));
        Ok(())
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut self.open(from)?, &mut bytes)?;
        self.replace(to, &bytes)?;
        // A copy copies the mode, as the disk's does.
        let mut marked = self.marked()?;
        if let Some(mode) = marked.get(&Self::parts(from)).copied() {
            marked.insert(Self::parts(to), mode);
        }
        Ok(bytes.len() as u64)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        // NO LINKS LIVE HERE: `MemoryFS` holds files and directories
        // only, so resolving `.` and `..` is the whole of it.
        self.meta(path)?;
        Ok(Path::new("/").join(Self::parts(path).join("/")))
    }

    fn symlink_meta(&self, path: &Path) -> io::Result<Meta> {
        self.meta(path)
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        self.meta(path)?;
        Err(io::Error::new(io::ErrorKind::InvalidInput, "not a link"))
    }

    /// The modification time `vfs` records on every write
    /// (`MemoryFS` sets it to now), with the length and the path, which
    /// together name one file as the disk's device and inode do: so a
    /// cache over this double believes an entry until the file is written
    /// again, as one over the disk does (CLOUD-2904 AU31).
    fn file_id(&self, path: &Path) -> Option<String> {
        if !self.at(path).ok()?.is_file().ok()? {
            return None;
        }
        let mut numbered = self.numbered().ok()?;
        let (next, ids) = &mut *numbered;
        let number = *ids.entry(Self::parts(path)).or_insert_with(|| {
            *next += 1;
            *next
        });
        Some(format!("memory:{number}"))
    }

    fn identity(&self, path: &Path) -> Option<(String, std::time::Duration)> {
        let meta = self.at(path).ok()?.metadata().ok()?;
        if meta.file_type != vfs::VfsFileType::File {
            return None;
        }
        let modified = meta.modified?.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some((
            format!(
                "memory:{}:{}:{}.{}",
                path.display(),
                meta.len,
                modified.as_secs(),
                modified.subsec_nanos()
            ),
            modified,
        ))
    }

    fn modified(&self, path: &Path) -> Option<std::time::SystemTime> {
        self.at(path).ok()?.metadata().ok()?.modified
    }
}
