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

/// The most a procfs record the engine reads holds: `/proc/<pid>/stat`,
/// `/proc/<pid>/cmdline`, `/proc/self/mounts`. One process's or one system's
/// line or short table, read with [`bounded_text`] against it (CLOUD-3134).
pub const PROC_BOUND: usize = 1024 * 1024;

/// The most one of the engine's own small records holds (a pid, a key, a
/// marker, a stamp), where a caller names no tighter bound of its own.
pub const RECORD_BOUND: usize = 64 * 1024;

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
    let Ok(mut stream) = open(path) else {
        return false;
    };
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
    let mut stream = open(path)?;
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
    let Ok(mut stream) = open(path) else {
        return false;
    };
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

/// Whether two files hold the same bytes, compared chunk by chunk and stopped
/// at the first chunk that differs. Two unreadable files compare equal, as two
/// failed whole reads did (`None == None`); one readable and one not differ.
#[must_use]
pub fn same_contents(left: impl AsRef<Path>, right: impl AsRef<Path>) -> bool {
    /// Fill `buffer` from `stream` up to its length or the end: the count.
    fn fill(stream: &mut Stream, buffer: &mut [u8]) -> Option<usize> {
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
    match (open(left), open(right)) {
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

/// The text of a file whose whole value is the answer (a digest, a short
/// record), streamed and BOUNDED: a file larger than `limit` bytes is an error,
/// never read whole. The bound is the caller's statement of what the file can
/// hold, so memory stays bounded by it rather than by whatever is on disk.
///
/// # Errors
///
/// The file cannot be opened or read, holds more than `limit` bytes, or is not
/// UTF-8.
pub fn bounded_text(path: impl AsRef<Path>, limit: usize) -> io::Result<String> {
    String::from_utf8(bounded_bytes(path, limit)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The bytes of a file whose whole value is the answer, streamed and BOUNDED as
/// [`bounded_text`] is, without the UTF-8 demand. A file over `limit` is
/// [`io::ErrorKind::FileTooLarge`], never `InvalidData`, so a reader that skips
/// non-text as binary never skips an oversize file as one.
///
/// # Errors
///
/// The file cannot be opened or read, or holds more than `limit` bytes.
pub fn bounded_bytes(path: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
    let mut stream = open(path)?;
    let mut out = Vec::new();
    let mut chunk = vec![0_u8; CHUNK.min(limit.saturating_add(1)).max(1)];
    loop {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Ok(out);
        }
        if out.len() + count > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                format!("holds more than its {limit}-byte bound"),
            ));
        }
        out.extend_from_slice(&chunk[..count]);
    }
}

/// The whole bytes of a file the caller STORED or FETCHED and must hand on
/// whole (a capture a parser reads, an artifact an unpacker takes), bounded
/// by the file's OWN length, never a constant (S1): a constant would refuse
/// what was legitimately written. Every caller is a stream owed: a parser
/// that streams (S2) or an unpacker over a reader (N1) retires its call. A
/// caller that only hashes or copies uses [`each_chunk`] instead.
///
/// # Errors
///
/// The file cannot be stat'ed or read, or grew while it was read.
pub fn stored_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    let len = std::fs::metadata(path)?.len();
    bounded_bytes(path, usize::try_from(len).unwrap_or(usize::MAX))
}

/// [`source_text`]'s bytes form: [`bounded_bytes`] under [`SOURCE_LIMIT`].
///
/// # Errors
///
/// As [`bounded_bytes`].
pub fn source_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    bounded_bytes(path, SOURCE_LIMIT)
}

/// The most a source a parser reads whole may hold: a Rust module, a policy, a
/// fixture report. A larger one is refused, never read (S1).
pub const SOURCE_LIMIT: usize = 16 << 20;

/// The text of a source whose parser needs it whole (a syntax tree, a policy
/// module): [`bounded_text`] under [`SOURCE_LIMIT`], the stated bound in place
/// of an unbounded read.
///
/// # Errors
///
/// As [`bounded_text`].
pub fn source_text(path: impl AsRef<Path>) -> io::Result<String> {
    bounded_text(path, SOURCE_LIMIT)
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
    fold(path, init, step, Lines::All)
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
    fold(path, init, step, Lines::Terminated)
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
    path: impl AsRef<Path>,
    init: T,
    mut step: impl FnMut(T, &str) -> ControlFlow<T, T>,
    lines: Lines,
) -> io::Result<T> {
    use std::io::BufRead as _;
    let mut reader = io::BufReader::with_capacity(CHUNK, open(path)?);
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

    fn scratch(name: &str, text: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fsio-stream-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let path = dir.join("file");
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

    /// Fails by: a bounded read that accepts a file past its bound, or cuts
    /// one at or under it.
    #[test]
    fn bounded_text_refuses_past_its_bound() {
        let path = scratch("bounded", b"0123456789");
        assert_eq!(bounded_text(&path, 10).expect("at the bound"), "0123456789");
        assert!(bounded_text(&path, 9).is_err());
        // Past the bound is FileTooLarge, never InvalidData (not-text): a
        // reader skipping binaries must not skip an oversize file as one.
        let too_large = bounded_bytes(&path, 9).expect_err("past the bound");
        assert_eq!(too_large.kind(), io::ErrorKind::FileTooLarge);
        assert_eq!(
            bounded_text(&path, 9).expect_err("past").kind(),
            io::ErrorKind::FileTooLarge
        );
        let binary = scratch("bounded-binary", b"\xff\xfe");
        assert_eq!(bounded_bytes(&binary, 9).expect("bytes"), b"\xff\xfe");
        assert_eq!(
            bounded_text(&binary, 9).expect_err("not text").kind(),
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
