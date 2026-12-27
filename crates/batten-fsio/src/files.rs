//! THE FILESYSTEM AS A BOUNDARY (CLOUD-2904 AU31).
//!
//! Batten's file IO is owned by this crate's [`crate::stream`] and
//! [`crate::durable`], but as free functions over real paths there was no seam,
//! so every test mocked files by writing the real disk. [`Files`] is that seam:
//! the primitives the rest of the crate's API reduces to, with two
//! implementations — [`Disk`], production, the owner's own functions unchanged,
//! and (behind the `memory` feature, which only test builds turn on) `Memory`,
//! the ecosystem's in-memory filesystem (`vfs`'s `MemoryFS`), never one written
//! here. `the_memory_files_answer_what_the_disk_answers` holds the two to the
//! same answers over the same operations.
//!
//! A run carries its [`Files`] as a value; a test is handed a fresh `Memory`
//! per case, so no two cases share a file and none touches the disk.

use std::io;
use std::path::{Path, PathBuf};

/// What a path is and, for a file, how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    /// Length in bytes; 0 for a directory.
    pub len: u64,
    /// What the path names, a symbolic link followed.
    pub kind: Kind,
}

/// What a path names: one answer, never two flags that could both hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A regular file.
    File,
    /// A directory.
    Dir,
    /// Anything else the disk can hold: a device, a socket, a pipe, or (from
    /// [`Files::symlink_meta`]) the link itself.
    Other,
}

/// The disk's metadata as one [`Meta`]: its file type decides the kind.
fn disk_meta(meta: &std::fs::Metadata) -> Meta {
    let kind = if meta.is_dir() {
        Kind::Dir
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Meta {
        len: if kind == Kind::Dir { 0 } else { meta.len() },
        kind,
    }
}

/// A lock [`Files::try_lock`] took, released when this is dropped.
///
/// The lock is OURS, not `vfs`'s (it offers none): the disk's is `std`'s
/// advisory `File::try_lock`, which the kernel releases when its holder dies
/// (`rules/rust/concurrency.md`); the in-memory one a table of held paths.
#[must_use = "the lock is released when this is dropped"]
pub struct Held {
    _release: Box<dyn std::any::Any + Send + Sync>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Held")
    }
}

/// The filesystem a run reads and writes. Every method takes an absolute path.
pub trait Files: Send + Sync + std::fmt::Debug {
    /// The file at `path`, streamed.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there; any other read error.
    fn open(&self, path: &Path) -> io::Result<Box<dyn io::Read + Send>>;

    /// The file at `path`, streamed from byte `offset`: a reader resuming
    /// where an earlier read stopped, without reading what came before. An
    /// offset at or past the end reads nothing.
    ///
    /// # Errors
    ///
    /// As [`Files::open`], or the seek's error.
    fn open_from(&self, path: &Path, offset: u64) -> io::Result<Box<dyn io::Read + Send>>;

    /// Replace `path` with `contents` atomically: a reader sees the old file or
    /// the new one, never a torn one. Its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()>;

    /// A streaming writer for `path`, created or truncated: what is written is
    /// readable once the writer is flushed or dropped. Not atomic — for a spool
    /// or a spilled leaf the run writes once and reads back; a record a reader
    /// may race is [`Files::replace`]. Its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>>;

    /// Append `text` to `path` as whole lines: a newline is added when `text`
    /// lacks one. The file is created if absent; its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn append(&self, path: &Path, text: &str) -> io::Result<()>;

    /// [`Files::append`] for a file with ONE sequential writer, a torn last
    /// line dropped first: what follows the last newline is truncated, so a
    /// fragment a dead writer left is never joined to the next line.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn append_whole_lines(&self, path: &Path, text: &str) -> io::Result<()> {
        self.append_whole_lines_as(path, text, crate::durable::Persist::Synced)
    }

    /// [`Files::append_whole_lines`] at a chosen persistence tier: `Atomic`
    /// only skips the wait for the disk, for a record a crash-only reader
    /// takes from the page cache and whose loss costs one repeat.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn append_whole_lines_as(
        &self,
        path: &Path,
        text: &str,
        persist: crate::durable::Persist,
    ) -> io::Result<()>;

    /// Create `path` holding `contents` unless something is already there:
    /// `true` when this call created it, `false` when it existed.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn create_exclusive(&self, path: &Path, contents: &[u8]) -> io::Result<bool> {
        self.create_exclusive_as(path, contents, crate::durable::Persist::Synced)
    }

    /// [`Files::create_exclusive`] at a chosen persistence tier: exactly one
    /// caller still creates it; `Atomic` only skips the wait for the disk, for
    /// a mark whose loss costs a repeat and nothing more.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn create_exclusive_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: crate::durable::Persist,
    ) -> io::Result<bool>;

    /// Make `path` and every missing directory above it.
    ///
    /// # Errors
    ///
    /// A file in the way; any other error.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;

    /// The names directly under the directory `path`, sorted.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn list(&self, path: &Path) -> io::Result<Vec<String>>;

    /// What is at `path`.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn meta(&self, path: &Path) -> io::Result<Meta>;

    /// Move the file `from` to `to`, replacing a file already at `to`.
    ///
    /// # Errors
    ///
    /// `NotFound` when `from` is missing; any other error.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Remove the file at `path`.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Remove the directory `path` and everything under it.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Remove the EMPTY directory `path`.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there; `DirectoryNotEmpty` when it holds
    /// anything.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;

    /// Copy the file `from` to `to`, replacing a file at `to`: the bytes copied.
    ///
    /// # Errors
    ///
    /// `NotFound` when `from` or `to`'s directory is missing.
    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64>;

    /// `path` with every `.` and `..` resolved and every link followed.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;

    /// What is at `path` itself, a link not followed.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn symlink_meta(&self, path: &Path) -> io::Result<Meta>;

    /// Where the link at `path` points.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there; `InvalidInput` when it is no link.
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;

    /// Take the advisory lock on the file `path` without waiting, creating
    /// the file when absent: `Some` holds the lock until it is dropped,
    /// `None` when another holder has it. Its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other error taking it —
    /// never another holder's, which is `None`.
    fn try_lock(&self, path: &Path) -> io::Result<Option<Held>>;

    /// Keep `path` to its owner alone: group and others lose every
    /// permission and the owner's are kept (a usual `0755` directory becomes
    /// `0700`, a `0644` file `0600`). A rename carries it and a copy copies it;
    /// a replace writes a new file without it, as the disk's inodes do.
    /// Unenforced where the platform has no such mode (Windows).
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn restrict(&self, path: &Path) -> io::Result<()>;

    /// Whether only the owner may reach `path`: no group or other permission.
    /// `true` where the platform has no such mode.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn is_private(&self, path: &Path) -> io::Result<bool>;

    /// Make the file at `path`, already written, as durable as `persist`
    /// asks: on disk the `Synced` tier waits for the device, `Atomic` does
    /// nothing. A streamed writer ([`Files::create`]) has no sync of its own,
    /// so a record staged through one is persisted here before it is renamed
    /// into place.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there; the device's refusal.
    fn persist(&self, path: &Path, persist: crate::durable::Persist) -> io::Result<()>;

    /// Whether anything is at `path`.
    fn exists(&self, path: &Path) -> bool {
        self.meta(path).is_ok()
    }

    /// Whether a regular file is at `path`, as [`Path::is_file`] answers the
    /// disk: a link is followed, and an error is `false`.
    fn is_file(&self, path: &Path) -> bool {
        self.meta(path).is_ok_and(|meta| meta.kind == Kind::File)
    }

    /// Whether a directory is at `path`, as [`Path::is_dir`] answers the disk.
    fn is_dir(&self, path: &Path) -> bool {
        self.meta(path).is_ok_and(|meta| meta.kind == Kind::Dir)
    }

    /// Whether paths here name the host's own filesystem, so a caller may
    /// answer through a host-only accelerator (the `ignore` walker and its
    /// memo) in place of the generic walk over this seam. Only an accelerator
    /// a contract case proves equal to the generic answer may hang off it; the
    /// double answers `false`, so every case takes the generic path.
    fn is_host(&self) -> bool {
        false
    }

    /// A source a parser reads whole, as UTF-8 text: [`Files::open`] read to
    /// its end, as [`crate::stream::source_text`] reads the disk.
    ///
    /// # Errors
    ///
    /// As [`Files::open`]; `InvalidData` when the bytes are not UTF-8.
    fn source_text(&self, path: &Path) -> io::Result<String> {
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut self.open(path)?, &mut bytes)?;
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// The file's change identity: git's stat tuple rendered for a key, and
    /// the later of its change times since the epoch. `None` where it cannot
    /// be stat'ed or this filesystem records no change time, so a cache keyed
    /// on it never believes an entry — the default for an implementation that
    /// records none.
    fn identity(&self, path: &Path) -> Option<(String, std::time::Duration)> {
        let _ = path;
        None
    }

    /// Which file is at `path`, unchanged by a write into it: the disk's
    /// device and inode. An append keeps it; a replace or a rename onto the
    /// path gives another. For a cache resuming a file it already read, where
    /// [`Files::identity`] changes with every append. `None` where this
    /// filesystem names no file, so such a cache never believes an entry.
    fn file_id(&self, path: &Path) -> Option<String> {
        let _ = path;
        None
    }

    /// The file's modification time, which a writer may set on purpose (an
    /// age given to a record) where [`Files::identity`]'s later change time
    /// cannot be. `None` where it cannot be stat'ed or this filesystem
    /// records none, so an age read from it is never believed.
    fn modified(&self, path: &Path) -> Option<std::time::SystemTime> {
        let _ = path;
        None
    }
}

/// [`Files`]' methods over any path and content a caller already holds, as
/// `std::fs` takes them: an owned `PathBuf`, a `String`, a `&str`.
///
/// `Files` stays object-safe (it is carried as `&dyn Files`), so its own
/// methods take `&Path` and `&[u8]`; this extension trait adds the generic
/// forms on top, implemented once for every `Files`, the way `futures`'
/// `AsyncReadExt` extends `AsyncRead`. A call moved off `std::fs` keeps its
/// arguments unchanged.
pub trait FilesAt {
    /// [`Files::source_text`] at any path.
    ///
    /// # Errors
    ///
    /// As [`Files::source_text`].
    fn source_text_at(&self, path: impl AsRef<Path>) -> io::Result<String>;

    /// [`Files::replace`] at any path, with any byte content.
    ///
    /// # Errors
    ///
    /// As [`Files::replace`].
    fn replace_at(&self, path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()>;

    /// `contents` written over the file at `path`, created or truncated in
    /// place, as `std::fs::write` does: the same file afterwards
    /// ([`Files::file_id`] kept), where [`FilesAt::replace_at`] puts another
    /// file there. Not atomic.
    ///
    /// # Errors
    ///
    /// As [`Files::create`], or the write's error.
    fn write_at(&self, path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()>;

    /// [`Files::append_whole_lines`] at any path.
    ///
    /// # Errors
    ///
    /// As [`Files::append_whole_lines`].
    fn append_whole_lines_at(
        &self,
        path: impl AsRef<Path>,
        text: impl AsRef<str>,
    ) -> io::Result<()>;

    /// [`Files::create_dir_all`] at any path.
    ///
    /// # Errors
    ///
    /// As [`Files::create_dir_all`].
    fn create_dir_all_at(&self, path: impl AsRef<Path>) -> io::Result<()>;

    /// [`Files::remove_file`] at any path.
    ///
    /// # Errors
    ///
    /// As [`Files::remove_file`].
    fn remove_file_at(&self, path: impl AsRef<Path>) -> io::Result<()>;
}

impl<T: Files + ?Sized> FilesAt for T {
    fn source_text_at(&self, path: impl AsRef<Path>) -> io::Result<String> {
        self.source_text(path.as_ref())
    }

    fn replace_at(&self, path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
        self.replace(path.as_ref(), contents.as_ref())
    }

    fn write_at(&self, path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
        use io::Write as _;
        let mut writer = self.create(path.as_ref())?;
        writer.write_all(contents.as_ref())?;
        writer.flush()
    }

    fn append_whole_lines_at(
        &self,
        path: impl AsRef<Path>,
        text: impl AsRef<str>,
    ) -> io::Result<()> {
        self.append_whole_lines(path.as_ref(), text.as_ref())
    }

    fn create_dir_all_at(&self, path: impl AsRef<Path>) -> io::Result<()> {
        self.create_dir_all(path.as_ref())
    }

    fn remove_file_at(&self, path: impl AsRef<Path>) -> io::Result<()> {
        self.remove_file(path.as_ref())
    }
}

/// Narrow `path` to the owner's permissions, group and others cleared.
#[cfg(unix)]
fn owner_only(path: &Path, meta: &std::fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(
        path,
        std::fs::Permissions::from_mode(meta.permissions().mode() & 0o700),
    )
}

/// No mode to narrow where the platform has none.
#[cfg(not(unix))]
fn owner_only(_path: &Path, _meta: &std::fs::Metadata) -> io::Result<()> {
    Ok(())
}

/// Whether the disk grants nothing to group or others.
#[cfg(unix)]
#[expect(
    clippy::verbose_bit_mask,
    reason = "the octal mask names the group and other bits; `trailing_zeros` hides them"
)]
fn private_mode(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o077 == 0
}

/// Private by default where the platform has no such mode.
#[cfg(not(unix))]
fn private_mode(_meta: &std::fs::Metadata) -> bool {
    true
}

/// The real filesystem: this crate's own functions, unchanged.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl Files for Disk {
    fn open(&self, path: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        Ok(Box::new(crate::stream::open(path)?))
    }

    fn open_from(&self, path: &Path, offset: u64) -> io::Result<Box<dyn io::Read + Send>> {
        use io::Seek as _;
        let mut file = std::fs::File::open(path)?;
        file.seek(io::SeekFrom::Start(offset))?;
        Ok(Box::new(io::BufReader::new(file)))
    }

    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        crate::durable::replace(path, contents)
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        Ok(Box::new(io::BufWriter::new(std::fs::File::create(path)?)))
    }

    fn append(&self, path: &Path, text: &str) -> io::Result<()> {
        crate::durable::append(path, text)
    }

    fn append_whole_lines_as(
        &self,
        path: &Path,
        text: &str,
        persist: crate::durable::Persist,
    ) -> io::Result<()> {
        crate::durable::append_whole_lines_as(path, text, persist)
    }

    fn create_exclusive_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: crate::durable::Persist,
    ) -> io::Result<bool> {
        crate::durable::create_exclusive_as(path, contents, persist)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn try_lock(&self, path: &Path) -> io::Result<Option<Held>> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Held {
                _release: Box::new(file),
            })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
        }
    }

    fn restrict(&self, path: &Path) -> io::Result<()> {
        owner_only(path, &std::fs::metadata(path)?)
    }

    fn is_private(&self, path: &Path) -> io::Result<bool> {
        Ok(private_mode(&std::fs::metadata(path)?))
    }

    fn persist(&self, path: &Path, persist: crate::durable::Persist) -> io::Result<()> {
        persist.sync(&std::fs::File::open(path)?, path)
    }

    fn is_host(&self) -> bool {
        true
    }

    fn list(&self, path: &Path) -> io::Result<Vec<String>> {
        let mut names = std::fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }

    fn meta(&self, path: &Path) -> io::Result<Meta> {
        Ok(disk_meta(&std::fs::metadata(path)?))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        std::fs::copy(from, to)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    fn symlink_meta(&self, path: &Path) -> io::Result<Meta> {
        Ok(disk_meta(&std::fs::symlink_metadata(path)?))
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::read_link(path)
    }

    fn file_id(&self, path: &Path) -> Option<String> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            meta.is_file()
                .then(|| format!("{}:{}", meta.dev(), meta.ino()))
        }
        // No inode off Unix: no file is named, so a cache keyed on it rereads.
        #[cfg(not(unix))]
        {
            let _ = meta;
            None
        }
    }

    fn identity(&self, path: &Path) -> Option<(String, std::time::Duration)> {
        let meta = std::fs::metadata(path).ok()?;
        let since = |time: std::time::SystemTime| time.duration_since(std::time::UNIX_EPOCH).ok();
        let modified = since(meta.modified().ok()?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let ctime = std::time::Duration::new(
                u64::try_from(meta.ctime()).ok()?,
                u32::try_from(meta.ctime_nsec()).ok()?,
            );
            Some((
                format!(
                    "stat:{}:{}:{}:{}.{}:{}.{}",
                    meta.dev(),
                    meta.ino(),
                    meta.size(),
                    meta.mtime(),
                    meta.mtime_nsec(),
                    meta.ctime(),
                    meta.ctime_nsec()
                ),
                modified.max(ctime),
            ))
        }
        // Without a device and inode, length and times are all a stat says, and
        // two different files can share them: the path joins them, so the
        // fields still name one file (code review of CLOUD-2315).
        #[cfg(not(unix))]
        {
            let created = meta.created().ok().and_then(since).unwrap_or_default();
            Some((
                format!(
                    "stat:{}:{}:{}:{}",
                    path.display(),
                    meta.len(),
                    modified.as_nanos(),
                    created.as_nanos()
                ),
                modified.max(created),
            ))
        }
    }

    fn modified(&self, path: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(path).ok()?.modified().ok()
    }
}

#[cfg(feature = "memory")]
pub use memory::Memory;

#[cfg(feature = "memory")]
mod memory {
    use std::io::{self, Write as _};
    use std::path::{Path, PathBuf};

    use super::{Files, Kind, Meta};

    /// An in-memory filesystem, one per case: `vfs`'s `MemoryFS`. Cloning it
    /// shares the same files, so a factory hands a run and its assertions one
    /// filesystem.
    #[derive(Debug, Clone)]
    pub struct Memory {
        root: vfs::VfsPath,
        /// The paths whose lock is held: sharing IS the subject here, so a
        /// mutex, shared by every clone as the files are.
        held: Locks,
        /// The paths kept to their owner ([`Files::restrict`]): the mode the
        /// disk would record, shared by every clone as the files are.
        private: Locks,
        /// Which file each path holds ([`Files::file_id`]): numbered when
        /// first asked, the number dropped by a replace or a removal and
        /// carried by a rename, as the disk's inode is.
        ids: Ids,
    }

    /// The file numbers a filesystem and its clones share: the next number,
    /// and each numbered path's.
    type Ids = std::sync::Arc<std::sync::Mutex<Numbers>>;

    /// The next file number, and each numbered path's.
    type Numbers = (u64, std::collections::BTreeMap<Vec<String>, u64>);

    /// A table of paths a filesystem and its clones share.
    type Locks = std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<Vec<String>>>>;

    /// A held lock's release: its path leaves the table when it drops.
    struct Release {
        held: Locks,
        path: Vec<String>,
    }

    impl Drop for Release {
        fn drop(&mut self) {
            if let Ok(mut held) = self.held.lock() {
                held.remove(&self.path);
            }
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
            Self {
                root: vfs::VfsPath::new(vfs::MemoryFS::new()),
                held: Locks::default(),
                private: Locks::default(),
                ids: Ids::default(),
            }
        }

        /// The file-number table, locked for one change.
        fn numbered(&self) -> io::Result<std::sync::MutexGuard<'_, Numbers>> {
            self.ids
                .lock()
                .map_err(|_| io::Error::other("the file-number table is poisoned"))
        }

        /// The owner-only table, locked for one change.
        fn marked(
            &self,
        ) -> io::Result<std::sync::MutexGuard<'_, std::collections::BTreeSet<Vec<String>>>>
        {
            self.private
                .lock()
                .map_err(|_| io::Error::other("the owner-only table is poisoned"))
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
            Self {
                root: vfs::VfsPath::new(vfs::OverlayFS::new(&[upper, lower])),
                held: Locks::default(),
                private: Locks::default(),
                ids: Ids::default(),
            }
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
        #[expect(
            clippy::expect_used,
            reason = "a case's own empty store refusing a directory is a broken test"
        )]
        pub fn scratch(&self, name: &str) -> PathBuf {
            let dir = Path::new("/").join(name);
            self.create_dir_all(&dir)
                .expect("a fresh in-memory directory");
            dir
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

        fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
            let at = self.at(path)?;
            parent_must_exist(&at)?;
            // ATOMIC BY CONSTRUCTION: the bytes are in place before the
            // writer is dropped, and nothing else reads this filesystem.
            let mut file = at.create_file().map_err(io_error)?;
            file.write_all(contents)?;
            file.flush()?;
            // A NEW FILE, as the disk's replace renames a new inode into
            // place: whatever mode and number the old one had are gone.
            self.marked()?.remove(&Self::parts(path));
            self.numbered()?.1.remove(&Self::parts(path));
            Ok(())
        }

        fn restrict(&self, path: &Path) -> io::Result<()> {
            self.meta(path)?;
            self.marked()?.insert(Self::parts(path));
            Ok(())
        }

        fn is_private(&self, path: &Path) -> io::Result<bool> {
            self.meta(path)?;
            Ok(self.marked()?.contains(&Self::parts(path)))
        }

        // Memory holds nothing a power failure could lose: every tier is
        // already met once the path is there.
        fn persist(&self, path: &Path, _persist: crate::durable::Persist) -> io::Result<()> {
            self.meta(path).map(drop)
        }

        // vfs's own writer: its bytes land on flush and on drop, as a
        // buffered disk file's do.
        fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
            let at = self.at(path)?;
            parent_must_exist(&at)?;
            if at.is_dir().map_err(io_error)? {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    "is a directory",
                ));
            }
            Ok(Box::new(at.create_file().map_err(io_error)?))
        }

        fn append(&self, path: &Path, text: &str) -> io::Result<()> {
            let at = self.at(path)?;
            parent_must_exist(&at)?;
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

        // Memory holds nothing a power failure could lose, so every tier is
        // the same operation.
        fn append_whole_lines_as(
            &self,
            path: &Path,
            text: &str,
            _persist: crate::durable::Persist,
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
                    self.replace(path, &bytes[..whole])?;
                }
            }
            self.append(path, text)
        }

        // Memory holds nothing a power failure could lose, so every tier is
        // the same operation.
        fn create_exclusive_as(
            &self,
            path: &Path,
            contents: &[u8],
            _persist: crate::durable::Persist,
        ) -> io::Result<bool> {
            let at = self.at(path)?;
            parent_must_exist(&at)?;
            if at.exists().map_err(io_error)? {
                return Ok(false);
            }
            self.replace(path, contents)?;
            Ok(true)
        }

        fn try_lock(&self, path: &Path) -> io::Result<Option<super::Held>> {
            // The lock file is created as the disk creates it: its directory
            // must exist, and a file already there is kept.
            self.create_exclusive(path, b"")?;
            let key = Self::parts(path);
            let mut held = self
                .held
                .lock()
                .map_err(|_| io::Error::other("the held-lock table is poisoned"))?;
            if !held.insert(key.clone()) {
                return Ok(None);
            }
            Ok(Some(super::Held {
                _release: Box::new(Release {
                    held: self.held.clone(),
                    path: key,
                }),
            }))
        }

        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            self.at(path)?.create_dir_all().map_err(io_error)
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
            // A RENAME REPLACES, as POSIX's does; `vfs` refuses an existing
            // destination, so it goes first.
            if to.exists().map_err(io_error)? {
                to.remove_file().map_err(io_error)?;
            }
            from.move_file(&to).map_err(io_error)?;
            // The moved file keeps its mode; the replaced one's is gone.
            let mut marked = self.marked()?;
            let carried = marked.remove(&from_key);
            marked.remove(&to_key);
            if carried {
                marked.insert(to_key.clone());
            }
            drop(marked);
            // The moved file keeps its number; the replaced one's is gone.
            let mut numbered = self.numbered()?;
            let number = numbered.1.remove(&from_key);
            numbered.1.remove(&to_key);
            if let Some(number) = number {
                numbered.1.insert(to_key, number);
            }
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
            if !at.is_dir().map_err(io_error)? {
                return Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"));
            }
            at.remove_dir_all().map_err(io_error)?;
            let gone = Self::parts(path);
            self.marked()?.retain(|marked| !marked.starts_with(&gone));
            self.numbered()?
                .1
                .retain(|numbered, _| !numbered.starts_with(&gone));
            Ok(())
        }

        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            let at = self.at(path)?;
            if !at.is_dir().map_err(io_error)? {
                return Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"));
            }
            if at.read_dir().map_err(io_error)?.next().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::DirectoryNotEmpty,
                    "directory not empty",
                ));
            }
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
            if marked.contains(&Self::parts(from)) {
                marked.insert(Self::parts(to));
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
}

#[cfg(all(test, feature = "memory"))]
#[expect(
    clippy::expect_used,
    reason = "a fixture that cannot be written is a broken test, not a reachable path"
)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Disk, Files, FilesAt, Held, Kind, Memory};

    /// Each generic form reaches the method it wraps, from owned arguments as
    /// `std::fs` takes them.
    ///
    /// Fails by: a form wired to the wrong method (the append replacing, the
    /// directory never made), which leaves the text below unread.
    #[test]
    fn the_generic_forms_reach_the_methods_they_wrap() {
        let files: &dyn Files = &Memory::new();
        let dir = PathBuf::from("/d");
        assert!(files.create_dir_all_at(dir.clone()).is_ok());
        assert!(
            files
                .replace_at(dir.join("f"), String::from("one\n"))
                .is_ok()
        );
        assert!(files.append_whole_lines_at(dir.join("f"), "two").is_ok());
        assert_eq!(
            files.source_text_at(dir.join("f")).ok().as_deref(),
            Some("one\ntwo\n")
        );
        assert!(files.remove_file_at(dir.join("f")).is_ok());
        assert!(!files.exists(&dir.join("f")));
    }

    /// A STREAMING WRITE: refused where the directory is missing or the target
    /// is a directory; its bytes readable once dropped; a second create
    /// truncates what the first wrote. `root/a` must already exist.
    fn create_answers(files: &dyn Files, root: &Path) -> String {
        let created = |path: &Path, bytes: &[u8]| -> String {
            match files.create(path) {
                Ok(mut writer) => match std::io::Write::write_all(&mut writer, bytes) {
                    Ok(()) => String::from("ok"),
                    Err(error) => format!("{:?}", error.kind()),
                },
                Err(error) => format!("{:?}", error.kind()),
            }
        };
        let read = |path: &Path| -> String {
            files
                .source_text(path)
                .unwrap_or_else(|error| format!("error {:?}", error.kind()))
        };
        let spool = root.join("a/spool");
        [
            created(&root.join("missing/spool"), b"x"),
            created(&root.join("a"), b"x"),
            created(&spool, b"a long first spool"),
            read(&spool),
            created(&spool, b"short"),
            read(&spool),
        ]
        .join(" | ")
    }

    /// OWNER-ONLY: a restricted directory and file read back private, a rename
    /// carries it, a copy copies it, and a missing path is `NotFound`. What an
    /// unrestricted path answers is the umask's, so it is never compared.
    fn private_answers(files: &dyn Files, root: &Path) -> String {
        let dir = root.join("private");
        let (file, moved, copied) = (dir.join("record"), dir.join("moved"), dir.join("copied"));
        let nowhere = root.join("nowhere");
        let kind = |result: std::io::Result<()>| result.map_err(|error| error.kind());
        let private = |path: &Path| files.is_private(path).map_err(|error| error.kind());
        let made = kind(
            files
                .create_dir_all(&dir)
                .and_then(|()| files.restrict(&dir)),
        );
        let written = kind(
            files
                .replace(&file, b"x")
                .and_then(|()| files.restrict(&file)),
        );
        let (dir_private, file_private) = (private(&dir), private(&file));
        let renamed = kind(files.rename(&file, &moved));
        let moved_private = private(&moved);
        let copy = files.copy(&moved, &copied).map_err(|error| error.kind());
        let synced = crate::durable::Persist::Synced;
        format!(
            "restrict {made:?} {written:?} private {dir_private:?} {file_private:?} \
             renamed {renamed:?} {moved_private:?} copied {copy:?} {:?} missing {:?} {:?} \
             persist {:?} {:?}",
            private(&copied),
            kind(files.restrict(&nowhere)),
            private(&nowhere),
            kind(files.persist(&copied, synced)),
            kind(files.persist(&nowhere, synced)),
        )
    }

    /// THE LOCK: taken once, refused to a second taker while held (on disk a
    /// second open file, as another process would hold), taken again once
    /// released, and a missing directory an error.
    fn lock_answers(files: &dyn Files, lock: &Path, missing: &Path) -> String {
        let held = |answer: &std::io::Result<Option<Held>>| matches!(answer, Ok(Some(_)));
        let first = files.try_lock(lock);
        let second = files.try_lock(lock);
        let (first_held, second_held) = (held(&first), held(&second));
        drop((first, second));
        let again = held(&files.try_lock(lock));
        format!(
            "lock {first_held} {second_held} {again} missing {:?}",
            files
                .try_lock(missing)
                .map(|answer| answer.is_some())
                .map_err(|error| error.kind())
        )
    }

    /// A PATH UNDER A FILE: opened, written and listed, each answered as the
    /// kernel answers it (`NotADirectory`; Windows `NotFound`), never as
    /// absence — a caller reading "not found" there reports a store missing
    /// that it could not look into.
    fn under_a_file(files: &dyn Files, under: &Path) -> String {
        let kind = |result: std::io::Result<()>| result.map_err(|error| error.kind());
        format!(
            "under a file: open {:?} write {:?} list {:?}",
            files.open(under).map(drop).map_err(|error| error.kind()),
            kind(files.replace(under, b"x")),
            files.list(under).map(drop).map_err(|error| error.kind()),
        )
    }

    /// A DIRECTORY REMOVED AS A FILE: refused, and never as absence — a caller
    /// reading "not found" as "already gone" reports a removal that did not
    /// happen. The kind is the platform's own (Linux `IsADirectory`, macOS
    /// `PermissionDenied`), so only that it is refused and not `NotFound` is
    /// compared.
    fn directory_removed_as_file(files: &dyn Files, directory: &Path) -> String {
        let answer = files.remove_file(directory);
        format!(
            "directory as file: refused {} absent {}",
            answer.is_err(),
            answer.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        )
    }

    /// THE UNSYNCED TIER answers as the synced one does: once, then never, the
    /// first contents kept, and a missing directory refused, not created.
    fn unsynced_exclusive_answers(files: &dyn Files, at: &Path, missing: &Path) -> String {
        let atomic = crate::durable::Persist::Atomic;
        let first = files.create_exclusive_as(at, b"1", atomic).ok();
        let second = files.create_exclusive_as(at, b"2", atomic).ok();
        let kept = files
            .source_text(at)
            .map_err(|error| error.kind())
            .map(|text| text == "1");
        let missing = files
            .create_exclusive_as(missing, b"1", atomic)
            .map_err(|error| error.kind());
        format!("unsynced {first:?} {second:?} kept {kept:?} missing {missing:?}")
    }

    /// WHAT IS AT A FILE, A DIRECTORY AND NOTHING: the metadata, its kind and
    /// its absence, and `is_file`/`is_dir` as `Path`'s own answer the disk.
    fn meta_answers(files: &dyn Files, file: &Path, dir: &Path, nowhere: &Path) -> String {
        let kinds = [file, dir, nowhere]
            .iter()
            .map(|path| format!("{} {}", files.is_file(path), files.is_dir(path)))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "{:?} {:?} {:?} {kinds}",
            files.meta(file).ok(),
            files.meta(dir).map(|meta| meta.kind).ok(),
            files.meta(nowhere).map_err(|e| e.kind()),
        )
    }

    /// THE UNSYNCED WHOLE-LINES APPEND answers as the synced one does: a torn
    /// tail dropped before the line lands, and a missing directory refused,
    /// not created.
    fn unsynced_append_answers(files: &dyn Files, at: &Path, missing: &Path) -> String {
        let atomic = crate::durable::Persist::Atomic;
        let torn = files
            .replace(at, b"at 1\nwai")
            .map_err(|error| error.kind());
        let appended = files
            .append_whole_lines_as(at, "wait 2", atomic)
            .map_err(|error| error.kind());
        let text = files.source_text(at).map_err(|error| error.kind());
        let missing = files
            .append_whole_lines_as(missing, "x", atomic)
            .map_err(|error| error.kind());
        format!("unsynced append {torn:?} {appended:?} {text:?} missing {missing:?}")
    }

    /// A file's identity and modification time, over an existing `file` and a
    /// `missing` path. The identity is present for a file, the same until the
    /// file is written and different after — what a cache keyed on it relies
    /// on; the values are each side's own. The modification time is present
    /// for a file just written and within a minute of now. Both are absent
    /// for a missing path.
    /// A read resumed at an offset: the tail from inside the file, nothing at
    /// and past its end, and the errors a missing path and a directory give.
    fn resumed_answers(files: &dyn Files, file: &Path, dir: &Path, missing: &Path) -> String {
        let from = |path: &Path, offset: u64| -> String {
            match files.open_from(path, offset) {
                Ok(mut stream) => {
                    let mut bytes = Vec::new();
                    match std::io::Read::read_to_end(&mut stream, &mut bytes) {
                        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
                        Err(error) => format!("error {:?}", error.kind()),
                    }
                }
                Err(error) => format!("error {:?}", error.kind()),
            }
        };
        format!(
            "from 1 {:?}, 3 {:?}, 9 {:?}, missing {}, dir {}",
            from(file, 1),
            from(file, 3),
            from(file, 9),
            from(missing, 0),
            from(dir, 0)
        )
    }

    /// Which file a path holds: kept by an append, another after a replace,
    /// carried by a rename, none for a missing path or a directory. Compared
    /// by relation, as the disk's inode and the double's number differ.
    fn file_id_answers(files: &dyn Files, root: &Path) -> String {
        let (dir, file, moved) = (root.join("ids"), root.join("ids/f"), root.join("ids/g"));
        let made = files.create_dir_all(&dir).map_err(|error| error.kind());
        let written = files.replace(&file, b"one\n").map_err(|error| error.kind());
        let first = files.file_id(&file);
        let appended = files.append(&file, "two").map_err(|error| error.kind());
        let truncated = files
            .write_at(&file, b"one\n")
            .map_err(|error| error.kind());
        let kept = files.file_id(&file);
        let replaced = files
            .replace(&file, b"three\n")
            .map_err(|error| error.kind());
        let fresh = files.file_id(&file);
        let renamed = files.rename(&file, &moved).map_err(|error| error.kind());
        let carried = files.file_id(&moved);
        format!(
            "file id {made:?} {written:?} {} {appended:?} {truncated:?} {} {replaced:?} {} {renamed:?} {} gone {} dir {}",
            first.is_some(),
            first == kept,
            fresh.is_some() && fresh != kept,
            carried.is_some() && carried == fresh,
            files.file_id(&file).is_some(),
            files.file_id(&dir).is_some()
        )
    }

    fn time_answers(files: &dyn Files, file: &Path, missing: &Path) -> String {
        let identity = |path: &Path| files.identity(path).map(|(fields, _)| fields);
        let before = identity(file);
        let again = identity(file);
        let written = files.replace(file, b"three").map_err(|error| error.kind());
        let after = identity(file);
        let now = batten_ambient::clock::real::wall();
        let recent = files.modified(file).is_some_and(|at| {
            let gap = now
                .duration_since(at)
                .unwrap_or_else(|ahead| ahead.duration());
            gap < std::time::Duration::from_secs(60)
        });
        format!(
            "identity {} {} {written:?} {} missing {}; modified {recent} missing {}",
            before.is_some(),
            before == again,
            before != after,
            identity(missing).is_some(),
            files.modified(missing).is_some()
        )
    }

    /// One script of operations, every answer written down, so two
    /// filesystems are compared by what they said, not by how.
    fn transcript(files: &dyn Files, root: &Path) -> Vec<String> {
        let at = |rest: &str| -> PathBuf { root.join(rest) };
        let read = |path: &Path| -> String {
            match files.open(path) {
                Ok(mut stream) => {
                    let mut bytes = Vec::new();
                    match std::io::Read::read_to_end(&mut stream, &mut bytes) {
                        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
                        Err(error) => format!("error {:?}", error.kind()),
                    }
                }
                // ONE ANSWER FOR OPEN AND READ: the disk opens a directory and
                // fails its read, a double may fail the open; a reader sees the
                // same error either way.
                Err(error) => format!("error {:?}", error.kind()),
            }
        };
        let kind = |result: std::io::Result<()>| match result {
            Ok(()) => String::from("ok"),
            Err(error) => format!("{:?}", error.kind()),
        };
        vec![
            kind(files.replace(&at("missing/f"), b"x")),
            kind(files.append(&at("missing/log"), "x")),
            kind(files.create_dir_all(&at("a/b"))),
            create_answers(files, root),
            lock_answers(files, &at("a/lock"), &at("missing/lock")),
            private_answers(files, root),
            // A directory read as a file: an error, and never "not found" — a
            // loader that took it for absence would answer with defaults.
            read(&at("a/b")),
            kind(files.replace(&at("a/b/f"), b"one")),
            under_a_file(files, &at("a/b/f/under")),
            kind(files.replace(&at("a/b/f"), b"two")),
            read(&at("a/b/f")),
            resumed_answers(files, &at("a/b/f"), &at("a/b"), &at("a/nowhere")),
            file_id_answers(files, root),
            time_answers(files, &at("a/b/f"), &at("a/nowhere")),
            kind(files.append(&at("a/log"), "x")),
            kind(files.append(&at("a/log"), "y\n")),
            read(&at("a/log")),
            // A TORN TAIL DROPPED: the fragment after the last newline is
            // gone before the line lands; a whole file, and an absent one,
            // are only appended to.
            kind(files.replace(&at("a/torn"), b"one\ntw")),
            kind(files.append_whole_lines(&at("a/torn"), "three")),
            read(&at("a/torn")),
            kind(files.append_whole_lines(&at("a/torn"), "four\n")),
            kind(files.append_whole_lines(&at("a/new"), "first")),
            format!("{} {}", read(&at("a/torn")), read(&at("a/new"))),
            unsynced_append_answers(files, &at("a/lap"), &at("nowhere/lap")),
            format!("{:?}", files.create_exclusive(&at("a/e"), b"1").ok()),
            format!("{:?}", files.create_exclusive(&at("a/e"), b"2").ok()),
            read(&at("a/e")),
            unsynced_exclusive_answers(files, &at("a/u"), &at("nowhere/u")),
            format!("{:?}", files.list(&at("a")).ok()),
            format!("{:?}", files.list(&at("nowhere")).map_err(|e| e.kind())),
            meta_answers(files, &at("a/b/f"), &at("a"), &at("nowhere")),
            kind(files.rename(&at("a/b/f"), &at("a/g"))),
            kind(files.replace(&at("a/h"), b"old")),
            kind(files.rename(&at("a/g"), &at("a/h"))),
            read(&at("a/h")),
            format!("{}", files.exists(&at("a/g"))),
            kind(files.rename(&at("a/gone"), &at("a/h"))),
            read(&at("a/nowhere")),
            format!("{:?}", files.copy(&at("a/h"), &at("a/c")).ok()),
            read(&at("a/c")),
            format!(
                "{:?}",
                files.copy(&at("a/gone"), &at("a/c")).map_err(|e| e.kind())
            ),
            // RELATIVE TO EACH SIDE'S OWN CANONICAL ROOT: the disk's temp
            // directory may itself sit behind a link.
            format!(
                "{:?}",
                files
                    .canonicalize(&at("a/b/../c"))
                    .ok()
                    .zip(files.canonicalize(root).ok())
                    .map(|(path, base)| path.strip_prefix(base).map(Path::to_path_buf).ok())
            ),
            format!(
                "{:?}",
                files.canonicalize(&at("a/nowhere")).map_err(|e| e.kind())
            ),
            format!("{:?}", files.symlink_meta(&at("a/c")).ok()),
            format!("{:?}", files.read_link(&at("a/c")).map_err(|e| e.kind())),
            format!(
                "{:?}",
                files.read_link(&at("a/nowhere")).map_err(|e| e.kind())
            ),
            directory_removed_as_file(files, &at("a/b")),
            kind(files.remove_dir(&at("a"))),
            kind(files.remove_dir(&at("a/b"))),
            kind(files.remove_dir(&at("a/b"))),
            kind(files.remove_file(&at("a/h"))),
            kind(files.remove_file(&at("a/h"))),
            kind(files.remove_dir_all(&at("a"))),
            format!("{:?}", files.list(root).ok()),
        ]
    }

    /// CONTRACT (CLOUD-2904 AU31): the in-memory filesystem answers every
    /// operation as the disk does — a write into a missing directory refused,
    /// a replace and an append (newline added, file created) read back, an
    /// exclusive create won once, listing sorted, metadata, a rename replacing
    /// its destination, every missing path `NotFound`.
    ///
    /// The disk side is the subject here, so it is real: a directory of its
    /// own under the system temp directory, removed after.
    /// THE DISK SEAM'S KIND QUESTIONS ARE `Path`'S OWN: over a file, a
    /// directory and a missing path, `Disk::is_file`/`is_dir`/`exists` answer
    /// what `Path::is_file`/`is_dir`/`exists` answer, so moving a call onto the
    /// seam changes no production answer.
    ///
    /// Fails by: a default that reads the wrong kind, or `exists` refusing a
    /// directory.
    #[test]
    fn the_disk_seams_kind_answers_are_paths_own() {
        let root = std::env::temp_dir().join(format!("batten-files-kinds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Disk.create_dir_all(&root).expect("a scratch directory");
        let file = root.join("f");
        Disk.replace(&file, b"x").expect("a file");
        // A DEVICE IS NEITHER (`Kind::Other`), where the platform has one.
        let device = Path::new(if cfg!(unix) { "/dev/null" } else { "NUL" });
        for path in [
            file.as_path(),
            root.as_path(),
            &root.join("nowhere"),
            device,
        ] {
            assert_eq!(
                (Disk.is_file(path), Disk.is_dir(path), Disk.exists(path)),
                (path.is_file(), path.is_dir(), path.exists()),
                "{}",
                path.display()
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    // CONTRACT: files
    #[test]
    fn the_memory_files_answer_what_the_disk_answers() {
        let root =
            std::env::temp_dir().join(format!("batten-files-contract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("the disk side's directory");
        let disk = transcript(&Disk, &root);
        let _ = std::fs::remove_dir_all(&root);
        let memory = Memory::new();
        memory
            .create_dir_all(&root)
            .expect("the memory side's directory");
        assert_eq!(transcript(&memory, &root), disk);
    }

    /// Every path under `root` with its bytes, sorted: what a tree holds.
    fn tree(files: &dyn Files, root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut held = Vec::new();
        for name in files.list(root).expect("a listed directory") {
            let path = root.join(&name);
            if files.meta(&path).expect("a listed path").kind == Kind::Dir {
                held.push((path.clone(), Vec::new()));
                held.extend(tree(files, &path));
            } else {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(
                    &mut files.open(&path).expect("a listed file"),
                    &mut bytes,
                )
                .expect("its bytes");
                held.push((path, bytes));
            }
        }
        held
    }

    /// THE FACTORY HOLDS THE RECORDING: a filesystem seeded from a recorded
    /// tree holds exactly what the recording holds, at `/`; a case's
    /// overrides (a replaced file, a removed one) are its own — another
    /// case's copy and the recording on disk are untouched — and the
    /// overlay's removal bookkeeping never shows in a listing.
    #[test]
    fn a_seeded_filesystem_holds_the_recorded_tree_and_owns_its_overrides() {
        let recorded =
            std::env::temp_dir().join(format!("batten-files-seeded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&recorded);
        std::fs::create_dir_all(recorded.join("repo/data/cache")).expect("the recording");
        std::fs::write(recorded.join("repo/batten.toml"), "[engine]\n").expect("a file");
        std::fs::write(recorded.join("repo/data/cache/facts"), [0_u8, 1, 2]).expect("a file");
        let base = Path::new("/");
        let first = Memory::seeded(&recorded);
        let second = Memory::seeded(&recorded);
        let as_recorded: Vec<_> = tree(&Disk, &recorded)
            .into_iter()
            .map(|(path, bytes)| {
                (
                    base.join(path.strip_prefix(&recorded).expect("under it")),
                    bytes,
                )
            })
            .collect();
        assert_eq!(tree(&first, base), as_recorded);
        first
            .replace(
                Path::new("/repo/batten.toml"),
                b"[engine]\nsource = \"x\"\n",
            )
            .expect("an override");
        first
            .remove_file(Path::new("/repo/data/cache/facts"))
            .expect("a removal");
        // READ BEFORE THE CLEANUP: the overlay reads the recording lazily, as
        // `OverlayFS` does, so the recording must outlive every read.
        let overridden = tree(&first, base);
        let untouched = tree(&second, base);
        let on_disk_after = tree(&Disk, &recorded).len();
        let _ = std::fs::remove_dir_all(&recorded);
        assert_eq!(untouched, as_recorded);
        assert_eq!(on_disk_after, as_recorded.len());
        assert_eq!(
            overridden,
            vec![
                (PathBuf::from("/repo"), Vec::new()),
                (
                    PathBuf::from("/repo/batten.toml"),
                    b"[engine]\nsource = \"x\"\n".to_vec()
                ),
                (PathBuf::from("/repo/data"), Vec::new()),
                (PathBuf::from("/repo/data/cache"), Vec::new()),
            ]
        );
    }
}
