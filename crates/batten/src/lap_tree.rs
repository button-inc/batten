//! A land lap's own worktree: provisioned at the lap's start, detached at the
//! commit the lap judges, and removed when anything goes wrong (CLOUD-2971).
//!
//! The owner's ruling: a lap speculates "from a frozen ref in a worktree so if
//! anything goes wrong you simply abandon the worktree and remove it". So no
//! stage runs in the agent's checkout and nothing there is written, reset or
//! undone: a red gate, a lost bet or a kill is answered by
//! [`gitwrite::remove_worktree`], and a kill by the next lap's start.
//!
//! One worktree per checkout, at a fixed id and path, so cargo's path-keyed
//! fingerprints hold across laps and two checkouts of one repository never
//! prune each other's. Its marker, `batten-lap-state` in the worktree's own git
//! directory, says whether the last lap ended green (the worktree may be reused)
//! and names the owner checkout, which [`crate::git::store_git_dir`] reads to keep every
//! store the lap writes in that checkout.

use crate::fsio::files::FilesAt as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::git::{MARKER, Marker};
use crate::gitwrite;

/// The variable naming the lap worktree a stage runs in; `exec` makes it the
/// stage's working directory.
pub const TREE_VAR: &str = "BATTEN_LAP_TREE";
/// A marker state: the lap is running, or ended red, lost a bet or was killed.
pub const RUNNING: &str = "running";
/// A marker state: the lap's landing retired the branch.
pub const GREEN: &str = "green";
/// The file in a lap worktree's admin directory naming the branch it laps for
/// (CLOUD-3013): the worktree is detached, because the branch is checked out in
/// the owner, so its `HEAD` cannot say which branch a stage keys by.
pub const BRANCH_FILE: &str = "batten-lap-branch";

/// The lap worktree of one checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LapTree {
    /// The worktree's directory, under the owner's state directory.
    pub dir: PathBuf,
    /// Its admin id, `batten-lap-<12 hex>`.
    pub id: String,
    /// The repository's common git directory.
    pub common: PathBuf,
    /// The checkout that started the lap.
    pub owner: PathBuf,
    /// The environment of the run that made it, which its removal runs under.
    env: batten_ambient::host::HostEnv,
}

/// What [`provision`] found at the lap's start, so the caller can say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provisioned {
    /// A new worktree was linked.
    Linked,
    /// The last lap's green, clean worktree was moved to the new commit.
    Reused,
}

/// The lap worktree `owner` would use, without touching the disk.
///
/// # Errors
///
/// An owner with no state directory or git common directory.
pub fn of(env: &batten_ambient::host::HostEnv, owner: &Path) -> Result<LapTree> {
    let owner = crate::git::canonical(owner);
    let state = crate::state::repo_state_dir_in(env, &owner)?;
    let key = crate::git::canonical(&state);
    let digest = blake3::hash(key.as_os_str().as_encoded_bytes()).to_hex();
    let id = format!("batten-lap-{}", &digest.as_str()[..12]);
    let common = PathBuf::from(crate::git::common_dir(env, &owner)?);
    let common = if common.is_absolute() {
        common
    } else {
        owner.join(common)
    };
    Ok(LapTree {
        dir: state.join("lap-tree"),
        id,
        common: crate::git::canonical(&common),
        owner,
        env: env.clone(),
    })
}

impl LapTree {
    /// The worktree's admin directory, which holds the marker.
    #[must_use]
    pub fn admin(&self) -> PathBuf {
        self.common.join("worktrees").join(&self.id)
    }

    /// The marker as it reads now, if any.
    #[must_use]
    pub fn marker(&self) -> Option<Marker> {
        crate::git::marker_in(&self.admin())
    }

    /// Write the marker: `state` at `commit`, owned by this checkout.
    ///
    /// # Errors
    ///
    /// A write the filesystem refuses.
    pub fn mark(&self, state: &str, commit: &str) -> Result<()> {
        let marker = Marker {
            state: state.to_owned(),
            commit: commit.to_owned(),
            owner: self.owner.clone(),
        };
        // CRASH-ONLY (CLOUD-3126): a marker a power loss leaves missing or torn
        // reads as no marker, and the next provision relinks the tree.
        crate::durable::replace_as(
            self.admin().join(MARKER),
            marker.line(),
            crate::durable::Persist::Atomic,
        )
        .with_context(|| format!("land: the lap marker for {} will not write", self.id))
    }

    /// Abandon the worktree: remove it and its admin entry.
    ///
    /// # Errors
    ///
    /// A removal the filesystem refuses.
    pub fn remove(&self) -> Result<()> {
        gitwrite::remove_worktree(&self.env, &self.common, &self.id, &self.dir)
    }
}

/// A worktree detached at `owner`'s index (CLOUD-2974), for a git hook whose
/// checks must read staged bytes, under its own id beside the lap tree, never
/// the lap tree, so a hook never moves a lap's worktree.
///
/// KEPT AND MOVED, NEVER RELINKED PER COMMIT: a fresh link checks out the
/// whole tree, measured at 1.67 s a hook on 5 Dec, where [`gitwrite::move_detached`]
/// writes only the files that differ from the last index it held. Crash-only:
/// a kept tree that is missing, dirty or will not move is removed and linked
/// fresh at `commit`, the caller's [`gitwrite::index_commit`].
///
/// # Errors
///
/// An index that will not write as a commit, or a worktree that will not
/// prune, remove or link.
pub fn staged(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    owner: &Path,
    commit: &str,
) -> Result<LapTree> {
    let lap = of(env, owner)?;
    let tree = LapTree {
        dir: lap.dir.with_file_name("staged-tree"),
        id: lap.id.replacen("batten-lap-", "batten-staged-", 1),
        ..lap
    };
    gitwrite::prune_worktrees(&tree.common, &tree.id)?;
    let kept = files.is_file(&tree.dir.join(".git"))
        && crate::git::uncommitted(env, &tree.dir).is_ok_and(|dirty| dirty == 0);
    if kept && gitwrite::move_detached(env, &tree.common, &tree.id, commit).is_ok() {
        return Ok(tree);
    }
    tree.remove()?;
    gitwrite::link_detached(env, &tree.common, &tree.dir, commit, &tree.id)?;
    Ok(tree)
}

/// Provision `owner`'s lap worktree at `commit` (CLOUD-2971), in four steps:
/// prune a dead admin entry; remove a worktree whose marker is missing or says
/// [`RUNNING`] (the last lap was killed or ended red); remove a [`GREEN`] one
/// that is dirty; then move a clean green one, or link a new one. The marker
/// reads [`RUNNING`] at `commit` on return, so every store the lap writes
/// resolves to `owner` from its first step.
///
/// # Errors
///
/// A worktree that will not prune, remove, move or link, or a marker that will
/// not write.
pub fn provision(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    owner: &Path,
    commit: &str,
) -> Result<(LapTree, Provisioned)> {
    let branch = crate::git::current_branch(env, owner).ok().flatten();
    let provisioned = provision_detached(files, env, owner, commit)?;
    if let Some(branch) = branch {
        crate::durable::replace_as(
            provisioned.0.admin().join(BRANCH_FILE),
            format!("{branch}\n"),
            crate::durable::Persist::Atomic,
        )
        .with_context(|| {
            format!(
                "land: the lap branch for {} will not write",
                provisioned.0.id
            )
        })?;
    }
    Ok(provisioned)
}

/// The branch the lap worktree holding `root` laps for, or `None` outside one
/// (CLOUD-3013).
#[must_use]
pub fn lap_branch(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Option<String> {
    let own = crate::git::git_dir(env, root).ok()?;
    crate::git::marker_in(&own)?;
    files
        .source_text_at(own.join(BRANCH_FILE))
        .ok()
        .map(|line| line.trim().to_owned())
        .filter(|branch| !branch.is_empty())
}

/// The branch a store under `root` is keyed by (CLOUD-2971): `HEAD`'s branch,
/// else, in a lap worktree detached by design, the branch it laps for.
///
/// # Errors
///
/// As [`crate::git::current_branch`].
pub fn keyed_branch(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Result<Option<String>> {
    Ok(crate::git::current_branch(env, root)?.or_else(|| lap_branch(files, env, root)))
}

/// The key a branch-scoped record under `root` is filed under: the branch, a
/// lap worktree's lapped branch, else [`crate::git::record_key`]'s
/// `detached-<sha12>` (CI's detached checkout keeps its commit key).
///
/// A LAP TREE KEYS LIKE ITS OWNER (8 Dec): `git::record_key` named the lap's
/// detached `HEAD` `detached-<sha12>`, so the lap read other record files than
/// the owner at the same commit and `enforce-tree`'s key differed between the
/// two (c68e6f56f189 against e3b760154d6b): a receipt one minted the other
/// could never hit.
///
/// # Errors
///
/// As [`crate::git::record_key`].
pub fn record_key(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Result<String> {
    match keyed_branch(files, env, root)? {
        Some(branch) => Ok(branch),
        None => crate::git::record_key(env, root),
    }
}

fn provision_detached(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    owner: &Path,
    commit: &str,
) -> Result<(LapTree, Provisioned)> {
    let tree = of(env, owner)?;
    gitwrite::prune_worktrees(&tree.common, &tree.id)?;
    let marker = tree.marker();
    let linked = files.is_file(&tree.dir.join(".git"));
    // Asked only of a green linked tree: the dirty read is the costly one.
    let dirty = (marker.as_ref().is_some_and(|marker| marker.state == GREEN) && linked)
        .then(|| crate::git::uncommitted(env, &tree.dir).ok())
        .flatten();
    let provisioned = if reusable(marker.as_ref(), linked, dirty) {
        gitwrite::move_detached(env, &tree.common, &tree.id, commit)?;
        Provisioned::Reused
    } else {
        // The build outputs outlive the relink (CLOUD-3047): a red lap's tree is
        // replaced, but its `target/` holds what a cold compile costs minutes to
        // rebuild, and cargo's own fingerprints decide what in it is stale.
        let kept = kept_target(&tree.dir);
        let _ = files.remove_dir_all(&kept);
        let held = files.rename(&tree.dir.join("target"), &kept).is_ok();
        tree.remove()?;
        if let Some(parent) = tree.dir.parent() {
            files.create_dir_all_at(parent).with_context(|| {
                format!(
                    "land: the lap tree's parent {} will not create",
                    parent.display()
                )
            })?;
        }
        gitwrite::link_detached(env, &tree.common, &tree.dir, commit, &tree.id)?;
        if held {
            let _ = files.rename(&kept, &tree.dir.join("target"));
        }
        Provisioned::Linked
    };
    let at = crate::git::head_commit(env, &tree.dir)?;
    tree.mark(RUNNING, &at)?;
    Ok((tree, provisioned))
}

/// Whether a lap tree is reused as it stands rather than removed and relinked
/// (CLOUD-2971): its marker is [`GREEN`], it is a linked worktree (`.git` a
/// file), and it holds no uncommitted change (`dirty`, `None` where it could
/// not be read). Anything else is relinked, so a lap never judges a tree no
/// commit holds.
#[must_use]
pub fn reusable(marker: Option<&Marker>, linked: bool, dirty: Option<usize>) -> bool {
    marker.is_some_and(|marker| marker.state == GREEN) && linked && dirty == Some(0)
}

/// Whether a dropped lap guard removes its tree (CLOUD-2904, CLOUD-3126): only
/// when the lap did not go green and the tree's marker still names the commit
/// this guard provisioned (`at`). A tree another lap re-provisioned at the same
/// path carries that lap's commit, and is not this guard's to remove.
#[must_use]
pub fn abandons(green: bool, marked: Option<&str>, at: Option<&str>) -> bool {
    !green && marked == at
}

/// Where a lap tree's `target/` waits while the tree is removed and relinked:
/// beside the tree, never inside it, so the removal cannot take it.
fn kept_target(tree: &Path) -> std::path::PathBuf {
    let mut name = tree.file_name().unwrap_or_default().to_os_string();
    name.push(".target-kept");
    tree.with_file_name(name)
}

/// Whether `root` is a lap worktree, by its marker.
#[must_use]
pub fn is_lap_tree(env: &batten_ambient::host::HostEnv, root: &Path) -> bool {
    crate::git::git_dir(env, root)
        .ok()
        .and_then(|own| crate::git::marker_in(&own))
        .is_some()
}

/// Whether a live lap holds the checkout `root` itself (CLOUD-2971), given that
/// `root`'s store has a live `land` lock.
///
/// THE LAP HOLDS THE TREE ITS STAGES READ, AND NOTHING ELSE: its own worktree.
/// The owner checkout is never held. No lap runs in place — provisioning fails
/// rather than falling back (`provision_the_lap`), and the entry push replays
/// in the lap tree — so before the lap tree is marked [`RUNNING`] nothing reads
/// the checkout either. Holding it then (8 Dec) refused the agent's `git` calls
/// for the whole start of every lap, minutes of pull and build, protecting
/// nothing. `land`'s one write into the owner, following its push
/// (`gitwrite::follow_branch`), moves only a fast-forward that loses no edit.
#[must_use]
pub fn holds(env: &batten_ambient::host::HostEnv, root: &Path) -> bool {
    is_lap_tree(env, root)
}

/// The environment a lap hands its stages from `root` (CLOUD-2971): in a lap
/// worktree, `CARGO_TARGET_DIR` at [`lap_target`], so a removal
/// never deletes the build and the fixed path keeps cargo's fingerprints, and
/// `BATTEN_LAP_BRANCH`, because the worktree is detached and a claim is keyed
/// by branch. Empty anywhere else.
#[must_use]
pub fn stage_env(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    branch: &str,
) -> Vec<(String, String)> {
    let Some(marker) = crate::git::git_dir(&cache.env(), root)
        .ok()
        .and_then(|own| crate::git::marker_in(&own))
    else {
        return Vec::new();
    };
    vec![
        (
            String::from("CARGO_TARGET_DIR"),
            lap_target(&marker.owner).display().to_string(),
        ),
        (
            String::from("BATTEN_TEST_TMPDIR"),
            lap_scratch(&cache.env(), &marker.owner)
                .display()
                .to_string(),
        ),
        (String::from("BATTEN_LAP_BRANCH"), branch.to_owned()),
        (String::from(TREE_VAR), root.display().to_string()),
        (String::from(MISE_TRUSTED), trusted_paths(cache, root)),
    ]
}

/// The lap's cargo target directory for the checkout `owner` (CLOUD-2904): the
/// owner's own `target/`, one cache per workspace, shared by the lap and every
/// checkout build.
///
/// SHARED AGAIN (16 Dec), reversing task #31's split: a second cache doubled
/// every artifact, and the lap's 29 GB beside the checkout's 11 GB held the
/// volume under its floor. The split's cause was two worktrees' copies of a
/// workspace crate side by side in one `deps/` (E0460 `found possibly newer
/// version of crate batten_fsio`); cargo 1.100 keeps each unit under its own
/// `build/<package>/<hash>/` (CLOUD-3018), so the two builds no longer share
/// a search directory. The fixture hazard stays closed where it lives: a
/// lap's scratch ([`lap_scratch`]) is outside every checkout.
#[must_use]
pub fn lap_target(owner: &Path) -> PathBuf {
    owner.join("target")
}

/// The cargo target a build run from `repo` keeps its units in: the lap's own
/// ([`lap_target`]) from a lap tree, else `repo`'s `target/` (task #31). Never
/// the owner checkout's from a lap, nor the lap's from the checkout.
#[must_use]
pub fn cache_root(env: &batten_ambient::host::HostEnv, repo: &Path) -> PathBuf {
    crate::git::git_dir(env, repo)
        .ok()
        .and_then(|own| crate::git::marker_in(&own))
        .map_or_else(|| repo.join("target"), |marker| lap_target(&marker.owner))
}

/// Where a lap's test fixtures are made: the owner's state directory, which
/// is no repository, so a fixture discovers no checkout above it.
#[must_use]
pub fn lap_scratch(env: &batten_ambient::host::HostEnv, owner: &Path) -> PathBuf {
    crate::state::repo_state_dir_in(env, owner).map_or_else(
        |_| env.temp_dir().join("batten-lap-scratch"),
        |state| state.join("lap-scratch"),
    )
}

/// The one directory every cargo build of `repo` keeps its intermediate units
/// in (CLOUD-2904): the inherited `CARGO_TARGET_DIR` when it is absolute (the
/// lap's stage environment, the runner config's `[env]`), else [`lap_target`] of the
/// checkout that owns `repo`.
///
/// A build that must not share uplifted artifacts (the mutation sweep, the
/// replay union) keeps its own `CARGO_TARGET_DIR` and points
/// `CARGO_BUILD_BUILD_DIR` here, so the dependency graph is compiled once per
/// container and the disk holds one copy of it.
#[must_use]
pub fn build_root(cache: &crate::run_cache::ParseCache, repo: &Path) -> PathBuf {
    cache
        .env()
        .var("CARGO_TARGET_DIR")
        .map(std::ffi::OsString::from)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| cache_root(&cache.env(), repo))
}

/// The checkout that owns `repo`: the marker's owner for a lap tree, `repo`
/// itself for anything else (CLOUD-3018).
#[must_use]
pub fn owner_of(env: &batten_ambient::host::HostEnv, repo: &Path) -> PathBuf {
    crate::git::git_dir(env, repo)
        .ok()
        .and_then(|own| crate::git::marker_in(&own))
        .map_or_else(|| repo.to_path_buf(), |marker| marker.owner)
}

/// The cargo target a running lap is building into, from the checkout `repo`
/// or from the lap tree itself (CLOUD-3018): [`lap_target`] of the checkout
/// that owns the lap, while that lap's worktree reads [`RUNNING`]; `None`
/// otherwise.
#[must_use]
pub fn live_target(env: &batten_ambient::host::HostEnv, repo: &Path) -> Option<PathBuf> {
    let owner = owner_of(env, repo);
    of(env, &owner)
        .ok()
        .filter(|tree| tree.marker().is_some_and(|marker| marker.state == RUNNING))
        .map(|_| lap_target(&owner))
}

/// The variable mise reads trusted config paths from, besides its own store.
pub const MISE_TRUSTED: &str = "MISE_TRUSTED_CONFIG_PATHS";

/// `MISE_TRUSTED_CONFIG_PATHS` with the lap worktree `root` added (CLOUD-2971).
///
/// A LAP TREE IS A PATH MISE HAS NEVER TRUSTED: trust is recorded per path, so
/// a worktree linked at a new path read no config and its stages fell through
/// to the system rustc (CLOUD-3001: `lint:clippy` on rustc 1.97 where the tree
/// declares 1.100.1). The tree is the owner's own commit, so the owner's trust
/// carries; whatever the variable already held is kept.
fn trusted_paths(cache: &crate::run_cache::ParseCache, root: &Path) -> String {
    let tree = root.display().to_string();
    match cache.env().var(MISE_TRUSTED) {
        Some(held) if !held.is_empty() => format!("{held}:{tree}"),
        _ => tree,
    }
}

/// A lap's worktree, abandoned when the lap leaves it by any route but
/// [`Abandon::green`] (CLOUD-2971). A return, a `?` and a `continue` all drop
/// it, so no path removes the worktree only on a clean exit; a kill drops
/// nothing and is answered by the next [`provision`].
#[derive(Debug)]
pub struct Abandon {
    tree: LapTree,
    green: std::cell::Cell<bool>,
    /// The commit this guard's lap froze, read from the marker when it was
    /// taken: the tree is this guard's to remove only while it still holds it.
    at: Option<String>,
}

impl Abandon {
    /// Hold `tree` for one lap.
    #[must_use]
    pub fn new(tree: LapTree) -> Self {
        let at = tree.marker().map(|marker| marker.commit);
        Self {
            tree,
            green: std::cell::Cell::new(false),
            at,
        }
    }

    /// The worktree this lap runs in.
    #[must_use]
    pub const fn tree(&self) -> &LapTree {
        &self.tree
    }

    /// Mark the lap green at `commit` and keep the worktree for the next lap.
    ///
    /// # Errors
    ///
    /// A marker that will not write; the worktree is then abandoned.
    pub fn green(&self, commit: &str) -> Result<()> {
        self.tree.mark(GREEN, commit)?;
        self.green.set(true);
        Ok(())
    }
}

impl Drop for Abandon {
    fn drop(&mut self) {
        // A TREE ANOTHER LAP RE-PROVISIONED IS NOT THIS GUARD'S (CLOUD-2904):
        // the entry's early tree, not taken by a lap at another commit, dropped
        // after that lap linked its own tree at the same path, and removed it,
        // so `land replay` opened a directory that was no longer a repository.
        let marked = self.tree.marker().map(|marker| marker.commit);
        if abandons(self.green.get(), marked.as_deref(), self.at.as_deref()) {
            let _ = self.tree.remove();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build's shared root is the RUN'S target (CLOUD-2904 AU30): an
    /// absolute `CARGO_TARGET_DIR` stated only on the run names it, and a
    /// relative one stated on the run falls back to the checkout's own.
    /// Fails by: the target read from the process's environment.
    #[test]
    fn the_build_root_is_the_target_the_run_names() {
        let root = |target: &str| {
            let env = batten_ambient::host::HostEnv::default().set("CARGO_TARGET_DIR", target);
            build_root(
                &crate::run_cache::ParseCache::off().with_host_env(env),
                Path::new("/au30-repo"),
            )
        };
        assert_eq!(root("/au30/target"), Path::new("/au30/target"));
        assert_eq!(
            root("relative"),
            cache_root(
                &batten_ambient::host::HostEnv::default(),
                Path::new("/au30-repo")
            )
        );
    }

    /// Fails by: a lap worktree, detached by design, naming no branch, so
    /// `land` in it dies at "a detached HEAD has no branch to key" (CLOUD-3013).
    /// Fails by: a lap worktree of a complete clone read as shallow, which
    /// refuses every `land replay` and `land lap` run in it (CLOUD-2589's
    /// gate, refusing at `::error:: land replay: this clone is shallow`).
    #[test]
    fn a_lap_worktree_of_a_complete_clone_is_not_shallow() {
        let top = crate::scratch::scratch("lap-not-shallow");
        gitwrite::init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "one\n").unwrap_or_else(|err| panic!("{err}"));
        gitwrite::commit_paths(&top, &["plain".to_owned()], "seed")
            .unwrap_or_else(|err| panic!("{err}"));
        let head = crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &top)
            .unwrap_or_else(|err| panic!("{err}"));
        let common = crate::git::git_dir(&batten_ambient::host::HostEnv::default(), &top)
            .unwrap_or_else(|err| panic!("{err}"));
        let lap = top.with_extension("lap-shallow");
        gitwrite::link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &lap,
            &head,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            (
                crate::git::is_shallow(&batten_ambient::host::HostEnv::default(), &top).ok(),
                crate::git::is_shallow(&batten_ambient::host::HostEnv::default(), &lap).ok()
            ),
            (Some(false), Some(false))
        );
    }

    /// Fails by: a lap's guard, dropped after a later lap re-provisioned the
    /// same path at another commit, removing that later lap's tree, which
    /// `land replay` then refused as "not a git repository" (CLOUD-2904).
    #[test]
    fn a_dropped_guard_leaves_a_tree_another_lap_reprovisioned() {
        let top = crate::scratch::scratch("lap-reprovisioned");
        gitwrite::init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "one\n").unwrap_or_else(|err| panic!("{err}"));
        gitwrite::commit_paths(&top, &["plain".to_owned()], "one")
            .unwrap_or_else(|err| panic!("{err}"));
        let first = crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &top)
            .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "two\n").unwrap_or_else(|err| panic!("{err}"));
        gitwrite::commit_paths(&top, &["plain".to_owned()], "two")
            .unwrap_or_else(|err| panic!("{err}"));
        let second = crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &top)
            .unwrap_or_else(|err| panic!("{err}"));
        let (early, _) = provision(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            &top,
            &first,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let early = Abandon::new(early);
        let (later, _) = provision(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            &top,
            &second,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let later = Abandon::new(later);
        drop(early);
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &later.tree().dir)
                .ok(),
            Some(second),
            "the later lap's tree survives the early guard"
        );
    }

    /// A RECORD KEY IS READ UNDER THE RUN'S CEILING (26 Dec, ring LT1,
    /// CLOUD-2904): the branch a record under `root` is keyed by is found by
    /// the environment handed in, whatever the process's environment holds.
    ///
    /// Fails by: `keyed_branch` handing git the process slot instead of the
    /// environment it is handed — the fenced read then walks past its ceiling
    /// and keys a branch its run cannot see.
    #[test]
    fn a_record_key_is_read_under_the_runs_ceiling() {
        let root = crate::scratch::scratch("lap-tree-key-ceiling");
        crate::gitwrite::init_on_main(&root).unwrap_or_else(|err| panic!("{err}"));
        crate::gitwrite::commit_paths(&root, &[], "fixture").unwrap_or_else(|err| panic!("{err}"));
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap_or_else(|err| panic!("{err}"));
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        );
        assert_eq!(
            record_key(&batten_fsio::disk::Disk, &open, &nested)
                .unwrap_or_else(|err| panic!("{err}")),
            "main",
            "the premise: an unfenced read keys the branch"
        );
        assert!(
            record_key(&batten_fsio::disk::Disk, &fenced, &nested).is_err(),
            "the run's own ceiling fences the repository"
        );
    }

    /// A LAP'S FIXTURE SCRATCH IS UNDER THE RUN'S STATE ROOT (27 Dec,
    /// CLOUD-2904).
    ///
    /// Fails by: `lap_scratch` placing the scratch under the process's state
    /// root instead of the environment it is handed — a run stating its own
    /// data home then makes its fixtures in another run's.
    #[test]
    fn a_laps_scratch_is_under_the_runs_state_root() {
        let owner = crate::scratch::scratch("lap-scratch-state-root");
        crate::gitwrite::init_on_main(&owner).unwrap_or_else(|err| panic!("{err}"));
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let scratch = lap_scratch(&run, &owner);
        assert!(
            scratch.starts_with("/run/data"),
            "the scratch is under the run's state root: {}",
            scratch.display()
        );
    }

    /// A LAP TREE IS PLACED UNDER THE RUN'S STATE ROOT (27 Dec, CLOUD-2904
    /// AU30), whatever the process's says.
    ///
    /// Fails by: `of` resolving the process's state root.
    #[test]
    fn a_lap_tree_is_under_the_runs_state_root() {
        let owner = crate::scratch::scratch("lap-tree-state-root");
        crate::gitwrite::init_on_main(&owner).unwrap_or_else(|err| panic!("{err}"));
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let tree = of(&run, &owner).unwrap_or_else(|err| panic!("{err}"));
        assert!(
            tree.dir.starts_with("/run/data"),
            "the lap tree is under the run's state root: {}",
            tree.dir.display()
        );
    }

    #[test]
    fn a_lap_worktree_names_the_branch_it_laps_for() {
        let disk = &crate::fsio::disk::Disk;
        let cache = crate::run_cache::ParseCache::off();
        let top = crate::scratch::scratch("lap-branch");
        gitwrite::init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "one\n").unwrap_or_else(|err| panic!("{err}"));
        gitwrite::commit_paths(&top, &["plain".to_owned()], "seed")
            .unwrap_or_else(|err| panic!("{err}"));
        let head =
            crate::git::head_commit(&cache.env(), &top).unwrap_or_else(|err| panic!("{err}"));
        let common = crate::git::git_dir(&cache.env(), &top).unwrap_or_else(|err| panic!("{err}"));
        let lap = top.with_extension("lap");
        gitwrite::link_detached(&cache.env(), &common, &lap, &head, "batten-lap-0")
            .unwrap_or_else(|err| panic!("{err}"));
        let admin = common.join("worktrees").join("batten-lap-0");
        assert_eq!(
            lap_branch(disk, &batten_ambient::host::HostEnv::default(), &lap),
            None
        );
        let marker = Marker {
            state: RUNNING.to_owned(),
            commit: head,
            owner: top.clone(),
        };
        crate::durable::replace(admin.join(MARKER), marker.line())
            .unwrap_or_else(|err| panic!("{err}"));
        crate::durable::replace(admin.join(BRANCH_FILE), "main\n")
            .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            crate::git::current_branch(&cache.env(), &lap)
                .ok()
                .flatten(),
            None
        );
        assert_eq!(
            lap_branch(disk, &batten_ambient::host::HostEnv::default(), &lap).as_deref(),
            Some("main")
        );
        assert_eq!(
            lap_branch(disk, &batten_ambient::host::HostEnv::default(), &top),
            None
        );
        // Fails by: a lap tree's stages left to a mise that does not trust its
        // path, so they run the system toolchain (CLOUD-2971, CLOUD-3001).
        let env = stage_env(&cache, &lap, "main");
        let trusted = env
            .iter()
            .find(|(name, _)| name == MISE_TRUSTED)
            .map_or_default(|(_, value)| value.clone());
        assert!(
            trusted
                .split(':')
                .any(|path| path == lap.display().to_string()),
            "{trusted}"
        );
        assert!(stage_env(&cache, &top, "main").is_empty());
        // Fails by: a receipt publish in the lap tree keyed on `HEAD` alone,
        // which a detached lap cannot answer (CLOUD-2971).
        assert_eq!(
            keyed_branch(disk, &batten_ambient::host::HostEnv::default(), &lap)
                .ok()
                .flatten()
                .as_deref(),
            Some("main")
        );
        assert_eq!(
            keyed_branch(disk, &batten_ambient::host::HostEnv::default(), &top)
                .ok()
                .flatten()
                .as_deref(),
            Some("main")
        );
        // Fails by: a lap tree filing its records under `detached-<sha12>`
        // while its owner files them under the branch, so a step key read
        // in one never matches the other at the same commit (plan step 5).
        assert_eq!(
            record_key(disk, &batten_ambient::host::HostEnv::default(), &lap).ok(),
            record_key(disk, &batten_ambient::host::HostEnv::default(), &top).ok(),
            "a lap tree and its owner key records alike"
        );
        assert_eq!(
            record_key(disk, &batten_ambient::host::HostEnv::default(), &lap)
                .ok()
                .as_deref(),
            Some("main")
        );
    }

    /// Fails by: a lap answering from its owner checkout's working tree
    /// (task #31) — the tree it judges, the content ids its cases are keyed
    /// on, or the committed authority it composes from moving when the owner
    /// is edited, left dirty or given a file the lapped commit never had.
    #[test]
    fn a_lap_answers_from_its_commit_whatever_the_owner_holds() {
        let cache = crate::run_cache::ParseCache::off();
        let top = crate::scratch::scratch("lap-poisoned-owner");
        gitwrite::init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        let seeded = [
            ("plain", "one\n"),
            ("mise.toml", "[tools]\n"),
            ("batten.toml", "version = 1\n"),
        ];
        for (path, text) in seeded {
            std::fs::write(top.join(path), text).unwrap_or_else(|err| panic!("{err}"));
        }
        let paths: Vec<String> = seeded.iter().map(|(path, _)| (*path).to_owned()).collect();
        gitwrite::commit_paths(&top, &paths, "seed").unwrap_or_else(|err| panic!("{err}"));
        let head =
            crate::git::head_commit(&cache.env(), &top).unwrap_or_else(|err| panic!("{err}"));
        let common = crate::git::git_dir(&cache.env(), &top).unwrap_or_else(|err| panic!("{err}"));
        let lap = top.with_extension("lap");
        gitwrite::link_detached(&cache.env(), &common, &lap, &head, "batten-lap-0")
            .unwrap_or_else(|err| panic!("{err}"));
        let marker = Marker {
            state: RUNNING.to_owned(),
            commit: head,
            owner: top.clone(),
        };
        crate::durable::replace(
            common.join("worktrees").join("batten-lap-0").join(MARKER),
            marker.line(),
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let tree = || crate::git::WorktreeRoot::at(&lap).unwrap_or_else(|err| panic!("{err}"));
        let clean = crate::mutate::schema::resource_ids(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &tree(),
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let composed = crate::committed_stages(&crate::run_cache::ParseCache::off(), &top, "HEAD")
            .unwrap_or_else(|err| panic!("{err}"));

        // THE OWNER, POISONED: an edited tracked file, a file the commit never
        // had, a toolchain that will not parse and an authority with a stage.
        std::fs::write(top.join("plain"), "edited in the owner\n")
            .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("stray"), "untracked\n").unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("mise.toml"), "[tools\nnot toml")
            .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(
            top.join("batten.toml"),
            "version = 1\n[[stage]]\nid = \"poison\"\n",
        )
        .unwrap_or_else(|err| panic!("{err}"));

        assert_eq!(
            tree().path(),
            crate::git::canonical(&lap),
            "the lap judges its own tree"
        );
        assert_eq!(
            crate::mutate::schema::resource_ids(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &tree()
            )
            .unwrap_or_else(|err| panic!("{err}")),
            clean,
            "the lap's content ids do not see the owner's edits"
        );
        assert_eq!(
            crate::committed_stages(&crate::run_cache::ParseCache::off(), &top, "HEAD")
                .unwrap_or_else(|err| panic!("{err}")),
            composed,
            "land composes the lap from the committed authority, not the owner's edit"
        );
        // A CARRIED START THE OWNER HAS COMMITTED PAST: `HEAD` now holds the
        // extra stage, and the lapped commit still composes from its own.
        gitwrite::commit_paths(&top, &["batten.toml".to_owned()], "past the lapped commit")
            .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            crate::committed_stages(&crate::run_cache::ParseCache::off(), &top, &marker.commit)
                .unwrap_or_else(|err| panic!("{err}")),
            composed,
            "a carried start composes from the commit it laps, not HEAD"
        );
        let handed = stage_env(&cache, &lap, "main");
        let lap_tree = crate::exec::lap_tree_of(&handed);
        assert_eq!(
            crate::exec::tools_root(lap_tree.as_ref(), &top),
            crate::git::canonical(&lap).as_path(),
            "a lap's stage resolves its tools in the lap's tree, not the owner's mise.toml"
        );
        // ONE CACHE PER WORKSPACE ([`lap_target`]): cargo keeps each unit under
        // its own `build/<package>/<hash>/`, so the two builds share nothing else.
        for tree in [&lap, &top] {
            assert_eq!(
                crate::git::canonical(&cache_root(&batten_ambient::host::HostEnv::default(), tree)),
                crate::git::canonical(&top).join("target"),
                "a lap and its owner build in the owner's target/"
            );
        }
        assert_eq!(
            crate::git::StateRoot::at(&lap)
                .unwrap_or_else(|err| panic!("{err}"))
                .path(),
            crate::git::canonical(&top),
            "the lap's state is still the owner's"
        );
    }
}
