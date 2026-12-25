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

/// The lap's settings as `env` answers them — the run's environment, never
/// the process slot (CLOUD-2904 AU30) — nothing published: what an
/// in-process caller with no lap of its own scopes, so the engine knows it
/// runs in process and runs its graph here rather than spawning `batten` by
/// name (#1276).
#[must_use]
pub fn from_env(env: &batten_ambient::host::HostEnv) -> LapEnv {
    let var = |name: &str| env.var(name);
    LapEnv {
        verify: var(VERIFY),
        workflow: var(WORKFLOW),
        repo: var(REPO),
        entry_gates: var(ENTRY_GATES),
        body_gates: var(BODY_GATES),
        body_source: var(BODY_SOURCE),
        verify_receipt: var(VERIFY_RECEIPT),
        beat_note: var(BEAT_NOTE),
        stop_note: var(STOP_NOTE),
        published: Vec::new(),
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
/// thread and `name` is one of the lap's, else `env`'s — the run's
/// environment, never the process's (CLOUD-2904 AU30).
#[must_use]
pub fn var(env: &batten_ambient::host::HostEnv, name: &str) -> Option<String> {
    let scoped = SCOPED.lock().ok().and_then(|scoped| {
        scoped
            .as_ref()
            .and_then(|env| env.get(name).map(|held| held.map(str::to_owned)))
    });
    match scoped {
        Some(held) => held,
        None => env.var(name),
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

    /// A LAP'S SETTINGS ARE READ FROM THE ENVIRONMENT HANDED IN (CLOUD-2904
    /// AU30), never the process slot: the in-process door scopes this around
    /// every run, so a slot read here hid each run's own `GH_REPO`.
    ///
    /// Fails by: `from_env` reading `batten_ambient::host::var`.
    #[test]
    fn a_laps_settings_are_read_from_the_environment_handed_in() {
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set(REPO, "run/repo");
        let process = batten_ambient::host::HostEnv::default()
            .set(REPO, "process/repo")
            .set(VERIFY, "process-verify");
        let settings = batten_ambient::host::with_env(process, || from_env(&run));
        assert_eq!(settings.repo.as_deref(), Some("run/repo"));
        assert_eq!(
            settings.verify, None,
            "a setting only the process states is unset"
        );
    }

    /// Fails by: a scoped setting losing to the host's environment, or an
    /// unset one in the scope falling through to it, or the scope outliving
    /// its body (CLOUD-3126).
    #[test]
    fn a_scoped_lap_env_replaces_every_setting_and_ends_with_its_body() {
        // THE RUN'S ENVIRONMENT ANSWERS OUTSIDE THE SCOPE (AU30): a setting
        // the process names and the run does not stays unset.
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("PATH", "/run/bin")
            .set(ENTRY_GATES, "run-gates");
        let env = LapEnv {
            verify: Some(String::from("true")),
            ..LapEnv::default()
        };
        let process = batten_ambient::host::HostEnv::default().set(VERIFY, "process-verify");
        batten_ambient::host::with_env(process, || {
            with_env(env, || {
                assert_eq!(var(&run, VERIFY).as_deref(), Some("true"));
                assert_eq!(var(&run, ENTRY_GATES), None, "unset in the scope is unset");
                assert_eq!(
                    var(&run, "PATH").as_deref(),
                    Some("/run/bin"),
                    "a name outside the lap's reads the run's environment"
                );
            });
            assert_eq!(
                var(&run, VERIFY),
                None,
                "the scope ended, and the process never answers"
            );
            assert_eq!(var(&run, ENTRY_GATES).as_deref(), Some("run-gates"));
        });
    }
}
