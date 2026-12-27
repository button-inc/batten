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
    /// What the operating system is asked to run, resolved in `env`.
    #[must_use]
    pub fn program(&self, env: &crate::host::HostEnv) -> OsString {
        match self {
            Program::Declared(program) => program.clone(),
            Program::Engine(path) => path.clone().into_os_string(),
            // THE RUNNING TOOLCHAIN'S CARGO where cargo itself set `$CARGO` (a
            // test or a build script), else the one on `PATH` — read in the
            // run's environment, never the process's (CLOUD-2904 AU30).
            Program::Cargo => {
                OsString::from(env.var("CARGO").unwrap_or_else(|| "cargo".to_owned()))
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

/// [`declared`] under `env`: the run's environment, never the process's
/// (CLOUD-2904 AU30), is the child's.
#[must_use]
pub fn declared_in(
    env: &crate::host::HostEnv,
    program: impl AsRef<std::ffi::OsStr>,
) -> std::process::Command {
    command_in(env, &Program::Declared(program.as_ref().to_os_string()))
}

/// [`declared`], on compio's runtime.
#[must_use]
pub fn compio_declared(program: impl AsRef<std::ffi::OsStr>) -> compio::process::Command {
    compio_command(&Program::Declared(program.as_ref().to_os_string()))
}

/// [`compio_declared`] under `env`, the run's environment.
#[must_use]
pub fn compio_declared_in(
    env: &crate::host::HostEnv,
    program: impl AsRef<std::ffi::OsStr>,
) -> compio::process::Command {
    compio_command_in(env, &Program::Declared(program.as_ref().to_os_string()))
}

/// The scope this process states, else the host's own: what a builder
/// handed no run reads, until every caller hands its run's.
fn process_scope() -> crate::host::HostEnv {
    crate::host::current().unwrap_or_else(crate::host::HostEnv::open)
}

/// A blocking child builder for `program`.
#[must_use]
pub fn command(program: &Program) -> std::process::Command {
    command_in(&process_scope(), program)
}

/// A blocking child builder for `program`, its environment `env`'s.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "the one door: every other crate forbids naming this type"
)]
pub fn command_in(env: &crate::host::HostEnv, program: &Program) -> std::process::Command {
    let mut command = std::process::Command::new(program.program(env));
    // A SEALED SCOPE IS THE CHILD'S WHOLE ENVIRONMENT (AU14): nothing the host
    // holds and the scope does not state reaches it. EACH NAME REMOVED, NEVER
    // `env_clear` (CLOUD-2904): under a cleared builder `std`'s `env_remove`
    // deletes the name from the builder's map instead of recording a removal,
    // so a caller's scrub was invisible to `get_envs`, and a rebuild that
    // states the scope again (`capture::on_runtime`) put a scrubbed
    // `NEXTEST_PROFILE` back on the sweep's nextest in process.
    if env.is_sealed() {
        for (name, _) in std::env::vars_os() {
            command.env_remove(name);
        }
    }
    // THE STATED SCOPE REACHES THE CHILD (CLOUD-3135): a value set or unset
    // on the run's environment is the run's environment as the engine reads
    // it, so a child it starts inherits it, as one would from a real
    // environment. A caller's own `.env` after this still wins.
    for (name, value) in env.stated() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command
}

/// A child builder on compio's runtime for `program`.
#[must_use]
pub fn compio_command(program: &Program) -> compio::process::Command {
    compio_command_in(&process_scope(), program)
}

/// A child builder on compio's runtime for `program`, its environment
/// `env`'s.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "the one door: every other crate forbids naming this type"
)]
pub fn compio_command_in(
    env: &crate::host::HostEnv,
    program: &Program,
) -> compio::process::Command {
    let mut command = compio::process::Command::new(program.program(env));
    // As [`command_in`]: a sealed scope is the whole environment, each host
    // name removed by name so a caller's scrub stays recorded, and the stated
    // scope reaches the child.
    if env.is_sealed() {
        for (name, _) in std::env::vars_os() {
            command.env_remove(name);
        }
    }
    for (name, value) in env.stated() {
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

    /// A CHILD TAKES THE RUN'S ENVIRONMENT, NEVER THE PROCESS'S (CLOUD-2904
    /// AU30): a builder handed a run's environment states it, whatever the
    /// process slot states. Read off the builders, so nothing runs.
    ///
    /// Fails by: `command_in`/`compio_command_in` reading the process slot,
    /// so an in-process run's child took another run's variables (the SBOM
    /// producer's `cargo fetch` ran without the case's `CARGO_HOME`).
    #[test]
    fn a_child_takes_the_environment_its_run_hands_it() {
        let run = crate::host::HostEnv::default()
            .sealed()
            .set("BATTEN_DOOR_RUN", "run");
        let process = crate::host::HostEnv::default()
            .set("BATTEN_DOOR_RUN", "process")
            .set("BATTEN_DOOR_PROCESS_ONLY", "process");
        let named = |envs: Vec<(String, Option<String>)>| {
            envs.into_iter()
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let (blocking, compio) = crate::host::with_env(process, || {
            let lossy = |(name, value): (&std::ffi::OsStr, Option<&std::ffi::OsStr>)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            };
            (
                named(
                    super::declared_in(&run, "true")
                        .get_envs()
                        .map(lossy)
                        .collect(),
                ),
                named(
                    super::compio_declared_in(&run, "true")
                        .get_envs()
                        .map(lossy)
                        .collect(),
                ),
            )
        });
        for envs in [blocking, compio] {
            assert_eq!(envs["BATTEN_DOOR_RUN"].as_deref(), Some("run"));
            assert_eq!(
                envs.get("BATTEN_DOOR_PROCESS_ONLY"),
                None,
                "a name only the process states never reaches the run's child"
            );
        }
    }

    /// CARGO IS THE RUN'S (27 Dec, CLOUD-2904 AU30): the toolchain a run
    /// names in `$CARGO` is the program its cargo child runs, whatever the
    /// process slot names. Read off the builders, so nothing runs.
    ///
    /// Fails by: `Program::program` reading `$CARGO` from the process slot.
    #[test]
    fn a_cargo_child_runs_the_runs_cargo() {
        let run = crate::host::HostEnv::default().set("CARGO", "/run/cargo");
        let process = crate::host::HostEnv::default().set("CARGO", "/process/cargo");
        let (blocking, compio) = crate::host::with_env(process, || {
            (
                super::command_in(&run, &super::Program::Cargo)
                    .get_program()
                    .to_os_string(),
                super::compio_command_in(&run, &super::Program::Cargo)
                    .get_program()
                    .to_os_string(),
            )
        });
        assert_eq!(blocking, "/run/cargo");
        assert_eq!(compio, "/run/cargo");
    }
}
