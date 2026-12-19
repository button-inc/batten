//! A verb's standard input, passed rather than ambient (CLOUD-3129, CLOUD-3135).
//!
//! A verb that reads stdin read `std::io::stdin()` directly, so a library
//! caller could hand it no input: every case that piped a payload spawned the
//! binary. An [`Input`] is either the process's own stdin or a text a caller
//! scoped through [`crate::Entry::with_stdin`], and a verb that reads through it
//! answers from that text as it would from a pipe carrying those bytes.
//!
//! A VERB'S ONE READER OF STDIN: the process's own comes through
//! `batten_ambient::stdio`, the door `clippy.toml` leaves it.
//!
//! A VALUE, NEVER A THREAD-SCOPED SEAM (CLOUD-3135): the input rides from the
//! entry into each verb as a parameter, so it is right wherever the verb runs,
//! an async task resumed on another thread included.

/// A verb's standard input: the process's own, or a scoped text.
#[derive(Debug, Default)]
pub struct Input {
    /// The text a caller scoped, taken by the first read.
    scoped: Option<String>,
    /// The boot time a caller scoped, as `BATTEN_BOOT_TIME` set to it would.
    boot: Option<String>,
    /// The free-space readings and temp directory a caller scoped, as
    /// `TARGET_PRUNE_FREE_MB` and `TMPDIR` set to them would.
    disk: Option<(String, std::path::PathBuf)>,
}

impl Input {
    /// The input a run reads: `scoped` where a caller handed one, else the
    /// process's own stdin.
    #[must_use]
    pub const fn new(
        scoped: Option<String>,
        boot: Option<String>,
        disk: Option<(String, std::path::PathBuf)>,
    ) -> Self {
        Self { scoped, boot, disk }
    }

    /// The free-space readings and temp directory a caller scoped
    /// (`Entry::with_disk`), if any.
    #[must_use]
    pub fn disk(&self) -> Option<(&str, &std::path::Path)> {
        self.disk
            .as_ref()
            .map(|(free, temp)| (free.as_str(), temp.as_path()))
    }

    /// The boot time a caller scoped (`Entry::with_boot_time`), if any: the
    /// in-process caller's `BATTEN_BOOT_TIME` (CLOUD-3129), never a thread's.
    #[must_use]
    pub fn boot_time(&self) -> Option<&str> {
        self.boot.as_deref()
    }

    /// Whether stdin is an interactive terminal. A scoped input is a pipe, never
    /// a terminal.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        if self.scoped.is_some() {
            return false;
        }
        batten_ambient::stdio::stdin_is_terminal()
    }

    /// [`Self::read_to_string`] appended to `buf`, as `Read::read_to_string`
    /// appends, answering the byte count read.
    ///
    /// # Errors
    ///
    /// As [`Self::read_to_string`].
    pub fn read_into(&mut self, buf: &mut String) -> std::io::Result<usize> {
        let text = self.read_to_string()?;
        buf.push_str(&text);
        Ok(text.len())
    }

    /// Stdin as a stream, for a reader that never holds it whole: the scoped
    /// text, taken once, or the process's own, locked.
    pub fn stream(&mut self) -> Box<dyn std::io::Read + '_> {
        match self.scoped.take() {
            Some(text) => Box::new(std::io::Cursor::new(text.into_bytes())),
            None => Box::new(batten_ambient::stdio::stdin()),
        }
    }

    /// Read all of stdin: the scoped text, taken once (a second read finds the
    /// pipe drained, as a real one would), or the process's own.
    ///
    /// # Errors
    ///
    /// The process's stdin cannot be read, or is not UTF-8.
    pub fn read_to_string(&mut self) -> std::io::Result<String> {
        if let Some(text) = self.scoped.take() {
            return Ok(text);
        }
        let mut raw = String::new();
        std::io::Read::read_to_string(&mut batten_ambient::stdio::stdin(), &mut raw)?;
        Ok(raw)
    }
}
