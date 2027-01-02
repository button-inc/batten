//! THE ONE STREAM IMPLEMENTATION (#1276): every byte this engine reads from a
//! child process, and every byte it hands one, moves through [`pump`].
//!
//! **One copy loop, three properties, no exceptions.**
//!
//! * *Chunk by chunk.* A chunk is written onward the moment it is read. Nothing
//!   is held past one chunk, so a minutes-long child's output is visible while
//!   it runs: reading to the end and writing afterwards made #1276's 485-second
//!   schema build look hung.
//! * *Backpressure.* Every write blocks until its sink takes the chunk, and the
//!   next read waits for every write. A slow sink stalls the read, the pipe
//!   fills, and the child's own write blocks: pressure reaches the writer
//!   instead of growing a buffer here.
//! * *Every sink, in order.* A tee is [`pump`] with several sinks. Each takes
//!   each chunk before the next sink does, so a sink a concurrent reader can see
//!   (a capture spool) is never behind one only this process can.
//!
//! **Built on it, nothing else:** [`Shared`] makes a buffer or a spool a sink a
//! caller can read while the pump still runs. A child's pipes are not pumped
//! here: they are tasks of the completion runtime that drives the child
//! (`batten::capture::drive`, CLOUD-2692), never a thread per pipe. A caller
//! that writes its own read loop over a child's pipe is a second
//! implementation, which is the defect this module exists to end.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The size of one chunk. A pipe's atomic write is 4 KiB on Linux, so 8 KiB
/// takes a whole such write and the next in one read.
const CHUNK: usize = 8192;

/// Copy `pipe` to every sink in `sinks`, chunk by chunk, until EOF.
///
/// Each chunk is written whole and flushed to every sink, in order, before the
/// next is read. An interrupted read is retried; any other read error, and any
/// sink refusing a write, stops the pump and is returned.
///
/// # Errors
///
/// The pipe cannot be read, or a sink refuses a write or a flush.
pub fn pump<R: Read>(mut pipe: R, sinks: &mut [&mut dyn Write]) -> std::io::Result<()> {
    let mut chunk = [0_u8; CHUNK];
    loop {
        let read = match pipe.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(why) if why.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(why) => return Err(why),
        };
        let bytes = chunk.get(..read).unwrap_or(&[]);
        for sink in sinks.iter_mut() {
            sink.write_all(bytes)?;
            sink.flush()?;
        }
    }
}

/// A sink behind a lock, readable by its owner while a pump writes it.
///
/// Cloning shares the sink. Each chunk is written under the lock, so a reader
/// taking the lock sees whole chunks, never a torn one. A poisoned lock means a
/// writer panicked mid-chunk; the write that finds it reports it, and the pump
/// stops rather than writing past a sink in an unknown state.
#[derive(Debug, Default)]
pub struct Shared<W>(Arc<Mutex<W>>);

impl<W> Clone for Shared<W> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<W> Shared<W> {
    /// Share `sink`.
    pub fn new(sink: W) -> Self {
        Self(Arc::new(Mutex::new(sink)))
    }

    /// Run `read` over the sink as it stands now, or `None` over a poisoned lock.
    pub fn with<T>(&self, read: impl FnOnce(&W) -> T) -> Option<T> {
        self.0.lock().ok().map(|held| read(&held))
    }

    /// Run `change` over the sink, or `None` over a poisoned lock.
    pub fn with_mut<T>(&self, change: impl FnOnce(&mut W) -> T) -> Option<T> {
        self.0.lock().ok().map(|mut held| change(&mut held))
    }

    /// The sink by value once nothing else shares it: `Ok(Some)`, or
    /// `Ok(None)` over a poisoned lock. `Err` hands the share back while a
    /// pump still holds one — a pump abandoned at its deadline does.
    ///
    /// # Errors
    ///
    /// Another clone, a running pump's, still shares the sink.
    pub fn into_inner(self) -> Result<Option<W>, Self> {
        Arc::try_unwrap(self.0)
            .map(|held| held.into_inner().ok())
            .map_err(Self)
    }
}

impl Shared<Vec<u8>> {
    /// The bytes written so far, copied out. Empty over a poisoned lock: the
    /// only writer is a pump, so poison means it panicked and there is nothing
    /// trustworthy to read.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.with(Clone::clone).unwrap_or_default()
    }
}

impl<W: Write> Write for Shared<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("stream: a shared sink was poisoned"))?
            .write(bytes)
    }

    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("stream: a shared sink was poisoned"))?
            .write_all(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("stream: a shared sink was poisoned"))?
            .flush()
    }
}

/// How long a finished child's pipes have to reach EOF once it is reaped: a
/// grandchild still holding a write end means EOF never comes, so the wait for
/// it is bounded and what arrived is kept.
pub const DRAIN_GRACE: Duration = Duration::from_secs(10);

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Fails by: a change through the share neither run nor answered
    /// (`Shared::with_mut` read as `None`).
    #[test]
    fn a_change_through_the_share_runs_and_answers() {
        let shared = Shared::new(vec![1_u8]);
        let other = shared.clone();
        assert_eq!(
            shared.with_mut(|sink| {
                sink.push(2);
                sink.len()
            }),
            Some(2)
        );
        assert_eq!(other.bytes(), [1, 2]);
    }

    /// Fails by: a write through the share reporting no byte taken, so a
    /// caller's `write_all` loops or gives up on bytes the sink holds.
    #[test]
    fn a_write_through_the_share_reports_what_it_took() {
        let mut shared = Shared::new(Vec::new());
        assert_eq!(shared.write(b"abc").unwrap(), 3);
        assert_eq!(shared.bytes(), b"abc");
    }

    /// Fails by: a flush through the share answering `Ok` without flushing
    /// the sink, so bytes a buffered sink holds never reach its writer
    /// (CLOUD-2789).
    #[test]
    fn a_flush_through_the_share_flushes_the_sink() {
        let mut shared = Shared::new(std::io::BufWriter::new(Vec::new()));
        shared.write_all(b"abc").unwrap();
        assert!(
            shared.with(|sink| sink.get_ref().is_empty()).unwrap(),
            "buffered until flushed"
        );
        shared.flush().unwrap();
        assert_eq!(shared.with(|sink| sink.get_ref().clone()).unwrap(), b"abc");
    }

    /// A pipe that yields `chunks` one per read, and on each read records what
    /// both sinks already held: the pump's ordering, observed.
    struct Pipe {
        chunks: Vec<&'static [u8]>,
        first: Shared<Vec<u8>>,
        second: Shared<Vec<u8>>,
        held_at_read: Vec<(usize, usize)>,
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.held_at_read
                .push((self.first.bytes().len(), self.second.bytes().len()));
            if self.chunks.is_empty() {
                return Ok(0);
            }
            let chunk = self.chunks.remove(0);
            buf[..chunk.len()].copy_from_slice(chunk);
            Ok(chunk.len())
        }
    }

    struct Refuses;

    impl Write for Refuses {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("full"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn pipe(chunks: Vec<&'static [u8]>) -> Pipe {
        Pipe {
            chunks,
            first: Shared::default(),
            second: Shared::default(),
            held_at_read: Vec::new(),
        }
    }

    /// Fails by: a chunk held past the next read (output shown late, or only
    /// at the end), a sink skipped, or the bytes changed on the way.
    #[test]
    fn every_chunk_reaches_every_sink_before_the_next_read() {
        let mut source = pipe(vec![b"abc", b"de", b"f"]);
        let (mut one, mut two) = (source.first.clone(), source.second.clone());
        pump(&mut source, &mut [&mut one, &mut two]).expect("pumped");
        assert_eq!(one.bytes(), b"abcdef");
        assert_eq!(two.bytes(), b"abcdef");
        assert_eq!(
            source.held_at_read,
            vec![(0, 0), (3, 3), (5, 5), (6, 6)],
            "each chunk reached both sinks before the next read"
        );
    }

    /// Fails by: a refusal swallowed (the pump reads on past a sink that took
    /// nothing), or a later sink written ahead of an earlier one.
    #[test]
    fn a_refusing_sink_stops_the_pump_before_any_later_sink_or_read() {
        let mut source = pipe(vec![b"x", b"y"]);
        let mut late = Shared::<Vec<u8>>::default();
        assert!(pump(&mut source, &mut [&mut Refuses, &mut late]).is_err());
        assert_eq!(source.held_at_read.len(), 1, "no read after a refusal");
        assert!(
            late.bytes().is_empty(),
            "no later sink ahead of an earlier one"
        );
    }

    /// Fails by: an interrupted read treated as the end or as a failure.
    #[test]
    fn an_interrupted_read_is_retried() {
        struct Interrupts(bool);
        impl Read for Interrupts {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 {
                    return Ok(0);
                }
                if buf[0] == 0 {
                    buf[0] = 1;
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                self.0 = true;
                buf[0] = b'z';
                Ok(1)
            }
        }
        let mut seen = Shared::<Vec<u8>>::default();
        pump(Interrupts(false), &mut [&mut seen]).expect("pumped");
        assert_eq!(seen.bytes(), b"z");
    }

    /// Fails by: a read error other than an interruption retried, which never
    /// ends on a pipe that keeps failing.
    #[test]
    fn a_failing_read_stops_the_pump_with_its_error() {
        struct Fails(u8);
        impl Read for Fails {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                if self.0 > 1 {
                    return Ok(0);
                }
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
        }
        let mut seen = Shared::<Vec<u8>>::default();
        let failed = pump(Fails(0), &mut [&mut seen]).expect_err("the read error is returned");
        assert_eq!(failed.kind(), std::io::ErrorKind::BrokenPipe);
    }

    /// Fails by: a `write` that reports success while taking no bytes.
    #[test]
    fn a_shared_write_takes_and_reports_its_bytes() {
        let mut sink = Shared::new(Vec::new());
        assert_eq!(sink.write(b"abc").expect("writes"), 3);
        assert_eq!(sink.bytes(), b"abc");
    }
}
