//! The environment settings a land lap reads, through one seam (CLOUD-3126):
//! `LAND_VERIFY`, `LAND_WORKFLOW`, `GH_REPO`, `LAND_ENTRY_GATES`,
//! `LAND_BODY_GATES`, `LAND_BODY_SOURCE`, `LAND_VERIFY_RECEIPT`,
//! `LEASE_BEAT_NOTE` and `LEASE_STOP_NOTE` — every one a consumer's task
//! runner may export for a lap to act on, so a lap run in process under that
//! runner inherited all of them, and the two notes spawned a program at every
//! lap.
//!
//! **THE SAME SEAM [`crate::rest::with_fixture`] IS, FOR THE SAME REASON.** A
//! library caller cannot set the environment (the workspace forbids the
//! `unsafe` `set_var` needs), so a lap was configurable only from a spawned
//! binary, and a lap run in process inherited whatever the host's environment
//! declared — a container's `LAND_ENTRY_GATES` stopped it at the entry gates.
//! [`with_env`] scopes a [`LapEnv`] to the calling thread and replaces every one
//! settings at once, so nothing the host set leaks into the run. Outside a
//! scope, [`var`] reads the environment, as the binary always has.

/// `$LAND_VERIFY`: the verify gate's argv, word-split.
pub const VERIFY: &str = "LAND_VERIFY";
/// `$LAND_WORKFLOW`: the workflow carrying the fast-forward verdict.
pub const WORKFLOW: &str = "LAND_WORKFLOW";
/// `$GH_REPO`: the forge repository, where the remote cannot name it.
pub const REPO: &str = "GH_REPO";
/// `$LAND_ENTRY_GATES`: the entry gates asked of the pull request body.
pub const ENTRY_GATES: &str = "LAND_ENTRY_GATES";
/// `$LAND_BODY_GATES`: the gates the ready step asks of the body.
pub const BODY_GATES: &str = "LAND_BODY_GATES";
/// `$LAND_BODY_SOURCE`: the program that reads the pull request's body.
pub const BODY_SOURCE: &str = "LAND_BODY_SOURCE";
/// `$LAND_VERIFY_RECEIPT`: the receipt a pulled verify verdict is read from.
pub const VERIFY_RECEIPT: &str = "LAND_VERIFY_RECEIPT";
/// `$LEASE_BEAT_NOTE`: the census beat a landing writes as it opens.
pub const BEAT_NOTE: &str = "LEASE_BEAT_NOTE";
/// `$LEASE_STOP_NOTE`: the census stop a landing writes as it ends.
pub const STOP_NOTE: &str = "LEASE_STOP_NOTE";

/// The settings, each `None` where unset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LapEnv {
    /// [`VERIFY`].
    pub verify: Option<String>,
    /// [`WORKFLOW`].
    pub workflow: Option<String>,
    /// [`REPO`].
    pub repo: Option<String>,
    /// [`ENTRY_GATES`].
    pub entry_gates: Option<String>,
    /// [`BODY_GATES`].
    pub body_gates: Option<String>,
    /// [`BODY_SOURCE`].
    pub body_source: Option<String>,
    /// [`VERIFY_RECEIPT`].
    pub verify_receipt: Option<String>,
    /// [`BEAT_NOTE`].
    pub beat_note: Option<String>,
    /// [`STOP_NOTE`].
    pub stop_note: Option<String>,
    /// Variables the lap hands its gate's environment, beside the ones it
    /// publishes itself: what a spawned lap inherited from its caller's
    /// environment, which a library caller cannot set (CLOUD-2904).
    pub published: Vec<(String, String)>,
}

impl LapEnv {
    /// The setting `name` holds, or `None` for a name that is not one of the
    /// lap's.
    #[expect(
        clippy::option_option,
        reason = "the outer `None` is a name that is not one of the lap's; the inner, a setting left unset"
    )]
    fn get(&self, name: &str) -> Option<Option<&str>> {
        let held = match name {
            VERIFY => &self.verify,
            WORKFLOW => &self.workflow,
            REPO => &self.repo,
            ENTRY_GATES => &self.entry_gates,
            BODY_GATES => &self.body_gates,
            BODY_SOURCE => &self.body_source,
            VERIFY_RECEIPT => &self.verify_receipt,
            BEAT_NOTE => &self.beat_note,
            STOP_NOTE => &self.stop_note,
            _ => return None,
        };
        Some(held.as_deref())
    }
}

/// The [`LapEnv`] scoped to this thread, if any: what a caller hands a thread
/// it starts, so the scope reaches work the lap runs off its own thread.
#[must_use]
pub fn current() -> Option<LapEnv> {
    SCOPED.lock().ok().and_then(|scoped| scoped.clone())
}

/// The scoped [`LapEnv`]'s [`LapEnv::published`] pairs; none outside a scope,
/// where the gate inherits this process's environment as it always has.
#[must_use]
pub fn published() -> Vec<(String, String)> {
    SCOPED.lock().ok().map_or_else(Vec::new, |scoped| {
        scoped
            .as_ref()
            .map_or_else(Vec::new, |env| env.published.clone())
    })
}

/// The settings [`with_env`] scoped to this process, if any: one lap runs in a
/// process, so a worker thread or a resumed task reads the scope its caller set.
static SCOPED: std::sync::Mutex<Option<LapEnv>> = std::sync::Mutex::new(None);

/// The setting `name`: the scoped [`LapEnv`]'s where one is scoped to this
/// thread and `name` is one of the lap's, else the environment's.
#[must_use]
pub fn var(name: &str) -> Option<String> {
    let scoped = SCOPED.lock().ok().and_then(|scoped| {
        scoped
            .as_ref()
            .and_then(|env| env.get(name).map(|held| held.map(str::to_owned)))
    });
    match scoped {
        Some(held) => held,
        None => host::var(name),
    }
}

/// Run `body` with `env` answering every lap setting on this thread, the
/// previous scope restored on the way out, unwinding included.
pub fn with_env<T>(env: LapEnv, body: impl FnOnce() -> T) -> T {
    /// Puts the scope it replaced back when dropped.
    struct Restore(Option<LapEnv>);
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

pub mod host {
    //! The host environment the engine reads, through one seam (CLOUD-2904).
    //!
    //! **THE SAME SEAM [`super`] IS, FOR THE HOOK.** A library caller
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

    /// Names this scope answers, each `Some(value)` or `None` for unset.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct HostEnv(BTreeMap<String, Option<String>>);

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
            .and_then(|scoped| scoped.as_ref().and_then(|env| env.0.get(name).cloned()))
    }

    /// Every name the scope states, `Some(value)` set and `None` unset: what a
    /// spawned child's environment takes, so a process the engine starts reads
    /// the host as the in-process caller stated it (CLOUD-2904).
    #[must_use]
    pub fn overrides() -> Vec<(String, Option<String>)> {
        current().map_or_else(Vec::new, |env| env.0.into_iter().collect())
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
        #[expect(
            clippy::disallowed_methods,
            reason = "the one read of the host, under the scope (CLOUD-3135)"
        )]
        scoped(name).unwrap_or_else(|| std::env::var(name).ok())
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EVERY SETTING ANSWERS ITS OWN NAME, AND A SCOPE IS HANDED ON WHOLE
    /// (CLOUD-2904): each of the nine names reads its own field, `current` is
    /// the scope itself, and `published` its pairs, none outside a scope.
    /// Fails by: a name answered by another field or by the host, or a scope
    /// that does not reach a thread the lap starts.
    #[test]
    fn each_setting_answers_its_name_and_the_scope_is_handed_on() {
        let env = LapEnv {
            verify: Some("v".into()),
            workflow: Some("w".into()),
            repo: Some("r".into()),
            entry_gates: Some("e".into()),
            body_gates: Some("b".into()),
            body_source: Some("s".into()),
            verify_receipt: Some("vr".into()),
            beat_note: Some("bn".into()),
            stop_note: Some("sn".into()),
            published: vec![("K".into(), "V".into())],
        };
        for (name, value) in [
            (VERIFY, "v"),
            (WORKFLOW, "w"),
            (REPO, "r"),
            (ENTRY_GATES, "e"),
            (BODY_GATES, "b"),
            (BODY_SOURCE, "s"),
            (VERIFY_RECEIPT, "vr"),
            (BEAT_NOTE, "bn"),
            (STOP_NOTE, "sn"),
        ] {
            assert_eq!(env.get(name), Some(Some(value)), "{name}");
        }
        assert_eq!(env.get("NOT_A_LAP_SETTING"), None);
        assert_eq!(current(), None);
        assert!(published().is_empty());
        with_env(env.clone(), || {
            assert_eq!(current(), Some(env.clone()));
            assert_eq!(published(), vec![("K".to_owned(), "V".to_owned())]);
        });
    }

    /// Fails by: a scoped setting losing to the host's environment, or an
    /// unset one in the scope falling through to it, or the scope outliving
    /// its body (CLOUD-3126).
    #[test]
    fn a_scoped_lap_env_replaces_every_setting_and_ends_with_its_body() {
        let path = host::var("PATH");
        let env = LapEnv {
            verify: Some(String::from("true")),
            ..LapEnv::default()
        };
        with_env(env, || {
            assert_eq!(var(VERIFY).as_deref(), Some("true"));
            assert_eq!(var(ENTRY_GATES), None, "unset in the scope is unset");
            assert_eq!(
                var("PATH"),
                path,
                "a name outside the lap's reads the environment"
            );
        });
        assert_eq!(var(VERIFY), host::var(VERIFY), "the scope ended");
    }
}
