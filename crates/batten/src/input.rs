//! A verb's standard input, with an in-process seam (CLOUD-3129).
//!
//! A verb that reads stdin read `std::io::stdin()` directly, so a library
//! caller could hand it no input: every case that piped a payload spawned the
//! binary. [`with_stdin`] scopes a text to the calling thread, and a verb that
//! reads through [`read_to_string`] and [`is_terminal`] answers from it as it
//! would from a pipe carrying those bytes. Thread-scoped, as
//! `rest::with_fixture` is, so cases side by side never read each other's
//! input; restored on the way out, unwinding included. Outside a scope both
//! read the process's real stdin, so the binary is unchanged.

use std::cell::RefCell;

thread_local! {
    /// The input [`with_stdin`] scoped to this thread, if any.
    static SCOPED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Run `body` with this thread's stdin answering `text`, as a pipe carrying
/// `text` would.
#[doc(hidden)]
pub fn with_stdin<T>(text: &str, body: impl FnOnce() -> T) -> T {
    /// Puts the scope it replaced back when dropped.
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED.with(|scoped| scoped.replace(self.0.take()));
        }
    }
    let _restore = Restore(SCOPED.with(|scoped| scoped.replace(Some(text.to_owned()))));
    body()
}

/// Whether stdin is an interactive terminal. A scoped input is a pipe, never
/// a terminal.
#[must_use]
pub fn is_terminal() -> bool {
    if SCOPED.with(|scoped| scoped.borrow().is_some()) {
        return false;
    }
    std::io::IsTerminal::is_terminal(&std::io::stdin())
}

/// [`read_to_string`] appended to `buf`, as `Read::read_to_string` appends:
/// the drop-in for a `std::io::stdin().read_to_string(&mut buf)` call site,
/// answering the byte count read.
///
/// # Errors
///
/// As [`read_to_string`].
pub fn read_into(buf: &mut String) -> std::io::Result<usize> {
    let text = read_to_string()?;
    buf.push_str(&text);
    Ok(text.len())
}

/// Read all of stdin: the scoped input, taken once (a second read finds the
/// pipe drained, as a real one would), or the process's own.
///
/// # Errors
///
/// The process's stdin cannot be read, or is not UTF-8.
pub fn read_to_string() -> std::io::Result<String> {
    if let Some(text) = SCOPED.with(|scoped| scoped.borrow_mut().as_mut().map(std::mem::take)) {
        return Ok(text);
    }
    let mut raw = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw)?;
    Ok(raw)
}
