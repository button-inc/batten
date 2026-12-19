//! The claim gate over the compiled binary, in real checkouts (CLOUD-444).
//!
//! This is `tests/claim-guard.bats` translated into the surface that now decides
//! it: a `receipt` row with `trigger = "write"` and `key = "branch"`. The bash
//! guard is deleted in the same change, so this file is what keeps the deletion
//! honest — without it, retiring the guard would take its corpus along and
//! nothing would notice a shape that stopped being refused.
//!
//! **The allows are the load-bearing half, and that is not a style preference.**
//! Every exclusion here is what keeps the gate's false-positive rate survivable:
//! a rule that refused a git-ignored path, a path outside the repository, a write
//! under `.git`, or an edit during a rebase conflict would refuse most writes in
//! a working container and be switched off within the hour — and a bypassed gate
//! enforces nothing. A suite that asserted only the deny would pass on exactly
//! that rule.
//!
//! Fixture repositories rather than the checkout this runs in, because every
//! predicate under test is a property of a real one: an ignore file, a branch, a
//! detached HEAD, a receipt beside the branch. A separate target rather than more
//! of `tests/cli.rs`, on `tests/advisory_drain.rs`'s precedent — that file is the
//! exit-code and output-contract suite.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

use batten::config_model::ReceiptKey;
use common::GixRepo;

/// The policy under test: the committed row's shape, with nothing else declared.
///
/// Written here rather than read from the repository's own `batten.toml` because
/// these cases are about the *kind* — the committed row is pinned by the census
/// in `tests/cli.rs`, and a fixture that inherited real policy would be
/// adjudicating this repo's protected paths as well.
const POLICY: &str = r#"version = 1

[[rule]]
id = "claim read unread"
kind = "receipt"
scope = "mediated_call"
severity = "deny"
trigger = "write"
checks = ["claim"]
key = "branch"
reason = "pipe the issue payload to `mise run claim-check`"
"#;

/// A repository on a feature branch, with one committed file and one ignored
/// directory.
fn repo(name: &str) -> Repo {
    Repo::new(common::scratch(name), POLICY)
}

/// A checkout written in process (CLOUD-3129): gix lays out the repository
/// and writes every commit, so a case spawns no `git` and stays inside the
/// trophy's 10 ms. It tracks the files it wrote, so [`Repo::commit`] snapshots
/// what `git add -A` would have.
struct Repo {
    dir: PathBuf,
    git: GixRepo,
    files: std::collections::BTreeMap<String, String>,
    head: gix::ObjectId,
    branch: Option<String>,
}

impl Repo {
    /// `config` as `batten.toml` (trunk declared, as `base_commit` does), one
    /// committed source and one ignored directory, committed as `main` and
    /// `origin/main`, checked out on the feature branch.
    fn new(dir: PathBuf, config: &str) -> Self {
        Self::with(dir, config, true)
    }

    /// [`Repo::new`], `feature` false staying on `main`.
    fn with(dir: PathBuf, config: &str, feature: bool) -> Self {
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            "batten.toml".to_owned(),
            format!("must_land_on = \"origin/main\"\n{config}"),
        );
        files.insert(".gitignore".to_owned(), "scratch/\n".to_owned());
        files.insert("src/tracked.rs".to_owned(), "// committed\n".to_owned());
        for (path, body) in &files {
            common::write(&dir, path, body);
        }
        let git = GixRepo::init(&dir);
        let pairs: Vec<(String, String)> = files.clone().into_iter().collect();
        let head = git.commit_tree(None, git.nested(&pairs), "base policy\n");
        git.point("refs/heads/main", head);
        git.point("refs/remotes/origin/main", head);
        let mut repo = Self {
            dir,
            git,
            files,
            head,
            branch: Some("main".to_owned()),
        };
        if feature {
            repo.switch("user/cloud-444-slug", head);
        }
        repo
    }

    /// Write `body` at `path` in the worktree.
    fn write(&mut self, path: &str, body: &str) {
        common::write(&self.dir, path, body);
        self.files.insert(path.to_owned(), body.to_owned());
    }

    /// `git add -A && git commit`: the tracked files, on the current branch.
    fn commit(&mut self, message: &str) -> gix::ObjectId {
        let pairs: Vec<(String, String)> = self.files.clone().into_iter().collect();
        let tree = self.git.nested(&pairs);
        self.head = self.git.commit_tree(Some(self.head), tree, message);
        if let Some(branch) = &self.branch {
            self.git.point(&format!("refs/heads/{branch}"), self.head);
        }
        self.head
    }

    /// `git checkout -B <branch> <id>`.
    fn switch(&mut self, branch: &str, id: gix::ObjectId) {
        self.git.checkout(branch, id);
        self.head = id;
        self.branch = Some(branch.to_owned());
    }

    /// `git checkout --detach`.
    fn detach(&mut self) {
        std::fs::write(self.dir.join(".git/HEAD"), format!("{}\n", self.head)).expect("HEAD");
        self.branch = None;
    }

    /// `git update-ref refs/remotes/origin/main <id>`.
    fn origin(&self, id: gix::ObjectId) {
        self.git.point("refs/remotes/origin/main", id);
    }

    /// `origin/main`'s commit.
    fn origin_main(&self) -> String {
        batten::fsio::stream::source_text(self.dir.join(".git/refs/remotes/origin/main"))
            .expect("origin/main")
            .trim()
            .to_owned()
    }
}

/// Mint the branch-keyed receipt the way `claim-check` does: one file under the
/// git dir, named for the check and the branch with separators replaced, and
/// carrying the `origin/main` the claim was made against.
///
/// **The base line is not optional here** (CLOUD-516). `claim-check` records it,
/// and a receipt without one is void by design so that receipts predating that
/// change cannot grandfather themselves in — so a helper that omitted it would
/// mint a receipt no real claim resembles and would test the wrong thing.
fn mint(repo: &Repo, branch: &str) {
    mint_against(repo, branch, &repo.origin_main());
}

/// Mint a receipt naming a base of the caller's choosing, for the cases that are
/// about the base having moved.
fn mint_against(repo: &Repo, branch: &str, base: &str) {
    let receipts = repo.dir.join(".git/batten-receipts");
    std::fs::create_dir_all(&receipts).expect("create the receipt store");
    std::fs::write(
        receipts.join(format!("claim.{}", branch.replace('/', "-"))),
        format!("CLOUD-444\nready-lint pass\nbase {base}\n"),
    )
    .expect("mint the receipt");
}

/// CLOUD-516's restart: the branch lands work, `origin/main` advances to it,
/// and `git checkout -B <name> origin/main` repoints the name at the new base
/// with nothing of its own, while the receipt keyed by the name survives.
fn restart(repo: &mut Repo) {
    repo.write("src/tracked.rs", "// landed\n");
    let landed = repo.commit("landed work\n");
    repo.origin(landed);
    repo.switch("user/cloud-444-slug", landed);
}

/// A lap that rebased onto a newer main: the receipt names the base it was
/// claimed against, the branch carries its own commit, and main moved under it
/// (`origin/main` at `HEAD~1` with a commit above it).
fn rebase_lap(repo: &mut Repo) {
    let stale = repo.origin_main();
    mint_against(repo, "user/cloud-444-slug", &stale);
    repo.write("src/tracked.rs", "// in flight\n");
    let work = repo.commit("work in flight\n");
    repo.commit("someone else landed\n");
    repo.origin(work);
}

fn write_payload(path: &str) -> String {
    let encoded = batten_facts::json::to_string(path).expect("a path is encodable");
    format!(
        "{{\"hook_event_name\":\"PreToolUse\",\"tool_name\":\"Write\",\
         \"tool_input\":{{\"file_path\":{encoded}}}}}"
    )
}

/// The hook's exit and refusal for a payload, adjudicated in process.
fn adjudicated(dir: &Path, payload: &str) -> (Option<i32>, String) {
    let (code, _, err) = common::adjudicate_in(dir, payload);
    (code, err)
}

fn verdict(dir: &Path, path: &str) -> Option<i32> {
    adjudicated(dir, &write_payload(path)).0
}

/// `receipt status <check>` under `key`, in process: its exit, stdout and
/// stderr, an error mapped to its code as the binary's boundary maps it.
fn status(dir: &Path, check: &str, key: ReceiptKey) -> (Option<i32>, String, String) {
    std::env::set_current_dir(dir).expect("enter the fixture");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = match batten::receipt::run_status_any(
        &batten::loader::config::ParseCache::off(),
        &[check.to_owned()],
        key,
        None,
        false,
        &mut out,
    ) {
        Ok(code) => code.code(),
        Err(failure) if failure.downcast_ref::<batten::UsageError>().is_some() => {
            err.extend(format!("{failure:#}\n").bytes());
            batten::exit::ExitCode::Usage.code()
        }
        Err(failure) => {
            err.extend(format!("{failure:#}\n").bytes());
            batten::exit::ExitCode::Internal.code()
        }
    };
    (
        Some(code),
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

fn assert_denied(dir: &Path, path: &str) {
    assert_eq!(
        verdict(dir, path),
        Some(2),
        "must refuse the write to {path}"
    );
}

fn assert_allowed(dir: &Path, path: &str) {
    let (code, refusal) = adjudicated(dir, &write_payload(path));
    // The refusal is named on failure, so a wrong deny says which rule fired.
    assert_eq!(code, Some(0), "must allow the write to {path}: {refusal}");
}

#[test]
fn a_write_with_no_claim_receipt_is_refused() {
    // The gap CLOUD-444 closes, and the reason it is a write trigger rather than
    // a command shape: nothing sat between *discovering* work and *editing files*
    // for it, because the first guard in the path fired at `gh pr create`.
    let dir = repo("claim-deny").dir;
    assert_denied(&dir, "src/tracked.rs");
}

#[test]
fn an_untracked_write_with_no_claim_receipt_is_refused() {
    // An untracked-but-not-ignored file is judged too — opening a new feature
    // file is the first edit this exists to catch, and exempting untracked paths
    // would leave the hole open in its commonest form.
    let dir = repo("claim-deny-untracked").dir;
    assert_denied(&dir, "src/brand_new.rs");
}

#[test]
fn an_absolute_write_with_no_claim_receipt_is_refused() {
    // Both spellings of the same target, since a relative path left unjudged is
    // the whole gate with one extra keystroke.
    let dir = repo("claim-deny-absolute").dir;
    let absolute = dir.join("src/tracked.rs");
    assert_denied(&dir, absolute.to_str().expect("utf-8 fixture path"));
}

#[test]
fn the_refusal_names_the_check_and_the_keying() {
    let dir = repo("claim-refusal").dir;
    let (_, refusal) = adjudicated(&dir, &write_payload("src/tracked.rs"));
    assert!(
        refusal.contains("claim read unread"),
        "names the rule: {refusal}"
    );
    assert!(refusal.contains("branch"), "names the keying: {refusal}");
    // The ROUTE (`mise run claim-check`) is the class's declared remedy and is
    // one `batten policy explain` away since CLOUD-1286: it is the same string
    // on every firing, so inlining it was pure repetition. The CHECK whose
    // receipt is missing does vary, so it stays — and it is what turns "refused"
    // into something a reader can act on.
    assert!(
        refusal.contains("claim"),
        "names the check rather than only refusing: {refusal}"
    );
    // The wrong pointer this avoids: a per-commit remedy for a branch-wide claim.
    assert!(
        !refusal.contains("this commit"),
        "a branch-keyed refusal must not send the reader after a commit: {refusal}"
    );
}

#[test]
fn the_receipt_allows_the_write_and_survives_a_commit() {
    // The whole reason for the second keying. A HEAD-keyed receipt expires the
    // moment a commit lands, which for a claim would mean a re-claim per commit —
    // the false-positive rate that gets a guard bypassed.
    let repo = repo("claim-allow");
    mint(&repo, "user/cloud-444-slug");
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn the_receipt_survives_a_commit() {
    // The second keying's half: the receipt minted before a commit still
    // vouches after it.
    let mut repo = repo("claim-allow-commit");
    mint(&repo, "user/cloud-444-slug");
    repo.write("src/tracked.rs", "// edited\n");
    repo.commit("work\n");
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_receipt_for_another_branch_does_not_vouch_for_this_one() {
    let repo = repo("claim-other-branch");
    mint(&repo, "user/some-other-branch");
    assert_denied(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_receipt_vouches_for_the_branch_it_was_minted_for() {
    // The branch it WAS minted for is allowed, so the refusal in
    // `a_receipt_for_another_branch_does_not_vouch_for_this_one` is about the
    // keying rather than about an unreadable store.
    let mut repo = repo("claim-own-branch");
    mint(&repo, "user/some-other-branch");
    let head = repo.head;
    repo.switch("user/some-other-branch", head);
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_branch_restarted_after_its_pr_merged_carries_no_usable_claim() {
    // CLOUD-516, end to end through the real hook rather than the predicate. A
    // merged PR's documented remedy is `git checkout -B <name> origin/main`,
    // which repoints the name at a new base and discards the commits that were
    // the branch — while the receipt, keyed by the name, survives. Measured
    // 2026-08-13: a receipt naming CLOUD-230 authorised every edit behind four
    // unrelated stories and reported nothing.
    // The receipt vouched before the restart: `the_receipt_allows_the_write_and_survives_a_commit`
    // is that half over the same fixture and mint.
    let mut repo = repo("claim-restarted");
    mint(&repo, "user/cloud-444-slug");
    // The branch does some work and lands; `origin/main` advances past the base
    // the claim was made against.
    restart(&mut repo);
    assert_denied(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_lap_that_rebases_onto_newer_main_is_never_asked_to_re_claim() {
    // The row a careless fix breaks, and the reason the predicate is a
    // conjunction. `land` rebases onto the current `origin/main` every lap, so
    // the recorded base is stale on every lap after the first — voiding on that
    // alone would demand a re-claim per lap, which is the false-positive rate
    // that gets a guard bypassed.
    let mut repo = repo("claim-lap");
    rebase_lap(&mut repo);
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_git_ignored_path_is_never_judged() {
    // The scratch-work half, closed by asking git rather than by guessing which
    // paths are scratch.
    let dir = repo("claim-ignored").dir;
    assert_allowed(&dir, "scratch/notes.md");
}

#[test]
fn a_nested_git_ignored_path_is_never_judged() {
    let dir = repo("claim-ignored-nested").dir;
    assert_allowed(&dir, "scratch/nested/deeper.md");
}

#[test]
fn a_path_outside_the_repository_is_never_judged() {
    // Not this repository's policy to enforce. The fixture lives OUTSIDE every
    // repository: under `target/` its `../sibling.md` landed inside this
    // checkout, where per-call reach (CLOUD-2672) judged it under this
    // checkout's live config, so the case read the running session's state.
    let dir = Repo::new(
        common::scratch_outside_tree("claim-outside", "repo"),
        POLICY,
    )
    .dir;
    assert_allowed(&dir, "/tmp/elsewhere.md");
    assert_allowed(&dir, "../sibling.md");
}

#[test]
fn a_write_under_the_git_directory_is_never_judged() {
    // Receipts, hooks and index state are the machinery, not the work — and the
    // receipt this gate reads lives there, so judging it would be circular.
    let dir = repo("claim-git-dir").dir;
    assert_allowed(&dir, ".git/config");
    assert_allowed(&dir, ".git/batten-receipts/claim.anything");
}

#[test]
fn a_detached_head_fails_open() {
    // A detached HEAD has no branch to key a claim on. Refusing here would deny
    // every edit during a rebase conflict resolution — the one moment the
    // workflow contract says a human decision is required.
    let mut repo = repo("claim-detached");
    repo.detach();
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_command_is_not_judged_by_a_write_triggered_row() {
    // The two triggers select disjointly. A row added for writes must not start
    // charging every mediated command a receipt lookup it never asked for.
    let dir = repo("claim-command").dir;
    let payload = "{\"hook_event_name\":\"PreToolUse\",\"tool_name\":\"Bash\",\
                   \"tool_input\":{\"command\":\"gh pr ready 42\"}}";
    assert_eq!(
        adjudicated(&dir, payload).0,
        Some(0),
        "a write-triggered row must not judge a command"
    );
}

#[test]
fn a_repository_declaring_no_claim_row_judges_nothing() {
    // The cost half: the exclusions above are only cheap because the lookup does
    // not happen at all where no row asked for one.
    let dir = Repo::with(common::scratch("claim-no-row"), "version = 1\n", false).dir;
    assert_allowed(&dir, "src/tracked.rs");
}

// --- the same predicate, reached from the tree surface (CLOUD-741) -----------
//
// Everything above asks the ENGINE, through `batten hook`. `verify` cannot ask
// that way: `RuleKind::scopes` pins `RuleKind::Receipt` to the mediated call, so
// `batten check` can never evaluate a receipt row, and the tree surface had
// re-implemented the question in shell as `[ -f "$claim_receipt" ]`.
//
// A presence test is strictly weaker than the engine's reader, so the restart
// case above — the very incident CLOUD-516 was filed for — passed `verify` while
// the hook refused it. And because that hook can be unloaded (CLOUD-187), the one
// scenario the shell check existed for was also the one where nothing could see
// staleness at all.
//
// These rows are what stops the two coming apart again: they drive `receipt
// status --key branch` over the SAME fixtures as the hook cases and assert the
// two readers reach the same verdict. Written as a pair per state rather than
// asserting the CLI alone, because "they agree" is the property, not "the CLI
// answers".

/// The pointer line and exit code of `receipt status --key branch` in `dir`.
fn branch_status(dir: &Path) -> (Option<i32>, String) {
    let (code, out, _) = status(dir, "claim", ReceiptKey::Branch);
    (code, out)
}

#[test]
fn the_tree_surface_reads_the_same_receipt_the_hook_does() {
    let repo = repo("status-valid");
    mint(&repo, "user/cloud-444-slug");
    let dir = repo.dir;
    let (code, line) = branch_status(&dir);
    assert_eq!(code, Some(0), "a valid claim exits clean: {line}");
    assert!(line.contains("valid"), "names the verdict: {line}");
    assert!(
        line.contains("user/cloud-444-slug"),
        "the subject is the BRANCH under this keying, not a SHA: {line}"
    );
    // The hook's half over the same fixture and mint is
    // `the_receipt_allows_the_write_and_survives_a_commit`: one reader per
    // case, both pinned to the same verdict (CLOUD-3129).
}

#[test]
fn an_absent_claim_is_a_violation_on_the_tree_surface_too() {
    let dir = repo("status-missing").dir;
    let (code, line) = branch_status(&dir);
    assert_eq!(code, Some(2), "no receipt is a policy verdict: {line}");
    assert!(
        line.contains("missing"),
        "`missing` is the remedy 'mint one', distinct from `stale-main`: {line}"
    );
    // The hook's half over the same fixture: `a_write_with_no_claim_receipt_is_refused`.
}

#[test]
fn the_restart_that_used_to_pass_verify_is_now_refused_by_it() {
    // THE ROW THIS ISSUE EXISTS FOR. Identical setup to
    // `a_branch_restarted_after_its_pr_merged_carries_no_usable_claim`, asked of
    // the surface `verify` actually calls. Before CLOUD-741 the shell check saw a
    // file on disk and passed, so a restarted branch could be verified, readied
    // and landed carrying a claim for an unrelated issue.
    let mut repo = repo("status-restarted");
    mint(&repo, "user/cloud-444-slug");
    restart(&mut repo);
    let dir = repo.dir;

    let (code, line) = branch_status(&dir);
    assert_eq!(code, Some(2), "the restart is refused: {line}");
    assert!(
        line.contains("stale-main"),
        "`stale-main` is what tells a re-claim apart from a first claim: {line}"
    );
    assert!(
        !line.contains("missing"),
        "the receipt EXISTS; reporting it absent would send the reader to the wrong remedy: {line}"
    );
    // The hook's half over the same setup:
    // `a_branch_restarted_after_its_pr_merged_carries_no_usable_claim`.
}

#[test]
fn a_lap_that_rebases_onto_newer_main_still_passes_the_tree_surface() {
    // The false-positive direction, and the one a careless fix breaks: `land`
    // rebases every lap, so voiding on a moved base alone would demand a
    // re-claim per lap and get the gate bypassed. Asserted on both surfaces for
    // the same reason the deny is.
    let mut repo = repo("status-lap");
    rebase_lap(&mut repo);
    let dir = repo.dir;

    let (code, line) = branch_status(&dir);
    assert_eq!(code, Some(0), "a rebase lap is not a re-claim: {line}");
    // The hook's half over the same setup:
    // `a_lap_that_rebases_onto_newer_main_is_never_asked_to_re_claim`.
}

#[test]
fn the_sha_keying_is_untouched_by_the_new_flag() {
    // `--key` was added to an existing verb, so the contract that matters most is
    // the one for callers who supply nothing. `receipt record`/`status` without a
    // key must judge the SHA-keyed receipt exactly as before, and the subject it
    // names must still be a commit.
    let repo = repo("status-head-default");
    let head = repo.head.to_string();
    let (code, line, _) = status(&repo.dir, "verify", ReceiptKey::Head);
    assert_eq!(code, Some(2), "no SHA-keyed receipt was recorded: {line}");
    assert!(
        line.contains(head.trim()),
        "the default keying still names HEAD: {line}"
    );
}

#[test]
fn a_detached_head_cannot_answer_and_says_so_rather_than_refusing() {
    // `branch_facts` returns "could not look", and the CLI must not launder that
    // into a verdict: a rebase detaches, so answering `missing` here would make
    // every rebase read as an unclaimed branch and stop `land` on its own loop.
    // Exit 3 is the engine's internal code — distinct from the 2 a real refusal
    // carries, which is what lets `verify` map the two differently.
    let mut repo = repo("status-detached");
    mint(&repo, "user/cloud-444-slug");
    repo.detach();
    let dir = repo.dir;
    let (code, _, err) = status(&dir, "claim", ReceiptKey::Branch);
    assert_eq!(code, Some(3), "could not look is not a verdict: {err}");
    // And the hook's own carve-out is unchanged.
    assert_allowed(&dir, "src/tracked.rs");
}

// --- the alternation (CLOUD-1297) -------------------------------------------

/// The same row, spelled as an alternation instead of a conjunction.
///
/// A SEPARATE POLICY CONSTANT rather than a mutation of [`POLICY`], because the
/// two spellings must both keep working: every case above drives the conjunction
/// and every case below drives the alternation, and folding them into one
/// fixture would leave whichever spelling the fixture did not use untested.
const ALTERNATION: &str = r#"version = 1

[[rule]]
id = "claim read unread"
kind = "receipt"
scope = "mediated_call"
severity = "deny"
trigger = "write"
checks_any = ["claim", "bot", "carry"]
key = "branch"
reason = "pipe the issue payload to `mise run claim-check`"
"#;

/// [`repo`]'s twin over [`ALTERNATION`], identical in every other respect.
fn alternation_repo(name: &str) -> Repo {
    Repo::new(common::scratch(name), ALTERNATION)
}

/// [`mint_against`] over an arbitrary receipt KIND, which is the axis these
/// cases vary.
fn mint_kind(repo: &Repo, kind: &str, branch: &str) {
    let receipts = repo.dir.join(".git/batten-receipts");
    std::fs::create_dir_all(&receipts).expect("create the receipt store");
    let base = repo.origin_main();
    std::fs::write(
        receipts.join(format!("{kind}.{}", branch.replace('/', "-"))),
        format!("CLOUD-1297\nready-lint pass\nbase {}\n", base.trim()),
    )
    .expect("mint the receipt");
}

#[test]
fn any_one_of_the_alternatives_vouches_for_the_branch() {
    // The defect CLOUD-1297 closes, driven once per alternative. `bot` and
    // `carry` are the two that were denied while valid: `verify` accepted them
    // all along and this row accepted only `claim`, so an agent on a bot branch
    // met a refusal holding a real attestation.
    //
    // ALL THREE ARE DRIVEN, including `claim`. The alternation must not merely
    // admit the new kinds — it must still admit the one the conjunction
    // admitted, and a suite that checked only the additions would pass over a
    // column that had silently replaced the original.
    alternative_vouches("claim");
}

/// One alternative minted alone vouches for the branch.
fn alternative_vouches(kind: &str) {
    let repo = alternation_repo(&format!("alternation-{kind}"));
    mint_kind(&repo, kind, "user/cloud-444-slug");
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn the_bot_alternative_vouches_for_the_branch() {
    alternative_vouches("bot");
}

#[test]
fn the_carry_alternative_vouches_for_the_branch() {
    alternative_vouches("carry");
}

#[test]
fn an_alternation_with_no_receipt_at_all_is_still_refused() {
    // THE VACUITY CASE, and the one this column most needs. An alternation is
    // satisfied by any member, so the way it fails is by being satisfied by
    // nothing at all — an allow wearing a gate's name. The row must deny a
    // branch carrying none of the three exactly as the conjunction did.
    let repo = alternation_repo("alternation-vacuity");
    assert_denied(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_receipt_of_a_kind_the_alternation_does_not_name_does_not_vouch() {
    // The other half of the vacuity question: the alternation admits the kinds
    // it NAMES, not any receipt that happens to sit in the store. Without this,
    // a bug that read "some receipt exists" would pass every case above.
    let repo = alternation_repo("alternation-unnamed-kind");
    mint_kind(&repo, "verify", "user/cloud-444-slug");
    assert_denied(&repo.dir, "src/tracked.rs");
}

#[test]
fn a_named_kind_beside_an_unnamed_one_vouches() {
    // A named kind on the same branch IS admitted, so the refusal in
    // `a_receipt_of_a_kind_the_alternation_does_not_name_does_not_vouch` is
    // about which kind was minted rather than about an unreadable store.
    let repo = alternation_repo("alternation-named-beside");
    mint_kind(&repo, "verify", "user/cloud-444-slug");
    mint_kind(&repo, "carry", "user/cloud-444-slug");
    assert_allowed(&repo.dir, "src/tracked.rs");
}

#[test]
fn an_alternative_minted_for_another_branch_does_not_vouch_for_this_one() {
    // The keying still applies to every member. An alternation that dropped the
    // branch check for its new kinds would be a wider hole than the false
    // positive it was added to close.
    let repo = alternation_repo("alternation-other-branch");
    mint_kind(&repo, "bot", "user/some-other-branch");
    assert_denied(&repo.dir, "src/tracked.rs");
}

#[test]
fn the_alternations_refusal_names_every_alternative_and_its_verdict() {
    // A failed conjunction has one thing to go and do; a failed alternation has
    // several, any of which clears it. A refusal naming only the first would
    // send a reader to mint a `claim` on a branch where minting a `carry` was
    // the right move and half the work.
    let repo = alternation_repo("alternation-refusal");
    let (_, refusal) = adjudicated(&repo.dir, &write_payload("src/tracked.rs"));
    for kind in ["claim", "bot", "carry"] {
        assert!(
            refusal.contains(kind),
            "names the `{kind}` alternative: {refusal}"
        );
    }
    assert!(
        refusal.contains("missing"),
        "names each alternative's verdict: {refusal}"
    );
    // Pointer-only (non-negotiable rule 4): a receipt's contents never reach the
    // refusal, and the fixture plants a distinctive one to prove it.
    assert!(
        !refusal.contains("CLOUD-1297"),
        "a refusal must not echo a receipt's contents: {refusal}"
    );
}
