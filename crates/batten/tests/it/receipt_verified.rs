//! `batten receipt verified` over the compiled binary — the composed
//! receipt read that retired `mise-tasks/verified.sh` (CLOUD-1148).
//!
//! # RETIREMENT LEDGER, PER PATH — what `shell retire partial` reads
//!
//! The predecessor was a gate over three reads: a `verify` receipt for this
//! exact HEAD, a `linear-check` receipt, and the `origin/main` that receipt was
//! taken against still being current. Every one of those is `receipt::validity`
//! already, so the port composes rather than reimplements — which is also why
//! the successor is `receipt.rs` rather than a module of its own.

// carried: mise-tasks/verified.sh crates/batten/src/receipt.rs kind:verb crates/batten/tests/it/receipt_verified.rs runs:batten+receipt+verified
// carried: tests/verified.bats crates/batten/src/receipt.rs kind:verb crates/batten/tests/it/receipt_verified.rs

//! # RETIREMENT LEDGER — `tests/verified.bats`, 10 cases
//!
//! **Every title below is the base file's, byte for byte.** The first draft of
//! this block invented them from the brief instead of reading
//! `git show origin/main:tests/verified.bats`, so all ten arms matched nothing
//! and `bats count dropped` reported ten unmapped cases — which is the
//! ratchet doing exactly what it exists to do.
//!
//! CARRIED — the predicate moved intact onto the composed verb.

// carried: "a commit with both current receipts is verified" crates/batten/tests/it/receipt_verified.rs
// carried: "a verify receipt alone is not enough — linear-check is a separate claim" crates/batten/tests/it/receipt_verified.rs
// carried: "an amend invalidates the receipt, because it produces a new HEAD" crates/batten/tests/it/receipt_verified.rs
// carried: "a main that moved under the branch invalidates the receipt" crates/batten/tests/it/receipt_verified.rs

//! CHANGED — behaviour that diverges deliberately, with its reason.

// changed: "THE INVERSION: a failed verify whose exit code was swallowed leaves HEAD unverified" crates/batten/tests/it/receipt_verified.rs the predicate is conserved and the WORDING moved: the verb says WHAT is unverified and the `mise` task keeping the `verified` name says what to do about it, because the remedy names `mise run verify` — a consumer task name, which non-negotiable rule 1 forbids in `crates/batten`. CLOUD-1991 retired that wrapper's shell body with its last caller, so the remedy prose is withdrawn rather than moved: the verb's pointer names the missing or stale receipt, and the receipt's name is the task that mints it
// changed: "the failure names what to run, not merely that it refused" crates/batten/tests/it/receipt_verified.rs the same move as the row above, and the same reason: a remedy that names a task cannot live in the repo-agnostic core. The wrapper emitted it until CLOUD-1991 retired the wrapper's shell body; the receipt the verb names is the task to run
// changed: "an unresolvable origin/main exits 2 — a checkout problem, not a verdict" crates/batten/tests/it/receipt_verified.rs the engine has ONE exit table and no per-verb exception (non-negotiable rule 5): `2` is the policy verdict everywhere and `1`/`3` are the only codes a Batten failure produces. The predecessor spelled an unusable checkout `2` and an unverified head `1`, which is the table inverted. The `mise` task keeping the `verified` name translated for the callers reading the old numbers — the shim shape CLOUD-1170 established — until CLOUD-1991 retired it with the last of them: `land` asks the receipts in-process, so the name answers on the engine's table
// changed: "outside a git repository it exits 2 rather than claiming unverified" crates/batten/tests/it/receipt_verified.rs the same inversion as the row above, on the other environment arm

//! SUBSUMED — the assertion is a property of a reader the verb now shares.

// subsumed: "a receipt for a different commit does not vouch for this one" crates/batten/tests/it/receipt_verified.rs
// subsumed: "output is a pointer — it names predicates and shas, never run contents" crates/batten/tests/it/receipt_verified.rs

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::Path;

use common::{Fixture, git_in, scratch};

/// A repository with one commit and an `origin/main` pointing at it.
///
/// Built through [`Fixture`] rather than by hand, and that is not style: the
/// scratch tree lives under `target/`, which is INSIDE this repository, so a
/// fixture that only ran `git init` still had this checkout above it — and
/// `repo_facts` answered about the real HEAD. Measured: the first draft of these
/// cases reported this branch's own sha back at them.
fn repo(name: &str) -> std::path::PathBuf {
    // A COMMITTED CONFIG, because a receipt records the policy epoch it was
    // taken under — `receipt record` refuses a tree with no `batten.toml` at
    // HEAD, and rightly: a receipt that named no policy would still be valid
    // after the policy changed underneath it.
    // AND IT DECLARES THE SET, because `verified_by` is the consumer's now: the
    // two names used to be a `const` in `receipt.rs`, which put this
    // repository's own task names inside `crates/batten` (rule 1). An
    // undeclared set REFUSES rather than passing, so a fixture that omitted the
    // row would exercise the usage error instead of the predicate.
    let dir = Fixture::at(scratch(name).join("repo"))
        .config("version = 1\n\n[receipt]\nverified_by = [\"verify\", \"linear-check\"]\n")
        .file("src.rs", "fn main() {}\n")
        .git()
        .base_commit()
        .build();
    crate::common::set_ref(&dir, "refs/remotes/origin/main", "HEAD");
    dir
}

fn out_of(dir: &Path, args: &[&str]) -> String {
    git_in(dir, args).trim().to_owned()
}

/// Record the two receipts a verified head carries, THROUGH THE ENGINE'S OWN
/// WRITER.
///
/// Hand-writing the files is what the first draft did, and it failed for the
/// right reason: a receipt is not a sha in a file. `validity` reads a statement
/// that also records WHICH checkout took it, so a hand-rolled one is `Missing`
/// — correctly. Driving `receipt record` makes this a test of the real
/// writer/reader pair rather than of my guess at their format, which is the same
/// argument `land.rs`'s tier makes for driving `land::record`.
fn record(dir: &Path, check: &str) {
    let output = crate::common::run_in_output(dir, ["receipt", "record", check])
        .expect("run batten receipt record");
    assert!(
        output.status.success(),
        "recording {check} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn verified(dir: &Path) -> (i32, String) {
    let output = crate::common::run_in_output(dir, ["receipt", "verified"])
        .expect("run batten receipt verified");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code().expect("exit code"), text)
}

/// **The discriminating pair: both receipts present is verified, one missing is
/// not.**
///
/// The predecessor existed because a caller acted on a zero that came from a
/// pipe rather than from the gate — `mise run verify 2>&1 | tail -60` exits with
/// `tail`'s status, so a branch `linear-check` had rejected reported success.
/// Composing the two reads into one verb is what makes that unaskable: there is
/// no half of this to answer.
#[test]
fn a_head_carrying_both_receipts_is_verified_and_one_missing_is_not() {
    let dir = repo("receipt-verified-pair");

    record(&dir, "verify");
    record(&dir, "linear-check");
    let (code, text) = verified(&dir);
    assert_eq!(code, 0, "both receipts valid is verified: {text}");

    // The other half, on a fixture that simply never recorded the second
    // receipt. Deleting the file by name is what the first draft did, and it
    // guessed the layout wrong and passed for the wrong reason — the head stayed
    // verified because nothing had been removed. Not recording it cannot guess.
    let half = repo("receipt-verified-half");
    record(&half, "verify");

    let (code, text) = verified(&half);
    assert_eq!(
        code, 2,
        "a missing receipt is a verdict about the tree: {text}"
    );
    assert!(
        text.contains("NOT verified"),
        "the predecessor's wording is conserved because a surviving suite reads for it: {text}"
    );
    assert!(
        text.contains("linear-check"),
        "the refusal names WHICH receipt is missing: {text}"
    );
}

/// A main checkout declaring `main_set`, plus a **linked worktree** whose own
/// branch declares `worktree_set`.
///
/// Both roots carry a `batten.toml` and both declare a set, so no anchor can
/// fail to find one — the only difference is WHICH, which is the difference a
/// single-root fixture cannot express.
fn repo_with_worktree(name: &str, main_set: &str, worktree_set: &str) -> std::path::PathBuf {
    let main = Fixture::at(scratch(name).join("repo"))
        .config(&format!(
            "version = 1\n\n[receipt]\nverified_by = {main_set}\n"
        ))
        .file("src.rs", "fn main() {}\n")
        .git()
        .base_commit()
        .build();
    crate::common::set_ref(&main, "refs/remotes/origin/main", "HEAD");
    // Branched before this branch's own set lands, so the worktree carries its
    // own authority rather than inheriting one.
    git_in(&main, &["branch", "sibling"]);

    let linked = scratch(&format!("{name}-linked"));
    let _ = fs::remove_dir_all(&linked);
    git_in(
        &main,
        &[
            "worktree",
            "add",
            "--quiet",
            linked.to_str().unwrap_or_default(),
            "sibling",
        ],
    );
    common::write(
        &linked,
        "batten.toml",
        &format!(
            "version = 1\nmust_land_on = \"origin/main\"\n\n[receipt]\nverified_by = {worktree_set}\n"
        ),
    );
    crate::common::commit_all(&linked, "this branch's own set");
    linked
}

/// **`verified_by` IS THE WORKING TREE'S, NOT THE MAIN CHECKOUT'S** (CLOUD-1586).
///
/// This is `git::worktree_root`'s own measured defect, verbatim: *"a worktree
/// whose branch TIGHTENED the check set was judged against the main checkout's
/// looser one and a head carrying half the receipts exited `0`."*
///
/// **The fix this replaces was a NO-OP and green, which is why the case is
/// here.** `worktree_root` was being handed `facts.repo_root` — already
/// `repo_root`'s answer, deliberately the main checkout because receipt STATE is
/// repository-wide (CLOUD-164) — and walking up from the main checkout's root
/// can only ever reach the main checkout. So the call named the right function,
/// resolved the wrong root, and no case in this file could tell: every one of
/// them runs from a single checkout where the two roots coincide.
#[test]
fn the_check_set_is_read_from_the_worktree_being_judged_not_the_main_checkout() {
    // Main is LOOSER — one check. The branch demands two.
    let linked = repo_with_worktree(
        "receipt-verified-worktree-tightened",
        "[\"verify\"]",
        "[\"verify\", \"linear-check\"]",
    );
    // Only the check BOTH sets name is recorded, so the answer turns entirely on
    // whether the second one was demanded.
    record(&linked, "verify");

    let (code, text) = verified(&linked);
    // THE ASSERTION THAT WAS GREEN OVER THE NO-OP: reading main's looser set
    // made this exit 0 with half the receipts.
    assert_eq!(
        code, 2,
        "the branch demands linear-check and it was never recorded: {text}"
    );
    assert!(
        text.contains("NOT verified"),
        "a head missing a receipt its own branch requires is not verified: {text}"
    );
    assert!(
        text.contains("linear-check"),
        "the refusal names the check THIS branch added: {text}"
    );
}

/// **ANTI-VACUITY: a branch that RETIRED a check is not held to it.**
///
/// The reverse direction, which `git::worktree_root`'s header names as *"as
/// bad"*: a main config naming a check the branch retired makes the worktree
/// permanently unverifiable. Without this case, an anchor that read the main
/// checkout — or one that unioned both — would satisfy the case above by simply
/// demanding more, and the union would be invisible.
#[test]
fn a_worktree_that_retired_a_check_is_not_judged_by_the_main_checkouts_set() {
    // Main is TIGHTER this time; the branch narrowed the set to one.
    let linked = repo_with_worktree(
        "receipt-verified-worktree-retired",
        "[\"verify\", \"linear-check\"]",
        "[\"verify\"]",
    );
    record(&linked, "verify");

    let (code, text) = verified(&linked);
    assert_eq!(
        code, 0,
        "this branch requires only `verify`, and it is recorded: {text}"
    );
    assert!(
        !text.contains("linear-check"),
        "a check this branch retired must not be demanded of it: {text}"
    );
}

/// A moved trunk expires the linear-check receipt, which is the whole reason
/// that receipt records the trunk it was taken against.
///
/// A head proven linear on a base that has since moved has been proven against
/// something that no longer exists. Without this the pair above passes over a
/// receipt that means nothing.
#[test]
fn a_moved_trunk_expires_the_receipt_taken_against_the_old_one() {
    let dir = repo("receipt-verified-moved-trunk");
    let head = out_of(&dir, &["rev-parse", "HEAD"]);
    record(&dir, "verify");
    record(&dir, "linear-check");
    assert_eq!(verified(&dir).0, 0, "the fixture starts verified");

    // Move trunk on, without touching the branch or its receipts.
    fs::write(dir.join("other.rs"), "fn other() {}\n").expect("seed a second file");
    git_in(&dir, &["add", "other.rs"]);
    git_in(&dir, &["commit", "-q", "-m", "chore: trunk moves"]);
    crate::common::set_ref(&dir, "refs/remotes/origin/main", "HEAD");
    git_in(&dir, &["reset", "-q", "--hard", &head]);

    let (code, text) = verified(&dir);
    assert_eq!(
        code, 2,
        "a receipt taken against a moved trunk is stale: {text}"
    );
    assert!(text.contains("NOT verified"), "got {text}");
}

/// Record `check` under a lap's speculation on `base` (CLOUD-2253 A3).
fn record_speculating(dir: &Path, check: &str, base: &str) {
    let output = crate::common::in_process()
        .args(["receipt", "record", check])
        .env("BATTEN_SPEC_BASE", base)
        .current_dir(dir)
        .streamed_output()
        .expect("run batten receipt record");
    assert!(
        output.status.success(),
        "recording {check} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A commit on HEAD touching `name`, and its sha.
fn commit(dir: &Path, name: &str) -> String {
    fs::write(dir.join(name), "fn x() {}\n").expect("write the file");
    git_in(dir, &["add", name]);
    git_in(dir, &["commit", "-q", "-m", &format!("chore: {name}")]);
    out_of(dir, &["rev-parse", "HEAD"])
}

/// **A WON SPECULATION RE-VERIFIES NOTHING** (CLOUD-2253 A3). A gate run over a
/// head replayed onto the lease holder's head judged that head as its base, and
/// the receipt says so: while the bet is pending the trunk it was taken against
/// still answers, once the holder lands the receipt is current, and a trunk
/// that went anywhere else expires it.
///
/// Fails by: the receipt recording the tracking ref it happened to read, so the
/// trunk reaching the judged base reads as stale and the gate runs again over
/// byte-identical inputs; or only one (head, base) slot kept, so the pending
/// bet's own laps re-run the gate.
#[test]
fn a_won_speculation_is_answered_from_the_receipt_its_gate_minted() {
    let dir = repo("receipt-verified-speculation");
    let holder = commit(&dir, "holder.rs");
    let _head = commit(&dir, "mine.rs");
    record_speculating(&dir, "verify", &holder);
    record_speculating(&dir, "linear-check", &holder);
    let (code, text) = verified(&dir);
    assert_eq!(code, 0, "the bet is pending and the trunk stood: {text}");

    crate::common::set_ref(&dir, "refs/remotes/origin/main", &holder);
    let (code, text) = verified(&dir);
    assert_eq!(code, 0, "the holder landed on the judged base: {text}");

    let elsewhere = out_of(&dir, &["rev-parse", "HEAD~2"]);
    git_in(&dir, &["checkout", "-q", "-b", "other", &elsewhere]);
    let moved = commit(&dir, "other.rs");
    git_in(&dir, &["checkout", "-q", "-"]);
    crate::common::set_ref(&dir, "refs/remotes/origin/main", &moved);
    let (code, text) = verified(&dir);
    assert_eq!(code, 2, "a trunk that took something else is stale: {text}");
}

/// An amend expires the receipt, because it produces a new HEAD.
///
/// The other half of the keying: the row above moves the TRUNK and this moves
/// the HEAD, and a reader that answered only one of them would vouch for work
/// nobody verified. Cheap to state and the pair is what makes the keying
/// meaningful rather than incidental.
#[test]
fn an_amended_head_expires_the_receipt_taken_against_the_old_one() {
    let dir = repo("receipt-verified-amended");
    record(&dir, "verify");
    record(&dir, "linear-check");
    assert_eq!(verified(&dir).0, 0, "the fixture starts verified");

    let before = out_of(&dir, &["rev-parse", "HEAD"]);
    git_in(&dir, &["commit", "-q", "--amend", "-m", "chore: reworded"]);
    let after = out_of(&dir, &["rev-parse", "HEAD"]);
    assert_ne!(before, after, "the amend minted a new sha");

    let (code, text) = verified(&dir);
    assert_eq!(
        code, 2,
        "a receipt names the commit it validated, and this is not that commit: {text}"
    );
    assert!(text.contains("NOT verified"), "got {text}");
}

/// **The exit table is the engine's, and the inversion is deliberate.**
///
/// The predecessor answered `1` for an unverified head and `2` for a checkout it
/// could not judge. The engine has one table with no per-verb exception: `2` is
/// the policy verdict everywhere, `1`/`3` are the only codes a Batten failure
/// produces. So the two swap, and the `mise` task keeping the old name is what
/// translates for callers that still read the old numbers.
///
/// Anti-vacuity for the pair above: without this, a verb that answered `2` for
/// everything — including a directory that is not a repository — would pass.
#[test]
fn a_checkout_that_cannot_be_judged_is_not_reported_as_an_unverified_head() {
    // OUTSIDE THE REPOSITORY TREE, not merely un-`git init`ed. The scratch tree
    // lives under `target/`, so a directory there still has this checkout above
    // it and `git rev-parse` climbs to it — which is a repository, and the case
    // would then be asserting the opposite of what it says.
    //
    // AND UNIQUE PER PROCESS. A fixed name under `temp_dir()` is shared by every
    // concurrent run — nextest runs each case in its own process, and two of them
    // racing meant one `remove_dir_all` deleting the directory the other had just
    // created. The lane keeps runs on one machine apart and the pid keeps the
    // processes within a lane apart; both are needed, since a lane is reused.
    // Found in review.
    let lane =
        batten_ambient::host::var("BATTEN_TEST_SCRATCH_LANE").unwrap_or_else(|| String::from("0"));
    let dir = crate::common::outside_tmp().join(format!(
        "batten-receipt-verified-not-a-repo-{lane}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create the fixture");

    let (code, text) = verified(&dir);
    assert_eq!(
        code, 1,
        "a directory that is not a repository is a usage error, never a verdict: {text}"
    );
    assert_ne!(
        code, 2,
        "exit 2 would report the WORK as unverified when the checkout is what could not be read"
    );
}

/// **A recorded receipt is written through the run's filesystem and nowhere
/// else** (AU31).
///
/// The repository is real — its HEAD, refs and committed config are git's, read
/// through gix — but the run's filesystem is a fresh in-memory store the case
/// owns. Both stores `receipt record` writes (the canonical receipt and the
/// compatibility file under the git directory) must land in that store, and the
/// disk must hold neither: a write that went around the seam would show up on
/// disk and be missing from the store.
#[test]
fn a_recorded_receipt_lands_only_in_the_runs_filesystem() {
    use batten::fsio::files::Files as _;

    let dir = repo("receipt-verified-held");
    let git_dir = std::path::PathBuf::from(out_of(&dir, &["rev-parse", "--absolute-git-dir"]));
    let head = out_of(&dir, &["rev-parse", "HEAD"]);
    let (files, cache) = held_store(&dir);

    let mut err = Vec::new();
    let code =
        batten::receipt::run_record(&cache, &dir, "verify", batten::Mode::default(), &mut err)
            .expect("record a receipt");
    assert_eq!(
        code,
        batten::exit::ExitCode::Success,
        "{}",
        String::from_utf8_lossy(&err)
    );

    let compat = git_dir
        .join("batten-receipts")
        .join(format!("verify.{head}"));
    assert!(
        files.exists(&compat),
        "the compatibility receipt is in the run's filesystem"
    );
    assert!(
        !compat.exists(),
        "nothing reached the disk: {}",
        compat.display()
    );
}

/// **A recorded receipt is stamped on the run's clock** (27 Dec, CLOUD-2904
/// AU30).
///
/// The run hands a fake clock set to one billion seconds past the epoch; the
/// receipt `receipt record` writes names that instant as its `recorded_at`.
///
/// Fails by: the stamp read from the host's clock, so the receipt names today.
#[test]
fn a_recorded_receipt_is_stamped_on_the_runs_clock() {
    let dir = repo("receipt-verified-clock");
    let (_files, cache) = held_store(&dir);
    let stores = std::sync::Arc::new(batten_facts::unit_store::InMemory::default());
    let cache =
        cache
            .with_stores(stores.clone())
            .with_clock(batten_ambient::clock::Clock::fake_at(
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000),
            ));

    let mut err = Vec::new();
    let code =
        batten::receipt::run_record(&cache, &dir, "verify", batten::Mode::default(), &mut err)
            .expect("record a receipt");
    assert_eq!(
        code,
        batten::exit::ExitCode::Success,
        "{}",
        String::from_utf8_lossy(&err)
    );
    let path = batten::record::units_path(
        &batten_fsio::disk::Disk,
        &batten_ambient::host::HostEnv::default(),
        &dir,
    )
    .expect("the repository's store path");
    let filed = batten_facts::unit_store::Stores::open(&*stores, &path)
        .expect("the run's store opens")
        .scan(batten_facts::unit_store::CHECK_SLOT)
        .expect("the slots read");
    let receipt: String = filed
        .iter()
        .map(|row| String::from_utf8_lossy(&row.value).into_owned())
        .collect();
    assert!(
        receipt.contains("2001-09-09T01:46:40Z"),
        "the receipt names the run's instant: {receipt}"
    );
}

/// A run's filesystem for the fixture at `dir`: a fresh in-memory store the
/// case owns, holding the fixture's own `batten.toml` (with the `must_land_on`
/// the fixture adds) at the same path, because the working tree's config is the
/// run's input, read through its filesystem.
fn held_store(
    dir: &Path,
) -> (
    std::sync::Arc<batten::fsio::memory::Memory>,
    batten::run_cache::ParseCache,
) {
    use batten::fsio::files::Files as _;

    let config = batten::fsio::disk::Disk
        .source_text(&dir.join("batten.toml"))
        .expect("the fixture's config");
    let files = std::sync::Arc::new(batten::fsio::memory::Memory::new());
    files
        .create_dir_all(dir)
        .expect("the worktree root in the store");
    files
        .replace(&dir.join("batten.toml"), config.as_bytes())
        .expect("the config in the store");
    let cache = batten::run_cache::ParseCache::off().with_files(files.clone());
    (files, cache)
}

/// **A recorded receipt's check slot is filed in the run's unit stores and
/// nowhere else** (AU31).
///
/// The repository is real; the run's filesystem and its unit stores are fresh
/// in-memory values the case owns. `receipt record` files the statement it
/// mints under the check's slot in the record store: the in-memory store at the
/// repository's store path must hold it, and the disk must hold no store there.
///
/// Fails by: the slot's store opened on the disk past the run's stores.
#[test]
fn a_recorded_receipts_slot_lands_only_in_the_runs_stores() {
    let dir = repo("receipt-verified-stores");
    let (_files, cache) = held_store(&dir);
    let stores = std::sync::Arc::new(batten_facts::unit_store::InMemory::default());
    let cache = cache.with_stores(stores.clone());

    let mut err = Vec::new();
    let code =
        batten::receipt::run_record(&cache, &dir, "verify", batten::Mode::default(), &mut err)
            .expect("record a receipt");
    assert_eq!(
        code,
        batten::exit::ExitCode::Success,
        "{}",
        String::from_utf8_lossy(&err)
    );

    let path = batten::record::units_path(
        &batten_fsio::disk::Disk,
        &batten_ambient::host::HostEnv::default(),
        &dir,
    )
    .expect("the repository's store path");
    let filed = batten_facts::unit_store::Stores::open(&*stores, &path)
        .expect("the run's store opens")
        .scan(batten_facts::unit_store::CHECK_SLOT)
        .expect("the slots read");
    assert_eq!(filed.len(), 1, "the run's store holds the one filed slot");
    assert!(
        !path.exists(),
        "no store reached the disk: {}",
        path.display()
    );
}

/// **A record judges the tree it records, never the process's directory.**
///
/// The fixture's working tree differs from HEAD, so its record is refused.
/// The check used to read `.`, the checkout the process stood in, so a dirty
/// fixture recorded whenever the process's own checkout was clean — and a clean
/// fixture was refused whenever it was not.
#[test]
fn a_record_refuses_the_dirty_tree_it_records_wherever_the_process_stands() {
    use batten::fsio::files::Files as _;

    let dir = repo("receipt-verified-dirty");
    // THE GIT WORKING TREE IS THE SUBJECT, so the edit is on disk: `status` is
    // git's answer about real files.
    batten::fsio::disk::Disk
        .replace(&dir.join("src.rs"), b"fn main() { let _ = 1; }\n")
        .expect("dirty the fixture");
    let (_files, cache) = held_store(&dir);

    let refused = batten::receipt::run_record(
        &cache,
        &dir,
        "verify",
        batten::Mode::default(),
        &mut Vec::new(),
    )
    .expect_err("a dirty tree is refused");
    assert!(
        refused.to_string().contains("1 uncommitted path(s)"),
        "the fixture's one changed path is counted: {refused}"
    );
}
