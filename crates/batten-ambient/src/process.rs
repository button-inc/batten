//! The one door to a child process (CLOUD-3135).
//!
//! A child is one of [`Program`]'s variants. The list is closed on purpose:
//! a new program is a reviewed diff to this enum, never a string at a call
//! site, so a helper child (`cat` standing in for "a process", `sh -c` as
//! glue, `kill(1)` for a syscall) has no variant to be written with. The
//! caller holds the returned builder and never spells its type, which is what
//! keeps clippy's path-based ban silent at every call site and loud anywhere
//! the type is named.

use std::ffi::OsString;
use std::path::PathBuf;

/// Every program Batten runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Program {
    /// An argv the consumer declared in their config (a step, a hook handler,
    /// a judge): the program is theirs, not this binary's choice.
    Declared(OsString),
    /// This binary, at the path the caller resolved (`current_exe`, or a
    /// private copy a test stamped).
    Engine(PathBuf),
    /// The pinned Rust toolchain's `cargo`.
    Cargo,
    /// The pinned `hk`.
    Hk,
    /// The pinned `mise`.
    Mise,
    /// Windows' `taskkill`, which ends a child's whole tree. Not the `kill(1)`
    /// case above: Unix ends a group through `rustix` in process, while the
    /// Windows syscall route (`TerminateJobObject`) needs `unsafe`, which this
    /// codebase forbids, so the system program is the only safe way.
    TaskKill,
}

impl Program {
    /// What the operating system is asked to run.
    #[must_use]
    pub fn program(&self) -> OsString {
        match self {
            Program::Declared(program) => program.clone(),
            Program::Engine(path) => path.clone().into_os_string(),
            // THE RUNNING TOOLCHAIN'S CARGO where cargo itself set `$CARGO` (a
            // test or a build script), else the one on `PATH`.
            Program::Cargo => {
                OsString::from(crate::host::var("CARGO").unwrap_or_else(|| "cargo".to_owned()))
            }
            Program::Hk => OsString::from("hk"),
            Program::Mise => OsString::from("mise"),
            Program::TaskKill => OsString::from("taskkill"),
        }
    }
}

/// A blocking child builder for an argv the consumer declared: their
/// program, not this binary's choice. `program` is anything spelling an
/// `OsStr`, as each declared argv arrives.
#[must_use]
pub fn declared(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    command(&Program::Declared(program.as_ref().to_os_string()))
}

/// [`declared`], on compio's runtime.
#[must_use]
pub fn compio_declared(program: impl AsRef<std::ffi::OsStr>) -> compio::process::Command {
    compio_command(&Program::Declared(program.as_ref().to_os_string()))
}

/// A blocking child builder for `program`.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "the one door: every other crate forbids naming this type"
)]
pub fn command(program: &Program) -> std::process::Command {
    std::process::Command::new(program.program())
}

/// A child builder on compio's runtime for `program`.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "the one door: every other crate forbids naming this type"
)]
pub fn compio_command(program: &Program) -> compio::process::Command {
    compio::process::Command::new(program.program())
}
