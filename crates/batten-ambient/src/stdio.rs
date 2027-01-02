//! THE PROCESS'S THREE STREAMS, ONE OWNER (#1276).
//!
//! `clippy.toml` bans every spelling of stdin, stdout and stderr outside this
//! module: the `std::io` calls, their handle types and locks, the `rustix`
//! descriptors and `Stdio::inherit`. A write goes through a [`Console`], which
//! a run takes from its own [`Streams`]: this process's, or a collection its
//! caller reads back, so a verb run in process says what a spawned one said.
//! A read of stdin goes through [`stdin`].
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "stays: the door to the process's three streams, a [`Console`] or `stdin`; `clippy.toml` bans every spelling of them outside this module"
)]

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What a run's writes are kept as where it collects them ([`Streams`]):
/// stdout and stderr apart, as a spawned engine's inherited pipes kept them,
/// and both in arrival order for a reader that wants what a terminal showed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Collected {
    /// What was written to stdout.
    pub stdout: Vec<u8>,
    /// What was written to stderr.
    pub stderr: Vec<u8>,
    /// Both, in arrival order.
    pub merged: Vec<u8>,
}

impl Collected {
    fn take(&mut self, buf: &[u8], stderr: bool) {
        if stderr {
            self.stderr.extend_from_slice(buf);
        } else {
            self.stdout.extend_from_slice(buf);
        }
        self.merged.extend_from_slice(buf);
    }
}

/// Where ONE RUN writes (CLOUD-2904 AU30): this process's own streams, or a
/// collection the run's caller reads back. A value the run carries, never a
/// process slot, so two runs in one process never read each other's output. A
/// clone is the same run's.
#[derive(Debug, Default, Clone)]
pub struct Streams {
    to: Option<Arc<Mutex<Collected>>>,
    stalled: Arc<AtomicBool>,
}

impl Streams {
    /// Streams kept for the caller rather than written to this process's.
    #[must_use]
    pub fn collecting() -> Self {
        Self {
            to: Some(Arc::default()),
            stalled: Arc::default(),
        }
    }

    /// The run's stdout.
    #[must_use]
    pub fn stdout(&self) -> Console {
        Console {
            stderr: false,
            to: self.to.clone(),
        }
    }

    /// The run's stderr.
    #[must_use]
    pub fn stderr(&self) -> Console {
        Console {
            stderr: true,
            to: self.to.clone(),
        }
    }

    /// What was collected so far, taken: empty where the run writes to this
    /// process's own streams.
    #[must_use]
    pub fn collected(&self) -> Collected {
        self.to
            .as_ref()
            .and_then(|to| to.lock().ok().map(|mut held| std::mem::take(&mut *held)))
            .unwrap_or_default()
    }

    /// Whether this run's output stall is already recorded.
    #[must_use]
    pub fn has_stalled(&self) -> bool {
        self.stalled.load(Ordering::Relaxed)
    }

    /// Record this run's output stall: `true` for the one call that did.
    #[must_use]
    pub fn stall(&self) -> bool {
        !self.stalled.swap(true, Ordering::SeqCst)
    }
}

/// A run's stdout or stderr, through the one owner.
#[derive(Debug, Clone)]
pub struct Console {
    stderr: bool,
    to: Option<Arc<Mutex<Collected>>>,
}

/// This process's own stdout.
#[must_use]
pub const fn stdout() -> Console {
    Console {
        stderr: false,
        to: None,
    }
}

/// This process's own stderr.
#[must_use]
pub const fn stderr() -> Console {
    Console {
        stderr: true,
        to: None,
    }
}

impl Console {
    /// Whether this is stderr.
    #[must_use]
    pub const fn is_stderr(&self) -> bool {
        self.stderr
    }

    /// Whether writes are kept for the run's caller rather than written out.
    #[must_use]
    pub const fn is_collected(&self) -> bool {
        self.to.is_some()
    }

    /// The same stream; each write is already one locked call.
    #[must_use]
    pub const fn lock(self) -> Self {
        self
    }

    /// `writeln!(stdio::stdout(), ..)` with no trait import: the macro calls
    /// this inherent method before any trait's.
    ///
    /// # Errors
    ///
    /// The stream refused the write.
    pub fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
        Write::write_fmt(self, args)
    }

    /// Whether the stream is an interactive terminal. A collected stream is a
    /// pipe, never a terminal.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        if self.is_collected() {
            return false;
        }
        if self.stderr {
            std::io::IsTerminal::is_terminal(&std::io::stderr())
        } else {
            std::io::IsTerminal::is_terminal(&std::io::stdout())
        }
    }
}

impl Write for Console {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(to) = &self.to {
            if let Ok(mut held) = to.lock() {
                held.take(buf, self.stderr);
            }
            return Ok(buf.len());
        }
        if self.stderr {
            std::io::stderr().write(buf)
        } else {
            std::io::stdout().write(buf)
        }
    }

    /// ONE FORMATTED LINE IS ONE WRITE: std hands each fragment over as it is
    /// formatted, so a `writeln!` reached the stream as its text and then its
    /// newline, and two steps sharing a pipe ran their lines together
    /// (`stage fmt ran 0.018stage pin ran 0.023`), which no reader could split.
    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
        self.write_all(args.to_string().as_bytes())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.stderr {
            std::io::stderr().flush()
        } else {
            std::io::stdout().flush()
        }
    }
}

#[cfg(unix)]
impl std::os::fd::AsFd for Console {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        if self.stderr {
            rustix::stdio::stderr()
        } else {
            rustix::stdio::stdout()
        }
    }
}

/// A child inheriting the stream: the process's own descriptor, which no
/// in-process collection can stand in for.
impl From<Console> for std::process::Stdio {
    fn from(console: Console) -> Self {
        if console.stderr {
            Self::from(std::io::stderr())
        } else {
            Self::from(std::io::stdout())
        }
    }
}

/// This process's stdin, locked: a reader with the call shapes a caller of
/// `std::io::stdin()` wrote (`.lock()`, `Read`, `BufRead`).
#[derive(Debug)]
pub struct Stdin(std::io::StdinLock<'static>);

/// This process's stdin.
#[must_use]
pub fn stdin() -> Stdin {
    Stdin(std::io::stdin().lock())
}

impl Stdin {
    /// The same reader; it is already locked.
    #[must_use]
    pub const fn lock(self) -> Self {
        self
    }
}

impl std::io::Read for Stdin {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl std::io::BufRead for Stdin {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.0.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.0.consume(amount);
    }
}

/// Whether this process's stdin is an interactive terminal.
#[must_use]
pub fn stdin_is_terminal() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stdin())
}

/// This process's stdin descriptor, for a reader that polls it (a waiter's
/// hang-up).
#[cfg(unix)]
#[must_use]
pub fn stdin_fd() -> std::os::fd::BorrowedFd<'static> {
    rustix::stdio::stdin()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// TWO RUNS IN ONE PROCESS EACH KEEP THEIR OWN OUTPUT (CLOUD-2904 AU30).
    /// Fails by: one run's bytes in the other's collection, a clone of a run
    /// collecting apart from it, the streams folded together, or the merged
    /// order lost.
    #[test]
    fn each_run_collects_its_own_output() {
        let (one, two) = (Streams::collecting(), Streams::collecting());
        one.stdout().write_all(b"a").unwrap();
        two.stderr().write_all(b"other").unwrap();
        one.clone().stderr().write_all(b"b").unwrap();
        one.stdout().write_all(b"c").unwrap();
        assert_eq!(
            one.collected(),
            Collected {
                stdout: b"ac".to_vec(),
                stderr: b"b".to_vec(),
                merged: b"abc".to_vec(),
            }
        );
        assert_eq!(two.collected().merged, b"other");
        assert_eq!(one.collected(), Collected::default(), "taken once");
        assert!(one.stderr().is_collected() && !one.stderr().is_terminal());
        assert!(one.stderr().is_stderr() && !one.stdout().is_stderr());
    }

    /// Says a line of its own on the same stream while it is being formatted:
    /// the second step writing between the first one's fragments, placed by the
    /// case instead of by the scheduler.
    struct Interrupts(Console);

    impl std::fmt::Display for Interrupts {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let mut same = self.0.clone();
            writeln!(same, "stage pin ran 0.023").map_err(|_| std::fmt::Error)?;
            f.write_str("fmt")
        }
    }

    /// Fails by: a formatted line reaching the stream in fragments, so another
    /// writer's line lands inside it.
    #[test]
    fn a_formatted_line_is_one_write() {
        let run = Streams::collecting();
        let step = Interrupts(run.stderr());
        writeln!(run.stderr(), "stage {step} ran 0.018").unwrap();
        // Through `dyn Write`, as every verb is handed its stream.
        let through: &mut dyn Write = &mut run.stderr();
        writeln!(through, "stage {step} hit 0.018").unwrap();
        assert_eq!(
            String::from_utf8(run.collected().stderr).unwrap(),
            "stage pin ran 0.023\nstage fmt ran 0.018\n\
             stage pin ran 0.023\nstage fmt hit 0.018\n"
        );
    }

    /// Fails by: a run's own streams reading as collected, or handing back
    /// bytes it wrote to the process.
    #[test]
    fn a_run_collecting_nothing_writes_to_the_process() {
        let run = Streams::default();
        assert!(!run.stdout().is_collected() && !run.stderr().is_collected());
        assert!(!stdout().is_collected() && !stderr().is_collected());
        assert_eq!(run.collected(), Collected::default());
    }

    /// Fails by: a stall recorded twice in one run, or one run's stall
    /// silencing another's.
    #[test]
    fn a_stall_is_recorded_once_a_run() {
        let (one, two) = (Streams::default(), Streams::default());
        assert!(!one.has_stalled());
        assert!(one.stall(), "the first call records it");
        assert!(!one.clone().stall(), "a clone is the same run");
        assert!(one.has_stalled() && !two.has_stalled());
        assert!(two.stall());
    }
}
