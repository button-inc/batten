//! THE PROCESS'S THREE STREAMS, ONE OWNER (#1276).
//!
//! `clippy.toml` bans every spelling of stdin, stdout and stderr outside this
//! module: the `std::io` calls, their handle types and locks, the `rustix`
//! descriptors and `Stdio::inherit`. A write goes through [`Console`], which
//! hands it first to the collector an in-process caller installed
//! ([`collect_with`]), so a verb run in process says what a spawned one said;
//! a read of stdin goes through [`stdin`].
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the door to the process's three streams: `clippy.toml` bans every spelling of them outside this module"
)]

use std::io::Write;
use std::sync::OnceLock;

/// The collector an in-process caller installed: given `Some(bytes)` and the
/// stream (`true` for stderr), whether it took them; given `None`, whether a
/// collection is open now.
pub type Collector = fn(Option<&[u8]>, bool) -> bool;

// PROCESS-WIDE: the collector of the process's own three streams
static COLLECTOR: OnceLock<Collector> = OnceLock::new();

/// Install the collector writes are offered to first. The first call wins;
/// the collector itself decides whether a collection is open.
pub fn collect_with(collector: Collector) {
    let _ = COLLECTOR.set(collector);
}

fn collecting() -> bool {
    COLLECTOR
        .get()
        .is_some_and(|collector| collector(None, false))
}

/// This process's stdout or stderr, through the one owner.
#[derive(Debug, Clone, Copy)]
pub struct Console {
    stderr: bool,
}

/// This process's stdout.
#[must_use]
pub const fn stdout() -> Console {
    Console { stderr: false }
}

/// This process's stderr.
#[must_use]
pub const fn stderr() -> Console {
    Console { stderr: true }
}

impl Console {
    /// Whether this is stderr.
    #[must_use]
    pub const fn is_stderr(self) -> bool {
        self.stderr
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
        if collecting() {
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
        if COLLECTOR
            .get()
            .is_some_and(|collector| collector(Some(buf), self.stderr))
        {
            return Ok(buf.len());
        }
        if self.stderr {
            std::io::stderr().write(buf)
        } else {
            std::io::stdout().write(buf)
        }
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
