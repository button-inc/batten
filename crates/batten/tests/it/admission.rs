//! Issued admissions, over the store and the compiled binary (CLOUD-1051).
//!
//! # What is under test
//!
//! The claim this row makes is not about a hash function. It is that **the
//! record's existence and state are what authorize**, and that a record cannot be
//! moved to a different situation, spent twice, or edited after issuance without
//! that being detectable. Every case below reddens exactly one of those clauses.
//!
//! The address's own property is asserted in `admission.rs`'s unit tier — field
//! boundaries, escaping, order independence — because those are properties of the
//! canonicalization rather than of the store. This file is the other half: what
//! happens when two processes reach for one record, when a record is rewritten
//! under its own key, when a chain points at itself.
//!
//! # The anti-vacuity arm is the last case
//!
//! A scheme that refused every presentation would satisfy every negative case
//! here. `a_correctly_answered_override_completes_end_to_end` is what makes the
//! rest mean something (CLOUD-418).

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use batten::admission::{self, Binding, Record, Refused, Situation, State};

/// A `[[verdict]]` row that CAN be overridden, and one that cannot.
///
/// # No class Batten ships declares an `override` route, and that is the default
///
/// Measured while writing this file: every one of `verdict::VENDORED`'s classes
/// — the seven native ones and the four preset ones — declares only `command`,
/// `document` and `issue` routes. So **nothing the binary itself refuses is
/// overridable**, which is CLOUD-1051's "a gate declaring no precondition simply
/// cannot be overridden" holding by construction rather than by anyone
/// remembering it.
///
/// Overridability is therefore a CONSUMER decision, declared in their own
/// authority, which is where it belongs under house style §8: whether a
/// repository's own gate has a legitimate break-glass is a question about that
/// repository. The fixture declares one so the end-to-end arm has something to
/// exercise; the negative arm uses a vendored class precisely because none of
/// them can be overridden.
const AUTHORITY: &str = r#"version = 1

[[verdict]]
id = "diff ship early"
gloss = "a branch whose whole diff is comment lines buys a CI matrix that confirms nothing"
class = """
Every changed line is a comment and no test moved, so a full required matrix
would confirm nothing that could differ. Ride the next change these files carry.
"""

[[verdict.route]]
id = "task run first"
kind = "command"
target = "let the next change to these files carry it"

[[verdict.route]]
id = "path admit first"
kind = "override"
precondition = "the prose IS the deliverable and cannot wait for the next change"
"#;

/// A throwaway repository with a real HEAD, so `override request` has one to
/// bind and the store has a state root to derive from.
fn fixture(name: &str) -> PathBuf {
    let root = common::scratch(&format!("admission-{name}"));
    common::write(&root, "batten.toml", AUTHORITY);
    crate::common::init_main(&root);
    crate::common::commit_all(&root, "seed");
    // THE STORE OUTLIVES THE CHECKOUT, and that is the design rather than a
    // leak: an override record is an out-of-tree receipt, so `common::scratch`
    // recreating the tree does not clear it. A case is therefore not isolated by
    // a fresh directory alone — measured, `a_crash_between_issuance_and_
    // consumption_leaves_the_record_consumable` passed on a clean container and
    // read `Spent` on the second run, because the previous run's record for the
    // identical articulation was still there.
    //
    // Clearing it here is what makes each run independent. It is also the only
    // place in this file that reaches into the store as a directory rather than
    // through the module's own API, which is why it is here and not in a case.
    if let Ok(store) =
        admission::store_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
    {
        let _ = std::fs::remove_dir_all(&store);
    }
    root
}

fn answers(reason: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "precondition".to_owned(),
            "the prose is the deliverable".to_owned(),
        ),
        ("lost".to_owned(), reason.to_owned()),
        (
            "rejected-route".to_owned(),
            "task run first: no next change is coming".to_owned(),
        ),
    ])
}

/// A binding for one case.
///
/// `reason` is what distinguishes cases from each other, and it has to: the
/// address is a pure function of the binding, so two cases articulating the
/// identical words would share one record. That is the scheme working — the same
/// reasoning IS the same admission — but it makes cases interfere, which is how
/// `a_crash_between_issuance_and_consumption_leaves_the_record_consumable` first
/// read `Spent`. Every caller below passes a distinct reason.
fn binding(subject: &str, anchor: &str, epoch: &str, reason: &str) -> Binding {
    Binding {
        rule: "diff ship early".to_owned(),
        verdict: "diff ship early".to_owned(),
        subject: subject.to_owned(),
        anchor: batten::admission::Anchor::Call {
            head: anchor.to_owned(),
        },
        epoch: epoch.to_owned(),
        answers: answers(reason),
        prev: None,
        author: "alec@button.is".to_owned(),
    }
}

/// The situation the binding above was minted for.
fn situation<'a>(subject: &'a str, anchor: &'a str, epoch: &'a str) -> Situation<'a> {
    Situation {
        rule: "diff ship early",
        verdict: "diff ship early",
        subject,
        anchor,
        epoch,
    }
}

fn refusal(root: &Path, admission: &str, expected: &Situation<'_>) -> Refused {
    admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        root,
        admission,
        expected,
    )
    .expect("the store answered")
    .expect_err("the presentation was refused")
}

/// CLOUD-1997: the subject a reader copies off the refusal line binds exactly as
/// the refusal does. A receipt refusal prints `verify commit` and binds
/// `verify,commit`; five admissions spent from the line were honoured by
/// nothing until the verbs normalised it. An admission issued under the
/// normalised subject is found by the situation the refusal builds.
#[test]
fn a_subject_copied_from_the_refusal_line_binds_as_the_refusal_does() {
    assert_eq!(
        admission::subject_as_bound("verify commit"),
        "verify,commit"
    );
    assert_eq!(
        admission::subject_as_bound("verify,commit"),
        "verify,commit"
    );
    assert_eq!(admission::subject_as_bound("receipt"), "receipt");
    // A path is bound as itself, never split.
    assert_eq!(
        admission::subject_as_bound("policy/agent-spawn.rego"),
        "policy/agent-spawn.rego"
    );
    // The tree surface matches `finding.path` verbatim, so a path with a space
    // must not be rejoined into a name no finding carries (CLOUD-1826).
    assert_eq!(admission::subject_as_bound("docs/a b.md"), "docs/a b.md");
    let root = fixture("copied-subject");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding(
            &admission::subject_as_bound("verify commit"),
            "head1",
            "epoch1",
            "the verify receipt names a head the rebase replaced",
        ),
    )
    .expect("issued");
    let spent = admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
        &situation("verify,commit", "call:head1", "epoch1"),
    )
    .expect("the store answered");
    assert!(
        spent.is_ok(),
        "the refusal's own subject finds the admission: {spent:?}"
    );
}

#[test]
fn an_admission_bound_to_another_subject_is_refused() {
    // The harvesting case, and the reason the subject is inside the hash rather
    // than beside it: an override earned for one diff must not release another.
    let root = fixture("other-subject");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs,b.rs", "head1", "epoch1", "the notes wait"),
    )
    .expect("issued");
    assert_eq!(
        refusal(&root, &issued, &situation("c.rs", "call:head1", "epoch1")),
        Refused::Unbound
    );
}

#[test]
fn an_admission_bound_to_another_anchor_is_refused() {
    // A branch that keeps committing keeps changing what it is asking to
    // release. Without HEAD in the binding, one articulation would cover every
    // later commit on the branch — which is the standing password again, with a
    // longer name.
    let root = fixture("other-anchor");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait for a head"),
    )
    .expect("issued");
    assert_eq!(
        refusal(&root, &issued, &situation("a.rs", "call:head2", "epoch1")),
        Refused::Unbound
    );
}

#[test]
fn an_admission_does_not_survive_the_config_generation_it_was_taken_under() {
    // THE CLAUSE THAT IS EASY TO LEAVE OUT. The most common honest reason to
    // override is that the gate is wrong — and the fix for a wrong gate is a
    // config change, which mints a new epoch. Binding the epoch means the
    // admission expires exactly when the thing that made it necessary is
    // repaired, rather than outliving it.
    let root = fixture("other-epoch");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait for an epoch"),
    )
    .expect("issued");
    assert_eq!(
        refusal(&root, &issued, &situation("a.rs", "call:head1", "epoch2")),
        Refused::Unbound
    );
}

#[test]
fn a_spent_admission_is_refused_and_the_same_words_reproduce_it() {
    // The two halves of "single-use per SITUATION", and they are one property.
    // Re-articulating with the SAME answers recomputes the SAME address, which is
    // already spent — so the counter a per-session scheme would need does not
    // exist, and overriding the same situation twice costs genuinely different
    // text rather than a second attempt.
    let root = fixture("spent");
    let situation = situation("a.rs", "call:head1", "epoch1");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait"),
    )
    .expect("issued");

    let spent = admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
        &situation,
    )
    .expect("the store answered")
    .expect("the first consume wins");
    assert_eq!(spent.state, State::Spent);

    assert_eq!(refusal(&root, &issued, &situation), Refused::Spent);

    // Re-issuing the identical articulation is idempotent on the address, and
    // does NOT reset the record — that would be the replay this exists to stop.
    let again = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait"),
    )
    .expect("issued");
    assert_eq!(again, issued);
    assert_eq!(refusal(&root, &again, &situation), Refused::Spent);
}

/// A SPEND CROSSES CONTAINERS AS A UNIT-STORE ROW (CLOUD-1544): with the
/// record's file gone, as in a container that pulled only the store's rows,
/// the address still reads spent, and re-issuing it does not mint it fresh.
///
/// Fails by: the spend writing the file alone, or `load` reading the file
/// alone, either of which makes an override spent elsewhere spendable here.
#[test]
fn a_spend_reads_spent_from_its_unit_row_when_the_file_is_gone() {
    let root = fixture("spent-row");
    let situation = situation("a.rs", "call:head1", "epoch1");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the row carries it"),
    )
    .expect("issued");
    admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
        &situation,
    )
    .expect("the store answered")
    .expect("the first consume wins");
    std::fs::remove_file(
        admission::record_path(
            &batten_ambient::host::current().unwrap_or_default(),
            &root,
            &issued,
        )
        .expect("path"),
    )
    .expect("drop");
    assert_eq!(refusal(&root, &issued, &situation), Refused::Spent);
    let again = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the row carries it"),
    )
    .expect("issued");
    assert_eq!(refusal(&root, &again, &situation), Refused::Spent);
}

#[test]
fn genuinely_different_answers_are_a_different_address_and_are_issuable() {
    // The discriminating half of the case above. Without this, a scheme that
    // simply refused every second request for a situation would pass — and
    // re-articulation would be impossible rather than merely expensive.
    let root = fixture("re-articulated");
    let situation = situation("a.rs", "call:head1", "epoch1");
    let first = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait"),
    )
    .expect("issued");
    admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &first,
        &situation,
    )
    .expect("the store answered")
    .expect("spent");

    let second = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the release window closes today"),
    )
    .expect("issued");
    assert_ne!(second, first, "different reasoning is a different address");
    admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &second,
        &situation,
    )
    .expect("the store answered")
    .expect("the fresh articulation is consumable");
}

#[test]
fn a_record_edited_after_issuance_no_longer_recomputes_and_is_refused() {
    // THE SELF-VERIFICATION CLAUSE, and the reason the corpus is evidence rather
    // than a log. Under a random bearer token this edit is undetectable: the
    // token still matches the record it is filed under, because the token never
    // depended on the record's contents.
    let root = fixture("tampered");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait, edited later"),
    )
    .expect("issued");

    let path = admission::record_path(
        &batten_ambient::host::current().unwrap_or_default(),
        &root,
        &issued,
    )
    .expect("record path");
    let mut record: Record =
        batten_facts::json::from_slice(&batten::fsio::stream::source_bytes(&path).expect("read"))
            .expect("parse");
    record
        .binding
        .answers
        .insert("lost".to_owned(), "actually nothing".to_owned());
    assert!(!record.recomputes(), "the edit broke the address");
    std::fs::write(
        &path,
        batten_facts::json::to_vec_pretty(&record).expect("serialize"),
    )
    .expect("write");

    assert_eq!(
        refusal(&root, &issued, &situation("a.rs", "call:head1", "epoch1")),
        Refused::Tampered
    );
}

#[test]
fn a_cycle_cannot_be_constructed_without_breaking_an_address() {
    // WHAT THIS CASE MEASURED, and it is stronger than what it set out to assert.
    //
    // It was written as "a cycling `prev` chain is refused", and it does not
    // reach the chain predicate at all — because **a cycle is unconstructible
    // under content addressing**. To make two records name each other, each
    // address must be computed over a binding that already carries the other's
    // address, and neither exists until the other does. The only way to write
    // the pair is to compute both addresses first and then edit `prev` in — which
    // is precisely the edit `recomputes` catches, one clause earlier.
    //
    // So the honest statement is: the forger cannot reach `ChainBroken`, because
    // they are stopped at `Tampered` while still holding a well-formed pair. The
    // `ChainBroken` arm is not dead — its live case is the sibling below, a link
    // that resolves to nothing — but it is not what a cycle produces, and a case
    // asserting otherwise would have been describing a defence that never fires.
    let root = fixture("cycle");
    let mut left = binding("a.rs", "head1", "epoch1", "first");
    let mut right = binding("a.rs", "head1", "epoch1", "second");
    let left_id = admission::address(&left);
    let right_id = admission::address(&right);
    left.prev = Some(right_id.clone());
    right.prev = Some(left_id.clone());
    // Neither address survives that edit, which is the finding.
    assert_ne!(admission::address(&left), left_id);
    assert_ne!(admission::address(&right), right_id);

    for (id, forged) in [(&left_id, &left), (&right_id, &right)] {
        let record = Record {
            statement_type: "https://in-toto.io/Statement/v1".to_owned(),
            predicate_type: admission::PREDICATE_TYPE.to_owned(),
            admission: id.clone(),
            binding: forged.clone(),
            state: State::Issued,
        };
        let path = admission::record_path(
            &batten_ambient::host::current().unwrap_or_default(),
            &root,
            id,
        )
        .expect("record path");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("store dir");
        std::fs::write(
            &path,
            batten_facts::json::to_vec_pretty(&record).expect("serialize"),
        )
        .expect("write");
    }

    let situation = Situation {
        rule: "diff ship early",
        verdict: "diff ship early",
        subject: "a.rs",
        anchor: "call:head1",
        epoch: "epoch1",
    };
    assert_eq!(
        refusal(&root, &left_id, &situation),
        Refused::Tampered,
        "the forger is stopped before the chain is ever walked"
    );
}

#[test]
fn a_prev_that_resolves_to_nothing_is_refused_rather_than_treated_as_a_terminus() {
    // A chain that ends by pointing at nothing is indistinguishable from one
    // somebody deleted the middle of, and reading it as a terminus would make
    // deletion the way to launder a history.
    let root = fixture("broken-link");
    let mut orphan = binding("a.rs", "head1", "epoch1", "first");
    orphan.prev = Some("0".repeat(64));
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        orphan,
    )
    .expect("issued");
    assert_eq!(
        refusal(&root, &issued, &situation("a.rs", "call:head1", "epoch1")),
        Refused::ChainBroken
    );
}

#[test]
fn an_unknown_admission_is_refused_rather_than_minted_on_presentation() {
    // The address is not the authority. Presenting a well-formed one the store
    // has never seen must refuse — otherwise anyone who can compute a hash holds
    // the bypass, which is the property this whole row exists to remove.
    let root = fixture("unknown");
    let computed = admission::address(&binding("a.rs", "head1", "epoch1", "never issued"));
    assert_eq!(
        refusal(&root, &computed, &situation("a.rs", "call:head1", "epoch1")),
        Refused::Unknown
    );
}

#[test]
fn two_concurrent_consumes_resolve_to_exactly_one_winner() {
    // The compare-and-set, under the lock this row introduced — `receipt.rs`
    // carried none. Threads rather than a fabricated interleaving, because the
    // claim is about the LOCK and a fabricated one would test the code around it.
    //
    // The loser is a policy refusal (`Spent`), never an internal error: a caller
    // that lost a race has been told something true about the record, and
    // reporting a fault would send them looking for a broken store.
    let root = fixture("concurrent");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait, raced"),
    )
    .expect("issued");

    // EIGHT CONSUMERS AT ONCE, one worker each, so all eight race the same
    // compare-and-set.
    let racers = [(); 8];
    let outcomes: Vec<Result<Record, Refused>> =
        batten_ambient::thread::fan_out(&racers, racers.len(), &|()| {
            admission::consume(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::files::Disk,
                &root,
                &issued,
                &Situation {
                    rule: "diff ship early",
                    verdict: "diff ship early",
                    subject: "a.rs",
                    anchor: "call:head1",
                    epoch: "epoch1",
                },
            )
            .expect("the store answered")
        })
        .into_iter()
        .map(|outcome| outcome.expect("the consumer finished"))
        .collect();

    assert_eq!(
        outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
        1,
        "exactly one consumer wins the compare-and-set"
    );
    for outcome in &outcomes {
        if let Err(refused) = outcome {
            assert_eq!(*refused, Refused::Spent, "a loser is a policy refusal");
        }
    }
}

#[test]
fn a_crash_between_issuance_and_consumption_leaves_the_record_consumable() {
    // There is no intermediate state to recover FROM: the state lives in one
    // record replaced by one atomic rename, so the only two things a crash can
    // leave are "issued" and "spent". This is the first of those, and a store
    // reopened from scratch is exactly what a crashed process leaves behind.
    let root = fixture("crash");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the notes wait, interrupted"),
    )
    .expect("issued");
    // Nothing else happens — the "crash" is the absence of a consume — and a
    // fresh read of the store finds the record where it was.
    let record = admission::load(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
    )
    .expect("the record survived");
    assert_eq!(record.state, State::Issued);
    admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
        &situation("a.rs", "call:head1", "epoch1"),
    )
    .expect("the store answered")
    .expect("still consumable after the crash");
}

// ---------------------------------------------------------------------------
// The verb, over the compiled binary.
// ---------------------------------------------------------------------------

#[test]
fn an_unanswered_question_yields_no_admission_and_prints_what_to_answer() {
    // The two-step, and it is one case because it is one property: the questions
    // are what a caller has not yet answered. Exit 1 rather than 2 — this is a
    // statement about the request, not a policy verdict.
    let root = fixture("unanswered");
    let output = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "a.rs",
        ],
        "",
    );
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        output.status.code(),
        Some(batten::exit::ExitCode::Usage.code()),
        "an unanswered request is a usage error: {stderr}"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).trim().is_empty(),
        "and nothing was issued on the data channel"
    );
    assert!(
        stderr.contains("precondition") && stderr.contains("lost"),
        "the declared questions are re-presented: {stderr}"
    );
    assert!(
        stderr.contains("This class declares task run first. Name the one you rejected"),
        "the declined routes are the non-override ones, re-presented: {stderr}"
    );
}

/// The head of a `(rule, subject)` chain is the record no other names as its
/// `prev`, and a chain of another rule or subject is not this one.
#[test]
fn the_chain_head_is_the_record_nothing_names_as_prev() {
    let root = fixture("chain-head");
    let first = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "the first link"),
    )
    .expect("issued");
    let mut later = binding("a.rs", "head1", "epoch1", "the second link");
    later.prev = Some(first.clone());
    let second = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        later,
    )
    .expect("issued");
    admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("b.rs", "head1", "epoch1", "another subject"),
    )
    .expect("issued");
    let store = admission::store_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
        .expect("the store resolves");
    std::fs::write(store.join("notes.txt"), "not a record").expect("write");

    let head = |rule: &str, subject: &str| {
        admission::chain_head(
            &batten_ambient::host::current().unwrap_or_default(),
            &batten::fsio::files::Disk,
            &root,
            rule,
            subject,
        )
        .expect("the store answered")
    };
    assert_eq!(head("diff ship early", "a.rs"), Some(second));
    assert_eq!(head("diff ship early", "nobody.rs"), None);
    assert_eq!(head("another rule", "a.rs"), None);
}

/// A spent block admits exactly the situation it binds: any one of the five
/// terms differing admits nothing.
#[test]
fn a_block_admits_only_the_situation_all_five_terms_name() {
    let root = fixture("block-terms");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "head1", "epoch1", "every term binds the block"),
    )
    .expect("issued");
    admission::consume(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
        &situation("a.rs", "call:head1", "epoch1"),
    )
    .expect("the store answered")
    .expect("spent");
    let block = admission::block(
        &admission::load(
            &batten_ambient::host::current().unwrap_or_default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &root,
            &issued,
        )
        .expect("the spent record"),
    );
    let terms = [
        "diff ship early",
        "diff ship early",
        "a.rs",
        "call:head1",
        "epoch1",
    ];
    let admits = |t: [&str; 5]| admission::admitted_by_block(&block, t[0], t[1], t[2], t[3], t[4]);
    assert_eq!(admits(terms), Some(issued));
    for at in 0..terms.len() {
        let mut other = terms;
        other[at] = "something else";
        assert_eq!(admits(other), None, "term {at} differs");
    }
}

/// AN ISSUED ADMISSION NAMES THE SPEND IT STILL NEEDS (CLOUD-2078).
///
/// Only a spent record admits, and no refusal line says `spend`: measured, a
/// request answered in full left the gate refusing with nothing saying why. The
/// address stays alone on stdout; the route rides stderr.
#[test]
fn an_issued_admission_names_the_spend_it_still_needs() {
    let root = fixture("issued-names-spend");
    let output = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "a.rs",
        ],
        "precondition=x\nlost=y\nrejected-route=z\n",
    );
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(output.status.code(), Some(0), "issued: {stderr}");
    assert_eq!(stdout.len(), 64, "the address alone on stdout: {stdout}");
    assert!(
        stderr.contains(&format!("run batten override spend --admission {stdout}"))
            && stderr.contains("--subject 'a.rs'"),
        "the spend that makes it admit is named with its terms: {stderr}"
    );
}

#[test]
fn a_class_declaring_no_override_route_cannot_be_overridden() {
    // The right default, and it composes with `verdict::validate`'s refusal of a
    // class whose ONLY route is an override: a class either offers a real way out
    // and may additionally be overridden, or it offers a real way out and may
    // not. `spawn run refused` is the second kind.
    let root = fixture("no-override-route");
    let output = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "check",
            "--verdict",
            "spawn run refused",
            "--subject",
            "a.rs",
        ],
        "precondition=x\nlost=y\nrejected-route=z\n",
    );
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        output.status.code(),
        Some(batten::exit::ExitCode::Usage.code()),
        "a class with no override route refuses the request: {stderr}"
    );
    assert!(
        stderr.contains("declares no `override` route"),
        "and says which clause: {stderr}"
    );
}

#[test]
fn an_undeclared_class_is_refused_naming_the_registry_size() {
    // Pointer-shaped, and deliberately not a listing: the whole registry on
    // stderr would be the payload this surface's own row is careful about.
    let root = fixture("unknown-class");
    let output = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "diff ship early",
            "--verdict",
            "no such class",
            "--subject",
            "a.rs",
        ],
        "precondition=x\nlost=y\nrejected-route=z\n",
    );
    assert_eq!(
        output.status.code(),
        Some(batten::exit::ExitCode::Usage.code())
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("class(es)"),
        "the answer is a count, not the table"
    );
}

#[test]
fn a_correctly_answered_override_completes_end_to_end() {
    // THE ANTI-VACUITY ARM (CLOUD-418). Every case above is a refusal, and a
    // mechanism that refused everything would satisfy all of them. This is the
    // legitimate break-glass, demonstrated end to end over the binary: three
    // answers in, one admission out, and the record in the store consumable
    // exactly once against the situation it names.
    let root = fixture("end-to-end");
    let output = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "a.rs,b.rs",
        ],
        "precondition=the prose IS the deliverable — this branch is the release notes\n\
         lost=the notes miss the release window and ship describing the previous version\n\
         rejected-route=task run first assumes a next change to these files, and there is none queued\n",
    );
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        output.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "a fully answered request issues: {stderr}"
    );
    let issued = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert_eq!(issued.len(), 64, "one hex address on stdout: {issued:?}");
    assert!(
        issued.chars().all(|c| c.is_ascii_hexdigit()),
        "and nothing else: {issued:?}"
    );

    let record = admission::load(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        &issued,
    )
    .expect("the store holds it");
    assert_eq!(record.state, State::Issued);
    assert!(record.recomputes(), "and it verifies against its own key");
    assert_eq!(record.binding.subject, "a.rs,b.rs");
    assert_eq!(record.binding.verdict, "diff ship early");
    assert_eq!(
        record.binding.answers.len(),
        3,
        "all three declared answers are in the record, which is where the reasoning lives"
    );
}

// ─── THE VERDICT TERM (CLOUD-1051) ───────────────────────────────────────────

#[test]
fn an_admission_for_one_class_is_not_presentable_against_another() {
    // THE ONE BINDING TERM THE CASES ABOVE LEAVE OPEN. Subject, anchor and epoch
    // each have their own case; the class did not, and it is the term that makes
    // `verdict` a required flag rather than something derived from the rule —
    // one rule can refuse under more than one class, and an override earned for
    // one of them must not release the other.
    let root = fixture("other-class");
    let issued = admission::issue(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &root,
        binding("a.rs", "HEAD1", "E1", "the class term"),
    )
    .expect("the admission issues");

    let elsewhere = Situation {
        verdict: "shell edit refused",
        ..situation("a.rs", "HEAD1", "E1")
    };
    assert_eq!(
        refusal(&root, &issued, &elsewhere),
        Refused::Unbound,
        "a different class is a different situation"
    );
}

// ─── THE VERB (CLOUD-1051) ───────────────────────────────────────────────────
//
// The cases above prove the MECHANISM. These three prove the surface, which is
// what the row's "no gate honours a bare env var" acceptance actually rests on:
// a gate calls this verb and reads its exit code, so the codes are the contract.

/// Issue an admission through the verb, and hand back the address it printed.
fn issued_through_the_verb(root: &Path, subject: &str) -> String {
    let output = common::run_with_stdin(
        root,
        &[
            "override",
            "request",
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            subject,
        ],
        // The three ids the class's own `override.precondition` generates. A
        // request answering fewer is exit 1 and issues nothing, which is what
        // `an_unanswered_question_yields_no_admission_and_prints_what_to_answer`
        // asserts — so the helper answers all of them and the cases below are
        // about the SPEND rather than about the request.
        "precondition=the prose IS the deliverable — this branch is the release notes\n\
         lost=the notes miss the release window and ship describing the previous version\n\
         rejected-route=task run first assumes a next change to these files, and there is none queued\n",
    );
    assert_eq!(output.status.code(), Some(0), "the request succeeds");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn the_verb_spends_a_legitimate_admission_and_reports_it() {
    // ANTI-VACUITY FOR THE SURFACE. Every refusal below is only meaningful if
    // this completes — and it is the loop a gate's task actually walks: refuse,
    // request, answer, spend, proceed.
    let root = fixture("verb-happy");
    let admission = issued_through_the_verb(&root, "a.rs");

    let output = common::run(
        &root,
        &[
            "override",
            "spend",
            "--admission",
            &admission,
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "a.rs",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "a bound admission spends");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // The pointer line is FIRST and unchanged, which is what keeps a caller that
    // parses one line working across this change.
    let first = stdout.lines().next().unwrap_or_default();
    assert!(
        first.contains("diff ship early") && first.contains("spent"),
        "the class and the outcome, on line one: {stdout:?}"
    );
    // THIS ASSERTION IS INVERTED, AND IT IS THE CHANGE RATHER THAN COLLATERAL
    // (CLOUD-1278). It read `!stdout.contains("deliverable")` under the comment
    // "POINTER, NEVER THE ANSWERS (rule 4) … a verb that echoed it would republish
    // it on every gate run", and that reading of rule 4 was wrong in a way that
    // cost the mechanism its entire product.
    //
    // Rule 4 stops a gate republishing REPOSITORY CONTENT — a secret it scanned,
    // a file it read, a subject line somebody typed. An articulation is none of
    // those: it is the caller's own words, composed to be read by a reviewer, and
    // `admission.rs`'s header says an address "authorizes nothing on its own" so a
    // record is "safe to print, log, quote in a commit and leave in a transcript".
    // `refusal.rs` already calls this "rule 4's deliberate inversion".
    //
    // Under the old assertion the reasoning existed only in a store scoped to the
    // machine that minted it — a container the platform reclaims here — so nobody
    // could ever read what an override had bought. The forcing function was a toll
    // with no audit trail, which is the opposite of why it was built.
    assert!(
        stdout.contains("deliverable"),
        "the answers ARE the product: spend prints the block a caller pastes into \
         the commit message, or the articulation dies with the container: {stdout:?}"
    );
    // And the block it prints must be one the offline checker accepts, or `spend`
    // is handing the caller something `commit check` will then refuse.
    let block = batten::admission::blocks(&stdout);
    assert_eq!(block.len(), 1, "exactly one block: {stdout:?}");
    assert!(
        block[0].recomputes(),
        "the printed block verifies with no store access: {stdout:?}"
    );
    assert_eq!(
        block[0].claimed, admission,
        "it names the address just spent"
    );
}

#[test]
fn the_verb_refuses_a_replay_with_the_policy_code() {
    // Exit 2 rather than 1, and that is §7 rather than a choice here: a refusal
    // to release is a policy verdict, and `2` means that on every verb.
    let root = fixture("verb-replay");
    let admission = issued_through_the_verb(&root, "a.rs");
    let args = [
        "override",
        "spend",
        "--admission",
        admission.as_str(),
        "--rule",
        "diff ship early",
        "--verdict",
        "diff ship early",
        "--subject",
        "a.rs",
    ];
    assert_eq!(
        common::run(&root, &args).status.code(),
        Some(0),
        "the first spend succeeds"
    );

    let replay = common::run(&root, &args);
    assert_eq!(
        replay.status.code(),
        Some(2),
        "a replay is a policy refusal"
    );
    assert!(
        String::from_utf8_lossy(&replay.stderr).contains("spent"),
        "and it says which arm refused"
    );
}

#[test]
fn the_verb_refuses_an_admission_presented_for_another_subject() {
    // THE SITUATION IS RE-STATED, NOT REMEMBERED, and this is what makes that
    // load-bearing: if the verb read the subject out of the record instead of
    // comparing the one it was given, every spend would be self-consistent by
    // construction and the binding would be decorative.
    let root = fixture("verb-elsewhere");
    let admission = issued_through_the_verb(&root, "a.rs");

    let output = common::run(
        &root,
        &[
            "override",
            "spend",
            "--admission",
            &admission,
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "b.rs",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(2),
        "an admission earned for one subject releases no other"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unbound"),
        "and names the arm"
    );
}

// ─── THE ADMISSION MUST ACTUALLY ADMIT (CLOUD-1120) ──────────────────────────
//
// Every case above proves the record's own protocol: it binds one situation, it
// is spendable once, it cannot be edited or moved. None of them runs `check`,
// and that turned out to be the whole gap — `admission::` was reached only by
// the two `override` verbs, so a record could be articulated, bound and spent
// while the gate that refused went on refusing. Measured on this repository: a
// `spent` record whose rule, class, subject and HEAD all equalled the refusal's,
// against a class declaring four routes of which none was reachable.
//
// `prose_only.rs` conserves "the override admits the branch and records which
// one it admitted" onto this file. The recording half was held here; the
// ADMITTING half was not held anywhere, which is why the gap survived a ledger
// built to catch exactly that. These cases are the missing half.

/// A consumer authority whose one policy row always refuses, so a `check` has a
/// finding with a declared class for an admission to bind to.
///
/// Registry equality runs in both directions, so this table declares exactly the
/// one token the module raises and no more.
const ADMITS: &str = r#"version = 1

[[rule]]
id = "always-refuses"
kind = "policy"
scope = "tree"
bundle = "policy-admits/"
severity = "deny"

# A SECOND ROW UNDER A SECOND SCOPE, and the subject deliberately names a file
# the tree rule also refuses. That collision is what
# `a_mint_for_a_mediated_rule_anchors_the_call_not_a_tree_finding` measures.
#
# KEYED, so it is not a PLAIN shape row: a plain one only ever raises `call name
# refused`, and `override request` refuses a subject it could never bind under
# any other class (CLOUD-1806). A keyed row's refusal is not listable from the
# row, so this mint is still issued — which is all these cases need of it.
[[rule]]
id = "mediated-refuses"
kind = "shape"
scope = "mediated_call"
severity = "deny"
pattern = "never-matches-anything"
requires_key = 'NEVER-[0-9]+'
base = "origin/main"
reason = "the fixture's mediated row; it exists to be minted against, never to fire"

[[verdict]]
id = "always probe probe"
gloss = "the fixture's row refuses unconditionally"
class = "A fixture predicate that always fires, so a case has a finding to admit."

[[verdict.route]]
id = "admits fix probe"
kind = "command"
target = "change the thing the fixture refuses"

[[verdict.route]]
id = "override admits probe"
kind = "override"
precondition = "the refusal is the fixture's point and there is nothing to fix"
"#;

/// Unconditional, so the case is about the admission rather than about whether
/// the predicate fired.
const ALWAYS: &str = r#"
package batten.admits

import rego.v1

rules contains "always-refuses"

violation contains {
	"rule": "always-refuses",
	"verdict": "always probe probe",
	"subjects": [{"path": "a.rs"}],
}
"#;

/// Both files, so a case can spend against one finding and watch the other
/// survive (CLOUD-1551).
///
/// The harvesting property needs TWO findings to be about anything. Asserting it
/// against a subject with no finding at all measures the fallback instead, which
/// is the arm CLOUD-1551 removed.
const BOTH: &str = r#"
package batten.admits

import rego.v1

rules contains "always-refuses"

violation contains {
	"rule": "always-refuses",
	"verdict": "always probe probe",
	"subjects": [{"path": path}],
} if {
	some path in ["a.rs", "b.rs"]
}
"#;

/// Conditioned on the tree, so a fixture decides whether the rule fires at all.
///
/// That is the discriminator the zero arm splits on (CLOUD-1551): the same rule
/// and the same subject, differing only in whether there was a finding to
/// address. An unconditional module cannot express the fail-open half.
const CONDITIONAL: &str = r#"
package batten.admits

import rego.v1

rules contains "always-refuses"

violation contains {
	"rule": "always-refuses",
	"verdict": "always probe probe",
	"subjects": [{"path": "a.rs"}],
} if {
	"a.rs" in input.tree.tracked
}
"#;

/// [`admits_fixture`]'s body with the module and the tracked files chosen by the
/// caller — the two axes CLOUD-1551's cases vary, and a third near-copy of this
/// builder is what naming them buys out.
fn admits_fixture_of(name: &str, module: &str, files: &[&str]) -> PathBuf {
    let root = common::scratch(&format!("admits-{name}"));
    common::write(&root, "batten.toml", ADMITS);
    common::write(&root, "policy-admits/gate.rego", module);
    for file in files {
        common::write(&root, file, "fn main() {}\n");
    }
    crate::common::init_main(&root);
    crate::common::commit_all(&root, "seed");
    // The store outlives the checkout, for `fixture`'s reason.
    if let Ok(store) =
        admission::store_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
    {
        let _ = std::fs::remove_dir_all(&store);
    }
    root
}

fn admits_fixture(name: &str) -> PathBuf {
    admits_fixture_of(name, ALWAYS, &["a.rs", "b.rs"])
}

/// How many records the store holds, which is `0` for a mint that refused.
///
/// An absent directory and an empty one are the same answer here: the fixture
/// removes the store at setup, so either means nothing was written.
fn records_in(root: &Path) -> usize {
    admission::store_dir(&batten_ambient::host::current().unwrap_or_default(), root)
        .ok()
        .and_then(|store| std::fs::read_dir(store).ok())
        .map_or(0, |entries| entries.filter_map(Result::ok).count())
}

/// Mint and spend one admission for `subject`, through the verbs a human uses.
fn spend_for(root: &Path, subject: &str, reason: &str) -> String {
    let issued = common::run_with_stdin(
        root,
        &[
            "override",
            "request",
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            subject,
        ],
        &format!(
            "precondition=the refusal is the fixture's point\nlost={reason}\n\
             rejected-route=admits fix probe has nothing to change\n"
        ),
    );
    let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
    assert_eq!(address.len(), 64, "an address was issued: {address:?}");
    let spent = common::run(
        root,
        &[
            "override",
            "spend",
            "--admission",
            &address,
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            subject,
        ],
    );
    assert_eq!(
        spent.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "the admission spends: {}",
        common::stderr(&spent)
    );
    address
}

#[test]
fn a_spent_admission_admits_the_finding_it_was_issued_for() {
    // THE CASE THE LEDGER CLAIMED AND NOTHING HELD. Against the binary as it
    // stood, this reddens: the record was spent and `check` still exited 2.
    let root = admits_fixture("happy");
    let before = common::run(&root, &["check"]);
    assert_eq!(
        before.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "the fixture row refuses before any admission: {}",
        common::stderr(&before)
    );

    let address = spend_for(
        &root,
        "a.rs",
        "the fixture would have nothing to demonstrate",
    );

    let after = common::run(&root, &["check"]);
    assert_eq!(
        after.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "a spent admission admits it: {}",
        common::stderr(&after)
    );
    // AND THE SUPPRESSION IS OBSERVABLE. A silent one is the bypass variable
    // again — the whole argument for a record is that an override is traceable
    // to the reasoning that bought it.
    let reported = common::stderr(&after);
    assert!(
        reported.contains("admitted a.rs") && reported.contains(&address),
        "the run names what it admitted and which record did it: {reported}"
    );
}

/// [`spend_for`], keeping the `Admits:` block `override spend` printed — the
/// copy that rides in a commit message, which CLOUD-1674's cases are about.
fn spend_block_for(root: &Path, subject: &str, reason: &str) -> (String, String) {
    let address = spend_for(root, subject, reason);
    // The block `spend` printed, rendered from the record it left rather than
    // scraped off stdout: same bytes, one renderer.
    let record = admission::load(
        &batten_ambient::host::current().unwrap_or_default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        root,
        &address,
    )
    .expect("the spent record is in the store");
    (address, admission::block(&record))
}

/// Delete the store, so anything admitted afterwards was read from the tree.
fn forget_store(root: &Path) {
    let store = admission::store_dir(&batten_ambient::host::current().unwrap_or_default(), root)
        .expect("the store resolves");
    let _ = std::fs::remove_dir_all(&store);
    assert!(!store.exists(), "the store is gone: {}", store.display());
}

#[test]
fn a_spent_block_in_the_head_commit_admits_with_no_store() {
    // CLOUD-1674. The store is the spending host's and nowhere else, so a runner
    // reading the same commit found no record and raised the finding the author
    // had already overridden — measured on PR #892: `verify` admitted locally,
    // CI's `batten-check` refused the same finding on the same commit. The block
    // `override spend` prints was already self-verifying (CLOUD-1278) and had no
    // reader on the tree surface. This is that reader.
    let root = admits_fixture("block-head");
    let (address, block) = spend_block_for(&root, "a.rs", "the block must travel");
    forget_store(&root);

    // With the store gone and the block nowhere, the finding is back: this is
    // the runner's situation before the change, and the arm that proves the
    // admission below comes from the message rather than from residue.
    let bare = common::run(&root, &["check"]);
    assert_eq!(
        bare.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "no store and no block refuses: {}",
        common::stderr(&bare)
    );

    common::git_in(
        &root,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &format!("carry\n\n{block}"),
        ],
    );
    let admitted = common::run(&root, &["check"]);
    assert_eq!(
        admitted.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "the block in HEAD's message admits with no store: {}",
        common::stderr(&admitted)
    );
    let reported = common::stderr(&admitted);
    assert!(
        reported.contains("admitted a.rs") && reported.contains(&address),
        "the run names what it admitted and which record did it: {reported}"
    );
}

/// Put `root` on a forge-shaped merge ref: HEAD is a merge commit carrying
/// `message`, and its SECOND parent is a commit whose message is `carried`.
///
/// What `actions/checkout` hands a runner on a `pull_request` event, reduced to
/// the two properties that decide this: the checked-out commit is synthesised by
/// the forge, so its message is never an author's, and the branch head is its
/// second parent. `ci.yml:252` already records that this is what CI checks out.
fn merge_ref_over(root: &Path, carried: &str, message: &str) {
    let base = crate::common::head(root);
    crate::common::branch_here(root, "pr");
    common::git_in(root, &["commit", "-q", "--allow-empty", "-m", carried]);
    common::git_in(root, &["checkout", "-q", &base]);
    common::git_in(root, &["merge", "-q", "--no-ff", "-m", message, "pr"]);
}

#[test]
fn a_spent_block_on_a_merge_refs_second_parent_admits() {
    // CLOUD-1674's OWN SURFACE, which its fix did not reach. The block arm above
    // reads HEAD, on the premise that HEAD is the commit carrying the admitted
    // change. On the runner it is not: `actions/checkout` checks out the pull
    // request's MERGE REF, so HEAD is a commit the forge synthesised whose
    // message is `Merge <head> into <base>` and which structurally cannot carry
    // a block. Measured on #984 — `batten-check` admitted the spend locally and
    // refused the identical commit in CI, which is the exact asymmetry the block
    // was introduced to end.
    let root = admits_fixture("block-merge-ref");
    let (address, block) = spend_block_for(&root, "a.rs", "the block must survive the merge ref");
    forget_store(&root);

    merge_ref_over(
        &root,
        &format!("carry\n\n{block}"),
        "Merge deadbeef into cafef00d",
    );

    // The merge commit's OWN message carries nothing — if this arm ever passes
    // because the block leaked into HEAD's message, the case is testing the arm
    // above instead of this one.
    let head = common::git_in(&root, &["log", "-1", "--format=%B"]);
    assert!(
        !head.contains("Admits:"),
        "the merge commit must carry no block, or this case proves nothing: {head}"
    );

    let admitted = common::run(&root, &["check"]);
    assert_eq!(
        admitted.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "the block on the merge ref's second parent admits: {}",
        common::stderr(&admitted)
    );
    let reported = common::stderr(&admitted);
    assert!(
        reported.contains("admitted a.rs") && reported.contains(&address),
        "the run names what it admitted and which record did it: {reported}"
    );
}

#[test]
fn a_merge_ref_whose_second_parent_carries_no_block_still_refuses() {
    // THE ANTI-VACUITY ARM, and it is the load-bearing one: reading `HEAD^2` at
    // all is only sound while it admits what that commit actually carries. A
    // second parent with no block must leave the finding exactly where the store
    // and the HEAD arm already left it — otherwise "look one commit further"
    // has become "stop asking".
    let root = admits_fixture("block-merge-ref-empty");
    let (_, _) = spend_block_for(&root, "a.rs", "spent, then left off the commit");
    forget_store(&root);

    merge_ref_over(
        &root,
        "carry, with no block",
        "Merge deadbeef into cafef00d",
    );

    let refused = common::run(&root, &["check"]);
    assert_eq!(
        refused.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "neither HEAD nor its second parent carries a block, so the finding stands: {}",
        common::stderr(&refused)
    );
}

#[test]
fn a_tampered_block_in_the_head_commit_admits_nothing() {
    // THE TAMPER CHECK the store arm gets for free by owning its records, paid
    // here by recomputation: an answer edited after the spend no longer hashes
    // to the address the block claims, and a block that does not recompute is
    // not evidence of anything.
    let root = admits_fixture("block-tampered");
    let (_, block) = spend_block_for(&root, "a.rs", "the words that were spent");
    forget_store(&root);
    let tampered = block.replace(
        "the words that were spent",
        "different words nobody articulated",
    );
    assert_ne!(tampered, block, "the edit reached an answer");

    common::git_in(
        &root,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &format!("carry\n\n{tampered}"),
        ],
    );
    let refused = common::run(&root, &["check"]);
    assert_eq!(
        refused.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "a block whose address no longer recomputes admits nothing: {}",
        common::stderr(&refused)
    );
    assert!(
        !common::stderr(&refused).contains("admitted"),
        "nothing was admitted: {}",
        common::stderr(&refused)
    );
}

#[test]
fn a_block_on_the_parent_commit_admits_nothing() {
    // HEAD ONLY. An admission rides the commit that carries the admitted change
    // and `land` replays exactly that commit; a walk over a range would let an
    // old block admit a later finding that happens to share its fingerprint.
    let root = admits_fixture("block-parent");
    let (_, block) = spend_block_for(&root, "a.rs", "this block is one commit too old");
    forget_store(&root);
    common::git_in(
        &root,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &format!("carry\n\n{block}"),
        ],
    );
    common::git_in(
        &root,
        &["commit", "-q", "--allow-empty", "-m", "a later commit"],
    );
    let refused = common::run(&root, &["check"]);
    assert_eq!(
        refused.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "a block on the parent is not HEAD's: {}",
        common::stderr(&refused)
    );
}

#[test]
fn an_issued_admission_that_was_never_spent_admits_nothing() {
    // THE ECONOMY. Articulating costs thinking; spending is the act. A mint that
    // suppressed on its own would restore the bypass variable it replaced —
    // read the refusal, type three sentences, never spend, never be refused.
    let root = admits_fixture("unspent");
    let issued = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "a.rs",
        ],
        "precondition=the refusal is the fixture's point\n\
         lost=nothing, which is the point of this case\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    assert_eq!(
        issued.status.code(),
        Some(batten::exit::ExitCode::Success.code())
    );

    let after = common::run(&root, &["check"]);
    assert_eq!(
        after.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "an unspent admission suppresses nothing: {}",
        common::stderr(&after)
    );
}

#[test]
fn an_admission_for_another_subject_admits_nothing() {
    // The harvesting case at the suppression surface: one legitimate override
    // must not clear every finding the same rule raises.
    //
    // REWRITTEN OVER TWO FINDINGS (CLOUD-1551). It used to mint for `b.rs`
    // against a module that only refuses `a.rs`, and its own comment said what
    // it was really measuring: "a mint for `b.rs` resolves no finding at all,
    // falling back to a `Call` anchor the tree path cannot match". That is the
    // silent arm this row removed, so the case was asserting the defect. The
    // property it exists for needs a second finding to be about anything at
    // all — spend against one of two, and the other must survive.
    //
    // Editing `a.rs` is deliberately NOT expected to expire an admission over
    // it: a scope finding's identity carries no content, which is the identity
    // the findings store already dedups by rather than a weaker one chosen here.
    let root = admits_fixture_of("other-subject", BOTH, &["a.rs", "b.rs"]);
    let address = spend_for(&root, "a.rs", "this case is about the subject term");

    let after = common::run(&root, &["check"]);
    assert_eq!(
        after.status.code(),
        Some(batten::exit::ExitCode::Violation.code()),
        "the finding on b.rs is untouched by an admission for a.rs: {}",
        common::stderr(&after)
    );
    // AND THE RIGHT ONE MOVED. Without this the case passes over a run that
    // admitted nothing at all, which is the vacuous reading of "still refuses".
    let reported = common::stderr(&after);
    assert!(
        reported.contains("admitted a.rs") && reported.contains(&address),
        "the admission spent on a.rs did clear a.rs: {reported}"
    );
    assert!(
        !reported.contains("admitted b.rs"),
        "and it did not reach b.rs: {reported}"
    );
}

#[test]
fn a_mint_addressing_no_finding_of_a_rule_that_fired_refuses_rather_than_binding_the_call() {
    // CLOUD-1551, and the arm the ambiguity arm was already defended against.
    //
    // `always-refuses` names `a.rs` and nothing else, so a mint for `b.rs`
    // matches no finding. Binding `call:<head>` there is a silent no-op:
    // `apply_admissions` looks up a `Finding` anchor, so the caller answers
    // three questions, spends the address, and suppresses nothing. Measured
    // 2026-09-06 — nine admissions issued and spent, eight findings unmoved.
    //
    // Fails by: against the binary as it stood, `override request` exits 0, the
    // record is written with a `call:` anchor, and nothing says so.
    let root = admits_fixture("addresses-nothing");
    let refused = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "b.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=nothing\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    assert_eq!(
        refused.status.code(),
        Some(batten::exit::ExitCode::Usage.code()),
        "a subject addressing none of what the rule produced refuses: {}",
        common::stderr(&refused)
    );
    // THE REFUSAL NAMES THE FIX (CLOUD-122), because the cause is a spelling
    // more often than not and the caller cannot see the finding's own pointer
    // from here.
    let said = common::stderr(&refused);
    assert!(
        said.contains("a.rs"),
        "it names the subject the scan did see: {said}"
    );
    // AND NOTHING WAS MINTED. A refusal that still wrote the record would leave
    // a spendable address behind, which is the no-op with an extra step.
    assert_eq!(
        records_in(&root),
        0,
        "a refused mint writes no record: {said}"
    );
}

/// Two findings over ONE path, told apart only by a second subject — the shape
/// `filed-here` raises when two rows name the same file (CLOUD-2126).
const TWINS: &str = r#"
package batten.admits

import rego.v1

rules contains "always-refuses"

violation contains {
	"rule": "always-refuses",
	"verdict": "always probe probe",
	"subjects": [{"path": "a.rs"}, {"artifact": row}],
} if {
	some row in ["ROW-1", "ROW-2"]
}
"#;

/// Request an admission for `subject`; return the run.
fn request_for(root: &Path, subject: &str) -> std::process::Output {
    common::run_with_stdin(
        root,
        &[
            "override",
            "request",
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            subject,
        ],
        "precondition=the refusal is the fixture's point\nlost=one twin of two\n\
         rejected-route=admits fix probe has nothing to change\n",
    )
}

#[test]
fn twin_findings_on_one_path_are_each_admitted_by_fingerprint() {
    // CLOUD-2126. Matching the path alone refused both twins as ambiguous and
    // left no route at all; the refusal now names each fingerprint, a
    // fingerprint selects one finding, and the PATH binds — `apply_admissions`
    // looks an admission up by the finding's path, so binding the fingerprint
    // would be spent and queried by nothing.
    //
    // Fails by: bind the fingerprint as the subject and the spend below refuses
    // `mismatch`; drop the fingerprint arm and the second request refuses.
    let root = admits_fixture_of("twins", TWINS, &["a.rs"]);
    let refused = request_for(&root, "a.rs");
    assert_eq!(
        refused.status.code(),
        Some(batten::exit::ExitCode::Usage.code()),
        "the path alone addresses two findings: {}",
        common::stderr(&refused)
    );
    let said = common::stderr(&refused);
    // By shape rather than by position: the message is a classed finding's
    // subject (CLOUD-2078), so its routes follow it on the line.
    let fingerprints: Vec<&str> = said
        .split(|c: char| !c.is_ascii_hexdigit())
        .filter(|word| word.len() == 64)
        .collect();
    assert_eq!(fingerprints.len(), 2, "the refusal names both: {said}");

    for (spent, fingerprint) in fingerprints.iter().enumerate() {
        let issued = request_for(&root, fingerprint);
        let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
        assert_eq!(
            address.len(),
            64,
            "a fingerprint addresses one: {}",
            common::stderr(&issued)
        );
        let spend = common::run(
            &root,
            &[
                "override",
                "spend",
                "--admission",
                &address,
                "--rule",
                "always-refuses",
                "--verdict",
                "always probe probe",
                "--subject",
                "a.rs",
            ],
        );
        assert_eq!(
            spend.status.code(),
            Some(batten::exit::ExitCode::Success.code()),
            "the path is what the admission bound: {}",
            common::stderr(&spend)
        );
        let after = common::run(&root, &["check"]);
        let expected = if spent == 0 {
            batten::exit::ExitCode::Violation
        } else {
            batten::exit::ExitCode::Success
        };
        assert_eq!(
            after.status.code(),
            Some(expected.code()),
            "admission {} of 2 clears exactly its twin: {}",
            spent + 1,
            common::stderr(&after)
        );
    }
}

#[test]
fn a_mint_for_a_rule_that_produced_no_finding_still_falls_back_to_the_call() {
    // THE FAIL-OPEN HALF, and the conjunct the case above does not reach
    // (CLOUD-418). The refusal is keyed on the rule having FIRED, never on the
    // row's declared scope — `scope` defaults to `Tree` when a row omits it, and
    // `policy::publishers_of` selects rows without consulting scope at all, so a
    // scope-keyed guard would refuse a delta-scoped row over an empty base:
    // exactly when a caller needs the break-glass.
    //
    // Same rule, same subject, same authority as the case above. The only thing
    // that differs is whether `a.rs` is in the tree for the module to name.
    //
    // Fails by: key the refusal on the row's scope instead and this exits 1.
    use batten::admission::{Anchor, Record};

    let root = admits_fixture_of("produced-nothing", CONDITIONAL, &["b.rs"]);
    let clean = common::run(&root, &["check"]);
    assert_eq!(
        clean.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "the premise: with `a.rs` absent the rule produces nothing: {}",
        common::stderr(&clean)
    );

    let issued = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "a.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=nothing\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
    assert_eq!(
        address.len(),
        64,
        "a rule that produced nothing still mints: {}",
        common::stderr(&issued)
    );

    let path = batten::admission::record_path(
        &batten_ambient::host::current().unwrap_or_default(),
        &root,
        &address,
    )
    .expect("record path");
    let record: Record =
        batten_facts::json::from_slice(&batten::fsio::stream::source_bytes(&path).expect("read"))
            .expect("parse");
    assert!(
        matches!(record.binding.anchor, Anchor::Call { .. }),
        "and it binds the HEAD exactly as every binding did: {:?}",
        record.binding.anchor
    );
}

#[test]
fn an_admission_does_not_survive_a_change_to_the_finding_it_was_taken_against() {
    // CLOUD-1125. This case asserted the COMMIT term and is rewritten rather than
    // deleted, because the guarantee it protects is still wanted — it was bound to
    // the wrong object. A case deleted to make a change pass is what `mutant` and
    // the `// carried:` ledger exist to refuse.
    //
    // The commit term made the mechanism unusable on a moving `main`: `land`
    // rebases at step two and runs the gate reading this at step three, so every
    // admission minted before `land` started was dead before it could be read.
    // Measured landing PR #726 — seven subjects minted and spent four times.
    let root = admits_fixture("moved-finding");
    spend_for(&root, "a.rs", "this case is about the anchor term");
    let admitted = common::run(&root, &["check"]);
    assert_eq!(
        admitted.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "admitted at the finding it was taken against: {}",
        common::stderr(&admitted)
    );

    // THE REPRODUCTION, and the arm that is red before this change: an unrelated
    // commit no longer expires it. Nothing about the finding moved, so the answer
    // is exactly as true as when it was given.
    common::write(&root, "c.rs", "fn later() {}\n");
    crate::common::commit_all(&root, "an unrelated commit");
    let moved = common::run(&root, &["check"]);
    assert_eq!(
        moved.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "an unrelated commit is not a change to the finding: {}",
        common::stderr(&moved)
    );
}

#[test]
fn a_mediated_anchor_and_a_finding_anchor_are_not_interchangeable() {
    // The two arms exist because there are two callers of `admitted`, and the tag
    // is what stops one answering for the other: a hook refusal answered at a HEAD
    // must not suppress a tree finding that happens to share its rule and subject.
    use batten::admission::Anchor;

    let finding = Anchor::Finding("abc123".to_owned());
    let call = Anchor::Call {
        head: "abc123".to_owned(),
    };
    assert_ne!(
        finding.token(),
        call.token(),
        "the same hex under two kinds must not collide"
    );
    assert_eq!(Anchor::parse(&finding.token()), Some(finding));
    assert_eq!(Anchor::parse(&call.token()), Some(call));
    // An unreadable tag matches nothing rather than defaulting, which is the
    // fail-closed direction for a suppression.
    assert_eq!(Anchor::parse("abc123"), None);
    assert_eq!(Anchor::parse("sha:abc123"), None);
}

#[test]
fn a_mint_for_a_mediated_rule_anchors_the_call_not_a_tree_finding() {
    // THE ROUTING THE MINT DOES NOT ASK ABOUT, pinned here because it holds by a
    // property stated in another file. `admission_anchor` prefers a `Finding`
    // anchor whenever the scan it runs matches `(rule, subject)`, while
    // `admit_mediated` only ever looks up a `Call` one — so a mint that returned
    // a `Finding` anchor for a mediated refusal would be a silent no-op: the
    // caller answers the questions, spends the address, and the hook finds
    // nothing.
    //
    // It cannot happen, and the reason is two rules away: a rule id is unique
    // across the whole `[[rule]]` table (`rules::validate`) and each row declares
    // ONE scope, so a mediated rule's id reaches no tree-scoped row, and
    // `policy_rule` skips a row whose scope is not `Tree` before it can produce a
    // finding. The subject here is `a.rs` — the very path the tree rule refuses —
    // so the pair a naive scan would match on is present and the anchor is still
    // the call's.
    use batten::admission::{Anchor, Record};

    let root = admits_fixture("mediated-scope");
    let issued = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "mediated-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "a.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=the call is the subject\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
    assert_eq!(address.len(), 64, "an address was issued: {address:?}");

    let path = batten::admission::record_path(
        &batten_ambient::host::current().unwrap_or_default(),
        &root,
        &address,
    )
    .expect("record path");
    let record: Record =
        batten_facts::json::from_slice(&batten::fsio::stream::source_bytes(&path).expect("read"))
            .expect("parse");
    assert!(
        matches!(record.binding.anchor, Anchor::Call { .. }),
        "a mediated rule mints the arm the hook queries, not a tree finding's: {:?}",
        record.binding.anchor
    );
}

#[test]
fn a_mediated_admission_spends_after_the_tree_moves_under_it() {
    // THE RACE ONE VERB OVER, and it was live for four commits on the branch that
    // removed the original. `run_override_spend` resolved its anchor by running
    // the rule, exactly as the mint does — so a mediated admission minted against
    // one tree and presented against another computed a DIFFERENT address and was
    // refused as unknown, though nothing about the answer had changed.
    //
    // That is the same defect CLOUD-1125 was opened for: `land` rebases between
    // the mint and the gate, and an admission whose address depends on the tree
    // dies whenever `main` moves. Binding the finding fixed the gate and left the
    // spend re-deriving.
    //
    // `spend` is handed the ADDRESS, so it holds the record and reads the anchor
    // out of it. `recomputes` re-hashes the whole binding, the anchor included, so
    // a forged one cannot hash to the address presented — the address is the
    // check, and a tree scan adds nothing it does not already pin.
    let root = admits_fixture("spend-after-move");
    let issued = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "mediated-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "a.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=the spend must survive a rebase\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
    assert_eq!(address.len(), 64, "an address was issued: {address:?}");

    // THE TREE MOVES, which is what `land` does between the two calls. A `Call`
    // anchor names the HEAD it was minted at, so this is precisely the state a
    // re-deriving spend could not reproduce.
    common::write(&root, "c.rs", "fn later() {}\n");
    crate::common::commit_all(&root, "an unrelated commit");

    let spent = common::run(
        &root,
        &[
            "override",
            "spend",
            "--admission",
            &address,
            "--rule",
            "mediated-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "a.rs",
        ],
    );
    assert_eq!(
        spent.status.code(),
        Some(batten::exit::ExitCode::Success.code()),
        "the answer is as true as when it was given, so it still spends: {}",
        common::stderr(&spent)
    );
}

/// A second module in the same bundle, publishing a predicate whose id is NOT
/// the enabling row's.
///
/// That inequality is the whole point. `ALWAYS` above names its predicate
/// `always-refuses`, the same string as the `[[rule]]` id enabling it, so every
/// case built on it matched a narrowing that filters rows by `declared.id ==
/// rule` — and the suite stayed green over a mint that could not work for any
/// real policy module, where a row carries many predicates under one id
/// (CLOUD-832).
const UNDER_A_ROW: &str = r#"
package batten.admits.under

import rego.v1

rules contains "predicate-under-a-row"

violation contains {
	"rule": "predicate-under-a-row",
	"verdict": "always probe probe",
	"subjects": [{"path": "b.rs"}],
}
"#;

fn admits_fixture_with_predicate(name: &str) -> PathBuf {
    let root = admits_fixture(name);
    common::write(&root, "policy-admits/under.rego", UNDER_A_ROW);
    crate::common::commit_all(&root, "a predicate under the row");
    root
}

/// A MINT FOR A POLICY PREDICATE ANCHORS THE FINDING, NOT THE CALL.
///
/// # The defect this exists because of
///
/// `admission_anchor` narrows the scan it runs to `declared.id == rule`, and a
/// refusal names the PREDICATE — so for every policy module whose predicate ids
/// differ from its enabling row's id, that filter selected NOTHING. The scan
/// produced no finding, the match count was `0`, and the mint took the
/// `Anchor::Call` fallback.
///
/// That fallback is documented as "never weaker than what shipped before", and
/// for a tree finding it is fatal: CLOUD-1125 moved every tree finding to a
/// `Finding` anchor, `apply_admissions` builds only that token, and
/// `a_mediated_anchor_and_a_finding_anchor_are_not_interchangeable` above pins
/// that the two do not collide. So the admission was answered, spent, and
/// queried by nothing — the exact silent no-op the fallback's own comment warns
/// a mismatched anchor produces.
///
/// Measured before the fix, on this repository: two admissions for
/// `issue file same` and `issue file held` — both predicates of the
/// `issue file other` row — were issued, spent, committed, and honoured by neither
/// gate. `batten-check` reported both findings unchanged afterwards.
///
/// # Why the existing cases could not see it
///
/// Every one of them mints against `always-refuses`, where the row id and the
/// predicate id are the same string, so the narrowing matched by coincidence.
/// The fixture is the reason the suite was green, which is why this case brings
/// its own module rather than reusing that one.
#[test]
fn a_mint_for_a_policy_predicate_anchors_the_finding_not_the_call() {
    use batten::admission::{Anchor, Record};

    let root = admits_fixture_with_predicate("policy-predicate");
    let issued = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "predicate-under-a-row",
            "--verdict",
            "always probe probe",
            "--subject",
            "b.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=the finding is the subject\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
    assert_eq!(
        address.len(),
        64,
        "an address was issued: {address:?} — {}",
        common::stderr(&issued)
    );

    let path = batten::admission::record_path(
        &batten_ambient::host::current().unwrap_or_default(),
        &root,
        &address,
    )
    .expect("record path");
    let record: Record =
        batten_facts::json::from_slice(&batten::fsio::stream::source_bytes(&path).expect("read"))
            .expect("parse");
    assert!(
        matches!(record.binding.anchor, Anchor::Finding(_)),
        "a policy predicate's mint anchors the finding it answers, never the HEAD: {:?}",
        record.binding.anchor
    );
}

// ─── `--config-from` (CLOUD-1917) ────────────────────────────────────────────

#[test]
fn an_admission_requested_under_config_from_spends_under_it() {
    // THE REPAIR ROUTE FOR AN UNLOADABLE WORKING CONFIG. The trusted ref holds
    // the authority that loads; the working tree's will not parse. `request`
    // bound the WORKING epoch (it passed `None`) while `spend` presented the
    // ref's, so this exact round trip refused `unbound` — the measured failure.
    let root = fixture("config-from");
    common::git_in(&root, &["branch", "trusted"]);
    common::write(
        &root,
        "batten.toml",
        &format!("{AUTHORITY}this is not toml\n"),
    );

    let requested = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "batten.toml",
            "--config-from",
            "trusted",
        ],
        "precondition=the prose IS the deliverable — the repair is the config itself\n\
         lost=the working config stays unloadable and every gate over it with it\n\
         rejected-route=task run first needs a config that loads to run at all\n",
    );
    assert_eq!(
        requested.status.code(),
        Some(0),
        "the request resolves against the ref: {}",
        String::from_utf8_lossy(&requested.stderr)
    );
    let admission = String::from_utf8_lossy(&requested.stdout).trim().to_owned();

    let spent = common::run(
        &root,
        &[
            "override",
            "spend",
            "--admission",
            &admission,
            "--rule",
            "diff ship early",
            "--verdict",
            "diff ship early",
            "--subject",
            "batten.toml",
            "--config-from",
            "trusted",
        ],
    );
    assert_eq!(
        spent.status.code(),
        Some(0),
        "the spend presents the epoch the request bound: {}",
        String::from_utf8_lossy(&spent.stderr)
    );
}

// ─── A MINT UNDER THE ROW ID (CLOUD-2779) ────────────────────────────────────
//
// The inverse of `a_mint_for_a_policy_predicate_anchors_the_finding_not_the_call`.
// Measured on #1276: `issue file held` for CLOUD-2826 minted with `--rule 'issue
// file other'` — the ROW id, which the remedy line prints — at two HEADs. The row
// selected its module, the module fired under `issue file held`, no finding
// carried `issue file other`, and the zero arm read that as "nothing fired" and
// bound `call:<head>`. `apply_admissions` binds `finding.rule` and a `finding:`
// anchor, so both spends were queried by nothing; the re-mint after each commit
// was this no-op repeated, not an anchor voiding.

/// Only the predicate whose id is not the row's, so nothing the row produces
/// carries the row id.
fn row_id_fixture(name: &str) -> PathBuf {
    admits_fixture_of(name, UNDER_A_ROW, &["a.rs", "b.rs"])
}

/// Fails by: against the binary as it stood, the mint exits 0 and stores a
/// `call:` record that admits nothing.
#[test]
fn a_mint_under_a_row_id_whose_finding_carries_another_rule_refuses_naming_it() {
    let root = row_id_fixture("row-id-mint");
    let refused = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "always-refuses",
            "--verdict",
            "always probe probe",
            "--subject",
            "b.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=minted under the row id\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    let said = common::stderr(&refused);
    assert_eq!(
        refused.status.code(),
        Some(batten::exit::ExitCode::Usage.code()),
        "a subject whose finding carries another rule refuses: {said}"
    );
    assert!(
        said.contains("--rule 'predicate-under-a-row'"),
        "it names the route under the rule the finding carries: {said}"
    );
    assert_eq!(
        records_in(&root),
        0,
        "a refused mint writes no record: {said}"
    );
}

/// The held-row shape: an artifact-subject finding is a `Scope` fingerprint, so
/// its admission is anchored on `(rule, subject)` and an unrelated commit
/// leaves it bound (CLOUD-1125). Pinned beside the case above because the
/// measured re-mints were blamed on this anchor and were the row-id no-op.
#[test]
fn an_unrelated_commit_leaves_a_predicate_admission_valid() {
    let root = row_id_fixture("row-id-survives");
    let issued = common::run_with_stdin(
        &root,
        &[
            "override",
            "request",
            "--rule",
            "predicate-under-a-row",
            "--verdict",
            "always probe probe",
            "--subject",
            "b.rs",
        ],
        "precondition=the refusal is the fixture's point\nlost=held across commits\n\
         rejected-route=admits fix probe has nothing to change\n",
    );
    let address = String::from_utf8_lossy(&issued.stdout).trim().to_owned();
    assert_eq!(address.len(), 64, "issued: {}", common::stderr(&issued));
    let spent = common::run(
        &root,
        &[
            "override",
            "spend",
            "--admission",
            &address,
            "--rule",
            "predicate-under-a-row",
            "--verdict",
            "always probe probe",
            "--subject",
            "b.rs",
        ],
    );
    assert_eq!(spent.status.code(), Some(0), "{}", common::stderr(&spent));
    let ok = Some(batten::exit::ExitCode::Success.code());
    let admitted = common::run(&root, &["check"]);
    assert_eq!(admitted.status.code(), ok, "{}", common::stderr(&admitted));
    common::write(&root, "c.rs", "fn later() {}\n");
    crate::common::commit_all(&root, "an unrelated commit");
    let moved = common::run(&root, &["check"]);
    assert_eq!(moved.status.code(), ok, "{}", common::stderr(&moved));
}
