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
    let mut command = std::process::Command::new(program.program());
    // A SEALED SCOPE IS THE CHILD'S WHOLE ENVIRONMENT (AU14): nothing the host
    // holds and the scope does not state reaches it. EACH NAME REMOVED, NEVER
    // `env_clear` (CLOUD-2904): under a cleared builder `std`'s `env_remove`
    // deletes the name from the builder's map instead of recording a removal,
    // so a caller's scrub was invisible to `get_envs`, and a rebuild that
    // states the scope again (`capture::on_runtime`) put a scrubbed
    // `NEXTEST_PROFILE` back on the sweep's nextest in process.
    if crate::host::is_sealed() {
        for (name, _) in std::env::vars_os() {
            command.env_remove(name);
        }
    }
    // THE STATED SCOPE REACHES THE CHILD (CLOUD-3135): a value set or unset
    // by `host::with_env` is this process's environment as the engine reads
    // it, so a child it starts inherits it, as one would from a real
    // environment. A caller's own `.env` after this still wins.
    for (name, value) in crate::host::overrides() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command
}

/// A child builder on compio's runtime for `program`.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "the one door: every other crate forbids naming this type"
)]
pub fn compio_command(program: &Program) -> compio::process::Command {
    let mut command = compio::process::Command::new(program.program());
    // As [`command`]: a sealed scope is the whole environment, each host name
    // removed by name so a caller's scrub stays recorded, and the stated
    // scope reaches the child.
    if crate::host::is_sealed() {
        for (name, _) in std::env::vars_os() {
            command.env_remove(name);
        }
    }
    for (name, value) in crate::host::overrides() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command
}

#[cfg(test)]
mod tests {
    /// A STATED SCOPE IS A CHILD'S ENVIRONMENT (CLOUD-3135): a value the scope
    /// sets reaches the child's builder, one it unsets is removed there, and a
    /// caller's own `.env` still wins. Read off the builder, so nothing runs.
    ///
    /// Fails by: the door building its child from the process environment
    /// alone, so an in-process caller's scope never reached a child (the reach
    /// suite of `mutate_schema` ran with none of its variables, 16 Dec).
    #[test]
    fn a_stated_scope_reaches_every_child_the_door_builds() {
        let scope = crate::host::HostEnv::default()
            .set("BATTEN_DOOR_SET", "scoped")
            .unset("BATTEN_DOOR_UNSET");
        let envs = crate::host::with_env(scope, || {
            let mut child = super::declared("true");
            child.env("BATTEN_DOOR_CALLER", "own");
            child
                .get_envs()
                .map(|(name, value)| {
                    (
                        name.to_string_lossy().into_owned(),
                        value.map(|value| value.to_string_lossy().into_owned()),
                    )
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        });
        assert_eq!(envs["BATTEN_DOOR_SET"].as_deref(), Some("scoped"));
        assert_eq!(envs["BATTEN_DOOR_UNSET"], None);
        assert_eq!(envs["BATTEN_DOOR_CALLER"].as_deref(), Some("own"));
    }
}
