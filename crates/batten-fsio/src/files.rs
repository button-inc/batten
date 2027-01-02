//! THE FILESYSTEM AS A BOUNDARY (CLOUD-2904 AU31).
//!
//! Batten's file IO is owned by this crate's [`crate::stream`] and
//! [`crate::durable`], but as free functions over real paths there was no seam,
//! so every test mocked files by writing the real disk. [`Files`] is that seam:
//! the primitives the rest of the crate's API reduces to. It names neither
//! implementation: `disk::Disk` is production, the owner's own functions
//! unchanged, and `memory::Memory` (behind the `memory` feature, which only
//! test builds turn on) the ecosystem's in-memory filesystem (`vfs`'s
//! `MemoryFS`), never one written here.
//! `the_memory_files_answer_what_the_disk_answers` holds the two to the same
//! answers over the same operations.
//!
//! A run carries its [`Files`] as a value; a test is handed a fresh `Memory`
//! per case, so no two cases share a file and none touches the disk.

use std::io;
use std::path::{Path, PathBuf};

/// A reader that also seeks: what [`Files::open_ranged`] hands out.
pub trait Ranged: io::Read + io::Seek + Send {}

impl<R: io::Read + io::Seek + Send> Ranged for R {}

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

/// A lock [`Files::try_lock`] took, released when this is dropped.
///
/// The lock is OURS, not `vfs`'s (it offers none): the disk's is `std`'s
/// advisory `File::try_lock`, which the kernel releases when its holder dies
/// (`rules/rust/concurrency.md`); the in-memory one a table of held paths.
#[must_use = "the lock is released when this is dropped"]
pub struct Held {
    _release: Box<dyn std::any::Any + Send + Sync>,
}

impl Held {
    /// A lock held for as long as `release` lives: its drop is the release.
    pub(crate) fn while_alive(release: impl std::any::Any + Send + Sync) -> Self {
        Self {
            _release: Box::new(release),
        }
    }
}

/// The refusal of [`Files::lock`] to the thread already holding `path`.
pub(crate) fn own_lock(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::Deadlock,
        format!("the lock {} is already held by this thread", path.display()),
    )
}

impl std::fmt::Debug for Held {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Held")
    }
}

/// Strip Windows' verbatim prefix, so a canonicalised path is comparable with
/// every other path a run holds.
///
/// `Path::canonicalize` answers `\\?\D:\a\batten` there, which shares no prefix
/// with a repository root spelled plain or with `std::path::absolute`'s answer,
/// so every path reads as outside the other: `receipt::judgeable` allowed every
/// write on Windows while denying correctly everywhere else, one red case out
/// of 2288.
///
/// A verbatim UNC path (`\\?\UNC\server\share`) is LEFT ALONE: its plain
/// spelling is not equivalent — verbatim paths skip normalisation — so rewriting
/// one would trade a comparison bug for a resolution bug. On every other platform
/// this is the identity.
#[must_use]
pub fn plain(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path;
    };
    if rest.starts_with("UNC\\") {
        return path;
    }
    PathBuf::from(rest)
}

/// The filesystem a run reads and writes. A relative path is taken as
/// [`Files::absolute`] takes it.
pub trait Files: Send + Sync + std::fmt::Debug {
    /// `path` in full, a relative one taken from where this filesystem is
    /// read: the process's directory on the disk, the root in memory, the
    /// run's own under [`crate::standing::Standing`]. Lexical: nothing is
    /// looked up, and no link is followed.
    fn absolute(&self, path: &Path) -> PathBuf;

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

    /// The file at `path`, read by range: for a parser that asks for a header
    /// and the parts it names, never the whole of a large file.
    ///
    /// # Errors
    ///
    /// As [`Files::open`].
    fn open_ranged(&self, path: &Path) -> io::Result<Box<dyn Ranged>>;

    /// Replace `path` with `contents` atomically: a reader sees the old file or
    /// the new one, never a torn one. Its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.replace_as(path, contents, crate::durable::Persist::Synced)
    }

    /// [`Files::replace`] at a chosen persistence tier: a reader still never
    /// sees a torn file; `Atomic` only skips the wait for the disk, for a
    /// record a power loss makes meaningless.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn replace_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: crate::durable::Persist,
    ) -> io::Result<()>;

    /// A streaming writer for `path`, created or truncated: what is written is
    /// readable once the writer is flushed or dropped. Not atomic — for a spool
    /// or a spilled leaf the run writes once and reads back; a record a reader
    /// may race is [`Files::replace`]. Its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>>;

    /// A streaming writer onto the end of `path`, created if absent: the bytes
    /// already there stay, and what is written is readable once the writer is
    /// flushed or dropped. For a byte stream one writer owns, reopened; whole
    /// records are [`Files::append_whole_lines`]. Its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn extend(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>>;

    /// Append `text` to `path` as whole lines: a newline is added when `text`
    /// lacks one. The file is created if absent; its directory must exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; any other write error.
    fn append(&self, path: &Path, text: &str) -> io::Result<()> {
        self.append_as(path, text, crate::durable::Persist::Synced)
    }

    /// [`Files::append`] at a chosen [`crate::durable::Persist`] tier: a line a
    /// lost machine makes useless waits for no disk.
    ///
    /// # Errors
    ///
    /// As [`Files::append`].
    fn append_as(
        &self,
        path: &Path,
        text: &str,
        persist: crate::durable::Persist,
    ) -> io::Result<()>;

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

    /// Make the one directory `path`, refused where anything already stands
    /// there: of several callers at once exactly one makes it, which is what
    /// lets a directory be a lock between processes.
    ///
    /// # Errors
    ///
    /// `AlreadyExists` where the path is taken, `NotFound` where its parent
    /// is missing; any other error.
    fn create_dir(&self, path: &Path) -> io::Result<()>;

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

    /// `path` with every `.` and `..` resolved and every link followed,
    /// spelled [`plain`].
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

    /// [`Files::try_lock`], waiting for another holder's release instead of
    /// answering `None`: on that release, never a clock. `parked` is called
    /// each time the wait is about to park, so a caller can say it waits.
    ///
    /// # Errors
    ///
    /// `NotFound` when the directory is missing; `Deadlock` when this thread
    /// already holds the lock, which a wait would never see released; any
    /// other error taking it.
    fn lock(&self, path: &Path, parked: &mut dyn FnMut()) -> io::Result<Held>;

    /// Keep `path` to its owner alone: group and others lose every
    /// permission and the owner's are kept (a usual `0755` directory becomes
    /// `0700`, a `0644` file `0600`). A rename carries it, a copy copies it and
    /// a replace keeps it ([`crate::durable::replace`]). Unenforced where the platform has no such mode (Windows).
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

    /// Let anyone run the file at `path`: its mode becomes `0755`, whatever
    /// it was, so an owner-only file ([`Files::restrict`]) no longer is. A
    /// rename carries it, a copy copies it and a replace keeps it, as
    /// `restrict`'s. Nothing to set where the platform has no such mode.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn make_executable(&self, path: &Path) -> io::Result<()>;

    /// Whether the owner may run the file at `path`. `true` where the platform
    /// has no such mode.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    fn is_executable(&self, path: &Path) -> io::Result<bool>;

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

    /// Whether two paths name the same file.
    ///
    /// Compared by CANONICAL path rather than by string: a checkout reached
    /// through a symlink, or spelled with a `.`, is still the same file, and a
    /// string comparison would miss it and report the committed wiring as a
    /// merged second authority. A path that does not canonicalize does not
    /// exist, and a file that does not exist collides with nothing.
    ///
    /// The collision is real rather than theoretical: several hosts spell their
    /// user-level surface and their project-level one identically, differing
    /// only in which directory they are resolved against, so a checkout that
    /// sits AT the home directory resolves both to one file.
    fn same_file(&self, one: &Path, two: &Path) -> bool {
        match (self.canonicalize(one), self.canonicalize(two)) {
            (Ok(left), Ok(right)) => left == right,
            _ => false,
        }
    }

    /// Whether paths here name the host's own filesystem, so a caller may
    /// answer through a host-only accelerator (the `ignore` walker and its
    /// memo) in place of the generic walk over this seam. Only an accelerator
    /// a contract case proves equal to the generic answer may hang off it; the
    /// double answers `false`, so every case takes the generic path.
    fn is_host(&self) -> bool {
        false
    }

    /// The whole file, for a consumer that takes every byte at once:
    /// [`Files::open`] read to its end.
    ///
    /// # Errors
    ///
    /// As [`Files::open`], or the read's error.
    fn source_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut self.open(path)?, &mut bytes)?;
        Ok(bytes)
    }

    /// A source a parser reads whole, as UTF-8 text: [`Files::open`] read to
    /// its end, as [`crate::stream::source_text`] reads the disk.
    ///
    /// # Errors
    ///
    /// As [`Files::open`]; `InvalidData` when the bytes are not UTF-8.
    fn source_text(&self, path: &Path) -> io::Result<String> {
        String::from_utf8(self.source_bytes(path)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// The bytes of every one of `files`, each given with its size where the
    /// caller already knows it; `None` for one that cannot be read. The disk
    /// puts every read in flight before any completes
    /// ([`crate::stream::read_many`]).
    fn read_many(&self, files: &[(PathBuf, u64)]) -> Vec<Option<Vec<u8>>> {
        files
            .iter()
            .map(|(path, _)| self.source_bytes(path).ok())
            .collect()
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

    /// [`Files::remove_dir_all`] at any path.
    ///
    /// # Errors
    ///
    /// As [`Files::remove_dir_all`].
    fn remove_dir_all_at(&self, path: impl AsRef<Path>) -> io::Result<()>;

    /// [`Files::list`] at any path, as entries `std::fs::read_dir`'s callers
    /// already read: sorted, each naming itself and answering what it is.
    ///
    /// # Errors
    ///
    /// As [`Files::list`].
    fn read_dir_at(&self, path: impl AsRef<Path>) -> io::Result<Entries<'_, Self>>;
}

impl Kind {
    /// Whether this is a directory.
    #[must_use]
    pub fn is_dir(self) -> bool {
        self == Self::Dir
    }

    /// Whether this is a regular file.
    #[must_use]
    pub fn is_file(self) -> bool {
        self == Self::File
    }
}

/// The entries of one directory, from [`FilesAt::read_dir_at`].
#[derive(Debug)]
pub struct Entries<'a, F: ?Sized> {
    files: &'a F,
    dir: PathBuf,
    names: std::vec::IntoIter<String>,
}

impl<'a, F: ?Sized> Iterator for Entries<'a, F> {
    type Item = io::Result<Entry<'a, F>>;

    fn next(&mut self) -> Option<Self::Item> {
        let name = self.names.next()?;
        Some(Ok(Entry {
            files: self.files,
            path: self.dir.join(&name),
            name,
        }))
    }
}

/// One name under a directory, with the methods of `std::fs::DirEntry`.
#[derive(Debug)]
pub struct Entry<'a, F: ?Sized> {
    files: &'a F,
    path: PathBuf,
    name: String,
}

impl<F: ?Sized> Entry<'_, F> {
    /// The directory's path with this name joined.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }

    /// The bare name.
    #[must_use]
    pub fn file_name(&self) -> std::ffi::OsString {
        self.name.clone().into()
    }
}

impl<F: Files + ?Sized> Entry<'_, F> {
    /// What the name is, a symbolic link not followed.
    ///
    /// # Errors
    ///
    /// As [`Files::symlink_meta`].
    pub fn file_type(&self) -> io::Result<Kind> {
        Ok(self.metadata()?.kind)
    }

    /// What the name is and how long, a symbolic link not followed.
    ///
    /// # Errors
    ///
    /// As [`Files::symlink_meta`].
    pub fn metadata(&self) -> io::Result<Meta> {
        self.files.symlink_meta(&self.path)
    }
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

    fn remove_dir_all_at(&self, path: impl AsRef<Path>) -> io::Result<()> {
        self.remove_dir_all(path.as_ref())
    }

    fn read_dir_at(&self, path: impl AsRef<Path>) -> io::Result<Entries<'_, Self>> {
        let dir = path.as_ref();
        Ok(Entries {
            files: self,
            dir: dir.to_path_buf(),
            names: self.list(dir)?.into_iter(),
        })
    }
}

#[cfg(all(test, feature = "test-util"))]
#[expect(
    clippy::expect_used,
    reason = "a fixture that cannot be written is a broken test, not a reachable path"
)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Files, FilesAt, Held, Kind};
    use crate::disk::Disk;
    use crate::memory::Memory;

    /// A listing's entries answer as `std::fs::read_dir`'s do, over the disk
    /// and over memory alike.
    ///
    /// Fails by: an entry naming the bare name as its path, a directory told
    /// as a file, a length lost, or a missing directory listed as empty.
    #[test]
    fn a_listings_entries_answer_as_the_disks_own_do() {
        let on_disk =
            std::env::temp_dir().join(format!("batten-files-listed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&on_disk);
        let disk: &dyn Files = &Disk;
        let memory: &dyn Files = &Memory::new();
        for (files, dir) in [(disk, on_disk.clone()), (memory, PathBuf::from("/d"))] {
            files.create_dir_all(&dir.join("sub")).expect("a tree");
            files.replace_at(dir.join("f"), "four").expect("a file");
            let told: Vec<_> = files
                .read_dir_at(&dir)
                .expect("a listing")
                .map(|entry| entry.expect("an entry"))
                .map(|entry| {
                    let kind = entry.file_type().expect("a kind");
                    let len = entry.metadata().expect("a stat").len;
                    let own = entry.path() == dir.join(entry.file_name());
                    (entry.file_name(), kind.is_file(), kind.is_dir(), len, own)
                })
                .collect();
            assert_eq!(told.len(), 2);
            assert_eq!(told.first(), Some(&("f".into(), true, false, 4, true)));
            let (name, file, sub, _, own) = told.last().expect("the directory");
            assert_eq!(
                (name.to_str(), *file, *sub, *own),
                (Some("sub"), false, true, true)
            );
            assert!(files.read_dir_at(dir.join("absent")).is_err());
        }
        std::fs::remove_dir_all(&on_disk).expect("the scratch directory goes");
    }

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
        // EXTENDED: refused as a create is, made where absent, the bytes there
        // kept, and each flush readable while the writer is still held.
        let extended = |path: &Path| -> String {
            let mut writer = match files.extend(path) {
                Ok(writer) => writer,
                Err(error) => return format!("{:?}", error.kind()),
            };
            let mut seen = Vec::new();
            for bytes in [b"-one", b"-two"] {
                let flushed = std::io::Write::write_all(&mut writer, bytes)
                    .and_then(|()| std::io::Write::flush(&mut writer));
                seen.push(format!("{:?} {}", flushed.is_ok(), read(path)));
            }
            seen.join(", ")
        };
        let spool = root.join("a/spool");
        [
            created(&root.join("missing/spool"), b"x"),
            created(&root.join("a"), b"x"),
            created(&spool, b"a long first spool"),
            read(&spool),
            created(&spool, b"short"),
            read(&spool),
            extended(&root.join("missing/spool")),
            extended(&root.join("a")),
            extended(&spool),
            extended(&root.join("a/unmade")),
            read(&root.join("a/unmade")),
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

    /// Both modes the seam sets, each by its own script.
    fn mode_answers(files: &dyn Files, root: &Path) -> String {
        [
            private_answers(files, root),
            executable_answers(files, root),
        ]
        .join("\n")
    }

    /// EXECUTABLE: a file is not until it is made so, which ends owner-only; a
    /// rename carries it, a copy copies it, narrowing it to its owner keeps it,
    /// a replace keeps both, one put back after a removal has neither, and a
    /// missing path is `NotFound`.
    fn executable_answers(files: &dyn Files, root: &Path) -> String {
        let dir = root.join("executable");
        let (file, moved, copied) = (dir.join("program"), dir.join("moved"), dir.join("copied"));
        let nowhere = root.join("nowhere");
        let kind = |result: std::io::Result<()>| result.map_err(|error| error.kind());
        let runs = |path: &Path| files.is_executable(path).map_err(|error| error.kind());
        let written = kind(
            files
                .create_dir_all(&dir)
                .and_then(|()| files.replace(&file, b"x"))
                .and_then(|()| files.restrict(&file)),
        );
        let before = runs(&file);
        let made = kind(files.make_executable(&file));
        let (after, still_private) = (runs(&file), files.is_private(&file).ok());
        let renamed = kind(files.rename(&file, &moved));
        let moved_runs = runs(&moved);
        let copy = files.copy(&moved, &copied).map_err(|error| error.kind());
        let copied_runs = runs(&copied);
        let narrowed = kind(files.restrict(&moved));
        let narrowed_runs = (runs(&moved), files.is_private(&moved).ok());
        let replaced = kind(files.replace(&moved, b"y"));
        let kept = (runs(&moved), files.is_private(&moved).ok());
        let put_back = kind(
            files
                .remove_file(&moved)
                .and_then(|()| files.replace(&moved, b"z")),
        );
        format!(
            "written {written:?} {before:?} made {made:?} {after:?} {still_private:?} \
             renamed {renamed:?} {moved_runs:?} copied {copy:?} {copied_runs:?} \
             narrowed {narrowed:?} {narrowed_runs:?} replaced {replaced:?} {kept:?} \
             put back {put_back:?} {:?} \
             missing {:?} {:?}",
            runs(&moved),
            kind(files.make_executable(&nowhere)),
            runs(&nowhere),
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

    /// THE WAITING LOCK: taken at once when free, refused to the thread that
    /// holds it, and given to another thread only once its holder lets go. The
    /// holder lets go when the waiter says it parks, so a wake is the release's.
    fn waited_lock_answers(files: &dyn Files, lock: &Path, missing: &Path) -> String {
        let quiet = |path: &Path| files.lock(path, &mut || {});
        let own = quiet(lock).expect("a free lock is taken");
        let again = quiet(lock).map(drop).map_err(|error| error.kind());
        let tried = files.try_lock(lock).map(|answer| answer.is_some());
        // Off Linux a harness has no helper to wait through, so a held lock is
        // `lock_wait`'s named refusal there and only the free lock is judged.
        let (parks, waited) = if cfg!(target_os = "linux") {
            let (tell, told) = std::sync::mpsc::channel();
            let (waited, parks) = batten_ambient::thread::both(
                move || {
                    files
                        .lock(lock, &mut || {
                            let _ = tell.send(());
                        })
                        .map(drop)
                        .map_err(|error| error.kind())
                },
                move || {
                    let parks = told.recv().is_ok();
                    drop(own);
                    parks
                },
            );
            (parks, waited)
        } else {
            drop(own);
            (true, Ok(()))
        };
        let freed = quiet(lock).is_ok();
        format!(
            "waited {again:?} {tried:?} {parks} {waited:?} {freed} missing {:?}",
            quiet(missing).map(drop).map_err(|error| error.kind())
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

    /// THE WRONG KIND, each way: bytes written to a directory, and a file
    /// removed as a directory. Refused, and never as absence: a writer told
    /// "written" reports a record nothing holds, and a cleaner told "already
    /// gone" passes over what it could not clear.
    fn wrong_kind_answers(files: &dyn Files, directory: &Path, file: &Path) -> String {
        let refused = |answer: std::io::Result<()>| {
            answer.is_err_and(|error| error.kind() != std::io::ErrorKind::NotFound)
        };
        format!(
            "wrong kind: append {} replace {} remove all {} remove {} still {} {}",
            refused(files.append(directory, "x")),
            refused(files.replace(directory, b"x")),
            refused(files.remove_dir_all(file)),
            refused(files.remove_dir(file)),
            files.is_dir(directory),
            files.is_file(file),
        )
    }

    /// A DIRECTORY MOVED goes with everything under it, an owner-only file
    /// still owner-only; over an empty directory it replaces, over one holding
    /// anything it is refused and nothing moves.
    fn directory_moved_answers(files: &dyn Files, root: &Path) -> String {
        let (from, to, full) = (root.join("from"), root.join("to"), root.join("full"));
        let kind = |result: std::io::Result<()>| result.map_err(|error| error.kind());
        let built = [from.join("in"), to.clone(), full.clone()]
            .iter()
            .try_for_each(|dir| files.create_dir_all(dir))
            .and_then(|()| files.replace(&from.join("in/f"), b"bytes"))
            .and_then(|()| files.restrict(&from.join("in/f")))
            .and_then(|()| files.replace(&full.join("kept"), b"kept"));
        let onto_full = files.rename(&from, &full).is_err();
        let moved = kind(files.rename(&from, &to));
        format!(
            "directory moved: built {:?} onto full {onto_full} {:?} moved {moved:?} {:?} {:?} {}",
            kind(built),
            files.list(&full).ok(),
            files.source_text(&to.join("in/f")).ok(),
            files.is_private(&to.join("in/f")).ok(),
            files.exists(&from),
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

    /// THE UNSYNCED REPLACE answers as the synced one does: the last contents
    /// read back whole, and a missing directory refused, not created. The file
    /// is removed after, so a later listing is the same as without it.
    fn unsynced_replace_answers(files: &dyn Files, at: &Path, missing: &Path) -> String {
        let atomic = crate::durable::Persist::Atomic;
        let mut answers = Vec::new();
        for contents in [b"longer".as_slice(), b"two"] {
            let wrote = files.replace_as(at, contents, atomic).map_err(|e| e.kind());
            let read = files.source_text(at).map_err(|error| error.kind());
            answers.push(format!("{wrote:?} {read:?}"));
        }
        let refused = files.replace_as(missing, b"x", atomic);
        let removed = files.remove_file(at).map_err(|error| error.kind());
        format!(
            "unsynced replace {answers:?} missing {:?} {removed:?}",
            refused.map_err(|error| error.kind())
        )
    }

    /// READ TOGETHER, each file answers at its own place: the bytes, and `None`
    /// for one that is missing, whatever order the reads finished in.
    fn many_answers(files: &dyn Files, file: &Path, missing: &Path) -> String {
        let size = files.meta(file).map_or(0, |meta| meta.len);
        let read = files.read_many(&[
            (missing.to_path_buf(), 1),
            (file.to_path_buf(), size),
            (missing.to_path_buf(), 0),
        ]);
        let text: Vec<_> = read
            .into_iter()
            .map(|bytes| bytes.map(String::from_utf8))
            .collect();
        format!("many {text:?}")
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
        // THE PLAIN APPEND KEEPS A TORN TAIL: it has many writers, so it never
        // truncates what another is still writing.
        let kept = files
            .replace(at, b"at 1\nwai")
            .and_then(|()| files.append_as(at, "wait 3", atomic))
            .and_then(|()| files.source_text(at))
            .map_err(|error| error.kind());
        let absent = files
            .append_as(missing, "x", atomic)
            .map_err(|error| error.kind());
        let missing = files
            .append_whole_lines_as(missing, "x", atomic)
            .map_err(|error| error.kind());
        format!(
            "unsynced append {torn:?} {appended:?} {text:?} kept {kept:?} missing {missing:?} {absent:?}"
        )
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
        // BY RANGE, OUT OF ORDER: the length asked first, then a middle byte,
        // then the one before it.
        let ranged = |path: &Path| -> std::io::Result<(u64, [u8; 1], [u8; 1])> {
            use std::io::{Read as _, Seek as _, SeekFrom};
            let mut stream = files.open_ranged(path)?;
            let len = stream.seek(SeekFrom::End(0))?;
            let (mut second, mut first) = ([0; 1], [0; 1]);
            stream.seek(SeekFrom::Start(1))?;
            stream.read_exact(&mut second)?;
            stream.seek(SeekFrom::Start(0))?;
            stream.read_exact(&mut first)?;
            Ok((len, second, first))
        };
        format!(
            "from 1 {:?}, 3 {:?}, 9 {:?}, missing {}, dir {}, ranged {:?} missing {:?}",
            from(file, 1),
            from(file, 3),
            from(file, 9),
            from(missing, 0),
            from(dir, 0),
            ranged(file).map_err(|error| error.kind()),
            ranged(missing).map_err(|error| error.kind())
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

    /// Two spellings of one file, two files, and one that is not there, over
    /// the script's `a/b/f`.
    fn same_file_answers(files: &dyn Files, root: &Path) -> String {
        let at = |path: &str| root.join(path);
        format!(
            "same file {} other {} missing {}",
            files.same_file(&at("a/b/f"), &at("a/./b/f")),
            files.same_file(&at("a/b/f"), &at("a/b")),
            files.same_file(&at("a/nowhere"), &at("a/nowhere"))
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
            // One directory: made once, refused the second time and over one
            // already standing, and never made under a missing parent.
            kind(files.create_dir(&at("a/one"))),
            kind(files.create_dir(&at("a/one"))),
            kind(files.create_dir(&at("a/b"))),
            kind(files.create_dir(&at("missing/one"))),
            kind(files.remove_dir(&at("a/one"))),
            create_answers(files, root),
            lock_answers(files, &at("a/lock"), &at("missing/lock")),
            waited_lock_answers(files, &at("a/lock"), &at("missing/lock")),
            mode_answers(files, root),
            // A directory read as a file: an error, and never "not found" — a
            // loader that took it for absence would answer with defaults.
            read(&at("a/b")),
            kind(files.replace(&at("a/b/f"), b"one")),
            under_a_file(files, &at("a/b/f/under")),
            kind(files.replace(&at("a/b/f"), b"two")),
            read(&at("a/b/f")),
            same_file_answers(files, root),
            unsynced_replace_answers(files, &at("a/r"), &at("nowhere/r")),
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
            many_answers(files, &at("a/h"), &at("a/gone")),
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
            wrong_kind_answers(files, &at("a/b"), &at("a/h")),
            directory_moved_answers(files, &at("a/moves")),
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
        // The same answers to RELATIVE paths, read from the run's directory.
        let beneath = Memory::new();
        beneath
            .create_dir_all(&root)
            .expect("the standing side's directory");
        let stood =
            crate::standing::Standing::new(root.clone(), std::sync::Arc::new(beneath.clone()));
        assert_eq!(transcript(&stood, Path::new("")), disk);
        stood
            .replace(Path::new("probe"), b"x")
            .expect("a relative write");
        assert!(
            beneath.is_file(&root.join("probe")),
            "what it wrote is under the run's directory"
        );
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
