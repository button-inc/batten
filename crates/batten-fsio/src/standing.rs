//! A filesystem read from a directory of the run's own (CLOUD-2904 task 58).
//!
//! A relative path means whatever directory the PROCESS is in, so a run told to
//! stand elsewhere read the wrong tree unless the whole process moved there,
//! and two runs in one process could not stand in two places. [`Standing`] is
//! the run's [`Files`] with every relative path taken from the run's directory;
//! an absolute one passes through. It decides nothing else: every answer is the
//! filesystem's beneath it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::durable::Persist;
use crate::files::{Files, Held, Meta};

/// `files`, its relative paths taken from `dir`.
#[derive(Debug, Clone)]
pub struct Standing {
    dir: PathBuf,
    files: Arc<dyn Files>,
}

impl Standing {
    /// `files` as a run standing in `dir`, an absolute directory, reads it.
    #[must_use]
    pub fn new(dir: PathBuf, files: Arc<dyn Files>) -> Self {
        Self { dir, files }
    }
}

impl Files for Standing {
    fn absolute(&self, path: &Path) -> PathBuf {
        // Joined, an absolute `path` replaces the directory.
        self.dir.join(path)
    }

    fn open(&self, path: &Path) -> io::Result<Box<dyn io::Read + Send>> {
        self.files.open(&self.absolute(path))
    }

    fn open_from(&self, path: &Path, offset: u64) -> io::Result<Box<dyn io::Read + Send>> {
        self.files.open_from(&self.absolute(path), offset)
    }

    fn open_ranged(&self, path: &Path) -> io::Result<Box<dyn crate::files::Ranged>> {
        self.files.open_ranged(&self.absolute(path))
    }

    fn replace_as(&self, path: &Path, contents: &[u8], persist: Persist) -> io::Result<()> {
        self.files
            .replace_as(&self.absolute(path), contents, persist)
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        self.files.create(&self.absolute(path))
    }

    fn extend(&self, path: &Path) -> io::Result<Box<dyn io::Write + Send>> {
        self.files.extend(&self.absolute(path))
    }

    fn append_as(&self, path: &Path, text: &str, persist: Persist) -> io::Result<()> {
        self.files.append_as(&self.absolute(path), text, persist)
    }

    fn append_whole_lines_as(&self, path: &Path, text: &str, persist: Persist) -> io::Result<()> {
        self.files
            .append_whole_lines_as(&self.absolute(path), text, persist)
    }

    fn create_exclusive_as(
        &self,
        path: &Path,
        contents: &[u8],
        persist: Persist,
    ) -> io::Result<bool> {
        self.files
            .create_exclusive_as(&self.absolute(path), contents, persist)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.files.create_dir_all(&self.absolute(path))
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        self.files.create_dir(&self.absolute(path))
    }

    fn list(&self, path: &Path) -> io::Result<Vec<String>> {
        self.files.list(&self.absolute(path))
    }

    fn meta(&self, path: &Path) -> io::Result<Meta> {
        self.files.meta(&self.absolute(path))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.files.rename(&self.absolute(from), &self.absolute(to))
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.files.remove_file(&self.absolute(path))
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        self.files.remove_dir_all(&self.absolute(path))
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.files.remove_dir(&self.absolute(path))
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<u64> {
        self.files.copy(&self.absolute(from), &self.absolute(to))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.files.canonicalize(&self.absolute(path))
    }

    fn symlink_meta(&self, path: &Path) -> io::Result<Meta> {
        self.files.symlink_meta(&self.absolute(path))
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        self.files.read_link(&self.absolute(path))
    }

    fn try_lock(&self, path: &Path) -> io::Result<Option<Held>> {
        self.files.try_lock(&self.absolute(path))
    }

    fn lock(&self, path: &Path, parked: &mut dyn FnMut()) -> io::Result<Held> {
        self.files.lock(&self.absolute(path), parked)
    }

    fn restrict(&self, path: &Path) -> io::Result<()> {
        self.files.restrict(&self.absolute(path))
    }

    fn is_private(&self, path: &Path) -> io::Result<bool> {
        self.files.is_private(&self.absolute(path))
    }

    fn make_executable(&self, path: &Path) -> io::Result<()> {
        self.files.make_executable(&self.absolute(path))
    }

    fn is_executable(&self, path: &Path) -> io::Result<bool> {
        self.files.is_executable(&self.absolute(path))
    }

    fn persist(&self, path: &Path, persist: Persist) -> io::Result<()> {
        self.files.persist(&self.absolute(path), persist)
    }

    fn is_host(&self) -> bool {
        self.files.is_host()
    }

    fn source_text(&self, path: &Path) -> io::Result<String> {
        self.files.source_text(&self.absolute(path))
    }

    fn read_many(&self, files: &[(PathBuf, u64)]) -> Vec<Option<Vec<u8>>> {
        let files: Vec<(PathBuf, u64)> = files
            .iter()
            .map(|(path, size)| (self.absolute(path), *size))
            .collect();
        self.files.read_many(&files)
    }

    fn identity(&self, path: &Path) -> Option<(String, std::time::Duration)> {
        self.files.identity(&self.absolute(path))
    }

    fn file_id(&self, path: &Path) -> Option<String> {
        self.files.file_id(&self.absolute(path))
    }

    fn modified(&self, path: &Path) -> Option<std::time::SystemTime> {
        self.files.modified(&self.absolute(path))
    }
}

#[cfg(all(test, feature = "test-util"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a case's own setup")]
    use super::*;
    use crate::memory::Memory;

    /// One filesystem, stood in at `/repo` through the wrapper and named in
    /// full beside it.
    fn stood() -> (Arc<Memory>, Standing) {
        let beneath = Arc::new(Memory::new());
        beneath.create_dir_all(Path::new("/repo")).unwrap();
        let stood = Standing::new(PathBuf::from("/repo"), beneath.clone());
        (beneath, stood)
    }

    #[test]
    fn a_relative_path_is_the_runs_and_an_absolute_one_its_own() {
        let (_, stood) = stood();
        assert_eq!(stood.absolute(Path::new("a")), Path::new("/repo/a"));
        assert_eq!(stood.absolute(Path::new("/b")), Path::new("/b"));
    }

    /// Every write lands under the run's directory, and only there.
    #[test]
    fn each_write_lands_in_the_runs_directory() {
        let (beneath, stood) = stood();
        let at = Path::new;
        stood.create_dir_all(at("dir")).unwrap();
        stood.replace(at("dir/a"), b"a").unwrap();
        stood.create(at("dir/b")).unwrap().write_all(b"b").unwrap();
        stood.append(at("dir/c"), "c").unwrap();
        stood.append_whole_lines(at("dir/d"), "d\n").unwrap();
        assert!(stood.create_exclusive(at("dir/e"), b"e").unwrap());
        assert!(!stood.create_exclusive(at("dir/e"), b"x").unwrap());
        assert_eq!(stood.copy(at("dir/a"), at("dir/f")).unwrap(), 1);
        stood.rename(at("dir/b"), at("dir/g")).unwrap();
        stood.remove_file(at("dir/c")).unwrap();
        let mut held = beneath.list(at("/repo/dir")).unwrap();
        held.sort();
        assert_eq!(held, ["a", "d", "e", "f", "g"]);
        assert_eq!(beneath.source_text(at("/repo/dir/g")).unwrap(), "b");
        stood.create_dir(at("one")).unwrap();
        assert!(beneath.is_dir(at("/repo/one")));
        stood.remove_dir(at("one")).unwrap();
        stood.create_dir_all(at("empty")).unwrap();
        stood.remove_dir(at("empty")).unwrap();
        assert!(!beneath.exists(at("/repo/empty")));
        stood.remove_dir_all(at("dir")).unwrap();
        assert!(!beneath.exists(at("/repo/dir")));
    }

    /// Every read answers as the full path does on the filesystem beneath.
    #[test]
    fn each_read_answers_as_the_full_path_does() {
        let (beneath, stood) = stood();
        let (short, full) = (Path::new("a"), Path::new("/repo/a"));
        beneath.replace(full, b"abc").unwrap();
        let read = |mut from: Box<dyn io::Read + Send>| {
            let mut text = String::new();
            from.read_to_string(&mut text).unwrap();
            text
        };
        assert_eq!(read(stood.open(short).unwrap()), "abc");
        assert_eq!(read(stood.open_from(short, 1).unwrap()), "bc");
        assert_eq!(read(stood.open_ranged(short).unwrap()), "abc");
        assert_eq!(stood.source_text(short).unwrap(), "abc");
        assert_eq!(stood.meta(short).unwrap(), beneath.meta(full).unwrap());
        assert_eq!(
            stood.symlink_meta(short).unwrap(),
            beneath.symlink_meta(full).unwrap()
        );
        assert_eq!(stood.canonicalize(short).unwrap(), full);
        assert_eq!(stood.list(Path::new("")).unwrap(), ["a"]);
        let lock = stood.try_lock(short).unwrap();
        assert!(lock.is_some() && beneath.try_lock(full).unwrap().is_none());
        drop(lock);
        let lock = stood.lock(short, &mut || {}).unwrap();
        assert!(beneath.try_lock(full).unwrap().is_none());
        drop(lock);
        assert_eq!(stood.is_host(), beneath.is_host());
    }
}
