//! `batten claim carry` over the compiled binary (CLOUD-1295).
//!
//! # Why this tier and not only the unit one
//!
//! `carry::judge` is pure and `src/carry.rs` drives every refusal against
//! strings. What it cannot see is whether the ENGINE builds the inputs that
//! predicate reads — the merge base, the table on each side, the set of other
//! changed paths. A dead reader and a clean branch are byte-identical on the
//! decision surface, which is the failure `rules/policy-modules.md`
//! records for exactly this shape.
//!
//! So ONE case builds a real repository and runs the real verb: the premise.
//! Every refusal is a decision `carry::judge` already makes over strings, so it
//! is asserted there, in process, once (`batten-base/src/carry.rs`).
//!
//! # The premise case is not decoration
//!
//! `a_branch_carrying_one_row_forward_mints_the_receipt` is what the refusals
//! below are refusals *against*. Without it a verb that refused everything would
//! satisfy all of them, which is CLOUD-418's vacuity.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use crate::common::{self, Fixture, write};

/// The licence table's path, as the engine names it.
const TABLE: &str = "mise-tasks/sbom-actions.tsv";

/// A base table with two mapped repos and a comment the parser must skip.
const BASE: &str = "# how each row was sourced\n\
tool/runner-action@aaa\tMIT\tCopyright (c) 2018 A Holder and contributors\n\
tool/install-action@bbb\tApache-2.0 OR MIT\tNONE\n";

/// A repository whose `origin/main` carries [`BASE`], with `head` then written
/// over the table and committed as the branch's own work.
///
/// `origin/main` is pinned by [`Fixture::base_commit`], so the merge base the
/// verb resolves is a real one rather than a fixture-only convention.
fn carry_branch(name: &str, head: &str) -> PathBuf {
    let dir = Fixture::new(name)
        .config("version = 1\n")
        .file(TABLE, BASE)
        .git()
        .base_commit()
        .build();
    // IN PROCESS (CLOUD-3129): the branch and its commit are written through
    // `gitwrite`, where `checkout -b`, `add` and `commit` were three processes.
    let base = batten::git::resolve_ref(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "HEAD",
    )
    .expect("HEAD resolves")
    .expect("the base commit");
    batten::gitwrite::set_ref(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/sbom-actions/carry-probe",
        &base,
    )
    .expect("the branch");
    std::fs::write(
        dir.join(".git/HEAD"),
        "ref: refs/heads/sbom-actions/carry-probe\n",
    )
    .expect("HEAD");
    write(&dir, TABLE, head);
    // Committed even when nothing changed, for `Fixture::work_commit`'s reason:
    // a branch that changes nothing is a case the verb must still judge
    // (`a_branch_that_changed_nothing_earns_no_receipt`).
    commit(&dir, &["batten.toml", TABLE], "ci(deps): carry");
    dir
}

/// `git add <paths> && git commit --allow-empty -m <message>`, in process.
fn commit(dir: &Path, paths: &[&str], message: &str) {
    let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
    batten::gitwrite::commit_paths(dir, &paths, message).expect("the commit");
}

/// `batten claim carry` as (exit code, stdout, stderr), in process.
fn carry(dir: &Path) -> (Option<i32>, String, String) {
    let ran = common::run_in(dir, &["claim", "carry"]);
    (Some(ran.code), ran.out, ran.err)
}

/// Whether the receipt the verb writes is on disk under the branch's name.
fn receipt(dir: &Path) -> Option<String> {
    let path = dir
        .join(".git")
        .join("batten-receipts")
        .join("carry.sbom-actions-carry-probe");
    batten::fsio::stream::source_text(path).ok()
}

/// THE PREMISE: the engine reads both tables and the other paths, and mints.
#[test]
fn a_branch_carrying_one_row_forward_mints_the_receipt() {
    let head = format!(
        "{BASE}tool/runner-action@ccc\tMIT\tCopyright (c) 2018 A Holder and contributors\n"
    );
    let dir = carry_branch("carry-happy", &head);
    let (code, _, err) = carry(&dir);
    assert_eq!(code, Some(0), "a derivable branch is admitted: {err}");
    let recorded = receipt(&dir).expect("the receipt is written");
    assert!(recorded.contains("carry 1 row(s)"), "{recorded}");
    // The base line is what gives this receipt CLOUD-516's staleness rule, the
    // same way `bot.<branch>` gets it. A receipt without one is trusted forever.
    assert!(recorded.contains("\nbase "), "records its base: {recorded}");
}
