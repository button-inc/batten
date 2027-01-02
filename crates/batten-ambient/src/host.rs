//! The host environment the engine reads, through one seam (CLOUD-2904).
//!
//! **THE SAME SEAM `batten_base::lap_env` IS, FOR THE HOOK.** A library caller
//! cannot set the environment (the workspace forbids the `unsafe` `set_var`
//! needs), so an in-process adjudication read the HOST's: a container whose
//! `BASH_MAX_TIMEOUT_MS` is raised pinned that ceiling, and one whose global git
//! config signs through a program under `/tmp` refused every commit-creating
//! call as `commit key unsafe`, where the spawned hook, its `HOME` pinned to a
//! scratch home, did neither. The two paths decided differently on one payload.
//!
//! A run carries its environment as a [`HostEnv`] value (`ParseCache::env`):
//! each name it states answers its value, or unset, and every other name reads
//! the host, as the binary always has. Nothing is installed for the process, so
//! two runs in one process never answer each other.

use std::collections::BTreeMap;

/// Names this scope answers, each `Some(value)` or `None` for unset, and
/// whether every other name reads the host ([`HostEnv::sealed`] says not).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostEnv(
    BTreeMap<String, Option<String>>,
    bool,
    /// Where the run under this environment stops.
    crate::stops::Stops,
);

impl HostEnv {
    /// `name` answers `value` in the scope.
    #[must_use]
    pub fn set(mut self, name: &str, value: impl Into<String>) -> Self {
        self.0.insert(name.to_owned(), Some(value.into()));
        self
    }

    /// `name` answers unset in the scope, whatever the host holds.
    #[must_use]
    pub fn unset(mut self, name: &str) -> Self {
        self.0.insert(name.to_owned(), None);
        self
    }

    /// EVERY NAME THE SCOPE DOES NOT STATE READS UNSET (18 Dec, AU14): the
    /// whole environment is what the caller stated, never the host's. A case
    /// under an open scope read whatever its machine set (a container's
    /// `BATTEN_STATE_REPO`, its `GIT_CONFIG_*`), so it answered differently by
    /// host. A sealed scope's children start from an empty environment too.
    #[must_use]
    pub const fn sealed(mut self) -> Self {
        self.1 = true;
        self
    }

    /// Whether [`HostEnv::sealed`] closed it.
    #[must_use]
    pub const fn is_sealed(&self) -> bool {
        self.1
    }

    /// The host's own environment: no name stated, every name read from the
    /// process. The real side of the seam (CLOUD-2904 AU30).
    #[must_use]
    pub const fn open() -> Self {
        Self(BTreeMap::new(), false, crate::stops::Stops::none())
    }

    /// The run under this environment stops as `stops` says.
    #[must_use]
    pub fn with_stops(mut self, stops: crate::stops::Stops) -> Self {
        self.2 = stops;
        self
    }

    /// Where the run under this environment stops.
    #[must_use]
    pub const fn stops(&self) -> &crate::stops::Stops {
        &self.2
    }

    /// This scope's answer for `name`: `Some(answer)` where it states the name
    /// or is sealed, `None` where the host answers.
    #[must_use]
    pub fn answer(&self, name: &str) -> Option<Option<String>> {
        self.0
            .get(name)
            .cloned()
            .or_else(|| self.is_sealed().then_some(None))
    }

    /// `$name`, as this scope answers it, else as the host's environment holds
    /// it.
    #[must_use]
    pub fn var(&self, name: &str) -> Option<String> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the one read of the host, only where `answer` states nothing (CLOUD-3135)"
        )]
        self.answer(name)
            .unwrap_or_else(|| std::env::var(name).ok())
    }

    /// `$name` as an `OsString`, as this scope answers it, else as the host's
    /// environment holds it: a path cargo hands a build script need not be
    /// UTF-8.
    #[must_use]
    pub fn var_os(&self, name: &str) -> Option<std::ffi::OsString> {
        if let Some(answer) = self.answer(name) {
            return answer.map(std::ffi::OsString::from);
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the one read of the host, only where `answer` states nothing (CLOUD-3135)"
        )]
        std::env::var_os(name)
    }

    /// The temp directory this scope states in `$TMPDIR`, else the platform's.
    ///
    /// `$TMPDIR` is unix's name for it. Windows answers through its own call,
    /// which reads the process, so there the scope's word is taken first too.
    #[must_use]
    pub fn temp_dir(&self) -> std::path::PathBuf {
        self.var_os("TMPDIR")
            .filter(|dir| !dir.is_empty())
            .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
    }

    /// Every name this scope states, `Some(value)` set and `None` unset: what a
    /// spawned child's environment takes.
    #[must_use]
    pub fn stated(&self) -> Vec<(String, Option<String>)> {
        self.0.clone().into_iter().collect()
    }

    /// The whole environment as this scope answers it: the host's variables
    /// with every stated name set or unset over them, none of the host's where
    /// sealed.
    #[must_use]
    pub fn vars_os(&self) -> std::vec::IntoIter<(std::ffi::OsString, std::ffi::OsString)> {
        let stated = self.stated();
        #[expect(
            clippy::disallowed_methods,
            reason = "the one read of the whole host, `stated` laid over it (CLOUD-3135)"
        )]
        let host = std::env::vars_os();
        let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> = host
            .filter(|_| !self.is_sealed())
            .filter(|(name, _)| !stated.iter().any(|(scoped, _)| name == scoped.as_str()))
            .collect();
        vars.extend(stated.into_iter().filter_map(|(name, value)| {
            value.map(|value| {
                (
                    std::ffi::OsString::from(name),
                    std::ffi::OsString::from(value),
                )
            })
        }));
        vars.into_iter()
    }
}

/// `$name` as this process's own environment holds it: for a reader that is the
/// process itself (a build script, a recorder child), never one inside a run,
/// which reads the run's [`HostEnv`].
#[must_use]
pub fn var(name: &str) -> Option<String> {
    HostEnv::open().var(name)
}

/// [`var`] as `std::env::var` shapes it: `Err(NotPresent)` where unset, so a
/// caller written against that signature (a build script's `?`, `.ok()`,
/// `is_ok_and`) keeps its handling.
///
/// # Errors
///
/// [`std::env::VarError::NotPresent`] when the environment holds no `name`.
pub fn var_result(name: &str) -> Result<String, std::env::VarError> {
    var(name).ok_or(std::env::VarError::NotPresent)
}

/// `$name` as an `OsString`, as this process's own environment holds it: a path
/// cargo hands a build script need not be UTF-8.
#[must_use]
pub fn var_os(name: &str) -> Option<std::ffi::OsString> {
    HostEnv::open().var_os(name)
}

/// This process's own environment, whole.
#[must_use]
pub fn vars_os() -> std::vec::IntoIter<(std::ffi::OsString, std::ffi::OsString)> {
    HostEnv::open().vars_os()
}

#[cfg(test)]
mod tests {
    use super::{HostEnv, var};

    /// A stated value and a stated unset both answer over the host, through
    /// every reader, and the process's own reads see neither.
    #[test]
    fn a_stated_name_answers_over_the_host_and_only_on_its_value() {
        let host = var("PATH");
        assert!(host.is_some(), "the suite runs with a PATH");
        let env = HostEnv::default()
            .unset("PATH")
            .set("BATTEN_HOST_ENV_CASE", "x");
        assert_eq!(env.var("PATH"), None);
        assert_eq!(env.var_os("PATH"), None);
        assert_eq!(env.var("BATTEN_HOST_ENV_CASE").as_deref(), Some("x"));
        assert_eq!(var("PATH"), host);
        assert_eq!(
            super::var_os("PATH").and_then(|it| it.into_string().ok()),
            host
        );
        assert_eq!(super::var_result("PATH").ok(), host);
        assert!(super::vars_os().any(|(name, _)| name == "PATH"));
        assert_eq!(var("BATTEN_HOST_ENV_CASE"), None);
        assert!(super::var_result("BATTEN_HOST_ENV_CASE").is_err());
    }

    /// A SCOPE IS A VALUE (AU30): two held side by side each answer their own
    /// names, sealed or open, and the open one reads the host.
    #[test]
    fn a_scope_value_answers_its_own_names() {
        let mine = HostEnv::default().set("BATTEN_HOST_ENV_CASE", "mine");
        let other = HostEnv::default()
            .set("BATTEN_HOST_ENV_CASE", "other")
            .sealed();
        let host = HostEnv::open().var("PATH");
        assert!(host.is_some(), "the suite runs with a PATH");
        assert_eq!(mine.var("BATTEN_HOST_ENV_CASE").as_deref(), Some("mine"));
        assert_eq!(other.var("BATTEN_HOST_ENV_CASE").as_deref(), Some("other"));
        assert_eq!(other.var("PATH"), None, "a sealed value reads only its own");
        assert_eq!(mine.var("PATH"), host, "an open value reads the host");
    }

    /// The temp directory is the one the scope states, and the platform's where
    /// it states none or an empty one.
    #[test]
    fn a_scope_states_its_own_temp_directory() {
        let stated = |dir: &str| HostEnv::default().set("TMPDIR", dir).sealed().temp_dir();
        assert_eq!(stated("/case/tmp"), std::path::PathBuf::from("/case/tmp"));
        assert_eq!(stated(""), std::env::temp_dir());
        assert_eq!(HostEnv::default().sealed().temp_dir(), std::env::temp_dir());
    }

    /// A SEALED SCOPE IS THE WHOLE ENVIRONMENT (AU14): a name the host holds
    /// and the scope does not state reads unset, through every reader.
    ///
    /// Fails by: a sealed scope falling through to the host for an unstated
    /// name, in `var`, `var_os` or `vars_os`.
    #[test]
    fn a_sealed_scope_reads_nothing_it_did_not_state() {
        assert!(var("PATH").is_some(), "the suite runs with a PATH");
        let env = HostEnv::default().set("BATTEN_HOST_ENV_CASE", "x").sealed();
        assert_eq!(env.var("PATH"), None);
        assert_eq!(env.var_os("PATH"), None);
        let names: Vec<_> = env.vars_os().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from("BATTEN_HOST_ENV_CASE")]
        );
        assert!(env.is_sealed());
    }
}
