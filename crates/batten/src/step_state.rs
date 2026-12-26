//! Where step and mutate state lives under a checkout: each step's run lock
//! and trace under the git dir, and the mutant sweep's schema mirror (its
//! state, its schema build tree and its hand-back build tree) under the state
//! directory.
//!
//! A MODULE OF ITS OWN, BELOW `step`, `mutate` AND `collect` (#1276, 10 Dec):
//! the disk collector sweeps these, and naming `step` or `mutate::schema` for
//! their paths put `step`, `mutate`, `land`, `replay` and six more in the
//! closure of every module reaching `collect`, so `disk_watch` reached 95
//! modules past the recorded worst of 93 (`module_closure`); holding them in
//! `collect` put `collect` in `step`'s closure instead (`land`: 96, measured
//! against 49b4af480). Paths only: this names `state` and `git`, nothing the
//! sweep builds on.

use std::path::{Path, PathBuf};

/// The schema mirror's state directory for the checkout at `root`.
///
/// # Errors
///
/// The repository state directory cannot be resolved.
pub fn mirror_state(env: &batten_ambient::host::HostEnv, root: &Path) -> anyhow::Result<PathBuf> {
    Ok(
        crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, root))?
            .join("mutate")
            .join("schema"),
    )
}

/// The schema build's target under the mirror `state` holds.
#[must_use]
pub fn schema_target(state: &Path) -> PathBuf {
    state.join("tree").join("target")
}

/// The target a hand-back builds into: ITS OWN, beside the schema build's
/// ([`schema_target`]) under the mirror `state` holds, with the same
/// arguments (`mutate::schema::cargo_dirs`) and seeded from it
/// (`mutate::schema::seed_handback_target`).
///
/// NEVER THE SCHEMA BUILD'S (CLOUD-2904). A hand-back builds the workspace
/// from the `classic` mirror, whose units hash as the schema build's do, so
/// in a shared target it wrote its own over them: the next schema build
/// rebuilt every workspace crate (1,050 s against 286 s for the lap before,
/// one comment edited), and a test binary it left there was built from
/// `classic`, so the paths its cases read fell outside the tree and their
/// reach recorded no reads.
///
/// NEVER A COLD TARGET EITHER (CLOUD-2253). The hand-back mirror built into
/// `classic/target` with no arguments: every dependency again, with debug
/// info, so its first build needed the declared 6,200 MB, and shards with
/// 5,585-6,155 MB of headroom recorded nine `error` verdicts that were all
/// caught when judged narrowed. Seeded from the schema build, its dependency
/// units are reused, and only the workspace crates are built again.
#[must_use]
pub fn handback_target(state: &Path) -> PathBuf {
    state.join("handback").join("target")
}

/// The schema mirror's build tree: a cache, one more tree the disk collector
/// ranks (`collect::trees`). It holds a whole incremental build, 6.0 GB measured
/// on #1276, outside `[prune] root`. Unseen by the collector, it left a lap's
/// parallel builds no room and the lap died of a full disk while the collector
/// reported nothing it might remove. Losing it costs one sweep rebuild; a held
/// build lock spares it while a sweep runs.
///
/// # Errors
///
/// The repository state directory cannot be resolved.
pub fn mirror_target(env: &batten_ambient::host::HostEnv, root: &Path) -> anyhow::Result<PathBuf> {
    Ok(schema_target(&mirror_state(env, root)?))
}

/// The schema mirror's hand-back build tree ([`handback_target`]): a cache
/// the disk collector ranks beside [`mirror_target`], for the same reason.
///
/// # Errors
///
/// The repository state directory cannot be resolved.
pub fn handback_mirror_target(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> anyhow::Result<PathBuf> {
    Ok(handback_target(&mirror_state(env, root)?))
}

/// The prefix of each step's run lock under the git dir.
///
pub(crate) const STEP_LOCKS: &str = "batten-step-lock";

/// The prefix of each step's last trace, and its undeclared listing, under the
/// git dir.
pub(crate) const STEP_TRACES: &str = "batten-step-trace";

/// Remove every step trace under `git_dir` whose step no runner holds, and
/// answer how many and how many bytes (CLOUD-2783).
///
/// A run removes its own trace once read, but a run that is killed first
/// leaves it: a stopped lap left a 15 GB `ci-suite` trace in `.git`, and the
/// disk admission refused the next lap with nothing it could collect. A trace
/// and its step's lock share one digest, so a trace whose lock can be taken has
/// no writer: that is the whole test, exact rather than an age guess.
#[must_use]
pub fn sweep_orphaned_traces(git_dir: &Path) -> (usize, u64) {
    let mut swept = (0, 0);
    for entry in std::fs::read_dir(git_dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(digest) = name
            .to_str()
            .and_then(|name| name.strip_prefix(&format!("{STEP_TRACES}-")))
            .and_then(|rest| rest.strip_suffix(".trace"))
            .and_then(|rest| rest.split('.').next())
        else {
            continue;
        };
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(git_dir.join(format!("{STEP_LOCKS}-{digest}")));
        let free = lock.as_ref().is_ok_and(|file| file.try_lock().is_ok());
        if !free {
            continue;
        }
        let bytes = entry.metadata().map_or(0, |meta| meta.len());
        if std::fs::remove_file(entry.path()).is_ok() {
            swept.0 += 1;
            swept.1 += bytes;
        }
    }
    swept
}
