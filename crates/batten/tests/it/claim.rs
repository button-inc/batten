//! `batten claim check` over the compiled binary: the helpers another suite
//! drives it with (`plan_complete`).
//!
//! The verb's own decision table moved in process, through `ClaimSite`, to
//! `crates/batten/tests/it/claim_cases.rs` (CLOUD-2697): every case there runs the
//! verb's path from argv to exit code and receipt without spawning a binary or
//! building a repository, which kept each under the 10 ms trophy budget.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Output;

use common::{Fixture, declared_board, declared_patterns, git_in, run_with_stdin};

/// A checkout on a feature branch, with the workspace version the §6 arrows read.
fn repo(name: &str) -> PathBuf {
    let dir = Fixture::new(name)
        // THE GRAMMAR IS THE CONSUMER'S, so the fixture declares it (CLOUD-1100).
        // Without these rows `claim check` reports could-not-look naming the
        // first missing id — which is the correct answer for a repository that
        // has declared no Ready grammar, and not what this suite is about.
        //
        // THE COLUMN VOCABULARY IS THE CONSUMER'S TOO, for the identical reason
        // one layer over (CLOUD-1623). Without `[board]` this gate refuses the
        // RUN naming `board.ready` — again the correct answer for a repository
        // that has declared no board, and again not what this suite is about.
        // The two comments are the same sentence about two tables, which is the
        // point: neither the grammar nor the columns are the engine's to assume.
        .config(&format!(
            "version = 1\n{}\n{}",
            declared_board(),
            declared_patterns()
        ))
        .file(
            "Cargo.toml",
            "[workspace.package]\nversion = \"0.0.125\"\n\n[workspace.dependencies]\nserde = \"1\"\n",
        )
        .git()
        .base_commit()
        .build();
    git_in(&dir, &["checkout", "-q", "-b", "feature/claim"]);
    dir
}

/// The out-of-tree receipt store this checkout keys its claims under.
fn receipts(dir: &Path) -> PathBuf {
    dir.join(".git").join("batten-receipts")
}

/// Write the session boundary the `SessionStart` hook writes before anything else.
fn stamp(dir: &Path) {
    let store = receipts(dir);
    std::fs::create_dir_all(&store).expect("the receipt store");
    std::fs::write(store.join("session-start"), "").expect("the session stamp");
}

/// Mint the read receipt **the way the engine mints it**.
///
/// The digest is `git hash-object` of the description string EXACTLY as the
/// tracker returned it, with no trailing newline — which is what
/// `[[mint]] issue-read`'s `{digest:description}` writes. That one byte is the
/// whole of CLOUD-1121's defect: the shell hashed `jq -r`'s output, which appends
/// a newline, so the two could never agree for any body not already ending in
/// one, and the rule refused every claim in every clone. It stayed invisible
/// because the suite fabricated the baseline the same wrong way, so reader and
/// fixture agreed with each other and neither agreed with the writer.
fn read_receipt(dir: &Path, id: &str, description: &str) {
    let store = receipts(dir);
    std::fs::create_dir_all(&store).expect("the receipt store");
    let digest = blob_id(dir, description);
    std::fs::write(
        store.join(format!("issue-read.{id}")),
        format!("issue-read {id} - {digest}\n"),
    )
    .expect("the read receipt");
}

/// `git hash-object` of `text`, with no trailing newline added.
fn blob_id(dir: &Path, text: &str) -> String {
    let scratch = dir.join(".git").join("hash-input");
    std::fs::write(&scratch, text).expect("the hash input");
    let id = git_in(
        dir,
        &["hash-object", scratch.to_str().expect("a utf-8 path")],
    );
    std::fs::remove_file(&scratch).expect("clean up the hash input");
    id.trim().to_owned()
}

/// A body that passes the readiness rule, so the sequence rules are what decide.
pub(crate) fn refined_body() -> String {
    "**Refinement — Ready (a summary)**\n\n\
     * **Source of truth (§1).** One authoritative artifact.\n\
     * **Commit / bump (§6).** `ci` → **no bump**.\n"
        .to_owned()
}

/// A `get_issue` payload.
fn issue(id: &str, status: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "status": status,
        "description": refined_body(),
        "updatedAt": "2026-08-01T00:00:00Z",
    })
}

pub(crate) fn check(dir: &Path, payload: &serde_json::Value, flags: &[&str]) -> Output {
    let mut args = vec!["claim", "check"];
    args.extend_from_slice(flags);
    run_with_stdin(dir, &args, &payload.to_string())
}

/// [`ready_to_pull`] with the row's body under the caller's control: the read
/// receipt records the same body, so the sequence rules still pass and only the
/// body's own content differs (CLOUD-2810's decided-mechanism bullets).
pub(crate) fn ready_to_pull_with(name: &str, body: &str) -> (PathBuf, serde_json::Value) {
    let dir = repo(name);
    let mut payload = issue("CLOUD-1", "Todo");
    payload["description"] = serde_json::Value::String(body.to_owned());
    stamp(&dir);
    read_receipt(&dir, "CLOUD-1", body);
    (dir, payload)
}

/// What the real checkout reads: the branch log, whether the branch exists,
/// the receipt store, and the claim base.
type CheckoutFacts = (
    Option<String>,
    bool,
    Option<PathBuf>,
    anyhow::Result<String>,
);

/// THE REAL CHECKOUT'S READS, IN PROCESS (CLOUD-3129). `claim_cases` hands each
/// fact to the verb through a fake site, so these four reads were reached by no
/// case: with `branch_log` planted to `None`, all 83 claim cases still passed.
/// A gix-written repository: `main` and `origin/main` at the trunk commit, the
/// checkout on `feature/claim` one commit ahead, its message naming the key.
fn checkout_facts() -> (PathBuf, String, CheckoutFacts) {
    let (dir, trunk) = claim_checkout();
    let facts = batten::claim_checkout_facts(&dir, "feature/claim");
    (dir, trunk, facts)
}

/// The checkout every fact case reads: a trunk, and `feature/claim` one
/// commit past it, checked out.
fn claim_checkout() -> (PathBuf, String) {
    let dir = common::scratch("claim-checkout-facts");
    let config = "version = 1\nmust_land_on = \"origin/main\"\n";
    std::fs::write(dir.join("batten.toml"), config).expect("the authority");
    let repo = common::GixRepo::init(&dir);
    let trunk = repo.commit(None, &[("batten.toml", config)], "chore: init\n");
    repo.point("refs/heads/main", trunk);
    repo.point("refs/remotes/origin/main", trunk);
    let work = repo.commit(
        Some(trunk),
        &[("batten.toml", config)],
        "feat: work\n\nRefs: CLOUD-7\n",
    );
    repo.point("refs/heads/feature/claim", work);
    repo.checkout("feature/claim", work);
    (dir, trunk.to_string())
}

#[test]
fn a_branch_log_naming_the_key_is_the_claim() {
    let (_, _, (log, ..)) = checkout_facts();
    let log = log.expect("the branch log since the trunk is read");
    assert!(log.contains("Refs: CLOUD-7"), "{log}");
    assert!(
        !log.contains("chore: init"),
        "the trunk's own commit is not the branch's: {log}"
    );
}

#[test]
fn an_absent_branch_is_no_claim() {
    let (dir, _) = claim_checkout();
    assert!(
        batten::claim_branch_exists(&dir, "feature/claim"),
        "the checked-out branch exists"
    );
    assert!(
        !batten::claim_branch_exists(&dir, "feature/absent"),
        "a branch with no ref is no claim"
    );
}

#[test]
fn a_receipt_for_the_key_is_the_claim() {
    let (dir, _, (_, _, store, _)) = checkout_facts();
    assert_eq!(
        store.expect("the receipt store resolves"),
        dir.join(".git").join("batten-receipts")
    );
}

#[test]
fn the_claim_base_is_the_trunk_merge_base() {
    let (_, trunk, (.., base)) = checkout_facts();
    assert_eq!(base.expect("the trunk resolves"), trunk);
}
