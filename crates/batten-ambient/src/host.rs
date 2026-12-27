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
//! [`with_env`] scopes a [`HostEnv`] to the calling thread: each name it holds
//! answers [`var`] with its value, or with unset, and every other name reads the
//! environment, as the binary always has.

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
            reason = "the one read of the host, under the scope (CLOUD-3135)"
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
            reason = "the one read of the host, under the scope (CLOUD-3135)"
        )]
        std::env::var_os(name)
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
            reason = "the one read of the host, under the scope (CLOUD-3135)"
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

/// The scope [`with_env`] installed in this process, if any.
static SCOPED: std::sync::Mutex<Option<HostEnv>> = std::sync::Mutex::new(None);

/// The scoped answer for `name`: `Some(answer)` where the scope names it,
/// `None` where no scope does.
#[must_use]
pub fn scoped(name: &str) -> Option<Option<String>> {
    SCOPED
        .lock()
        .ok()
        .and_then(|scoped| scoped.as_ref().and_then(|env| env.answer(name)))
}

/// Whether the scope in force is [`HostEnv::sealed`]: a child then starts from
/// an empty environment and takes only what the scope states.
#[must_use]
pub fn is_sealed() -> bool {
    current().is_some_and(|env| env.is_sealed())
}

/// Every name the scope states, `Some(value)` set and `None` unset: what a
/// spawned child's environment takes, so a process the engine starts reads
/// the host as the in-process caller stated it (CLOUD-2904).
#[must_use]
pub fn overrides() -> Vec<(String, Option<String>)> {
    current().map_or_else(Vec::new, |env| env.stated())
}

/// This thread's scope, if any: what a caller hands a thread it spawns, so
/// the work it moves there reads the host as the caller does (CLOUD-2904).
#[must_use]
pub fn current() -> Option<HostEnv> {
    SCOPED.lock().ok().and_then(|scoped| scoped.clone())
}

/// `$name`, as the scope answers it, else as the environment holds it.
#[must_use]
pub fn var(name: &str) -> Option<String> {
    scoped(name).unwrap_or_else(|| HostEnv::open().var(name))
}

/// [`var`] as `std::env::var` shapes it: `Err(NotPresent)` where unset, so a
/// caller written against that signature (a build script's `?`, `.ok()`,
/// `is_ok_and`) keeps its handling.
///
/// # Errors
///
/// [`std::env::VarError::NotPresent`] when neither the scope nor the
/// environment holds `name`.
pub fn var_result(name: &str) -> Result<String, std::env::VarError> {
    var(name).ok_or(std::env::VarError::NotPresent)
}

/// `$name` as an `OsString`, as the scope answers it, else as the environment
/// holds it: a path cargo hands a build script need not be UTF-8.
#[must_use]
pub fn var_os(name: &str) -> Option<std::ffi::OsString> {
    current().unwrap_or_default().var_os(name)
}

/// The whole environment as the scope answers it: the host's variables with
/// every scoped name set or unset over them, so a reader of the full set (a
/// declared-environment digest) sees what [`var`] sees (CLOUD-2904).
#[must_use]
pub fn vars_os() -> std::vec::IntoIter<(std::ffi::OsString, std::ffi::OsString)> {
    current().unwrap_or_default().vars_os()
}

/// Run `body` with `env` answering on this thread, the previous scope restored
/// on the way out, unwinding included.
pub fn with_env<T>(env: HostEnv, body: impl FnOnce() -> T) -> T {
    /// Puts the scope it replaced back when dropped.
    struct Restore(Option<HostEnv>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Ok(mut scoped) = SCOPED.lock() {
                *scoped = self.0.take();
            }
        }
    }
    let _restore = Restore(
        SCOPED
            .lock()
            .ok()
            .and_then(|mut scoped| scoped.replace(env)),
    );
    body()
}

#[cfg(test)]
mod tests {
    use super::{HostEnv, var, with_env};

    /// Fails by: a scoped unset reading the host's value, or a scope leaking
    /// past its body.
    #[test]
    fn a_scope_answers_its_names_and_ends_with_its_body() {
        let host = var("PATH");
        assert!(host.is_some(), "the suite runs with a PATH");
        let env = HostEnv::default()
            .unset("PATH")
            .set("BATTEN_HOST_ENV_CASE", "x");
        with_env(env, || {
            assert_eq!(var("PATH"), None);
            assert_eq!(var("BATTEN_HOST_ENV_CASE").as_deref(), Some("x"));
        });
        assert_eq!(var("PATH"), host);
        assert_eq!(var("BATTEN_HOST_ENV_CASE"), None);
    }

    /// A SCOPE IS A VALUE (AU30): two scopes held side by side each answer
    /// their own names, sealed or open, with nothing installed for the
    /// process, and the open scope reads the host as the slot-less reader does.
    ///
    /// Fails by: a scope's read going through the process slot, so the second
    /// value answers the first one's names, or neither answers without it.
    #[test]
    fn a_scope_value_answers_its_own_names_without_the_process_slot() {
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

    /// A SEALED SCOPE IS THE WHOLE ENVIRONMENT (AU14): a name the host holds
    /// and the scope does not state reads unset, through every reader.
    ///
    /// Fails by: a sealed scope falling through to the host for an unstated
    /// name, in `var`, `var_os` or `vars_os`.
    #[test]
    fn a_sealed_scope_reads_nothing_it_did_not_state() {
        assert!(var("PATH").is_some(), "the suite runs with a PATH");
        let env = HostEnv::default().set("BATTEN_HOST_ENV_CASE", "x").sealed();
        with_env(env, || {
            assert_eq!(var("PATH"), None);
            assert_eq!(super::var_os("PATH"), None);
            let names: Vec<_> = super::vars_os().map(|(name, _)| name).collect();
            assert_eq!(
                names,
                vec![std::ffi::OsString::from("BATTEN_HOST_ENV_CASE")]
            );
            assert!(super::is_sealed());
        });
        assert!(var("PATH").is_some(), "the seal ends with its body");
    }
}
