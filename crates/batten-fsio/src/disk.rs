//! The filesystem a run reads and writes in production: this crate's own
//! [`crate::stream`] and [`crate::durable`] behind the [`Files`] seam, which
//! names no implementation, so a run handed another carries none of this.

use std::io;
use std::path::{Path, PathBuf};

use batten_ambient::lock_wait;

use crate::files::{Files, Held, Kind, Meta, own_lock};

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

/// The lock file at `path`, made when absent and never truncated.
fn lock_file(path: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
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

/// Whether the disk lets the owner run it.
#[cfg(unix)]
fn executable_mode(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o100 != 0
}

/// Runnable by default where the platform has no such mode.
#[cfg(not(unix))]
fn executable_mode(_meta: &std::fs::Metadata) -> bool {
    true
}

/// The real filesystem: this crate's own functions, unchanged.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl Files for Disk {
    fn absolute(&self, path: &Path) -> PathBuf {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn open(&self, path: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        Ok(Box::new(crate::stream::open(path)?))
    }

    fn open_from(&self, path: &Path, offset: u64) -> io::Result<Box<dyn io::Read + Send>> {
        use io::Seek as _;
        let mut file = std::fs::File::open(path)?;
        file.seek(io::SeekFrom::Start(offset))?;
        Ok(Box::new(io::BufReader::new(file)))
    }

    fn open_ranged(&self, path: &Path) -> io::Result<Box<dyn crate::files::Ranged>> {
        Ok(Box::new(std::fs::File::open(path)?))
    }

    fn replace_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: crate::durable::Persist,
    ) -> io::Result<()> {
        crate::durable::replace_as(path, contents, persist)
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        Ok(Box::new(io::BufWriter::new(std::fs::File::create(path)?)))
    }

    fn extend(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        // stream: one owner's byte stream, reopened; never a record store.
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true) // stream:
            .open(path)?;
        Ok(Box::new(io::BufWriter::new(file)))
    }

    fn append_as(
        &self,
        path: &Path,
        text: &str,
        persist: crate::durable::Persist,
    ) -> io::Result<()> {
        crate::durable::append_as(path, text, persist)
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

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    fn try_lock(&self, path: &Path) -> io::Result<Option<Held>> {
        let taken = lock_wait::try_acquire(lock_file(path)?, lock_wait::Mode::Exclusive)?;
        Ok(taken.map(Held::while_alive))
    }

    fn lock(&self, path: &Path, parked: &mut dyn FnMut()) -> io::Result<Held> {
        match lock_wait::acquire_announced(
            lock_file(path)?,
            path,
            lock_wait::Mode::Exclusive,
            None,
            parked,
        )? {
            lock_wait::Taken::Held(held) => Ok(Held::while_alive(held)),
            // No stop is handed in, so only this thread's own hold is left.
            lock_wait::Taken::Stopped | lock_wait::Taken::Reentrant => Err(own_lock(path)),
        }
    }

    fn restrict(&self, path: &Path) -> io::Result<()> {
        owner_only(path, &std::fs::metadata(path)?)
    }

    fn is_private(&self, path: &Path) -> io::Result<bool> {
        Ok(private_mode(&std::fs::metadata(path)?))
    }

    fn make_executable(&self, path: &Path) -> io::Result<()> {
        crate::durable::make_executable(path)
    }

    fn is_executable(&self, path: &Path) -> io::Result<bool> {
        Ok(executable_mode(&std::fs::metadata(path)?))
    }

    fn persist(&self, path: &Path, persist: crate::durable::Persist) -> io::Result<()> {
        persist.sync(&std::fs::File::open(path)?)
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
        std::fs::canonicalize(path).map(crate::files::plain)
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

    fn read_many(&self, files: &[(PathBuf, u64)]) -> Vec<Option<Vec<u8>>> {
        crate::stream::read_many(files)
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
