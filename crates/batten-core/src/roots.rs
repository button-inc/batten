//! Which directory a run answers from: its anchor, the root a mediated call is
//! judged by, and the root its session's ledger lives under (CLOUD-2204,
//! CLOUD-2672). Below the engine, so a fact about a call reads its roots with
//! no edge up into the dispatch that placed it.

use std::path::{Path, PathBuf};

use anyhow::Result;
use batten_base::run_cache::ParseCache;

/// The committed authority's file name.
pub const CONFIG_FILE: &str = "batten.toml";

/// The checkout holding `start` whose root carries [`CONFIG_FILE`], else the
/// repository's own root: a linked worktree answers from its own authority
/// (CLOUD-2532).
///
/// # Errors
///
/// As [`crate::git::repo_root`]: not a directory, not inside a repository, or a
/// layout with no working tree to root.
pub fn authority_root(start: &Path) -> Result<PathBuf> {
    crate::git::authority_root(start, CONFIG_FILE)
}

/// The authority as resolved from the directory `here` rather than the working
/// directory, so an in-process caller resolves what a child spawned in `here`
/// would: `here` itself when it carries [`CONFIG_FILE`], else
/// [`authority_root`], else `here`.
#[must_use]
pub fn anchor_at(files: &dyn batten_fsio::files::Files, here: &Path) -> PathBuf {
    if files.is_file(&here.join(CONFIG_FILE)) {
        return here.to_path_buf();
    }
    // The worktree's own authority before the repository's (CLOUD-2532): from a
    // linked worktree's subdirectory, `repo_root` alone is the MAIN checkout.
    authority_root(here).unwrap_or_else(|_| here.to_path_buf())
}

/// The root the call in hand is judged by; unplaced, the anchor of the
/// directory the run stands in, kept for the run.
///
/// A directory this cannot resolve is the working directory, not an error: a
/// hook mediates every call wherever the agent stands, most of it outside any
/// repository, and refusing there would stop ordinary work (CLOUD-70).
/// Resolved lazily: a pass-through reads no root at all (CLOUD-777).
#[must_use]
pub fn judging(cache: &ParseCache) -> &Path {
    cache
        .placed()
        .and_then(|placed| placed.root.as_deref())
        .unwrap_or_else(|| cache.anchored(|| anchor_at(cache.files(), cache.cwd())))
}

/// The session's home (CLOUD-2672): the root its ledger lives under, which a
/// visit to another repository never moves. Falls back to [`judging`] where the
/// call resolved no home, so a reader is never left without a store.
#[must_use]
pub fn session_home(cache: &ParseCache) -> &Path {
    cache
        .placed()
        .and_then(|placed| placed.home.as_deref())
        .unwrap_or_else(|| judging(cache))
}

#[cfg(test)]
mod tests {
    use super::{judging, session_home};
    use batten_base::run_cache::{ParseCache, Placed};
    use std::path::{Path, PathBuf};

    /// Fails by: a home read as the judging root, a missing home read as none,
    /// or one call's roots answering another's.
    #[test]
    fn a_call_is_judged_by_its_root_and_kept_under_its_home() {
        let run = ParseCache::off();
        let visiting = run.for_call(Placed {
            root: Some(PathBuf::from("/visited")),
            home: Some(PathBuf::from("/home")),
        });
        let homeless = run.for_call(Placed {
            root: Some(PathBuf::from("/other")),
            home: None,
        });
        assert_eq!(judging(&visiting), Path::new("/visited"));
        assert_eq!(session_home(&visiting), Path::new("/home"));
        assert_eq!(judging(&homeless), Path::new("/other"));
        assert_eq!(session_home(&homeless), Path::new("/other"));
    }

    /// Fails by: an unplaced call resolving anything but the run's kept anchor.
    #[test]
    fn an_unplaced_call_stands_at_the_runs_anchor() {
        let run = ParseCache::off();
        let kept = run.anchored(|| PathBuf::from("/anchored")).to_path_buf();
        assert_eq!(judging(&run), kept);
        assert_eq!(session_home(&run), kept);
    }
}
