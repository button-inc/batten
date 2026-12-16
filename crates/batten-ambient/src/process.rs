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
}

impl Program {
    /// What the operating system is asked to run.
    #[must_use]
    pub fn program(&self) -> OsString {
        match self {
            Program::Declared(program) => program.clone(),
            Program::Engine(path) => path.clone().into_os_string(),
            Program::Cargo => OsString::from("cargo"),
            Program::Hk => OsString::from("hk"),
            Program::Mise => OsString::from("mise"),
        }
    }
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
