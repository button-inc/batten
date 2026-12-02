//! End-to-end tests over the compiled binary for `batten config lint`
//! (CLOUD-87).
//!
//! The lint answers a question neither schema validation nor `--config-from`
//! does: this config parses fine and is judged against a trusted base — but does
//! it *gate anything*? A set declared and empty, a rule switched off, a severity
//! quietly rated down all survive both of those checks.
//!
//! Kept out of `tests/cli.rs` deliberately — that file is the exit-code and
//! output-contract suite, and other work appends to it.
//!
//! # The retirement ledger for `mise-tasks/config-lint.sh` (CLOUD-1162, unit 15)
//!
//! The program was a WRAPPER: it spawned `batten config lint` — the successor —
//! and then adjudicated the answer against a claim receipt and a commit trailer.
//! Both halves are the verb's now, so the wrapper collapses into the thing it
//! already called. The 23.5s it cost was almost entirely `cargo run` start-up
//! paid once per bats case, which is why the port IS the performance fix.
//!
//! Two deleted paths, two file arms. The successor is engine source that widens
//! no command surface — `config lint` already shipped — so both are
//! `kind:mechanism` rather than `kind:verb`.
//!
// carried: mise-tasks/config-lint.sh crates/batten/src/lint.rs kind:mechanism crates/batten/tests/it/config_lint.rs
// carried: tests/config-lint.bats crates/batten/src/lint.rs kind:mechanism crates/batten/tests/it/config_lint.rs
//!
//! ## CARRIED — the smell half, which this file already covered
//!
// carried: "a clean config exits 0 and states its count" crates/batten/tests/it/config_lint.rs
// carried: "an empty protected set fails the gate with a pointer" crates/batten/tests/it/config_lint.rs
// carried: "a rule switched off fails the gate" crates/batten/tests/it/config_lint.rs
// carried: "output is pointer-only — no config body echoed" crates/batten/tests/it/config_lint.rs
// carried: "a malformed config is a usage error, not a verdict" crates/batten/tests/it/config_lint.rs
// carried: "the gate leaves the config it judges unmodified" crates/batten/tests/it/config_lint.rs
// carried: "with no base ref the base-ref class does not run at all" crates/batten/tests/it/config_lint.rs
// carried: "with a base ref supplied a weakening fails the gate" crates/batten/tests/it/config_lint.rs
// carried: "with a base ref supplied an unweakened tree still exits 0" crates/batten/tests/it/config_lint.rs
// carried: "a base ref that does not resolve is a usage error, never a silent pass" crates/batten/tests/it/config_lint.rs
//!
//! ## CARRIED — the admission half, now decided in `lint::admissions`
//!
// carried: "a groomed clause plus a matching commit trailer admits the weakening" crates/batten/tests/it/config_lint.rs
// carried: "a commit trailer the groom does not name is refused" crates/batten/src/lint.rs
// carried: "a groomed clause with no commit trailer is refused" crates/batten/src/lint.rs
// carried: "an admission is keyed to the smell AND the key, not to either alone" crates/batten/src/lint.rs
// carried: "one unadmitted smell keeps the whole run a verdict" crates/batten/src/lint.rs
// carried: "the admission reports a pointer, never the clause's prose" crates/batten/tests/it/config_lint.rs
//!
//! **SUPERSEDED BY CLOUD-1078.** The admission these arms carried — a groomed
//! clause and a commit trailer — no longer admits anything: both were written by
//! the author of the weakening, and in CI the trailer was the whole admission.
//! A weakening is admitted only by a human's answer recorded in
//! [`batten::asked::LEDGER`], and the cases below assert that route. The arms
//! above stay as the record of where the shell suite's cases went.
//!
//! ## CHANGED — one case asserted the defect, so it could not be carried
//!
//! CLOUD-841: a receipt that EXISTS and names no weakening read as no receipt at
//! all, so the trailer alone admitted. The bats case pinned that behaviour as
//! correct. The successor refuses it, and
//! `lint::tests::a_groom_that_looked_and_named_nothing_refuses_the_trailer` is
//! the case in the direction the decision actually goes.
//!
// changed: "with no claim receipt the trailer alone admits, which is CI's shape" crates/batten/src/lint.rs the case still holds for a receipt that is ABSENT, which is what it names, but the shell reached that arm for a receipt that was merely SILENT too; the successor tells the two apart and only the first admits
//!
//! ## WITHDRAWN — three cases whose subject the retirement deletes
//!
//! Each named a property of the SHELL rather than of the decision, and there is
//! nothing left for them to be about. Recorded rather than dropped, because a
//! case that vanishes without a reason is indistinguishable from one forgotten.
//!
// withdrawn: "the task carries no bypass branch at all" the case greps the program's own bytes for a BYPASS branch, and the program is deleted; the property it protected is now structural, since `config lint` reads no environment variable on this path and `lint::admissions` takes its two sources as arguments
// withdrawn: "the refusal points at grooming, not at a flag to set" the shell composed that refusal text and no longer exists; the verb emits a pointer plus a verdict token, and the remedy prose it used to print is `config weakens unnamed`'s registry row rather than a string in a gate
// withdrawn: "the rationale claims no caller that grep cannot find" the case gated the deleted program's own header against the workflow tree, and a header that no longer exists cannot make a claim to reconcile
//!
//! # The retirement ledger for `mise-tasks/ci-drift.sh` (CLOUD-843, CLOUD-54)
//!
//! The second program to retire onto this same verb, and for the same reason: its
//! last line was `config lint --host-rules -`, so the ADJUDICATION was already
//! here. What the shell owned was a credentialed fetch — `gh repo view` plus
//! `gh api repos/<repo>/rules/branches/<branch>` — which the engine may not
//! perform at all (house-style §5, `evaluator-io-check`).
//!
//! So the fetch moved OUT rather than in, which is CLOUD-1277's own formulation
//! for this family: *"the polling stays outside; only the decision moves in."* It
//! is a step in `.github/workflows/ci-drift.yml` now, where the job token already
//! is, and a `gh api` that fails reds the job before the gate runs.
//!
//! **CLOUD-1277 asked for a channel this did not need.** That row proposes a
//! producer-written document under `$GIT_DIR` declared by `[[rule.external]]`,
//! because `input.tree.forge` is a `name -> token` map and cannot carry a nested
//! ruleset. Both halves are true and neither applies: that shape is what a
//! tree-scoped MODULE would need, and the successor here is a VERB reading an
//! argument. `--host-rules` has taken a path since it shipped.
//!
//! Two deleted paths, two file arms. The successor is engine source that widens
//! no command surface — `config lint --host-rules` already shipped — so both are
//! `kind:mechanism`.
//!
// carried: mise-tasks/ci-drift.sh crates/batten-base/src/ci.rs kind:mechanism crates/batten/tests/it/config_lint.rs
// carried: tests/ci-drift.bats crates/batten-base/src/ci.rs kind:mechanism crates/batten/tests/it/config_lint.rs
//!
//! ## CARRIED — the decision half, which this file already covered
//!
// carried: "THE DEFECT: a fetch that could not look is exit 1, never a green verdict" crates/batten/tests/it/config_lint.rs
// carried: "the decision's verdict passes through, so drift fails the gate" crates/batten/tests/it/config_lint.rs
// carried: "the decision is the offline one, over stdin — the gate spawns no second fetch" crates/batten/tests/it/config_lint.rs
//!
//! ## CHANGED — one case, because the payload arrives by a different route
//!
// changed: "the fetched bytes reach the decision on stdin, unaltered" crates/batten/tests/it/config_lint.rs the bytes now arrive as a declared PATH rather than on stdin; `--host-rules` has always taken both, and the path arm is what lets the fetch live in the workflow instead of in a program that must pipe
//!
//! ## WITHDRAWN — two cases whose subject the retirement deletes
//!
//! Both were about the shell's own plumbing rather than about the decision. A
//! failed fetch no longer has a program to hand nothing to — the workflow step
//! fails and the gate never runs — and the branch is an argument the workflow
//! supplies rather than a variable a program defaults.
//!
// withdrawn: "a failed fetch hands nothing to the decision" the program that did the fetching and the piping is deleted; the workflow step fails first, so there is no in-between state left to assert
// withdrawn: "the branch is the one CI_DRIFT_BRANCH names, and main is the default" the default moved into the workflow's own expansion, which is ungoverned and not this tier's subject
//!
//! ## SUBSUMED — the four wiring cases, which `ci-local-parity` already owns
//!
//! They assert that `verify` and CI arm the same task, that CI arms it with the
//! PR's own base ref rather than a hardcoded trunk, that the fetch and the
//! `CONFIG_LINT_BASE` value agree on the `origin/` namespace, and that the job is
//! not shallow. **The task name survives this retirement**, so every one of those
//! call sites is byte-identical and every assertion still holds — they are about
//! `mise.toml` and `ci.yml`, which this change does not move.
//!
// subsumed: "verify arms the same task CI arms" crates/batten/tests/it/ci_parity.rs
// subsumed: "the armed caller names the PR's own base ref, not a hardcoded one" crates/batten/tests/it/ci_parity.rs
// subsumed: "the armed caller and the fetch agree on the ref namespace" crates/batten/tests/it/ci_parity.rs
// subsumed: "the job that arms the gate clones the history the trailer read needs" crates/batten/tests/it/ci_parity.rs
// subsumed: "this repo's own config is clean — the gate on the real tree" crates/batten/tests/it/checks_green.rs
// subsumed: "no environment variable waives a base-ref weakening" crates/batten/tests/it/guardrail_bypass.rs

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use batten::capture::StreamedChild as _;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use common::{Fixture, batten, stderr, stdout};

/// Create a temp repo containing a `batten.toml` with `contents`.
fn repo_with_config(name: &str, contents: &str) -> PathBuf {
    Fixture::new(name).config(contents).build()
}

/// A pull-request-shaped fixture: `base` pinned as `origin/main`, `working` in
/// the tree on top.
fn pr_fixture(name: &str, base: &str, working: &str) -> PathBuf {
    Fixture::new(name)
        .config(base)
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(working)
        .work_commit()
        .build()
}

fn lint(dir: &Path, extra: &[&str]) -> Output {
    let mut args = vec!["config", "lint"];
    args.extend_from_slice(extra);
    common::run(dir, &args)
}

/// A pull request that WEAKENS policy, whose work commit carries `trailer` as a
/// `Weakens:` line when one is given.
///
/// The trailer is kept as an input on purpose: it no longer admits anything, and
/// the #962 shape is only statable as a branch that carries one and asked nothing.
fn weakening_pr(name: &str, trailer: Option<&str>) -> PathBuf {
    weakening_pr_from(Fixture::new(name), trailer)
}

/// [`weakening_pr`] built in `fixture`, for a case that chooses where it lives.
fn weakening_pr_from(fixture: Fixture, trailer: Option<&str>) -> PathBuf {
    // `must_land_on` because a fixture has no remote, so no recorded default
    // branch: without a declared target a CLAIMED run could not find its fork
    // point and would stay unarmed, and every claim-armed case below would pass
    // by never deciding anything.
    let base = "version = 1\nmust_land_on = \"origin/main\"\n\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n";
    let working = base.replace("\"deny\"", "\"warn\"");
    let dir = fixture
        .config(base)
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(&working)
        .build();
    common::git_in(&dir, &["add", "-A"]);
    let message = match trailer {
        Some(pair) => format!("the pull request\n\nWeakens: {pair}"),
        None => "the pull request".to_owned(),
    };
    common::git_in(&dir, &["commit", "-q", "--allow-empty", "-m", &message]);
    dir
}

/// Mint a claim receipt for the fixture's current branch.
///
/// A claim no longer admits anything (CLOUD-1078). It is still what ARMS a run
/// with no base ref at the branch's fork point, which the cases below need.
/// Written through `claim::receipt_name` rather than a literal, because the
/// filename is the contract between the minter and this reader.
fn claim(dir: &Path) {
    let branch = common::git_in(dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let branch = branch.trim();
    let store = dir.join(".git").join("batten-receipts");
    fs::create_dir_all(&store).unwrap();
    fs::write(
        store.join(batten::claim::receipt_name(branch)),
        "CLOUD-1\nready-lint pass\n",
    )
    .unwrap();
}

/// The pair every case below weakens.
const PAIR: &str = "severity-lowered rule[no-todo].severity";

/// A host result for one question naming [`PAIR`], answered with `answer`.
///
/// Shaped as the host's own `PostToolUse` result — `questions[]` with their
/// options, and `answers` keyed by question text — measured from a live session.
fn question(answer: &str) -> serde_json::Value {
    let asked = format!("This branch lowers a rule's severity: `{PAIR}`. Admit the weakening?");
    serde_json::json!({
        "questions": [{
            "question": asked,
            "header": "Weakening",
            "multiSelect": false,
            "options": [
                {"label": "Admit it", "description": "the rule stays at warn"},
                {"label": "Refuse", "description": "restore deny"}
            ]
        }],
        "answers": {asked: answer}
    })
}

/// Put the question to the "human" through the real hook recorder, so the
/// ledger this tier reads is one the engine wrote (CLOUD-1078, CLOUD-845).
fn ask(dir: &Path, answer: &str) -> usize {
    batten::record_asked_for_test(
        batten::config_model::Harness::ClaudeCode,
        "AskUserQuestion",
        &question(answer),
        dir,
    )
}

/// THE #962 SHAPE, over the compiled binary: a trailer naming the weakening and
/// no question asked. The trailer admitted this in CI until CLOUD-1078.
#[test]
fn a_commit_trailer_alone_admits_nothing() {
    let dir = weakening_pr("lint-admit-trailer-only", Some(PAIR));
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
    assert!(!stdout(&out).contains("admitted"), "{}", stdout(&out));
}

/// The route that remains, end to end: the hook records the answer, the lint
/// reads the line this branch added, and the weakening is admitted and says how.
#[test]
fn an_answered_question_admits_the_weakening_it_names() {
    let dir = weakening_pr("lint-admit-asked", None);
    assert_eq!(ask(&dir, "Admit it"), 1, "the hook recorded the answer");
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert!(
        stdout(&out).contains(&format!("admitted {PAIR} (asked)")),
        "{}",
        stdout(&out)
    );
}

/// A session standing ABOVE its checkouts — a workspace whose parent holds
/// several repositories — records the answer into the checkout beneath that
/// declares Batten, never into the parent, which no commit carries and no gate
/// reads. Measured 2026-10-12: three answers lost that way, the gate refusing
/// after each.
#[test]
fn an_answer_recorded_above_the_checkout_lands_in_the_checkout() {
    let parent = common::scratch_outside_tree("asked-workspace", "parent");
    // Built in place, never moved: on Windows the temp dir and `target/` are
    // different drives, and a rename cannot cross one.
    let consumer = weakening_pr_from(Fixture::at(parent.join("consumer")), None);
    let plain = Fixture::at(parent.join("plain")).git().build();

    assert_eq!(
        ask(&parent, "Admit it"),
        1,
        "recorded once, in the checkout"
    );
    assert!(
        !parent.join(batten::asked::LEDGER).exists(),
        "a directory that is not a checkout gets no ledger"
    );
    assert!(
        !plain.join(batten::asked::LEDGER).exists(),
        "a repository that does not declare Batten gets no ledger"
    );
    let out = lint(&consumer, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert!(
        stdout(&out).contains(&format!("admitted {PAIR} (asked)")),
        "{}",
        stdout(&out)
    );
}

/// The mirror, without which the case above is satisfied by a lint that admits
/// on any recorded question at all.
#[test]
fn a_question_answered_the_other_way_admits_nothing() {
    let dir = weakening_pr("lint-admit-declined", None);
    assert_eq!(ask(&dir, "Refuse"), 1);
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
}

/// A hand-composed envelope is not a host asking anyone. The neutral contract
/// has no question tool, so the recorder writes nothing and nothing is admitted.
#[test]
fn a_hand_composed_answer_is_never_recorded() {
    let dir = weakening_pr("lint-admit-hand", None);
    let written = batten::record_asked_for_test(
        batten::config_model::Harness::ExitCode,
        "AskUserQuestion",
        &question("Admit it"),
        &dir,
    );
    assert_eq!(written, 0);
    assert!(!dir.join(batten::asked::LEDGER).exists());
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
}

/// An answer given for an earlier change is not an answer about this one: a
/// ledger line already on the base admits nothing here.
#[test]
fn an_answer_inherited_from_the_base_admits_nothing() {
    let base = "version = 1\nmust_land_on = \"origin/main\"\n\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"deny\"\n";
    let dir = Fixture::new("lint-admit-inherited")
        .config(base)
        .git()
        .build();
    // The answer lands on the base commit, then the branch weakens.
    assert_eq!(ask(&dir, "Admit it"), 1);
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-q", "-m", "base with an answer"]);
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    common::write(&dir, "batten.toml", &base.replace("\"deny\"", "\"warn\""));
    common::git_in(&dir, &["commit", "-q", "-am", "the pull request"]);
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
}

/// A ledger whose recorded lines were edited records nothing, so it admits
/// nothing — even when the edited line now reads as an admission.
#[test]
fn a_rewritten_ledger_admits_nothing() {
    let base = "version = 1\nmust_land_on = \"origin/main\"\n\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"deny\"\n";
    let dir = Fixture::new("lint-admit-rewritten")
        .config(base)
        .git()
        .build();
    assert_eq!(ask(&dir, "Refuse"), 1);
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-q", "-m", "base with a refusal"]);
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let ledger = dir.join(batten::asked::LEDGER);
    let refused = fs::read_to_string(&ledger).unwrap();
    fs::write(
        &ledger,
        refused.replace("\"answer\":\"Refuse\"", "\"answer\":\"Admit it\""),
    )
    .unwrap();
    common::write(&dir, "batten.toml", &base.replace("\"deny\"", "\"warn\""));
    common::git_in(&dir, &["commit", "-q", "-am", "the pull request"]);
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
}

#[test]
fn an_admission_carries_a_pointer_and_never_the_question_prose() {
    // Non-negotiable rule 4: the question is prose, and it lives in the ledger
    // where a reviewer reads it in the diff. The report carries the pair and the
    // verdict token only.
    let dir = weakening_pr("lint-admit-pointer", None);
    ask(&dir, "Admit it");
    let out = lint(&dir, &["--config-from", "origin/main"]);
    let text = format!("{}{}", stdout(&out), stderr(&out));
    assert!(text.contains("severity-lowered"), "{text}");
    assert!(
        !text.contains("lowers a rule's severity"),
        "no question text is echoed: {text}"
    );
    assert!(
        !text.contains("restore deny"),
        "no option text is echoed: {text}"
    );
}

#[test]
fn an_unclaimed_run_decides_no_admission_at_all() {
    // With no claim and no base ref there is nothing to compare against, so the
    // run is byte-identical to what it was before the admission half existed.
    // This is the consumer that never adopted the mechanism.
    let dir = weakening_pr("lint-admit-unclaimed", Some(PAIR));
    let out = lint(&dir, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert!(!stdout(&out).contains("admitted"), "{}", stdout(&out));
}

/// THE ACCEPTANCE CASE FOR CLOUD-1896: a claimed branch is armed at its fork
/// point with no base ref, so the pre-commit step refuses a weakening where it
/// is made rather than eleven days later.
#[test]
fn a_claimed_branch_is_armed_at_its_fork_point_without_a_base_ref() {
    let dir = weakening_pr("lint-admit-claimed", Some(PAIR));
    claim(&dir);
    let out = lint(&dir, &[]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "a weakening nobody answered must refuse with no --config-from: {}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("severity-lowered"),
        "the refusal names the smell: {}",
        stdout(&out)
    );
}

/// The pre-commit shape: the weakening and the answer are both in the WORK TREE
/// and no commit exists yet. The ledger is read from the tree, so the answer
/// admits before the change is committed — and without it the same edit refuses.
#[test]
fn the_claim_armed_run_admits_what_was_answered_before_any_commit_exists() {
    let base = "version = 1\nmust_land_on = \"origin/main\"\n\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n";
    let dir = Fixture::new("lint-admit-precommit")
        .config(base)
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(&base.replace("\"deny\"", "\"warn\""))
        .build();
    claim(&dir);
    let out = lint(&dir, &[]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
    ask(&dir, "Admit it");
    let out = lint(&dir, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert!(stdout(&out).contains("(asked)"), "{}", stdout(&out));
}

/// The claim arms the ROOT's authority and nothing below it.
///
/// A `batten.toml` in a subdirectory of a claimed repository is a different
/// config from the one the claim and the history are about; arming it at the
/// root's fork point would diff it against the ROOT's base config and charge it
/// the root's groom. Measured before this boundary existed: a scratch fixture
/// under `target/` — no `.git` of its own, so git discovery resolved it to the
/// enclosing checkout — was armed from that checkout's claim and reported the
/// checkout's own groomed smells as its own.
#[test]
fn a_config_below_the_repository_root_is_not_armed_by_the_roots_claim() {
    let dir = weakening_pr(
        "lint-admit-nested",
        Some("severity-lowered rule[no-todo].severity"),
    );
    claim(&dir);
    // The premise: at the root, this claimed branch IS armed and refuses.
    assert_eq!(lint(&dir, &[]).status.code(), Some(2));

    let nested = dir.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        nested.join("batten.toml"),
        "version = 1\n\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"warn\"\nno_fix_reason = \"class 3 (x): y\"\n",
    )
    .unwrap();
    let out = lint(&nested, &[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "a nested config is judged single-tree, never against the root's history: {}",
        stdout(&out)
    );
}

/// A linked worktree carrying its own `batten.toml` IS the root of its
/// authority (CLOUD-2532), so its claimed branch is armed at its fork point.
///
/// `repo_root` from a linked worktree is the MAIN checkout, so comparing `here`
/// against it never matched and the claim never armed there: a weakening on a
/// claimed worktree branch passed the pre-commit lint that refuses it in the
/// main checkout. The claim is read from the worktree's own git dir, which is
/// where `git_dir` keys a worktree's receipts.
#[test]
fn a_claimed_worktree_branch_is_armed_at_its_fork_point() {
    let main = weakening_pr("lint-admit-worktree", Some(PAIR));
    let linked = common::scratch("lint-admit-worktree-linked");
    let _ = fs::remove_dir_all(&linked);
    common::git_in(
        &main,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "linked",
            linked.to_str().unwrap_or_default(),
            "HEAD",
        ],
    );
    let git_dir = common::git_in(&linked, &["rev-parse", "--absolute-git-dir"]);
    let store = Path::new(git_dir.trim()).join("batten-receipts");
    fs::create_dir_all(&store).unwrap();
    fs::write(
        store.join(batten::claim::receipt_name("linked")),
        "CLOUD-1\nready-lint pass\n",
    )
    .unwrap();
    let out = lint(&linked, &[]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "a claimed worktree branch's unanswered weakening must refuse: {}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("severity-lowered"),
        "{}",
        stdout(&out)
    );
}

/// Why the FORK POINT and not the trunk's tip: a trunk that moved after the
/// branch was cut must not be charged to the branch.
///
/// The trunk tightens `no-todo` from `warn` to `deny` after this branch forked,
/// and the branch never touches it. Compared against the tip, the branch's
/// `warn` would read as `severity-lowered` — a weakening nobody on this branch
/// made, refused on a claimed branch with no route but grooming a lie. Against
/// the fork point there is nothing to report.
#[test]
fn the_claim_armed_run_does_not_charge_the_branch_for_trunk_changes() {
    let forked = "version = 1\nmust_land_on = \"origin/main\"\n\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"x\"\nseverity = \"warn\"\nno_fix_reason = \"class 3 (x): y\"\n";
    let dir = Fixture::new("lint-admit-trunk-moved")
        .config(forked)
        .git()
        .undeclared_trunk()
        .base_commit()
        .build();
    // Advance the trunk alone: commit the tightening, point the remote at it,
    // then return the branch to where it forked.
    common::write(&dir, "batten.toml", &forked.replace("\"warn\"", "\"deny\""));
    common::git_in(&dir, &["commit", "-q", "-am", "the trunk tightens"]);
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    common::git_in(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
    claim(&dir);

    let out = lint(&dir, &[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "a trunk change after the fork is not this branch's weakening: {}",
        stdout(&out)
    );
    // The explicit base still means what it says: pointed at the tip, the same
    // tree DOES read as lowered, which is what makes the case above a statement
    // about which base the claim arms at rather than about an empty diff.
    let out = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
}

/// A `forbid` rule at the given severity.
fn rule(id: &str, severity: &str) -> String {
    format!(
        "\n[[rule]]\nid = \"{id}\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\npattern = \"TODO\"\nseverity = \"{severity}\"\nno_fix_reason = \"class 3 (x): y\"\n"
    )
}

// --- single-tree smells ------------------------------------------------------

#[test]
fn a_clean_config_exits_zero_and_still_states_its_count() {
    // Stating zero matters: silence would be indistinguishable from "the lint
    // did not run", which is how a skipped gate reads as a passing one.
    let dir = repo_with_config(
        "lint-clean",
        &format!("version = 1\nprotected = [\"a\"]\n{}", rule("r", "deny")),
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "config-lint: 0 smell(s)\n");
}

#[test]
fn an_empty_protected_set_is_a_violation_with_a_pointer() {
    // CLOUD-87's headline acceptance. Exit 2 — a smell is a verdict about the
    // config, the same class as a rule finding.
    let dir = repo_with_config("lint-empty-protected", "version = 1\nprotected = []\n");
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        "batten.toml:2 empty-protected-set\nconfig-lint: 1 smell(s)\n"
    );
}

#[test]
fn the_pointer_names_the_line_the_key_is_written_on() {
    let dir = repo_with_config(
        "lint-line-number",
        "version = 1\n\n# a comment\n\nprotected = []\n",
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stdout(&output).starts_with("batten.toml:5 empty-protected-set\n"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn an_absent_set_is_not_a_smell() {
    // Absent means "this repository does not use the feature"; flagging it would
    // fire on every minimal config, which is how a lint teaches people to
    // ignore it. Deletion of a populated set is caught by the base-ref class.
    let dir = repo_with_config("lint-absent-set", "version = 1\n");
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "config-lint: 0 smell(s)\n");
}

#[test]
fn a_rule_switched_off_is_a_smell() {
    // `severity = "allow"` reads as a gate in the file and is not one.
    let dir = repo_with_config(
        "lint-rule-disabled",
        &format!("version = 1\n{}", rule("no-todo", "allow")),
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stdout(&output).contains("rule-disabled"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn a_pin_below_another_key_is_invalid_and_still_loads() {
    // The pin heads the file, after only `version`: below any other key the file
    // is refused by name and line, never by a load error, so the engine that
    // must read the pin to follow it still can.
    let pin = format!(
        "engine = {{ release = \"v{}\" }}\n",
        env!("CARGO_PKG_VERSION")
    );
    let dir = repo_with_config(
        "lint-pin-buried",
        &format!("version = 1\nunlanded = [\"x\"]\n{pin}"),
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(2), "{}", stdout(&output));
    assert_eq!(
        stdout(&output),
        "batten.toml:3 engine-pin-out-of-order\nconfig-lint: 1 smell(s)\n"
    );
    let show = common::run(&dir, &["config", "show"]);
    assert!(
        show.status.success(),
        "a buried pin still loads: {}",
        stdout(&show)
    );
    let headed = repo_with_config(
        "lint-pin-headed",
        &format!("version = 1\n{pin}unlanded = [\"x\"]\n"),
    );
    assert!(
        !stdout(&lint(&headed, &[])).contains("engine-pin-out-of-order"),
        "a pin under `version` is in order"
    );
}

#[test]
fn every_empty_set_is_reported_and_the_output_is_byte_stable() {
    let dir = repo_with_config(
        "lint-all-empty",
        "version = 1\nunlanded = []\nscope = []\nprotected = []\n",
    );
    let first = lint(&dir, &[]);
    assert_eq!(first.status.code(), Some(2));
    assert_eq!(
        stdout(&first),
        "batten.toml:2 empty-unlanded-set\n\
         batten.toml:3 empty-scope-set\n\
         batten.toml:4 empty-protected-set\n\
         config-lint: 3 smell(s)\n"
    );
    let second = lint(&dir, &[]);
    assert_eq!(
        first.stdout, second.stdout,
        "the report must be byte-stable"
    );
}

#[test]
fn the_output_never_carries_the_config_bytes() {
    // Non-negotiable rule 4: a location and a stable id, never the content.
    let dir = repo_with_config(
        "lint-pointer-only",
        "version = 1\n# a very distinctive comment\nprotected = []\n",
    );
    let text = stdout(&lint(&dir, &[]));
    assert!(!text.contains("very distinctive comment"), "got: {text}");
    assert!(!text.contains("version = 1"), "got: {text}");
}

// --- a waiver that cannot reach its rule (CLOUD-293) -------------------------

/// A config with one `shape` rule — the mediated-call kind, which reads no
/// `glob` — plus whatever waiver rows the case needs.
fn shape_config(waivers: &str) -> String {
    format!(
        "version = 1\n\n[[rule]]\nid = \"no-merge\"\nkind = \"shape\"\n\
         scope = \"mediated_call\"\npattern = \"gh pr merge\"\n\
         reason = \"land by fast-forward\"\nseverity = \"deny\"\n{waivers}"
    )
}

fn waiver_row(rule: &str) -> String {
    format!(
        "\n[[waiver]]\nrule = \"{rule}\"\nreason = \"tracked in CLOUD-1\"\nexpires = \"2099-01-01\"\n"
    )
}

/// A config declaring one `judge` RULE — the one kind left outside
/// `waiver::reaches` after CLOUD-610 — plus whatever waiver rows follow.
///
/// Not to be confused with `judge_config` further down, which builds a `[judge]`
/// TABLE: that is the payload-boundary knob, this is a `[[rule]]` row of kind
/// `judge`. Two different config surfaces that share a word.
fn judge_rule_config(waivers: &str) -> String {
    format!(
        "version = 1\n\n[[rule]]\nid = \"intentional\"\nkind = \"judge\"\n\
         glob = \"**/*.rs\"\ncriteria = \"does this read as intentional\"\n\
         tier = \"advisory\"\nno_fix_reason = \"class 3 (a person): answered by a person\"\n{waivers}"
    )
}

#[test]
fn a_waiver_over_an_unreachable_kind_is_a_violation_naming_the_kind() {
    // CLOUD-293's headline acceptance, over the compiled binary — now on the one
    // kind that stayed unreachable. A judge row is refused the `severity` column,
    // so it mints no finding for `waiver::apply` and renders no `Decision` for
    // `hook::adjudicate`, and a waiver over it suppresses nothing either way.
    let dir = repo_with_config(
        "lint-waiver-judge",
        &judge_rule_config(&waiver_row("intentional")),
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        "batten.toml:waiver[intentional] judge waiver-unreachable-kind\nconfig-lint: 1 smell(s)\n"
    );
}

#[test]
fn a_waiver_over_a_reachable_kind_exits_zero() {
    // The half that keeps the smell worth reading: it must not fire on every
    // waiver in the file. `forbid` mints findings, so its waiver is live.
    let dir = repo_with_config(
        "lint-waiver-forbid",
        &format!("version = 1\n{}{}", rule("r", "deny"), waiver_row("r")),
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "config-lint: 0 smell(s)\n");
}

#[test]
fn a_waiver_over_a_mediated_kind_exits_zero_since_the_hook_honours_it() {
    // CLOUD-610's retirement over the compiled binary, and the pairing is the
    // point: the same `shape` row that produced the smell above now produces
    // none, because `hook::adjudicate` consults the waiver table this file
    // declares. A `judge` waiver still smells (above), which is what proves the
    // set was read from `waiver::reaches` rather than restated in the lint.
    let dir = repo_with_config("lint-waiver-shape", &shape_config(&waiver_row("no-merge")));
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "config-lint: 0 smell(s)\n");
}

#[test]
fn the_unreachable_smell_reaches_the_machine_channel_unchanged() {
    // No new field: the pointer splits into the same `at`/`id` pair every other
    // smell uses, so a consumer needs no second convention for this one.
    let dir = repo_with_config(
        "lint-waiver-json",
        &judge_rule_config(&waiver_row("intentional")),
    );
    let output = lint(&dir, &["-J"]);
    assert_eq!(output.status.code(), Some(2));
    let text = stdout(&output);
    assert!(
        text.contains("\"at\": \"waiver[intentional] judge\""),
        "got: {text}"
    );
    assert!(
        text.contains("\"id\": \"waiver-unreachable-kind\""),
        "got: {text}"
    );
    // Pointer-only: never the justification, never the criteria the rule judges by.
    assert!(!text.contains("tracked in CLOUD-1"), "got: {text}");
    assert!(
        !text.contains("does this read as intentional"),
        "got: {text}"
    );
}

// --- base-ref comparison smells ----------------------------------------------

#[test]
fn a_severity_lowered_against_the_base_ref_is_a_smell() {
    // CLOUD-87's second acceptance, and the one that needs CLOUD-31's loader.
    // Without a base ref this config is entirely clean — a `warn` rule is legal.
    let repo = pr_fixture(
        "lint-severity-lowered",
        &format!("version = 1\n{}", rule("no-todo", "deny")),
        &format!("version = 1\n{}", rule("no-todo", "warn")),
    );
    assert_eq!(
        lint(&repo, &[]).status.code(),
        Some(0),
        "the single-tree view cannot see the lowering"
    );
    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        // The key path, not `:0`. `trust` located this weakening precisely and
        // the conversion now keeps that location, so the pointer names the key
        // that was lowered and matches what `check --config-from` prints for the
        // same finding (CLOUD-233).
        //
        // The refusal names its cause (CLOUD-2303): nothing on this branch asked.
        "batten.toml:rule[no-todo].severity severity-lowered\nconfig-lint: 1 smell(s)\n\
         config-lint: refused severity-lowered rule[no-todo].severity (not-asked)\n"
    );
}

#[test]
fn a_deleted_protected_entry_is_a_smell_against_the_base_ref() {
    // The deletion the single-tree class deliberately does not flag: absent is
    // not empty, but absent-having-been-present is a weakening.
    let repo = pr_fixture(
        "lint-protected-deleted",
        "version = 1\nprotected = [\"crates/**\"]\n",
        "version = 1\n",
    );
    assert_eq!(lint(&repo, &[]).status.code(), Some(0));
    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stdout(&output).contains("protected-removed"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn tightening_against_the_base_ref_is_not_a_smell() {
    let repo = pr_fixture(
        "lint-tightened",
        "version = 1\nprotected = [\"a\"]\n",
        "version = 1\nprotected = [\"a\", \"b\"]\nstrictness = \"strict\"\n",
    );
    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "config-lint: 0 smell(s)\n");
}

#[test]
fn the_smell_ids_are_the_same_names_the_check_delta_uses() {
    // One definition of "weakened", shared: the lint's base-ref ids come off the
    // same `WeakeningKind` the `check` delta is built from, so the two can never
    // disagree about what happened.
    let repo = pr_fixture(
        "lint-shared-vocabulary",
        "version = 1\nprotected = [\"a\"]\nstrictness = \"strict\"\n",
        "version = 1\n",
    );
    let linted = stdout(&lint(&repo, &["--config-from", "origin/main"]));
    assert!(linted.contains("protected-removed"), "got: {linted}");
    assert!(linted.contains("strictness-lowered"), "got: {linted}");

    // The same run through `check` names the same two keys.
    let checked = batten()
        .args(["check", "--config-from", "origin/main"])
        .current_dir(&repo)
        .streamed_output()
        .expect("run batten check");
    let checked = String::from_utf8_lossy(&checked.stdout);
    assert!(
        checked.contains("batten.toml:protected[a]"),
        "got: {checked}"
    );
    assert!(checked.contains("batten.toml:strictness"), "got: {checked}");
}

#[test]
fn the_keys_cloud_721_added_reach_the_lint_with_their_own_pointers() {
    // The two cases CLOUD-721 named were reported CLEAN by a comparison that
    // claimed to cover their key, and a third — the verb table — was not
    // compared at all. All three arrive through the one definition of
    // "weakened", so this asserts the whole path rather than the module's own
    // view of it.
    let base = concat!(
        "version = 1\n",
        "\n[[verb]]\nverb = \"rm\"\neffect = \"destructive\"\n",
        "\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n",
        "pattern = \"TODO\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n",
        "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"tracked\"\nexpires = \"2020-01-01\"\n",
    );
    // Same rule, same severity, same waiver key: the glob is narrowed to match
    // nothing, the lapsed waiver is extended past the decade, and the mutating
    // verb row is deleted.
    let working = concat!(
        "version = 1\n",
        "\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"nothing/here/**\"\n",
        "pattern = \"TODO\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n",
        "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"tracked\"\nexpires = \"2099-01-01\"\n",
    );
    let repo = pr_fixture("lint-cloud-721-keys", base, working);

    // Single-tree, all three are invisible: every one of them is a statement
    // about the pair of files.
    assert_eq!(lint(&repo, &[]).status.code(), Some(0));

    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        "batten.toml:rule[no-todo].glob rule-predicate-changed\n\
         batten.toml:verb[rm] verb-removed\n\
         batten.toml:waiver[no-todo].expires waiver-expiry-extended\n\
         config-lint: 3 smell(s)\n\
         config-lint: refused rule-predicate-changed rule[no-todo].glob (not-asked)\n\
         config-lint: refused verb-removed verb[rm] (not-asked)\n\
         config-lint: refused waiver-expiry-extended waiver[no-todo].expires (not-asked)\n",
        "each key carries its own pointer, so none of the three can collapse \
         into another (CLOUD-233)"
    );

    // Byte-stable across two runs over the same tree (§6), which the digest
    // token in the rule pointer is the newest way to get wrong.
    assert_eq!(
        stdout(&lint(&repo, &["--config-from", "origin/main"])),
        stdout(&output)
    );

    // Pointer-only: the narrowed glob is config content and never reaches the
    // output (non-negotiable rule 4).
    assert!(
        !stdout(&output).contains("nothing/here"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn an_arriving_narrowing_key_is_clean_while_the_same_row_widened_is_not() {
    // CLOUD-1394, over the compiled binary against a REAL base ref, because the
    // acceptance turns on the engine building the comparison rather than on the
    // module's own view of it. Both arms live in one case on purpose: an
    // assertion that the narrowing is clean passes trivially under a gate that
    // stopped firing at all, which is the failure this replaces rather than a
    // variant of it.
    let row = |extra: &str| {
        format!(
            "version = 1\n\n[[rule]]\nid = \"ready-receipt\"\nkind = \"receipt\"\n\
             scope = \"mediated_call\"\nseverity = \"deny\"\npattern = \"gh pr ready\"\n\
             checks = [\"verify\"]\nkey = \"head\"\nreason = \"run verify\"\n{extra}"
        )
    };

    // The narrowing: a bound arrives where the base declared none, so a receipt
    // this row already accepted can only stop qualifying by aging out.
    let narrowed = pr_fixture("lint-1394-narrowed", &row(""), &row("max_age = 3600\n"));
    let output = lint(&narrowed, &["--config-from", "origin/main"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "an arriving `max_age` is not a weakening; got: {}",
        stdout(&output)
    );
    assert_eq!(stdout(&output), "config-lint: 0 smell(s)\n");

    // The mirror, same row and same column: raising the bound admits receipts
    // the base refused, and nothing here ranks that.
    let widened = pr_fixture(
        "lint-1394-widened",
        &row("max_age = 3600\n"),
        &row("max_age = 86400\n"),
    );
    let output = lint(&widened, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        "batten.toml:rule[ready-receipt].max_age rule-predicate-changed\n\
         config-lint: 1 smell(s)\n\
         config-lint: refused rule-predicate-changed rule[ready-receipt].max_age (not-asked)\n"
    );

    // And the counterexample the ranking is DECLARED rather than inferred for:
    // an optional key, absent before and absence-preserving, that the ranking
    // does not declare is charged, never inferred a narrowing.
    let undeclared = pr_fixture(
        "lint-1394-undeclared",
        &row(""),
        &row("policy_url = \"https://example.com\"\n"),
    );
    let output = lint(&undeclared, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        "batten.toml:rule[ready-receipt].policy_url rule-predicate-changed\n\
         config-lint: 1 smell(s)\n\
         config-lint: refused rule-predicate-changed rule[ready-receipt].policy_url (not-asked)\n"
    );
}

#[test]
fn the_reverse_edit_of_those_keys_is_clean() {
    // The direction half, at the same boundary the verdict is taken: a widened
    // glob, an expiry pulled in, and a verb row ADDED lower no bar.
    let tight = concat!(
        "version = 1\n",
        "\n[[verb]]\nverb = \"rm\"\neffect = \"destructive\"\n",
        "\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n",
        "pattern = \"TODO\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n",
        "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"tracked\"\nexpires = \"2020-01-01\"\n",
    );
    let loose = concat!(
        "version = 1\n",
        "\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"nothing/here/**\"\n",
        "pattern = \"TODO\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n",
        "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"tracked\"\nexpires = \"2099-01-01\"\n",
    );
    let repo = pr_fixture("lint-cloud-721-reverse", loose, tight);
    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(
        stdout(&output),
        // The lapsed waiver in the WORKING tree is a single-tree smell of its
        // own, and it is there either way — it is what makes the pair honest:
        // the base-ref class contributes exactly one line, the predicate change,
        // reported as a CHANGE in both directions because ranking two globs
        // would be a judgement.
        "batten.toml:16 waiver-expired\n\
         batten.toml:rule[no-todo].glob rule-predicate-changed\n\
         config-lint: 2 smell(s)\n\
         config-lint: refused waiver-expired 16 (not-asked)\n\
         config-lint: refused rule-predicate-changed rule[no-todo].glob (not-asked)\n"
    );
    assert!(
        !stdout(&output).contains("verb-removed"),
        "adding a mediated verb row raises the bar: {}",
        stdout(&output)
    );
    assert!(
        !stdout(&output).contains("waiver-expiry-extended"),
        "pulling an expiry IN raises the bar: {}",
        stdout(&output)
    );
}

// --- a dropped row (CLOUD-1428) ----------------------------------------------

#[test]
fn a_dropped_row_does_not_shift_the_waivers_reported_after_it() {
    // THE FAIL-OPEN REVIEW REPRODUCED, and it is the exact class this change
    // exists to close arriving through the change itself. `smells` pairs the
    // located view (raw text, every row) against the parsed config (pruned) BY
    // POSITION, so one dropped row shifted every later waiver and truncated the
    // last: the same file went from `waiver-expired` at exit 2 to `0 smell(s)`
    // at exit 0 once an unrelated row carried a key this build cannot resolve.
    //
    // The discriminating shape is a dropped row BEFORE the expired one. With
    // the order reversed the positional pairing still happens to line up, so
    // the case would pass against the defect.
    let dir = repo_with_config(
        "lint-dropped-row-shift",
        concat!(
            "version = 1\n",
            "\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n",
            "pattern = \"TODO\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n",
            "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"first\"\nexpires = \"2099-01-01\"\n",
            "from_a_newer_schema = true\n",
            "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"lapsed\"\nexpires = \"2020-01-01\"\n",
        ),
    );
    let output = lint(&dir, &[]);
    let said = stdout(&output);
    assert!(
        said.contains("waiver-expired"),
        "the expired waiver after a dropped row must still be reported: {said}"
    );
    // AND THE DROP IS ITSELF A SMELL, because `config show` naming it reaches
    // nobody in a pipeline: this is the verb CI runs.
    assert!(
        said.contains("config-row-unresolved"),
        "a row this build could not resolve is a gate that is OFF: {said}"
    );
    assert_eq!(output.status.code(), Some(2), "smells are exit 2: {said}");
}

/// `--unresolved` is the push's question alone (CLOUD-2999).
///
/// Fails by: the flag judging every smell (the weakening half exits 2), or
/// dropping the dropped-row finding (the first half exits 0).
#[test]
fn the_unresolved_flag_judges_only_dropped_rows() {
    let dropped = repo_with_config(
        "lint-unresolved-dropped",
        concat!(
            "version = 1\n",
            "\n[[rule]]\nid = \"no-todo\"\nkind = \"forbid\"\nglob = \"**/*.rs\"\n",
            "pattern = \"TODO\"\nseverity = \"deny\"\nno_fix_reason = \"class 3 (x): y\"\n",
            "\n[[waiver]]\nrule = \"no-todo\"\nreason = \"first\"\nexpires = \"2099-01-01\"\n",
            "from_a_newer_schema = true\n",
        ),
    );
    let output = lint(&dropped, &["--unresolved"]);
    let said = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a dropped row refuses: {said}"
    );
    assert!(said.contains("config-row-unresolved"), "{said}");

    // A weakening against its base with no admission: plain lint refuses it,
    // the push's question does not, and says nothing.
    let weakened = weakening_pr("lint-unresolved-weakening", None);
    let plain = lint(&weakened, &["--config-from", "origin/main"]);
    assert_eq!(plain.status.code(), Some(2), "{}", stdout(&plain));
    let output = lint(&weakened, &["--unresolved"]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert_eq!(stdout(&output), "", "silence when nothing was dropped");

    // Beside `--json` it is a usage error, never a verdict.
    let output = lint(&weakened, &["--unresolved", "--json"]);
    assert_eq!(output.status.code(), Some(1));
}

// --- errors are usage errors, never verdicts ---------------------------------

#[test]
fn a_malformed_config_is_a_usage_error() {
    // Exit 1, not 2: "I cannot read this" is a statement about the invocation.
    // A harness reading 2 would report a policy denial that never happened (§7).
    let dir = repo_with_config("lint-malformed", "version = 1\nthis is not toml\n");
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "stdout stays the answer channel");
}

#[test]
fn a_missing_config_is_a_usage_error() {
    let dir = common::scratch_repo("lint-missing-config");
    assert_eq!(lint(&dir, &[]).status.code(), Some(1));
}

#[test]
fn an_unknown_base_ref_is_a_usage_error() {
    let repo = pr_fixture("lint-unknown-ref", "version = 1\n", "version = 1\n");
    let output = lint(&repo, &["--config-from", "origin/nonexistent"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

// --- the surface ------------------------------------------------------------

#[test]
fn config_lint_is_declared_read_in_the_spec() {
    // §5: the derived agent allowlist is `filter(effect == read)`, so a lint that
    // only inspects must say so or it is needlessly excluded.
    let output = batten()
        .arg("spec")
        .streamed_output()
        .expect("run batten spec");
    let spec: serde_json::Value = serde_json::from_slice(&output.stdout).expect("spec is JSON");
    let config = spec["subcommands"]
        .as_array()
        .expect("subcommands")
        .iter()
        .find(|node| node["path"] == "config")
        .expect("config is in the spec");
    let lint = config["subcommands"]
        .as_array()
        .expect("subcommands")
        .iter()
        .find(|node| node["path"] == "config lint")
        .expect("config lint is in the spec");
    assert_eq!(lint["effect"], "read");
}

#[test]
fn this_repositorys_own_config_is_clean() {
    // Consumer #1: the lint Batten ships runs against the config Batten is
    // gated by, which is also what `mise run config-lint` asserts in the gate.
    let repo = common::committed_repo().to_path_buf();
    let output = batten()
        .args(["config", "lint"])
        .current_dir(&repo)
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten config lint");
    assert_eq!(
        output.status.code(),
        Some(0),
        "this repository's batten.toml has a smell: {}",
        stdout(&output)
    );
}

// --- one weakening, one pointer, whichever verb reports it --------------------
//
// CLOUD-233. `config lint` and `check --config-from` reuse one comparison, so
// they must agree on where a weakening *is*. They did not: this verb substituted
// `:0` for the key `trust` had already computed, which pointed nowhere and — since
// a smell's identity was `(line, id)` — made two weakenings of one kind compare
// equal, so `dedup` silently dropped all but the first.

#[test]
fn two_rules_lowered_in_one_edit_are_both_reported() {
    // The count is the sharp end: under-reporting a weakening is worse than
    // mislocating it, and no test asserted cardinality before this one.
    let repo = pr_fixture(
        "lint-two-lowerings",
        &format!("version = 1{}{}", rule("one", "deny"), rule("two", "deny")),
        &format!("version = 1{}{}", rule("one", "warn"), rule("two", "warn")),
    );
    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stdout(&output),
        "batten.toml:rule[one].severity severity-lowered\n\
         batten.toml:rule[two].severity severity-lowered\n\
         config-lint: 2 smell(s)\n\
         config-lint: refused severity-lowered rule[one].severity (not-asked)\n\
         config-lint: refused severity-lowered rule[two].severity (not-asked)\n",
        "both lowerings, each under its own key"
    );
}

#[test]
fn the_two_verbs_agree_on_where_a_weakening_is() {
    // The assertion that would have caught this, and which neither verb's own
    // suite can express alone: the pointer half of each line must match, so a
    // caller can join a smell to the weakening it came from.
    let repo = pr_fixture(
        "lint-pointer-joinable",
        &format!("version = 1{}", rule("no-todo", "deny")),
        &format!("version = 1{}", rule("no-todo", "warn")),
    );
    let lint_out = stdout(&lint(&repo, &["--config-from", "origin/main"]));

    let check = batten()
        .args(["check", "--config-from", "origin/main"])
        .current_dir(&repo)
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten check");
    let check_out = String::from_utf8_lossy(&check.stdout).into_owned();

    // The pointer is everything up to the first space; the trailing token differs
    // by verb on purpose — one names the smell, the other the verdict transition.
    let pointer = |text: &str| -> String {
        text.lines()
            .find(|line| line.starts_with("batten.toml:"))
            .and_then(|line| line.split_whitespace().next())
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(
        pointer(&lint_out),
        pointer(&check_out),
        "lint: {lint_out}check: {check_out}"
    );
    assert_eq!(pointer(&lint_out), "batten.toml:rule[no-todo].severity");
}

// --- the judge payload boundary (CLOUD-135) ----------------------------------

/// A config with a protected set and a `[judge]` table, with `extra` appended
/// inside that table.
fn judge_config(extra: &str) -> String {
    format!("version = 1\nprotected = [\"secrets/**\"]\n\n[judge]\nraw = [\"span_text\"]\n{extra}")
}

#[test]
fn a_judge_over_a_protected_set_needs_no_answer_because_the_engine_gives_one() {
    // `judge-over-protected-unstated` used to fire here. It is gone with the key
    // it asked about: protected content now refuses the whole invocation, so
    // there is no question for a config to leave unanswered, and a smell over a
    // decision the engine makes structurally could never fire.
    let dir = repo_with_config("judge-unstated", &judge_config(""));
    let output = lint(&dir, &[]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "an unanswerable question is not a smell: {}",
        stdout(&output)
    );
}

#[test]
fn the_removed_protected_egress_key_is_refused_rather_than_ignored() {
    // The key was the issue's own rejected alternative — "a committed opt-in key
    // for protected egress … not a latent key". A config still carrying it must
    // hear that it no longer does anything, rather than parsing green and
    // leaving its author believing protected content still crosses.
    //
    // **THE REFUSAL MOVED FROM THE LOADER TO THE LINT (CLOUD-1428), and the
    // author still hears it.** This asserted exit `1` — the whole file failing
    // to load — which on 2026-09-06 was measured as the worse failure: a key
    // `main` added to `[capture]` took every released binary's whole config
    // down, and since a load failure is exit `1`, which does not block a call,
    // every mediated gate failed open for a day. So the key is named and the
    // run is a verdict, rather than the file being dead.
    //
    // A key this engine deliberately REMOVED — as against one it never had —
    // could keep the hard refusal, and the mechanism for that is
    // `config::RETIRED_KEYS`. It carries top-level names only, so a sub-key like
    // this one cannot be named there today; whoever retires the next sub-key
    // should widen that census rather than rely on the loader's granularity.
    for answer in ["pointer", "raw"] {
        let dir = repo_with_config(
            &format!("judge-removed-{answer}"),
            &judge_config(&format!("over_protected = \"{answer}\"\n")),
        );
        let output = lint(&dir, &[]);
        assert_eq!(
            output.status.code(),
            Some(2),
            "a key that is gone is a config verdict, never a silent ignore"
        );
        let said = format!("{}{}", stdout(&output), stderr(&output));
        assert!(
            said.contains("over_protected"),
            "the refusal names the key that is gone: {said}"
        );
    }
}

#[test]
fn a_judge_with_no_protected_set_owes_no_answer() {
    // Absent is not empty, the rule this whole module runs on: a config with
    // nothing marked protected has no protected content to decide about, and
    // firing there would make the smell noise on every minimal config.
    let dir = repo_with_config(
        "judge-no-protected",
        "version = 1\n\n[judge]\nraw = [\"span_text\"]\n",
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
}

#[test]
fn a_protected_set_with_no_judge_owes_no_answer_either() {
    let dir = repo_with_config(
        "judge-absent",
        "version = 1\nprotected = [\"secrets/**\"]\n",
    );
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
}

// --- the merge-contract drift gate (CLOUD-54) --------------------------------
//
// The host ruleset is the authority; `[ci]` is a projection a gate polices. The
// payload arrives from the caller — agents fetch, gates decide — so every case
// below is a pure comparison over bytes on disk or stdin, with no network.

/// A config declaring `[ci]`, with `extra` appended inside the table.
fn ci_config(extra: &str) -> String {
    format!("version = 1\n\n[ci]\nrequired_checks = [\"final\"]\n{extra}")
}

/// One of the committed rules-API fixtures, by file stem.
fn rules_fixture(stem: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ci")
        .join(format!("{stem}.json"))
}

/// `config lint --host-rules <fixture>` in `dir`.
fn lint_against(dir: &Path, stem: &str) -> Output {
    lint(
        dir,
        &[
            "--host-rules",
            rules_fixture(stem).to_str().expect("fixture path is UTF-8"),
        ],
    )
}

#[test]
fn a_projection_matching_the_host_is_silent_and_clean() {
    let dir = repo_with_config("ci-agrees", &ci_config(""));
    let output = lint_against(&dir, "rules-required-checks");
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("0 smell(s)"),
        "agreement is the count stated at zero, never silence that could be a \
         lint which did not run"
    );
}

/// CLOUD-2273: `land linear` reads `ci.required_linear_history`, so a projection
/// that DENIES the host's rule would leave the local gate weaker than the trunk —
/// the drift in the dangerous direction, named by its key. Unclaimed is silent
/// (the case above), and `land linear` reads it as the stricter answer.
#[test]
fn a_linear_history_rule_the_config_denies_is_drift() {
    let dir = repo_with_config(
        "ci-denies-linear",
        &ci_config("required_linear_history = false\n"),
    );
    let output = lint_against(&dir, "rules-required-checks");
    assert_eq!(output.status.code(), Some(2), "{}", stdout(&output));
    let text = stdout(&output);
    assert!(
        text.contains("ci-required-linear-history-drift")
            && text.contains("ci.required_linear_history")
            && text.contains("+required"),
        "{text:?}"
    );
}

#[test]
fn a_check_the_host_requires_and_the_config_lacks_is_drift() {
    let dir = repo_with_config(
        "ci-missing-check",
        "version = 1\n\n[ci]\nrequired_checks = [\"other\"]\n",
    );
    let output = lint_against(&dir, "rules-required-checks");
    assert_eq!(output.status.code(), Some(2), "drift is a policy verdict");
    let text = stdout(&output);
    assert!(
        text.contains("ci-required-checks-drift"),
        "the smell names itself: {text:?}"
    );
    assert!(
        text.contains("ci.required_checks"),
        "and the key to edit: {text:?}"
    );
    assert!(
        text.contains("+final") && text.contains("-other"),
        "signed by which side has each token — `+` host, `-` config: {text:?}"
    );
}

#[test]
fn a_check_the_config_claims_and_the_host_does_not_require_is_drift_too() {
    // Not harmless: a stale name in the projection is exactly what a downstream
    // reader would wait on forever.
    let dir = repo_with_config(
        "ci-stale-check",
        "version = 1\n\n[ci]\nrequired_checks = [\"final\", \"ghost\"]\n",
    );
    let output = lint_against(&dir, "rules-required-checks");
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).contains("-ghost"));
}

#[test]
fn a_host_ruleset_that_cannot_be_read_is_could_not_look_never_agreement() {
    // `ci-drift.sh`'s ONE `#MUTANT` row, re-homed rather than assumed
    // (CLOUD-843). Its predicate was `could-not-look-is-a-pass`, over the
    // program's `exit 1` on a failed fetch, and its own header said why: "a drift
    // check that could not look has not found agreement, and reporting green
    // there is the false-green shape this engine exists to catch."
    //
    // WRITTEN BECAUSE THE LEDGER ARM ABOVE WAS FALSE WITHOUT IT. That arm records
    // the case as `carried:` to this file, and this file had no case over an
    // unreadable payload — only over rulesets it could read. That is CLOUD-908's
    // exact class, `retires_with` conserving files rather than logic, and it was
    // caught by re-reading the arm rather than by any gate: nothing checks that a
    // named successor actually covers what it claims.
    let dir = repo_with_config("ci-unreadable-rules", &ci_config(""));
    let output = lint(&dir, &["--host-rules", "/nonexistent-ruleset.json"]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "a payload that cannot be read is a usage error, never agreement"
    );
    assert!(
        !stdout(&output).contains("0 smell"),
        "could-not-look reported as a clean comparison: {:?}",
        stdout(&output)
    );
}

#[test]
fn a_payload_that_is_not_a_ruleset_is_could_not_look_too() {
    // The sibling arm, and the one that discriminates: an unreadable path and a
    // readable file that is not a rules-API response are different failures with
    // the same obligation. Without this, the case above passes over a verb that
    // refuses only on `open()` and would happily compare against `{}`.
    //
    // Unchanged by CLOUD-380: `{}` carries none of the repository keys, so it is
    // not routed to the `[host]` arm and gets this arm's refusal exactly as
    // before. Routing on a recognised KEY rather than on being an object is what
    // preserves that.
    let dir = repo_with_config("ci-not-a-ruleset", &ci_config(""));
    let payload = dir.join("not-a-ruleset.json");
    std::fs::write(&payload, "{}").expect("write payload");
    let output = lint(&dir, &["--host-rules", payload.to_str().unwrap()]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "a payload that is not a rules-API array is a usage error"
    );
}

/// CLOUD-759's anti-vacuity pair, and both halves are required or this ships as
/// a sensor.
///
/// A deferral names the condition for its own reversal; the condition is later
/// satisfied; nothing re-fires. Both instances this row was opened for were found
/// by accident while looking for something else, which is the point — nothing was
/// watching one fact that three issue bodies reasoned from.
#[test]
fn a_deferral_whose_condition_now_holds_is_reported_and_one_still_waiting_is_silent() {
    let manifest = "[workspace.package]\nrust-version = \"1.98\"\n";
    let row = |issue: &str, reaches: &str| {
        format!(
            "version = 1\n\n[[deferral]]\nissue = \"{issue}\"\nfact = \"rust-version\"\n\
             reaches = \"{reaches}\"\nreason = \"why it waits\"\n"
        )
    };

    // CLOUD-647's measured instance: deferred on `rust-version = 1.88.0` against
    // a 1.85.0 pin, and the pin is now 1.98 — fully discharged and still carried.
    let reached = repo_with_config("deferral-reached", &row("CLOUD-647", "1.88.0"));
    std::fs::write(reached.join("Cargo.toml"), manifest).expect("write manifest");
    let output = lint(&reached, &[]);
    assert_eq!(output.status.code(), Some(2), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("deferral[CLOUD-647].reaches deferral-reversible"),
        "the pointer names the row that owns the decision: {}",
        stdout(&output)
    );
    // POINTER, NEVER THE PROSE (rule 4): the reason is config content and the
    // finding carries none of it.
    assert!(
        !stdout(&output).contains("why it waits"),
        "{}",
        stdout(&output)
    );

    // The half that makes the first one mean something: a condition the tree
    // cannot yet show is silent, not reported.
    let waiting = repo_with_config("deferral-waiting", &row("CLOUD-999", "1.99.0"));
    std::fs::write(waiting.join("Cargo.toml"), manifest).expect("write manifest");
    let output = lint(&waiting, &[]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "a deferral still waiting is not a finding: {}",
        stdout(&output)
    );
}

/// A manifest this cannot read reports nothing, rather than every deferral.
///
/// The could-not-look direction for a gate that ADDS refusals: a deferral is
/// raised only when the tree can SHOW its condition holds. The opposite reading
/// would refuse every deferral on a checkout whose manifest moved.
#[test]
fn a_deferral_over_an_unreadable_manifest_is_silent_rather_than_reported() {
    let dir = repo_with_config(
        "deferral-no-manifest",
        "version = 1\n\n[[deferral]]\nissue = \"CLOUD-647\"\nfact = \"rust-version\"\n\
         reaches = \"1.0.0\"\nreason = \"why it waits\"\n",
    );
    let output = lint(&dir, &[]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "no manifest is could-not-look, never a blanket refusal: {}",
        stdout(&output)
    );
}

/// A failed fetch must never read as agreement (CLOUD-380).
///
/// The forge answers an error as a JSON OBJECT, and the repository response is an
/// object too. Routing on shape alone would compare an all-absent projection
/// against a declared `[host]` and find nothing to report — exit `0` over a fetch
/// that never happened, which is the one answer this comparison must not give.
#[test]
fn a_forge_error_object_is_refused_rather_than_compared_as_agreement() {
    let dir = repo_with_config(
        "host-error-payload",
        "version = 1\n\n[host]\ndelete_branch_on_merge = true\n",
    );
    let path = dir.join("error.json");
    fs::write(&path, r#"{"message":"Not Found","status":"404"}"#).expect("write payload");

    let output = lint(&dir, &["--host-rules", path.to_str().unwrap()]);
    assert_ne!(
        output.status.code(),
        Some(0),
        "an error payload is never a clean comparison: {}",
        stdout(&output)
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "and it is could-not-look rather than drift: {}",
        stderr(&output)
    );
}

/// CLOUD-380's discriminating pair, over the compiled binary with the payload on
/// disk so the suite stays offline.
///
/// The load-bearing half is that the refusal NAMES THE KEY. A comparison that
/// exits non-zero on any non-200 looks identical from outside until you read what
/// it said, and naming the key is what separates the two.
#[test]
fn a_host_setting_the_tree_disagrees_with_is_refused_and_names_the_key() {
    let dir = repo_with_config(
        "host-drift",
        "version = 1

[host]
delete_branch_on_merge = true
",
    );
    let payload = dir.join("repo.json");
    std::fs::write(&payload, r#"{"delete_branch_on_merge": false}"#).expect("write payload");

    let output = lint(&dir, &["--host-rules", payload.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2), "drift is a policy verdict");
    assert!(
        stdout(&output).contains("host.delete_branch_on_merge"),
        "the refusal names the key an author must edit: {}",
        stdout(&output)
    );
    // POINTER, NEVER PAYLOAD: which side claims what, never a byte of the
    // host's response.
    assert!(
        stdout(&output).contains("-true,+false"),
        "{}",
        stdout(&output)
    );
}

/// The agreement half, plus the arm that keeps this from over-reporting.
///
/// A key the tree does not claim is silent: a consumer projecting one setting
/// must not be told it disagrees about two it never mentioned. Without this the
/// case above passes over a comparison that reports every absent key as drift.
#[test]
fn a_host_setting_the_tree_agrees_with_is_clean_and_an_unclaimed_one_is_silent() {
    let dir = repo_with_config(
        "host-agree",
        "version = 1

[host]
delete_branch_on_merge = true
",
    );
    let payload = dir.join("repo.json");
    std::fs::write(
        &payload,
        r#"{"delete_branch_on_merge": true, "web_commit_signoff_required": false,
            "security_and_analysis": {"secret_scanning_push_protection": {"status": "disabled"}}}"#,
    )
    .expect("write payload");

    let output = lint(&dir, &["--host-rules", payload.to_str().unwrap()]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "two unclaimed keys the host reports are not drift: {}",
        stdout(&output)
    );
}

#[test]
fn a_host_that_constrains_merge_methods_while_the_config_omits_them_is_drift() {
    // The dangerous direction: the projection silently claims freedom the host
    // does not grant.
    let dir = repo_with_config("ci-omits-methods", &ci_config(""));
    let output = lint_against(&dir, "rules-merge-methods");
    assert_eq!(output.status.code(), Some(2));
    let text = stdout(&output);
    assert!(text.contains("ci-allowed-merge-methods-drift"), "{text:?}");
    assert!(text.contains("+squash"), "{text:?}");
}

#[test]
fn a_config_claiming_a_method_the_host_does_not_allow_is_drift() {
    let dir = repo_with_config(
        "ci-extra-method",
        &ci_config("allowed_merge_methods = [\"merge\", \"squash\"]\n"),
    );
    let output = lint_against(&dir, "rules-merge-methods");
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).contains("-merge"));
}

#[test]
fn a_legacy_payload_is_clean_on_the_method_half_and_still_compares_checks() {
    // No `pull_request` rule at all — the shape legacy branch protection
    // produces. A config that omits the key agrees with it.
    let dir = repo_with_config(
        "ci-legacy",
        "version = 1\n\n[ci]\nrequired_checks = [\"build\", \"test\"]\n",
    );
    assert_eq!(
        lint_against(&dir, "rules-legacy").status.code(),
        Some(0),
        "omitting the key agrees with a host that constrains no method"
    );

    // The check half is still compared, so a legacy payload is not a free pass.
    let wrong = repo_with_config(
        "ci-legacy-wrong",
        "version = 1\n\n[ci]\nrequired_checks = [\"build\"]\n",
    );
    let output = lint_against(&wrong, "rules-legacy");
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).contains("+test"));
}

#[test]
fn a_payload_that_is_not_a_rules_array_is_a_usage_error() {
    let dir = repo_with_config("ci-bad-payload", &ci_config(""));
    let path = dir.join("not-rules.json");
    fs::write(&path, "{\"message\":\"Not Found\"}").expect("write payload");
    let output = lint(&dir, &["--host-rules", path.to_str().unwrap()]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "a gate handed the wrong document says so rather than deriving an empty \
         contract from it"
    );
    assert!(stderr(&output).contains("rules-API array"));
}

#[test]
fn asking_for_a_comparison_the_config_cannot_join_is_a_usage_error() {
    // `--host-rules` with no committed `[ci]`: the caller asked for a comparison
    // one side cannot participate in, and answering "no drift" would be a pass
    // over nothing.
    let dir = repo_with_config("ci-absent", "version = 1\n");
    let output = lint_against(&dir, "rules-required-checks");
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("[ci]"));
}

#[test]
fn a_malformed_ci_table_is_refused_at_parse() {
    // A VALUE this build has an opinion about is still a load error: an empty
    // roster, a duplicate, a merge method the schema does not admit. The engine
    // knows every one of these keys and is refusing what they hold.
    for (name, table) in [
        ("ci-empty", "[ci]\nrequired_checks = []\n"),
        ("ci-duplicate", "[ci]\nrequired_checks = [\"a\", \"a\"]\n"),
        (
            "ci-bad-method",
            "[ci]\nrequired_checks = [\"a\"]\nallowed_merge_methods = [\"fast-forward\"]\n",
        ),
    ] {
        let dir = repo_with_config(name, &format!("version = 1\n\n{table}"));
        let output = lint(&dir, &[]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{name}: a malformed table is refused, never ignored"
        );
    }
}

/// AN UNKNOWN KEY IN `[ci]` IS A NAMED VERDICT, NOT A DEAD FILE (CLOUD-1428).
///
/// This case lived in the loop above and asserted exit `1` — the whole config
/// failing to load. Measured 2026-09-06: `[capture]` on `main` grew
/// `inline_max_bytes`, every released binary predated it, and because a load
/// failure is exit `1` — which the exit contract says does not block a call —
/// every mediated gate failed open and no session could start for a day.
///
/// So it still refuses and still names the key; what it no longer does is take
/// the rest of the file with it. The distinction from the loop above is the one
/// the whole change turns on: an unknown KEY is a schema this build predates, a
/// bad VALUE is a schema it knows and rejects.
#[test]
fn an_unknown_ci_key_is_named_without_killing_the_file() {
    let dir = repo_with_config(
        "ci-unknown-key",
        "version = 1\n\n[ci]\nrequired_checks = [\"a\"]\nbogus = 1\n",
    );
    let output = lint(&dir, &[]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "an unknown key is a config verdict"
    );
    let said = format!("{}{}", stdout(&output), stderr(&output));
    assert!(
        said.contains("bogus") && said.contains("config-row-unresolved"),
        "and it is named, by key and by class: {said}"
    );
}

#[test]
fn the_drift_report_is_byte_stable_and_reads_stdin() {
    let dir = repo_with_config(
        "ci-stable",
        "version = 1\n\n[ci]\nrequired_checks = [\"other\"]\n",
    );
    let payload = fs::read_to_string(rules_fixture("rules-required-checks")).expect("fixture");

    // `-` is stdin, which is how the CI task pipes a live fetch in.
    let piped = |args: &[&str]| -> Output {
        let mut command = batten();
        command
            .current_dir(&dir)
            .args(["config", "lint", "--host-rules", "-"])
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn().expect("spawn batten");
        std::io::Write::write_all(
            &mut child.stdin.take().expect("piped stdin"),
            payload.as_bytes(),
        )
        .expect("write payload");
        child.streamed_wait().expect("run batten")
    };

    let first = piped(&["-J"]);
    let second = piped(&["-J"]);
    assert_eq!(first.status.code(), Some(2));
    assert_eq!(
        first.stdout, second.stdout,
        "identical input must produce identical bytes"
    );
    assert!(
        String::from_utf8_lossy(&first.stdout).contains("ci-required-checks-drift"),
        "the machine channel carries the smell too"
    );
}

#[test]
fn lint_without_the_flag_is_unchanged() {
    // The drift half is additive: a run that does not ask for it must behave
    // exactly as it did before this landed.
    let dir = repo_with_config("ci-no-flag", &ci_config(""));
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert!(!stdout(&output).contains("ci-"), "no drift smell appears");
}

// --- the pair a CI job's pass/fail reduces to (CLOUD-236) --------------------

#[test]
fn the_armed_comparison_is_a_two_sided_verdict_over_one_tree() {
    // CLOUD-236 arms `--config-from` in CI against the PR's own base ref, and a
    // CI job is a boolean: it fails or it does not. So the behavioural claim the
    // workflow rests on is a PAIR, asserted here rather than inferred from the
    // two halves living in separate cases — a gate that only ever fails is
    // indistinguishable from one that is stuck, and it is the passing half that
    // says the arming has not simply broken every PR.
    //
    // Same base, same rule, one variable: whether the working tree lowered it.
    let base = format!("version = 1\n{}", rule("no-todo", "deny"));

    let weakened = pr_fixture(
        "armed-weakened",
        &base,
        &format!("version = 1\n{}", rule("no-todo", "warn")),
    );
    let refused = lint(&weakened, &["--config-from", "origin/main"]);
    assert_eq!(
        refused.status.code(),
        Some(2),
        "a branch that lowers the bar it is judged by must be the policy verdict"
    );
    assert!(
        stdout(&refused).contains("severity-lowered"),
        "got: {}",
        stdout(&refused)
    );

    let unchanged = pr_fixture("armed-unchanged", &base, &base);
    let allowed = lint(&unchanged, &["--config-from", "origin/main"]);
    assert_eq!(
        allowed.status.code(),
        Some(0),
        "arming the flag must not fail a branch that changed no policy"
    );
    assert_eq!(stdout(&allowed), "config-lint: 0 smell(s)\n");
}

#[test]
fn the_armed_comparison_still_reports_a_single_tree_smell() {
    // The two classes compose rather than replace each other. This is what the
    // task-level bypass is bounded against: armed, one invocation can report a
    // base-ref weakening AND a property of the commit, and a hatch for the first
    // must not quietly cover the second (`mise-tasks/config-lint.sh`).
    let repo = pr_fixture(
        "armed-both-classes",
        &format!(
            "version = 1\nprotected = [\"a\"]\n{}",
            rule("no-todo", "deny")
        ),
        &format!("version = 1\nprotected = []\n{}", rule("no-todo", "warn")),
    );
    let output = lint(&repo, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(2));
    let seen = stdout(&output);
    assert!(seen.contains("empty-protected-set"), "got: {seen}");
    assert!(seen.contains("severity-lowered"), "got: {seen}");
}

/// A glob widened only to follow a file the branch moved is no weakening, and
/// a branch with that move and that glob reports nothing for it
/// (CLOUD-2789).
///
/// Fails by: the move-explained finding kept and every other one dropped.
#[test]
fn a_glob_that_only_follows_a_moved_file_is_not_reported() {
    let rule = |glob: &str| {
        format!(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"forbid\"\nglob = \"{glob}\"\n\
             pattern = \"x\"\nseverity = \"deny\"\nscope = \"tree\"\n"
        )
    };
    let dir = Fixture::new("config-lint-moved-glob")
        .config(&rule("crates/a/src/**/*.rs"))
        .files(&[
            ("crates/a/src/x.rs", "pub fn x() {}\n"),
            ("crates/a/src/kept.rs", "pub fn kept() {}\n"),
        ])
        .git()
        .base_commit()
        .build();
    fs::create_dir_all(dir.join("crates/b/src")).unwrap();
    common::git_in(&dir, &["mv", "crates/a/src/x.rs", "crates/b/src/x.rs"]);
    let base = fs::read_to_string(dir.join("batten.toml")).unwrap();
    fs::write(
        dir.join("batten.toml"),
        base.replace("crates/a/src/**/*.rs", "crates/{a,b}/src/**/*.rs"),
    )
    .unwrap();
    common::git_in(&dir, &["commit", "-q", "-am", "move x into b"]);
    let today = batten::waiver::Date::parse("2026-08-10").unwrap();
    let found: Vec<String> = batten::lint::run(&dir, Some("origin/main"), today)
        .unwrap()
        .iter()
        .map(batten::lint::Smell::line_text)
        .collect();
    assert!(
        !found
            .iter()
            .any(|line| line.contains("rule-predicate-changed")),
        "{found:?}"
    );
    // THE PREMISE: the same glob change with no move IS reported.
    let unmoved = Fixture::new("config-lint-unmoved-glob")
        .config(&rule("crates/a/src/**/*.rs"))
        .files(&[("crates/a/src/kept.rs", "pub fn kept() {}\n")])
        .git()
        .base_commit()
        .build();
    let base = fs::read_to_string(unmoved.join("batten.toml")).unwrap();
    fs::write(
        unmoved.join("batten.toml"),
        base.replace("crates/a/src/**/*.rs", "crates/{a,b}/src/**/*.rs"),
    )
    .unwrap();
    fs::write(unmoved.join("crates/a/src/x.rs"), "pub fn x() {}\n").unwrap();
    fs::create_dir_all(unmoved.join("crates/b/src")).unwrap();
    fs::write(unmoved.join("crates/b/src/y.rs"), "pub fn y() {}\n").unwrap();
    common::git_in(&unmoved, &["add", "-A"]);
    common::git_in(&unmoved, &["commit", "-q", "-m", "add y in b"]);
    let found: Vec<String> = batten::lint::run(&unmoved, Some("origin/main"), today)
        .unwrap()
        .iter()
        .map(batten::lint::Smell::line_text)
        .collect();
    assert!(
        found
            .iter()
            .any(|line| line.contains("rule-predicate-changed")),
        "{found:?}"
    );
}

/// Fails by: `config lint` passing a config whose committed module this engine
/// cannot evaluate — a call to a function it does not carry — so `engine gate`,
/// which asks this verb under the pinned release, passes a tree where every
/// mediated call is then refused `engine-cannot-adjudicate` (CLOUD-2840: the
/// install gate calling `data.batten.library.read_only` ahead of the release
/// that carries it). A module that loads still passes.
#[test]
fn a_module_this_engine_cannot_evaluate_is_refused_not_dropped() {
    let rule = "version = 1\n\n[[rule]]\nid = \"m\"\n\
                no_fix_reason = \"class 3 (a call rewrite): nothing persists to repair\"\n\
                kind = \"policy\"\nscope = \"mediated_call\"\nmodule = \"policy/m.rego\"\n\
                severity = \"deny\"\n";
    let module = |body: &str| {
        format!(
            "package batten.m\nimport rego.v1\n\nrules contains \"m\"\n\n\
             violation contains {{\"rule\": \"m\", \"verdict\": \"call name refused\"}} if {{\n\t{body}\n}}\n"
        )
    };
    let dir = Fixture::new("config-lint-unevaluable")
        .config(rule)
        .file(
            "policy/m.rego",
            &module("data.batten.nothing.here(input.call)"),
        )
        .build();
    let output = lint(&dir, &[]);
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    let said = common::stderr(&output);
    assert!(
        said.contains("policy/m.rego") && said.contains("data.batten.nothing.here"),
        "the refusal names the module and the call it cannot evaluate: {output:?}"
    );
    let dir = Fixture::new("config-lint-evaluable")
        .config(rule)
        .file("policy/m.rego", &module("input.call.go"))
        .build();
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

/// Fails by: a module the working config registers and its BASE lacks read as a
/// load failure, so `config lint` against `origin/main` (verify, CI, a claimed
/// branch's fork point) aborts on every branch that adds a module — the shape
/// of #1276, which adds nine. Absent at the base is no load failure: the lint
/// reads the smells and exits as it always did.
#[test]
fn a_module_the_base_lacks_is_no_load_failure() {
    let rule = "version = 1\n\n[[rule]]\nid = \"m\"\n\
                no_fix_reason = \"class 3 (a call rewrite): nothing persists to repair\"\n\
                kind = \"policy\"\nscope = \"mediated_call\"\nmodule = \"policy/m.rego\"\n\
                severity = \"deny\"\n";
    let module = "package batten.m\nimport rego.v1\n\nrules contains \"m\"\n\n\
                  violation contains {\"rule\": \"m\", \"verdict\": \"call name refused\"} if {\n\
                  \tinput.call.go\n}\n";
    let dir = Fixture::new("config-lint-base-lacks-module")
        .config("version = 1\n")
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(rule)
        .file("policy/m.rego", module)
        .work_commit()
        .build();
    let output = lint(&dir, &["--config-from", "origin/main"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        !common::stderr(&output).contains("absent at"),
        "absence at the base is no refusal: {output:?}"
    );
}

/// A policy row registering `policy/{name}.rego`, raising a declared verdict.
fn module_rule(name: &str) -> String {
    format!(
        "[[rule]]\nid = \"{name}\"\n\
         no_fix_reason = \"class 3 (a call rewrite): nothing persists to repair\"\n\
         kind = \"policy\"\nscope = \"mediated_call\"\nmodule = \"policy/{name}.rego\"\n\
         severity = \"deny\"\n\n"
    )
}

/// A module for [`module_rule`] whose one condition is `body`.
fn module_text(name: &str, body: &str) -> String {
    format!(
        "package batten.{name}\nimport rego.v1\n\nrules contains \"{name}\"\n\n\
         violation contains {{\"rule\": \"{name}\", \"verdict\": \"call name refused\"}} if {{\n\t{body}\n}}\n"
    )
}

/// A claimed branch whose work commit adds `name`'s module, its condition `body`.
fn claimed_branch_adding(fixture: &str, name: &str, body: &str) -> PathBuf {
    // `must_land_on` because a fixture has no remote default branch: without a
    // declared target the claimed run finds no fork point and stays unarmed,
    // and the case would read the tree and prove nothing (as `weakening_pr`).
    let head = "version = 1\nmust_land_on = \"origin/main\"\n";
    let dir = Fixture::new(fixture)
        .config(head)
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(&format!("{head}\n{}", module_rule(name)))
        .file(&format!("policy/{name}.rego"), &module_text(name, body))
        .work_commit()
        .build();
    claim(&dir);
    dir
}

/// Fails by: a module the branch ADDS skipped because the fork point lacks it,
/// so under claimed arming a bare `config lint` (what `engine gate` runs with
/// the pinned release) passes a module that release cannot evaluate — B1's
/// own shape, `install-gate.rego` being absent on main (CLOUD-2840).
#[test]
fn a_claimed_branch_adding_an_unevaluable_module_is_refused() {
    let dir = claimed_branch_adding(
        "config-lint-claimed-unevaluable",
        "m",
        "data.batten.nothing.here(input.call)",
    );
    let output = lint(&dir, &[]);
    let said = common::stderr(&output);
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    assert!(
        said.contains("policy/m.rego") && said.contains("data.batten.nothing.here"),
        "the added module is judged from the tree: {output:?}"
    );
}

/// The anti-vacuity half: an added module that loads passes, so the case
/// above refuses the call and not the addition.
#[test]
fn a_claimed_branch_adding_an_evaluable_module_passes() {
    let dir = claimed_branch_adding("config-lint-claimed-evaluable", "m", "input.call.go");
    let output = lint(&dir, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

/// Fails by: one module absent everywhere disarming the load check for every
/// other rule, so an unevaluable module beside it passes.
#[test]
fn one_absent_module_never_disarms_the_load_check() {
    let dir = Fixture::new("config-lint-one-absent")
        .config(&format!(
            "version = 1\n\n{}{}",
            module_rule("m"),
            module_rule("gone")
        ))
        .file(
            "policy/m.rego",
            &module_text("m", "data.batten.nothing.here(input.call)"),
        )
        .build();
    let output = lint(&dir, &[]);
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    assert!(
        common::stderr(&output).contains("data.batten.nothing.here"),
        "the present module is still judged: {output:?}"
    );
}

/// A branch whose work commit MODIFIES `name`'s module from `base_body` to
/// `work_body`; claimed, so a bare `config lint` is armed at the fork point too.
fn branch_modifying(fixture: &str, name: &str, base_body: &str, work_body: &str) -> PathBuf {
    let head = "version = 1\nmust_land_on = \"origin/main\"\n";
    let config = format!("{head}\n{}", module_rule(name));
    let module = format!("policy/{name}.rego");
    let dir = Fixture::new(fixture)
        .config(&config)
        .file(&module, &module_text(name, base_body))
        .git()
        .undeclared_trunk()
        .base_commit()
        .file(&module, &module_text(name, work_body))
        .work_commit()
        .build();
    claim(&dir);
    dir
}

/// Fails by: a MODIFIED module judged by its BASE text, so a branch that fixes
/// a module the engine could not load is refused for the text it replaced —
/// #1276's own shape, `egress-fencing.rego`'s base copy judged against the
/// working `[[verdict]]` table, so `verify:config-lint` exited 1 (CLOUD-2840).
#[test]
fn a_modified_module_is_judged_by_its_working_text() {
    let dir = branch_modifying(
        "config-lint-modified-fixed",
        "m",
        "data.batten.nothing.here(input.call)",
        "input.call.go",
    );
    for extra in [&["--config-from", "origin/main"][..], &[]] {
        let output = lint(&dir, extra);
        assert_eq!(output.status.code(), Some(0), "{extra:?}: {output:?}");
    }
}

/// Fails by: a MODIFIED module read at the base, so a branch that makes it
/// unevaluable passes, and `engine gate` (the pinned release asking this verb)
/// passes a module that release cannot load — the added-module case's shape,
/// reached through an edit instead of an addition (CLOUD-2840).
#[test]
fn a_modified_module_the_engine_cannot_evaluate_is_refused() {
    let dir = branch_modifying(
        "config-lint-modified-unevaluable",
        "m",
        "input.call.go",
        "data.batten.nothing.here(input.call)",
    );
    for extra in [&["--config-from", "origin/main"][..], &[]] {
        let output = lint(&dir, extra);
        let said = common::stderr(&output);
        assert_ne!(output.status.code(), Some(0), "{extra:?}: {output:?}");
        assert!(
            said.contains("policy/m.rego") && said.contains("data.batten.nothing.here"),
            "{extra:?}: the modified module is judged by the text it runs: {output:?}"
        );
    }
}

/// A module `name` publishing each of `ids`, each raising on its own field.
fn module_publishing(name: &str, ids: &[&str]) -> String {
    use std::fmt::Write as _;
    let mut declared = String::new();
    let mut raised = String::new();
    for id in ids {
        write!(declared, "rules contains \"{id}\"\n\n").expect("a String takes every write");
        write!(
            raised,
            "violation contains {{\"rule\": \"{id}\", \"verdict\": \"call name refused\"}} if {{\n\
             \tinput.call.{id}\n}}\n\n"
        )
        .expect("a String takes every write");
    }
    format!("package batten.{name}\nimport rego.v1\n\n{declared}{raised}")
}

/// Fails by: one load mixing sources, so a base-read module's claims meet a
/// tree-read module's: moving the predicate id `x` out of a MODIFIED module
/// into an ADDED one reads as two modules declaring it, and the move is
/// refused as a collision it is not (CLOUD-2840). Judged against the base it
/// answers as it does on the tree alone.
#[test]
fn moving_an_id_into_an_added_module_is_no_collision() {
    let head = "version = 1\n";
    let dir = Fixture::new("config-lint-id-moved")
        .config(&format!("{head}\n{}", module_rule("a")))
        .file("policy/a.rego", &module_publishing("a", &["a", "x"]))
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(&format!("{head}\n{}{}", module_rule("a"), module_rule("b")))
        .file("policy/a.rego", &module_publishing("a", &["a"]))
        .file("policy/b.rego", &module_publishing("b", &["b", "x"]))
        .work_commit()
        .build();
    let against_base = lint(&dir, &["--config-from", "origin/main"]);
    let tree = lint(&dir, &[]);
    for output in [&against_base, &tree] {
        assert!(
            !common::stderr(output).contains("both declare"),
            "the id was moved, not duplicated: {output:?}"
        );
    }
    assert_eq!(
        against_base.status.code(),
        tree.status.code(),
        "{against_base:?}"
    );
}

/// Fails by: a bundle root that is THERE but holds no module read as sources
/// absent, so the rule is left unloaded, the set checks stand down, and a gate
/// enabling nothing passes as configured. Only a root that is not there at all
/// is absent; this one is refused, naming it (CLOUD-2840).
#[test]
fn an_empty_bundle_root_is_refused_not_unloaded() {
    let config = "version = 1\n\n[[rule]]\nid = \"b\"\n\
                  no_fix_reason = \"class 3 (a call rewrite): nothing persists to repair\"\n\
                  kind = \"policy\"\nscope = \"mediated_call\"\nbundle = \"policy/b/\"\n\
                  severity = \"deny\"\n";
    let dir = Fixture::new("config-lint-empty-bundle")
        .config(config)
        .file("policy/b/README.md", "no module here\n")
        .build();
    let output = lint(&dir, &[]);
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    assert!(
        common::stderr(&output).contains("carries no `.rego` module"),
        "the empty root is named: {output:?}"
    );
}
