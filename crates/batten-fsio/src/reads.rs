//! The streamed reads, asked of a run's filesystem ([`crate::files::Files`]).

use std::io;
use std::path::Path;

use crate::files::Files;

/// [`crate::stream`]'s reads over a path, asked of a run's [`Files`]: each
/// opens through the seam and streams through the same reader the free
/// function uses, so a call moved off the disk keeps its arguments.
pub trait ReadsAt: Files {
    /// [`Files::open`] at any path.
    ///
    /// # Errors
    ///
    /// As [`Files::open`].
    fn open_at(&self, path: impl AsRef<Path>) -> io::Result<Box<dyn io::Read + Send>> {
        self.open(path.as_ref())
    }

    /// The whole file, for a consumer that takes bytes and no stream.
    ///
    /// # Errors
    ///
    /// As [`Files::open`], or the read's error.
    fn source_bytes_at(&self, path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        crate::stream::whole_bytes_of(self.open(path.as_ref())?)
    }

    /// [`crate::stream::lines`] over this filesystem.
    ///
    /// # Errors
    ///
    /// As [`Files::open`].
    fn lines_at(
        &self,
        path: impl AsRef<Path>,
    ) -> io::Result<crate::stream::LineStream<Box<dyn io::Read + Send>>> {
        Ok(crate::stream::lines_of(self.open(path.as_ref())?))
    }

    /// [`crate::stream::fold_lines`] over this filesystem.
    ///
    /// # Errors
    ///
    /// As [`Files::open`], or the read's error.
    fn fold_lines_at<T>(
        &self,
        path: impl AsRef<Path>,
        init: T,
        step: impl FnMut(T, &str) -> std::ops::ControlFlow<T, T>,
    ) -> io::Result<T> {
        crate::stream::fold_lines_of(self.open(path.as_ref())?, init, step)
    }

    /// [`crate::stream::each_chunk`] over this filesystem.
    ///
    /// # Errors
    ///
    /// As [`Files::open`], or the read's error.
    fn each_chunk_at(&self, path: impl AsRef<Path>, each: impl FnMut(&[u8])) -> io::Result<()> {
        crate::stream::each_chunk_of(self.open(path.as_ref())?, each)
    }

    /// [`crate::stream::first_line`] over this filesystem.
    ///
    /// # Errors
    ///
    /// As [`Files::open`], or the read's error.
    fn first_line_at(&self, path: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
        crate::stream::first_line_of(self.open(path.as_ref())?, limit)
    }

    /// Whether the file holds exactly `expected`; an unreadable one does not.
    fn holds_at(&self, path: impl AsRef<Path>, expected: &[u8]) -> bool {
        self.open(path.as_ref())
            .is_ok_and(|stream| crate::stream::holds_of(stream, expected))
    }

    /// Whether two files hold the same bytes; an unreadable one matches none.
    fn same_contents_at(&self, left: impl AsRef<Path>, right: impl AsRef<Path>) -> bool {
        crate::stream::same_contents_of(self.open(left.as_ref()), self.open(right.as_ref()))
    }
}

impl<T: Files + ?Sized> ReadsAt for T {}

#[cfg(all(test, feature = "test-util"))]
#[expect(
    clippy::expect_used,
    reason = "a fixture that cannot be written is a broken test, not a reachable path"
)]
mod tests {
    use std::path::PathBuf;

    use super::ReadsAt as _;
    use crate::files::{Files, FilesAt as _};
    use crate::memory::Memory;

    /// Each streamed read asks the filesystem it was called on: the file is in
    /// memory alone, so one reaching the disk reads nothing.
    ///
    /// Fails by: a form opening the path on the disk, or answering for the
    /// wrong file or prefix.
    #[test]
    fn the_streamed_reads_ask_the_filesystem_they_are_called_on() {
        let files: &dyn Files = &Memory::new();
        let (one, two) = (PathBuf::from("/one"), PathBuf::from("/two"));
        files.replace_at(&one, "a\nb\n").expect("a file");
        files.replace_at(&two, "a\nc\n").expect("a file");
        let mut opened = String::new();
        std::io::Read::read_to_string(&mut files.open_at(&one).expect("open"), &mut opened)
            .expect("a read");
        assert_eq!(opened, "a\nb\n");
        assert_eq!(files.source_bytes_at(&one).expect("bytes"), b"a\nb\n");
        let lines: Vec<String> = files
            .lines_at(&one)
            .expect("lines")
            .map(|line| line.expect("a line"))
            .collect();
        assert_eq!(lines, ["a", "b"]);
        let last = files.fold_lines_at(&one, String::new(), |_, line| {
            std::ops::ControlFlow::Continue(line.to_owned())
        });
        assert_eq!(last.expect("a fold"), "b");
        let mut seen = Vec::new();
        files
            .each_chunk_at(&one, |chunk| seen.extend_from_slice(chunk))
            .expect("chunks");
        assert_eq!(seen, b"a\nb\n");
        assert_eq!(files.first_line_at(&one, 8).expect("a line"), b"a");
        assert!(files.holds_at(&one, b"a\nb\n") && !files.holds_at(&two, b"a\nb\n"));
        assert!(!files.holds_at("/absent", b""));
        assert!(files.same_contents_at(&one, &one) && !files.same_contents_at(&one, &two));
    }
}
