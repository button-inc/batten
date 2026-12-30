//! Streamed reads (CLOUD-3134, `rules/rust.md` "Governing principles").
//!
//! # Why
//!
//! A whole-file read is eager work the owner's ruling forbids: input is consumed
//! as a stream, and nothing is read that the decision does not need. A caller
//! here reads in bounded chunks, and stops as soon as its answer is known: a
//! comparison at the first differing chunk, a line fold at the line it wanted.
//!
//! # How
//!
//! Each [`Stream`] owns a current-thread compio runtime scoped to the one read,
//! as the ruling's IO-class split asks (file IO is completion-based on compio):
//! `io_uring` on Linux, IOCP on Windows, a pool on macOS. Each chunk is one
//! `read_at` of at most [`CHUNK`] bytes, so memory is bounded by the chunk, never
//! by the file. Where no runtime can be built the chunks are read through
//! `std::fs`, as [`crate::read_many`] falls back.
//!
//! # Effect
//!
//! Reads only.

use std::io::{self, Read};
use std::ops::ControlFlow;
use std::path::Path;

/// The most one chunk reads: bounded, so a large file costs memory in chunks.
pub const CHUNK: usize = 64 * 1024;

/// How a [`Stream`] reaches the file.
enum Source {
    /// The fallback where no runtime can be built.
    Blocking(std::fs::File),
}

/// A file read in bounded chunks, as a [`Read`]: a streamed parser
/// (`serde_json::from_reader`, a line reader) consumes it as it arrives.
pub struct Stream {
    source: Source,
    at: u64,
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let how = match self.source {
            Source::Blocking(_) => "blocking",
        };
        out.debug_struct("Stream")
            .field("source", &how)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// Open `path` for a streamed read.
///
/// # Errors
///
/// The file cannot be opened.
pub fn open(path: impl AsRef<Path>) -> io::Result<Stream> {
    // A STREAM HOLDS NO RING OF ITS OWN (15 Dec): an io_uring per open, freed
    // by the kernel later and charged to the lap's memory cgroup, was ~12 GB of
    // kernel memory beside ~600 MB of processes, and the lap was OOM-killed four
    // times in a row. A stream is one sequential read, which a ring cannot
    // speed up; the batched reads (`read_many`) keep one runtime per batch.
    let source = Source::Blocking(std::fs::File::open(path.as_ref())?);
    Ok(Stream { source, at: 0 })
}

/// How many bytes `stream` has read so far: what a reader that stopped early
/// actually cost, for a caller that counts reads.
#[must_use]
pub fn position(stream: &Stream) -> usize {
    usize::try_from(stream.at).unwrap_or(usize::MAX)
}

/// Any reader, counting what it handed out: the cost of a reader that stopped
/// early, for a caller counting reads over a reader the seam opened (where
/// [`position`] has no [`Stream`] to ask).
#[derive(Debug)]
pub struct Tally<R> {
    source: R,
    consumed: usize,
}

impl<R: Read> Tally<R> {
    /// Count what `source` hands out from here on.
    pub const fn new(source: R) -> Self {
        Self {
            source,
            consumed: 0,
        }
    }

    /// How many bytes have been read through this tally.
    #[must_use]
    pub const fn consumed(&self) -> usize {
        self.consumed
    }
}

impl<R: Read> Read for Tally<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let read = self.source.read(out)?;
        self.consumed = self.consumed.saturating_add(read);
        Ok(read)
    }
}

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let want = out.len().min(CHUNK);
        if want == 0 {
            return Ok(0);
        }
        // SEQUENTIAL, NEVER SEEKED (S1): the stream is the file's one reader and
        // reads it in order, so the descriptor's own offset is the position. A
        // seek before each read bought nothing and refused every pipe or FIFO
        // (`Illegal seek`), which a whole `read_to_string` read fine.
        let read = match &mut self.source {
            Source::Blocking(file) => file.read(&mut out[..want])?,
        };
        self.at += u64::try_from(read).unwrap_or(u64::MAX);
        Ok(read)
    }
}

/// Whether the file at `path` holds exactly `expected`, read chunk by chunk and
/// stopped at the first chunk that differs. An unreadable file holds nothing.
#[must_use]
pub fn holds(path: impl AsRef<Path>, expected: &[u8]) -> bool {
    open(path).is_ok_and(|stream| holds_of(stream, expected))
}

/// [`holds`] over any reader: one the run's filesystem opened. A reader that
/// fails holds nothing.
#[must_use]
pub fn holds_of(mut stream: impl io::Read, expected: &[u8]) -> bool {
    let mut chunk = vec![0_u8; CHUNK];
    let mut rest = expected;
    loop {
        let Ok(count) = stream.read(&mut chunk) else {
            return false;
        };
        if count == 0 {
            return rest.is_empty();
        }
        if count > rest.len() || chunk[..count] != rest[..count] {
            return false;
        }
        rest = &rest[count..];
    }
}

/// The bytes of the file at `path` before its first newline, read chunk by
/// chunk and stopped there: a binary of megabytes costs one chunk. A first
/// line longer than `limit` bytes is cut at `limit`, never read on.
///
/// # Errors
///
/// The file cannot be opened or read.
pub fn first_line(path: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
    first_line_of(open(path)?, limit)
}

/// [`first_line`] over any reader: one the run's filesystem opened.
///
/// # Errors
///
/// The reader fails.
pub fn first_line_of(mut stream: impl io::Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = vec![0_u8; CHUNK.min(limit.max(1))];
    while out.len() < limit {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        if let Some(end) = chunk[..count].iter().position(|byte| *byte == b'\n') {
            out.extend_from_slice(&chunk[..end]);
            break;
        }
        out.extend_from_slice(&chunk[..count]);
    }
    out.truncate(limit);
    Ok(out)
}

/// Whether the file at `path` begins with `prefix`, reading no more than the
/// prefix's own length. An unreadable file begins with nothing.
#[must_use]
pub fn begins_with(path: impl AsRef<Path>, prefix: &[u8]) -> bool {
    open(path).is_ok_and(|stream| begins_with_of(stream, prefix))
}

/// [`begins_with`] over any reader: a store's `Files::open` included, so a
/// caller holding the run's filesystem judges a prefix without the disk.
#[must_use]
pub fn begins_with_of(mut stream: impl io::Read, prefix: &[u8]) -> bool {
    let mut held = vec![0_u8; prefix.len()];
    let mut filled = 0;
    while filled < held.len() {
        match stream.read(&mut held[filled..]) {
            Ok(0) | Err(_) => return false,
            Ok(count) => filled += count,
        }
    }
    held == prefix
}

/// Whether two files hold the same BYTES, where `same_file` asks whether they
/// are the same file; an unreadable side is never "same".
///
/// HERE, BESIDE THE READER IT CALLS (CLOUD-2904): held at the crate root it was
/// the root's one edge into this module (batten-fsio propagation 3333 to 4444).
#[must_use]
pub fn same_bytes(left: &Path, right: &Path) -> bool {
    // Both open, then chunk by chunk, since `same_contents` alone calls two
    // unreadable files equal.
    open(left).is_ok() && open(right).is_ok() && same_contents(left, right)
}

/// The bytes of every one of `files`, each given with its size from a stat the
/// caller already took, with every read in flight before any completes.
///
/// Each read is spawned onto one compio runtime before the first is awaited,
/// so a cold page cache is served at the device's queue depth rather than one
/// file at a time. Where no runtime can be built the files are read here, in
/// order. `None` is a file that could not be read.
#[must_use]
pub fn read_many(files: &[(std::path::PathBuf, u64)]) -> Vec<Option<Vec<u8>>> {
    let Ok(runtime) = compio::runtime::Runtime::new() else {
        return files
            .iter()
            .map(|(path, _)| source_bytes(path).ok())
            .collect();
    };
    runtime.block_on(async {
        use compio::io::AsyncReadAtExt as _;
        let reads: Vec<_> = files
            .iter()
            .cloned()
            .map(|(path, size)| {
                compio::runtime::spawn(async move {
                    let file = compio::fs::File::open(&path).await?;
                    let buffer = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
                    let compio::BufResult(read, buffer) = file.read_exact_at(buffer, 0).await;
                    read.map(|()| buffer)
                })
            })
            .collect();
        let mut out = Vec::with_capacity(reads.len());
        for read in reads {
            out.push(read.await.ok().and_then(Result::ok));
        }
        out
    })
}

/// Whether two files hold the same bytes, compared chunk by chunk and stopped
/// at the first chunk that differs. Two unreadable files compare equal, as two
/// failed whole reads did (`None == None`); one readable and one not differ.
#[must_use]
pub fn same_contents(left: impl AsRef<Path>, right: impl AsRef<Path>) -> bool {
    same_contents_of(open(left), open(right))
}

/// [`same_contents`] over two streams a caller opened itself, so a run compares
/// files through its own filesystem.
#[must_use]
pub fn same_contents_of(left: io::Result<impl io::Read>, right: io::Result<impl io::Read>) -> bool {
    /// Fill `buffer` from `stream` up to its length or the end: the count.
    fn fill(stream: &mut impl io::Read, buffer: &mut [u8]) -> Option<usize> {
        let mut filled = 0;
        while filled < buffer.len() {
            match stream.read(&mut buffer[filled..]) {
                Ok(0) => break,
                Ok(count) => filled += count,
                Err(_) => return None,
            }
        }
        Some(filled)
    }
    match (left, right) {
        (Ok(mut left), Ok(mut right)) => {
            let (mut one, mut two) = (vec![0_u8; CHUNK], vec![0_u8; CHUNK]);
            loop {
                let (Some(a), Some(b)) = (fill(&mut left, &mut one), fill(&mut right, &mut two))
                else {
                    return false;
                };
                if a != b || one[..a] != two[..b] {
                    return false;
                }
                if a == 0 {
                    return true;
                }
            }
        }
        (Err(_), Err(_)) => true,
        _ => false,
    }
}

/// A file size past the 16 MiB cap reads once carried, for the cases that
/// prove a large file reads whole, streams and hashes (S1, 18 Dec).
pub const LARGE_FILE: usize = (16 << 20) + 1;

/// The whole bytes of the file at `path`, read through the stream to its end:
/// for a consumer that genuinely needs every byte at once (a parser building
/// a tree, an unpacker over a buffer). NEVER REFUSES A FILE FOR ITS SIZE: a
/// read that rejected what was legitimately written broke engine install,
/// git status and captures (S1, 18 Dec). Pipes and files still being written
/// read to their end, as `read_to_string` read them. A consumer that only
/// hashes, copies, compares or scans uses the streamed forms instead.
///
/// # Errors
///
/// The file cannot be opened or read.
pub fn whole_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    whole_bytes_of(open(path)?)
}

/// [`whole_bytes`] over any byte source: what a reader handed by a
/// filesystem seam is read whole through, for a consumer that needs every
/// byte at once.
///
/// # Errors
///
/// The source fails a read.
pub fn whole_bytes_of(mut source: impl io::Read) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    source.read_to_end(&mut out)?;
    Ok(out)
}

/// [`whole_bytes`] as UTF-8 text.
///
/// # Errors
///
/// The file cannot be opened or read, or is not UTF-8.
pub fn whole_text(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(whole_bytes(path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// A file the caller stored or fetched, read whole: [`whole_bytes`].
///
/// # Errors
///
/// As [`whole_bytes`].
pub fn stored_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    whole_bytes(path)
}

/// A source a parser reads whole, as bytes: [`whole_bytes`].
///
/// # Errors
///
/// As [`whole_bytes`].
pub fn source_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    whole_bytes(path)
}

/// A source a parser reads whole, as text: [`whole_text`].
///
/// # Errors
///
/// As [`whole_text`].
pub fn source_text(path: impl AsRef<Path>) -> io::Result<String> {
    whole_text(path)
}

/// Fold the lines of the file at `path`, each without its line ending, as they
/// arrive: `step` answers `Break` to stop reading once its answer is known.
///
/// # Errors
///
/// The file cannot be opened or read, or a line is not UTF-8.
pub fn fold_lines<T>(
    path: impl AsRef<Path>,
    init: T,
    step: impl FnMut(T, &str) -> ControlFlow<T, T>,
) -> io::Result<T> {
    fold(open(path)?, init, step, Lines::All)
}

/// [`fold_lines`] over any byte source: the one line fold, so a reader of
/// lines is handed a run's file ([`crate::files::Files::open`]) or bytes in
/// memory, and the disk is only opened in front of it.
///
/// # Errors
///
/// The source cannot be read, or a line is not UTF-8.
pub fn fold_lines_of<T>(
    source: impl io::Read,
    init: T,
    step: impl FnMut(T, &str) -> ControlFlow<T, T>,
) -> io::Result<T> {
    fold(source, init, step, Lines::All)
}

/// [`fold_terminated_lines`] over any byte source, as [`fold_lines_of`].
///
/// # Errors
///
/// As [`fold_lines_of`].
pub fn fold_terminated_lines_of<T>(
    source: impl io::Read,
    init: T,
    step: impl FnMut(T, &str) -> ControlFlow<T, T>,
) -> io::Result<T> {
    fold(source, init, step, Lines::Terminated)
}

/// [`fold_lines`] over only the lines a newline TERMINATES, each with only its
/// `\n` removed: an unterminated last line is a torn write, never a record, and
/// is not handed to `step` (a journal's reader, which `lines()` cannot be,
/// since it yields a torn tail like a whole one).
///
/// # Errors
///
/// As [`fold_lines`].
pub fn fold_terminated_lines<T>(
    path: impl AsRef<Path>,
    init: T,
    step: impl FnMut(T, &str) -> ControlFlow<T, T>,
) -> io::Result<T> {
    fold(open(path)?, init, step, Lines::Terminated)
}

/// Which lines a fold hands on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lines {
    /// Every line, `\n` and a `\r` before it removed.
    All,
    /// Terminated lines only, only `\n` removed.
    Terminated,
}

fn fold<T>(
    source: impl io::Read,
    init: T,
    mut step: impl FnMut(T, &str) -> ControlFlow<T, T>,
    lines: Lines,
) -> io::Result<T> {
    use std::io::BufRead as _;
    let mut reader = io::BufReader::with_capacity(CHUNK, source);
    let mut line = String::new();
    let mut acc = init;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(acc);
        }
        let terminated = line.ends_with('\n');
        if lines == Lines::Terminated && !terminated {
            return Ok(acc);
        }
        let trimmed = line.strip_suffix('\n').unwrap_or(&line);
        let trimmed = match lines {
            Lines::All => trimmed.strip_suffix('\r').unwrap_or(trimmed),
            Lines::Terminated => trimmed,
        };
        match step(acc, trimmed) {
            ControlFlow::Continue(next) => acc = next,
            ControlFlow::Break(done) => return Ok(done),
        }
    }
}

/// The lines of the file at `path`, each without its line ending (`\n` or
/// `\r\n`), read in bounded chunks as the iterator is pulled: the streamed
/// form of a whole read followed by `.lines()` (S1). A caller that stops early
/// (`find`, `any`, `nth`) reads no further.
///
/// Each item is a [`io::Result`]: a read that fails part way is an error the
/// caller sees, never a silently shorter file.
///
/// # Errors
///
/// The file cannot be opened.
pub fn lines(path: impl AsRef<Path>) -> io::Result<LineStream> {
    Ok(lines_of(open(path)?))
}

/// The lines of any byte source, as [`lines`] reads a file's: the one line
/// scan, so a consumer of lines is tested over in-memory bytes and the file
/// is only [`open`] in front of it.
pub fn lines_of<R: io::Read>(source: R) -> LineStream<R> {
    LineStream {
        reader: io::BufReader::with_capacity(CHUNK, source),
        done: false,
    }
}

/// Hand each chunk of the file at `path` to `each` as it is read, in order,
/// every chunk at most [`CHUNK`] bytes: the streamed form of a whole read fed
/// to a hasher (`hasher.update(&bytes)`), so memory is bounded by the chunk,
/// never by the file (S1).
///
/// # Errors
///
/// The file cannot be opened or read.
pub fn each_chunk(path: impl AsRef<Path>, each: impl FnMut(&[u8])) -> io::Result<()> {
    each_chunk_of(open(path)?, each)
}

/// [`each_chunk`] over any byte source.
///
/// # Errors
///
/// The source fails a read.
pub fn each_chunk_of(mut source: impl io::Read, mut each: impl FnMut(&[u8])) -> io::Result<()> {
    let mut buffer = vec![0_u8; CHUNK];
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        each(&buffer[..count]);
    }
}

/// The iterator [`lines`] and [`lines_of`] return.
#[derive(Debug)]
pub struct LineStream<R = Stream> {
    reader: io::BufReader<R>,
    done: bool,
}

impl<R: io::Read> Iterator for LineStream<R> {
    type Item = io::Result<String>;

    fn next(&mut self) -> Option<Self::Item> {
        use std::io::BufRead as _;
        if self.done {
            return None;
        }
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => {
                self.done = true;
                None
            }
            Ok(_) => {
                if line.ends_with('\n') {
                    line.pop();
                    if line.ends_with('\r') {
                        line.pop();
                    }
                }
                Some(Ok(line))
            }
            Err(err) => {
                self.done = true;
                Some(Err(err))
            }
        }
    }
}

/// The lines of the file at `path` as BYTES, each without its line ending
/// (`\n` or `\r\n`): the streamed form of a whole `read` followed by a lossy
/// decode and `.lines()`, for a reader that must see non-UTF-8 bytes (a NUL
/// that marks a binary, a lossy census) rather than fail on them (S1).
///
/// # Errors
///
/// The file cannot be opened.
pub fn byte_lines(path: impl AsRef<Path>) -> io::Result<ByteLineStream> {
    Ok(byte_lines_of(open(path)?))
}

/// The byte lines of any source, as [`byte_lines`] reads a file's.
pub fn byte_lines_of<R: io::Read>(source: R) -> ByteLineStream<R> {
    ByteLineStream {
        reader: io::BufReader::with_capacity(CHUNK, source),
        done: false,
    }
}

/// The iterator [`byte_lines`] and [`byte_lines_of`] return.
#[derive(Debug)]
pub struct ByteLineStream<R = Stream> {
    reader: io::BufReader<R>,
    done: bool,
}

impl<R: io::Read> Iterator for ByteLineStream<R> {
    type Item = io::Result<Vec<u8>>;

    fn next(&mut self) -> Option<Self::Item> {
        use std::io::BufRead as _;
        if self.done {
            return None;
        }
        let mut line = Vec::new();
        match self.reader.read_until(b'\n', &mut line) {
            Ok(0) => {
                self.done = true;
                None
            }
            Ok(_) => {
                if line.last() == Some(&b'\n') {
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                }
                Some(Ok(line))
            }
            Err(err) => {
                self.done = true;
                Some(Err(err))
            }
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::cast_possible_truncation,
    reason = "test setup panics on failure, and a byte pattern is `n % 251`"
)]
mod tests {
    use super::*;

    /// A file holding `text`, removed when the case that owns it ends.
    fn scratch(name: &str, text: &[u8]) -> tempfile::TempPath {
        let path = tempfile::Builder::new()
            .prefix(&format!("fsio-stream-{name}-"))
            .tempfile()
            .expect("scratch")
            .into_temp_path();
        std::fs::write(&path, text).expect("write");
        path
    }

    /// Every byte a stream yields, drained a buffer at a time.
    fn drained(mut stream: Stream) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buffer = [0_u8; 4096];
        loop {
            let count = stream.read(&mut buffer).expect("read");
            if count == 0 {
                return out;
            }
            out.extend_from_slice(&buffer[..count]);
        }
    }

    /// Fails by: a stream that drops or repeats bytes across chunk boundaries.
    #[test]
    fn a_stream_reads_every_byte_across_chunks() {
        let text: Vec<u8> = (0..(CHUNK * 2 + 17)).map(|n| (n % 251) as u8).collect();
        let path = scratch("bytes", &text);
        assert_eq!(drained(open(&path).expect("open")), text);
    }

    /// Fails by: a tally that counts the buffer offered instead of the bytes
    /// handed out, or stops counting after the first read.
    #[test]
    fn a_tally_counts_what_it_handed_out() {
        let mut tally = Tally::new(&b"0123456789"[..]);
        let mut out = [0_u8; 4];
        assert_eq!(io::Read::read(&mut tally, &mut out).expect("read"), 4);
        assert_eq!(tally.consumed(), 4);
        let mut big = [0_u8; 64];
        assert_eq!(io::Read::read(&mut tally, &mut big).expect("read"), 6);
        assert_eq!(tally.consumed(), 10);
    }

    /// Fails by: a comparison that passes a prefix, a longer file, or a
    /// differing chunk past the first.
    #[test]
    fn holds_is_exact() {
        let text: Vec<u8> = (0..(CHUNK + 5)).map(|n| (n % 7) as u8).collect();
        let path = scratch("holds", &text);
        assert!(holds(&path, &text));
        assert!(!holds(&path, &text[..text.len() - 1]));
        let mut longer = text.clone();
        longer.push(0);
        assert!(!holds(&path, &longer));
        let mut changed = text.clone();
        changed[CHUNK + 2] ^= 1;
        assert!(!holds(&path, &changed));
        assert!(!holds(path.with_file_name("absent"), b""));
        // The reader form judges any reader the same way, a failing one as
        // holding nothing.
        assert!(holds_of(&text[..], &text));
        assert!(!holds_of(&text[..], &changed));
        assert!(!holds_of(&text[..text.len() - 1], &text));
    }

    /// Fails by: a torn last line handed on as a record, or a terminated
    /// line's `\r` stripped where `split('\n')` kept it.
    #[test]
    fn a_terminated_fold_drops_a_torn_tail() {
        let path = scratch("torn", b"one\r\ntwo\nthr");
        let held = fold_terminated_lines(&path, Vec::new(), |mut seen, line| {
            seen.push(line.to_owned());
            ControlFlow::Continue(seen)
        })
        .expect("fold");
        assert_eq!(held, ["one\r", "two"]);
    }

    /// Fails by: a first line read past its newline, or past its limit.
    #[test]
    fn first_line_stops_at_its_newline_and_limit() {
        let mut text = b"#!/bin/sh provision-exec\n".to_vec();
        text.extend(std::iter::repeat_n(b'x', CHUNK * 2));
        let path = scratch("first", &text);
        assert_eq!(
            first_line(&path, 4096).expect("read"),
            b"#!/bin/sh provision-exec"
        );
        assert_eq!(first_line(&path, 4).expect("read"), b"#!/b");
        let bare = scratch("first-bare", b"no newline");
        assert_eq!(first_line(&bare, 4096).expect("read"), b"no newline");
        assert_eq!(
            first_line_of(&text[..], 4096).expect("read"),
            b"#!/bin/sh provision-exec"
        );
        assert_eq!(first_line_of(&text[..], 4).expect("read"), b"#!/b");
    }

    /// Fails by: a prefix check that passes a shorter file or a differing
    /// prefix.
    #[test]
    fn begins_with_is_exact_on_the_prefix() {
        let path = scratch("prefix", b"exit 0\nmore");
        assert!(begins_with(&path, b"exit 0\n"));
        assert!(!begins_with(&path, b"exit 1\n"));
        assert!(!begins_with(&path, b"exit 0\nmore and more"));
        assert!(begins_with(&path, b""));
    }

    /// Fails by: files differing past the first chunk read as the same, a
    /// prefix read as the same, or two absent files read as different.
    #[test]
    fn same_contents_compares_every_chunk() {
        let text: Vec<u8> = (0..(CHUNK + 9)).map(|n| (n % 13) as u8).collect();
        let (one, two) = (scratch("same-a", &text), scratch("same-b", &text));
        assert!(same_contents(&one, &two));
        let mut changed = text.clone();
        changed[CHUNK + 4] ^= 1;
        let three = scratch("same-c", &changed);
        assert!(!same_contents(&one, &three));
        let four = scratch("same-d", &text[..CHUNK]);
        assert!(!same_contents(&one, &four));
        let absent = one.with_file_name("absent");
        assert!(same_contents(&absent, absent.with_file_name("absent-too")));
        assert!(!same_contents(&one, &absent));
    }

    /// NO READ REFUSES A FILE (S1, 18 Dec): a file past the size the old caps
    /// stopped at reads whole; text that is not UTF-8 is still `InvalidData`,
    /// and its bytes still read. (A pipe's read is held by the FIFO cases in
    /// `mutate`, which a seek in `Stream::read` failed.)
    ///
    /// Fails by: any size bound returning, or the UTF-8 check lost.
    #[test]
    fn a_whole_read_takes_any_size_and_any_pipe() {
        let large = vec![b'z'; LARGE_FILE];
        let path = scratch("whole-large", &large);
        assert_eq!(whole_bytes(&path).expect("large reads").len(), LARGE_FILE);
        let binary = scratch("whole-binary", b"\xff\xfe");
        assert_eq!(whole_bytes(&binary).expect("bytes"), b"\xff\xfe");
        assert_eq!(
            whole_text(&binary).expect_err("not text").kind(),
            io::ErrorKind::InvalidData
        );
    }

    /// Fails by: a fold that reads past its `Break`, keeps line endings, or
    /// drops a last line with no newline.
    #[test]
    fn fold_lines_stops_and_strips() {
        let path = scratch("lines", b"one\r\ntwo\nthree");
        let all = fold_lines(&path, Vec::new(), |mut seen, line| {
            seen.push(line.to_owned());
            ControlFlow::Continue(seen)
        })
        .expect("fold");
        assert_eq!(all, ["one", "two", "three"]);
        let first = fold_lines(&path, String::new(), |_, line| {
            ControlFlow::Break(line.to_owned())
        })
        .expect("fold");
        assert_eq!(first, "one");
    }

    /// The chunks, joined, are the file, and none is larger than a chunk.
    ///
    /// Fails by: a chunk skipped or repeated, a short read treated as the end,
    /// or a chunk over [`CHUNK`].
    #[test]
    fn each_chunk_hands_on_the_whole_file_in_bounded_chunks() {
        let text: Vec<u8> = (0..(CHUNK * 2 + 7)).map(|n| (n % 251) as u8).collect();
        let (mut joined, mut widest) = (Vec::new(), 0);
        each_chunk_of(text.as_slice(), |chunk| {
            widest = widest.max(chunk.len());
            joined.extend_from_slice(chunk);
        })
        .expect("read");
        assert_eq!(joined, text);
        assert!(widest <= CHUNK, "no chunk is wider than CHUNK");
    }

    /// CONTRACT: the file form hands on what the in-memory form does for the
    /// same bytes, and a missing file is an error, never an empty stream.
    #[test]
    fn each_chunk_over_a_file_is_each_chunk_of_its_bytes() {
        let text = b"some bytes\n";
        let path = scratch("each-chunk", text);
        let mut joined = Vec::new();
        each_chunk(&path, |chunk| joined.extend_from_slice(chunk)).expect("read");
        assert_eq!(joined, text);
        assert!(each_chunk(path.with_extension("absent"), |_| ()).is_err());
    }

    /// The streamed `.lines()`: the same lines `str::lines` gives the whole
    /// text, and a caller that stops early reads no further.
    ///
    /// Fails by: a line ending kept, a last line with no newline dropped, a
    /// trailing empty line invented, or the whole file read for the first line.
    #[test]
    fn lines_match_str_lines_and_stop_early() {
        let text = "one\r\ntwo\n\nthree";
        let streamed: Vec<String> = lines_of(text.as_bytes())
            .collect::<io::Result<_>>()
            .expect("read");
        assert_eq!(streamed, text.lines().collect::<Vec<_>>());
        let big = [b"x\n".repeat(CHUNK), b"tail".to_vec()].concat();
        let mut first = lines_of(Counted {
            bytes: big.as_slice(),
            read: 0,
        });
        assert_eq!(first.next().expect("a line").expect("read"), "x");
        assert!(
            first.reader.get_ref().read <= CHUNK,
            "the first line reads at most one chunk"
        );
    }

    /// `byte_lines` is `lines` without the UTF-8 demand: the same split for
    /// text, and a non-UTF-8 byte (a NUL, an invalid sequence) arrives in its
    /// line instead of failing the read. A file reads as its bytes do.
    ///
    /// Fails by: a line ending kept, a last line dropped, or a non-UTF-8 line
    /// refused.
    #[test]
    fn byte_lines_split_as_lines_do_and_keep_every_byte() {
        let text = "one\r\ntwo\n\nthree";
        let bytes: Vec<Vec<u8>> = byte_lines_of(text.as_bytes())
            .collect::<io::Result<_>>()
            .expect("read");
        let strings: Vec<Vec<u8>> = text.lines().map(|l| l.as_bytes().to_vec()).collect();
        assert_eq!(bytes, strings);
        let raw = b"a\0b\n\xff\xfe\n";
        let split: Vec<Vec<u8>> = byte_lines_of(&raw[..])
            .collect::<io::Result<_>>()
            .expect("non-UTF-8 reads");
        assert_eq!(split, vec![b"a\0b".to_vec(), b"\xff\xfe".to_vec()]);
        let path = scratch("byte-line-stream", raw);
        let from_file: Vec<Vec<u8>> = byte_lines(&path)
            .expect("open")
            .collect::<io::Result<_>>()
            .expect("read");
        assert_eq!(from_file, split);
        assert!(byte_lines(path.with_extension("absent")).is_err());
    }

    /// A byte source that counts what it handed out.
    struct Counted<'a> {
        bytes: &'a [u8],
        read: usize,
    }

    impl io::Read for Counted<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let count = io::Read::read(&mut self.bytes, out)?;
            self.read += count;
            Ok(count)
        }
    }

    /// CONTRACT: the file form gives the lines the in-memory form gives for
    /// the same bytes, and a missing file is an error.
    #[test]
    fn lines_of_a_file_are_lines_of_its_bytes() {
        let text = "one\r\ntwo\n\nthree";
        let path = scratch("line-stream", text.as_bytes());
        let from_file: Vec<String> = lines(&path)
            .expect("open")
            .collect::<io::Result<_>>()
            .expect("read");
        let from_bytes: Vec<String> = lines_of(text.as_bytes())
            .collect::<io::Result<_>>()
            .expect("read");
        assert_eq!(from_file, from_bytes);
        assert!(lines(path.with_extension("absent")).is_err());
    }
}
