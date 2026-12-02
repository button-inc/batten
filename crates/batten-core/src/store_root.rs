//! Where a lap's worktree keeps its stores: in the checkout that started it
//! (CLOUD-2971).
//!
//! A land lap runs in a linked worktree detached at a frozen commit, and a red
//! or killed lap is answered by removing that worktree. Every store a stage
//! writes — receipts, records, slots, locks, captures — must therefore resolve
//! to the OWNER checkout, or a removal would delete what the lap proved and a
//! receipt minted in the worktree would never hit in the checkout.
//!
//! The owner is read off the lap's marker, `batten-lap-state`, in the
//! worktree's own git directory. A directory without that marker, every other
//! linked worktree included, resolves exactly as it did before this module.
//!
//! Distinct from `batten`'s `store.rs`, which is the findings store.

use std::path::{Path, PathBuf};

use anyhow::Result;

/// The marker a lap writes in its worktree's own git directory.
pub const MARKER: &str = "batten-lap-state";

/// The lap marker's three fields: `<state> <commit> <owner>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// `running` or `green`.
    pub state: String,
    /// The commit the lap froze.
    pub commit: String,
    /// The checkout that started the lap.
    pub owner: PathBuf,
}

impl Marker {
    /// Parse one marker line; `None` for anything but three fields.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        let mut fields = line.trim_end_matches('\n').splitn(3, ' ');
        let state = fields.next()?.to_owned();
        let commit = fields.next()?.to_owned();
        let owner = PathBuf::from(fields.next()?);
        if state.is_empty() || commit.is_empty() || owner.as_os_str().is_empty() {
            return None;
        }
        Some(Self {
            state,
            commit,
            owner,
        })
    }

    /// The marker's one line.
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} {} {}\n", self.state, self.commit, self.owner.display())
    }
}

/// The marker held in `git_dir`, a per-worktree git directory, if any.
#[must_use]
pub fn marker_in(git_dir: &Path) -> Option<Marker> {
    crate::fsio::read_to_string(git_dir.join(MARKER))
        .ok()
        .and_then(|line| Marker::parse(&line))
}

/// The lap marker of the worktree holding `dir`, if `dir` is in a lap worktree.
fn lap_owner(dir: &Path) -> Option<PathBuf> {
    let own = crate::git::git_dir(dir).ok()?;
    marker_in(&own).map(|marker| marker.owner)
}

/// The git directory a store under `dir` is keyed by: the owner checkout's in a
/// lap worktree, [`crate::git::git_dir`] of `dir` everywhere else.
///
/// # Errors
///
/// As [`crate::git::git_dir`].
pub fn store_git_dir(dir: &Path) -> Result<PathBuf> {
    match lap_owner(dir) {
        Some(owner) => crate::git::git_dir(&owner),
        None => crate::git::git_dir(dir),
    }
}

/// The checkout a state directory under `dir` is named by: the owner in a lap
/// worktree, `dir` everywhere else.
#[must_use]
pub fn state_checkout(dir: &Path) -> PathBuf {
    lap_owner(dir).unwrap_or_else(|| dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded(name: &str) -> (PathBuf, String) {
        let top = crate::scratch::scratch(name);
        crate::gitwrite::init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "one\n").unwrap_or_else(|err| panic!("{err}"));
        crate::gitwrite::commit_paths(&top, &["plain".to_owned()], "seed")
            .unwrap_or_else(|err| panic!("{err}"));
        let head = crate::git::head_commit(&top).unwrap_or_else(|err| panic!("{err}"));
        (top, head)
    }

    /// Fails by: a lap worktree resolving its stores to itself, which a removal
    /// would delete (CLOUD-2971).
    #[test]
    fn a_lap_worktree_resolves_to_its_owner_checkouts_stores() {
        let (top, head) = seeded("store-root-lap");
        let common = top.join(".git");
        let lap = top.with_extension("lap");
        crate::gitwrite::link_detached(&common, &lap, &head, "batten-lap-0")
            .unwrap_or_else(|err| panic!("{err}"));
        let marker = Marker {
            state: "running".to_owned(),
            commit: head,
            owner: top.clone(),
        };
        crate::durable::replace(
            common.join("worktrees/batten-lap-0").join(MARKER),
            marker.line(),
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            store_git_dir(&lap).unwrap_or_else(|err| panic!("{err}")),
            crate::git::git_dir(&top).unwrap_or_else(|err| panic!("{err}"))
        );
        assert_eq!(state_checkout(&lap), top);
    }

    /// Fails by: an ordinary linked worktree redirected (CLOUD-2971).
    #[test]
    fn another_linked_worktree_resolves_as_today() {
        let (top, head) = seeded("store-root-other");
        let common = top.join(".git");
        let other = top.with_extension("other");
        crate::gitwrite::link_detached(&common, &other, &head, "other")
            .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            store_git_dir(&other).unwrap_or_else(|err| panic!("{err}")),
            crate::git::git_dir(&other).unwrap_or_else(|err| panic!("{err}"))
        );
        assert_ne!(
            store_git_dir(&other).unwrap_or_else(|err| panic!("{err}")),
            crate::git::git_dir(&top).unwrap_or_else(|err| panic!("{err}"))
        );
        assert_eq!(state_checkout(&other), other);
    }

    /// Fails by: a main checkout resolved anywhere but its own git directory.
    #[test]
    fn a_main_checkout_resolves_as_today() {
        let (top, _) = seeded("store-root-main");
        assert_eq!(
            store_git_dir(&top).unwrap_or_else(|err| panic!("{err}")),
            crate::git::git_dir(&top).unwrap_or_else(|err| panic!("{err}"))
        );
        assert_eq!(state_checkout(&top), top);
    }

    /// Fails by: a malformed marker read as a lap.
    #[test]
    fn a_marker_parses_three_fields_only() {
        assert_eq!(Marker::parse("running abc"), None);
        assert_eq!(Marker::parse(""), None);
        let marker = Marker::parse("green abc /x y\n").unwrap_or_else(|| panic!("parses"));
        assert_eq!(marker.owner, PathBuf::from("/x y"));
        assert_eq!(Marker::parse(&marker.line()), Some(marker));
    }
}
