//! The incremental range a step judges (CLOUD-2973, the design's second base).
//!
//! A lap carries ONE baseline, `$BATTEN_LAP_BASE`: the commit the branch was
//! replayed onto. A step that judges a range may judge less: head against the
//! commit of its own last completed run, when that commit is in `base..head`.
//! That commit is RECORDED per step in the shared state
//! (`<state>/mutate/schema/since/<step>/<commit>`), which the mutate carry
//! publishes and pulls under one ref for every branch, so a commit one branch
//! recorded narrows another's range exactly when it is in its history.
//!
//! THE BASELINE STILL RUNS (comment on CLOUD-2973): under `CI`, with no
//! recorded commit, when none is in `base..head`, and for a shard or a
//! whole-tree run, which record nothing. A commit is recorded only by a run
//! that exited 0 over its whole range, so head <- recorded <- ... <- baseline
//! is a chain of passed ranges.

use std::path::{Path, PathBuf};

/// The directory, under a mutate store, holding each step's recorded commits.
pub const DIR: &str = "since";

/// How many recorded commits a step keeps; the oldest by record time go.
pub const KEPT: usize = 32;

/// Whether `text` is a full lowercase commit id.
#[must_use]
pub fn is_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `step` may name a directory of the store: one path segment.
#[must_use]
pub fn is_step(step: &str) -> bool {
    !step.is_empty()
        && !step.starts_with('.')
        && step
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':' | b'.'))
}

/// The commits recorded for `step` under the mutate store `store`, sorted.
#[must_use]
pub fn recorded(store: &Path, step: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(store.join(DIR).join(step)) else {
        return Vec::new();
    };
    let mut commits: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_commit(name))
        .collect();
    commits.sort();
    commits
}

/// Record that `step` passed over its whole range at `commit`, at `seconds`,
/// then keep only the newest [`KEPT`].
///
/// # Errors
///
/// The store cannot be written.
pub fn record(store: &Path, step: &str, commit: &str, seconds: i64) -> std::io::Result<()> {
    if !is_step(step) || !is_commit(commit) {
        return Ok(());
    }
    let dir = store.join(DIR).join(step);
    std::fs::create_dir_all(&dir)?;
    batten_facts::durable::replace(dir.join(commit), format!("{seconds}\n"))?;
    let mut held: Vec<(i64, PathBuf)> = std::fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|entry| {
            let at = std::fs::read_to_string(entry.path())
                .ok()
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(0);
            (at, entry.path())
        })
        .collect();
    if held.len() > KEPT {
        held.sort();
        for (_, path) in &held[..held.len() - KEPT] {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

/// The base `step` judges against at `head`: of its recorded commits in
/// `base..head`, the one nearest head; `base` where none is, or under `ci`.
///
/// # Errors
///
/// The history cannot be walked.
pub fn chosen(
    dir: &Path,
    store: &Path,
    step: &str,
    (base, head): (&str, &str),
    ci: bool,
) -> anyhow::Result<String> {
    let candidates = recorded(store, step);
    if ci || candidates.is_empty() {
        return Ok(base.to_owned());
    }
    let range = crate::git::commits_reachable(dir, &[head.to_owned()], &[base.to_owned()])?;
    let mut best: Option<(usize, String)> = None;
    // HEAD ITSELF NARROWS NOTHING: a run already passed at this commit is
    // answered by its own pass record over the baseline's range.
    for commit in candidates
        .into_iter()
        .filter(|commit| commit != head && range.contains(commit))
    {
        let between =
            crate::git::commits_reachable(dir, &[head.to_owned()], std::slice::from_ref(&commit))?
                .len();
        if best.as_ref().is_none_or(|(count, _)| between < *count) {
            best = Some((between, commit));
        }
    }
    Ok(best.map_or_else(|| base.to_owned(), |(_, commit)| commit))
}

/// Whether this process runs under CI, where the baseline always runs.
#[must_use]
pub fn under_ci() -> bool {
    batten_base::lap_env::host::var("CI")
        .is_some_and(|value| !value.trim().is_empty() && value != "false")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A repository at a fresh temp directory, with a store beside it.
    fn repo(tag: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("batten-since-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        git(&dir.join("repo"), &["init", "-q", "-b", "main"]);
        (dir.join("repo"), dir.join("store"))
    }

    #[expect(
        clippy::disallowed_types,
        reason = "stays: a test fixture's own git history, built in a temp directory (CLOUD-2973)"
    )]
    fn git(dir: &Path, args: &[&str]) -> String {
        use crate::capture::Streamed as _;
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .streamed_output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(dir: &Path, file: &str) -> String {
        std::fs::write(dir.join(file), file).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", file]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// A recorded passing run at head-1 makes the next run judge only the one
    /// commit after it. Fails by: the baseline chosen though a record is in
    /// `base..head`.
    #[test]
    fn a_second_run_one_commit_later_judges_from_the_recorded_commit() {
        let (dir, store) = repo("second");
        let base = commit(&dir, "a");
        commit(&dir, "b");
        let ran = commit(&dir, "c");
        record(&store, "mutant-changed", &ran, 1).unwrap();
        let head = commit(&dir, "d");
        let chosen = chosen(&dir, &store, "mutant-changed", (&base, &head), false).unwrap();
        assert_eq!(chosen, ran);
        let diff = git(&dir, &["diff", "--name-only", &format!("{chosen}..{head}")]);
        assert_eq!(diff, "d", "only the one touched file is in the range");
    }

    /// Fails by: a step with no record judging from anything but the baseline.
    #[test]
    fn no_recorded_commit_takes_the_baseline() {
        let (dir, store) = repo("none");
        let base = commit(&dir, "a");
        let head = commit(&dir, "b");
        assert_eq!(
            chosen(&dir, &store, "mutant-changed", (&base, &head), false).unwrap(),
            base
        );
    }

    /// Fails by: a commit off head's history (another branch's, or one a
    /// rebase replaced) narrowing the range.
    #[test]
    fn a_recorded_commit_that_is_not_an_ancestor_takes_the_baseline() {
        let (dir, store) = repo("stray");
        let base = commit(&dir, "a");
        git(&dir, &["checkout", "-q", "-b", "other"]);
        let stray = commit(&dir, "x");
        git(&dir, &["checkout", "-q", "main"]);
        let head = commit(&dir, "b");
        record(&store, "mutant-changed", &stray, 1).unwrap();
        assert_eq!(
            chosen(&dir, &store, "mutant-changed", (&base, &head), false).unwrap(),
            base
        );
    }

    /// Fails by: CI judging less than the whole range, or one step's record
    /// narrowing another's.
    #[test]
    fn ci_and_other_steps_take_the_baseline() {
        let (dir, store) = repo("ci");
        let base = commit(&dir, "a");
        let ran = commit(&dir, "b");
        record(&store, "mutant-changed", &ran, 1).unwrap();
        let head = commit(&dir, "c");
        assert_eq!(
            chosen(&dir, &store, "mutant-changed", (&base, &head), true).unwrap(),
            base
        );
        assert_eq!(
            chosen(&dir, &store, "test-replay", (&base, &head), false).unwrap(),
            base
        );
    }

    /// Fails by: the store growing without bound, or keeping the oldest.
    #[test]
    fn a_step_keeps_only_its_newest_records() {
        let (_, store) = repo("kept");
        for at in 0..(KEPT + 3) {
            record(
                &store,
                "s",
                &format!("{at:040x}"),
                i64::try_from(at).unwrap(),
            )
            .unwrap();
        }
        let held = recorded(&store, "s");
        assert_eq!(held.len(), KEPT);
        assert!(!held.contains(&format!("{:040x}", 0)));
    }
}
