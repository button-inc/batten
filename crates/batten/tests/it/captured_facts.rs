//! `input.tree.captured`, over the compiled binary (CLOUD-1188).
//!
//! **The reduction is the family, and two of these cases are the only proof it is
//! real.** A fact carrying whole payloads would put a tracker's prose on the
//! policy input where any module could lift it into a `subjects` pointer, so
//! `no_payload_prose_reaches_the_policy_input` asserts non-negotiable rule 4
//! rather than promising it. One of this suite's declared rows reduces a `token`
//! over the payload's own prose, so what has to hold is the FAMILY's refusal and
//! not a module's discipline — and the refusal is a refusal rather than a
//! truncation, because a prefix of an issue body is still an issue body.
//! `captured.rs`'s own unit tier pins that bound directly.
//!
//! **The store, never stdin.** `two_runs_over_an_unchanged_store_agree` is what a
//! `Surface::Check` fact owes and what stdin structurally cannot offer: the
//! capture listing is sorted by handle rather than by time, so the answer is a
//! pure function of the store's bytes. A stdin channel would also be dropped by
//! the surface table before projection, would be context re-sent every turn, and
//! is invisible to the `batten step` key — three refusals, any one sufficient.
//!
//! A `with input as` case can do none of this: it fabricates the very shape the
//! engine may be unable to produce (CLOUD-845, CLOUD-857), and here it would
//! fabricate the reduction itself.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

use common::{StateHome as _, batten, scratch, stderr, stdout, write};

/// The key a row declares, and the token that selects a capture.
const DECLARED_KEY: &str = "PROBE-1";
/// A key no capture carries — the nothing-was-captured arm.
const ABSENT_KEY: &str = "PROBE-9";
/// Prose distinctive enough that finding it anywhere is unambiguous. This is the
/// thing rule 4 refuses to carry, and the `token` reduction over it must refuse.
const PROSE: &str = "PAYLOAD-PROSE-THAT-MUST-NOT-REACH-THE-POLICY-INPUT and more words";

fn config() -> String {
    format!(
        r#"version = 1

[[rule]]
id = "probe"
kind = "policy"
scope = "tree"
module = "probe.rego"
severity = "deny"

[[rule.captured]]
id = "state"
key = "{DECLARED_KEY}"
node = "status"
reduce = "token"

[[rule.captured]]
id = "body"
key = "{DECLARED_KEY}"
node = "description"
reduce = "token"

[[rule.captured]]
id = "labels"
key = "{DECLARED_KEY}"
node = "labels"
reduce = "count"

[[rule.captured]]
id = "missing"
key = "{ABSENT_KEY}"
node = "status"
reduce = "present"

[[verdict]]
id = "captured state probe"
gloss = "the declared reduction produced the expected state token"
class = "A fixture class, raised only by this suite's probe module."

[[verdict.route]]
id = "probe state probe"
kind = "document"
target = "probe.rego"

[[verdict]]
id = "captured count probe"
gloss = "the declared count reduction produced the expected number"
class = "A fixture class, raised only by this suite's probe module."

[[verdict.route]]
id = "probe count probe"
kind = "document"
target = "probe.rego"

[[verdict]]
id = "captured prose probe"
gloss = "a payload's prose reached the policy input, which rule 4 refuses"
class = "A fixture class, raised only by this suite's probe module."

[[verdict.route]]
id = "probe prose probe"
kind = "document"
target = "probe.rego"

[[verdict]]
id = "captured absent probe"
gloss = "a key nothing captured answered anyway"
class = "A fixture class, raised only by this suite's probe module."

[[verdict.route]]
id = "probe absent probe"
kind = "document"
target = "probe.rego"
"#
    )
}

/// Four predicates over one key, and the set is what discriminates.
///
/// `probe-prose` and `probe-absent` must never fire; `probe-state` and
/// `probe-count` must, and they read different reductions, so a projection that
/// emitted one constant could not satisfy both.
const PROBE: &str = r#"package batten.probe

import rego.v1

rules contains "probe-state"

rules contains "probe-count"

rules contains "probe-prose"

rules contains "probe-absent"

violation contains {
	"rule": "probe-state",
	"verdict": "captured state probe",
} if {
	is_object(input.tree.captured)
	input.tree.captured.state == "unstarted"
}

violation contains {
	"rule": "probe-count",
	"verdict": "captured count probe",
} if {
	is_object(input.tree.captured)
	input.tree.captured.labels == 2
}

# THE RULE-4 PROBE. It fires on any value long enough or spaced enough to be
# prose, so a widened projection or a relaxed reduction turns this red.
violation contains {
	"rule": "probe-prose",
	"verdict": "captured prose probe",
} if {
	is_object(input.tree.captured)
	some value in input.tree.captured
	is_string(value)
	contains(value, " ")
}

# A key nothing captured must be ABSENT, never present with a falsy answer.
violation contains {
	"rule": "probe-absent",
	"verdict": "captured absent probe",
} if {
	is_object(input.tree.captured)
	input.tree.captured.missing == false
}

test_a_token_reduction_fires if {
	count(violation) > 0 with input as {"tree": {"captured": {"state": "unstarted"}}}
}

test_a_count_reduction_fires_the_other_class if {
	some v in violation with input as {"tree": {"captured": {"labels": 2}}}
	v.rule == "probe-count"
}

test_prose_fires_the_rule_four_probe if {
	some v in violation with input as {"tree": {"captured": {"state": "two words"}}}
	v.rule == "probe-prose"
}

test_could_not_look_does_not_fault if {
	count(violation) == 0 with input as {"tree": {"captured": null}}
}
"#;

/// The captured response the store holds — the shape a tracker returns.
fn payload() -> String {
    batten_facts::json::json!({
        "id": DECLARED_KEY,
        "status": "unstarted",
        "labels": ["one", "two"],
        "description": PROSE,
    })
    .to_string()
}

/// A repository whose rows declare four reductions, with one response captured.
///
/// The store path is DERIVED rather than guessed: `state::derive_repo_name`
/// keys it to this checkout, which is the same function the child resolves it
/// through, so the fixture and the binary cannot disagree about where the store
/// is. `capture::store_in` then writes the blob exactly as `exec` would — the
/// whole argument for this channel is that it reads what an agent already
/// populated, so a fixture writing the bytes some other way would test a path no
/// consumer takes.
fn fixture(name: &str, capture: bool) -> (PathBuf, PathBuf) {
    let dir = scratch(&format!("captured-{name}"));
    let home = scratch(&format!("captured-home-{name}"));
    write(&dir, "batten.toml", &config());
    write(&dir, "probe.rego", PROBE);
    crate::common::init_main(&dir);
    if capture {
        let store = home
            .join("data")
            .join(env!("CARGO_PKG_NAME"))
            .join(batten::state::derive_repo_name(&dir).expect("derive the repo state segment"))
            .join("captures");
        std::fs::create_dir_all(&store).expect("create the capture store");
        batten::capture::store_in(
            &batten::fsio::files::Disk,
            &store,
            batten::capture::Stream::Response,
            payload().as_bytes(),
        )
        .expect("store the response");
    }
    (dir, home)
}

fn check(dir: &Path, home: &Path) -> std::process::Output {
    let mut command = batten();
    command.current_dir(dir).state_home(home).arg("check");
    command.streamed_output().expect("run batten check")
}

#[test]
fn a_declared_reduction_reaches_the_module() {
    // THE POSITIVE. Before this family a tree-scoped board predicate read
    // undefined, Rego took undefined as *does not hold*, and every one of the ten
    // gates was a CLI verb because it had nowhere to read from.
    let (dir, home) = fixture("state", true);
    let outcome = check(&dir, &home);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    assert!(
        answer.contains("probe-state"),
        "a declared token reduction must reach the module\n{answer}{cause}"
    );
}

#[test]
fn the_projection_carries_each_declared_reduction() {
    // THE POSITIVE CONTROL (CLOUD-418). Two reductions of different KINDS over
    // one captured response: a projection emitting a single constant could
    // satisfy the case above and not this one, because a count and a token
    // resolve through different arms.
    let (dir, home) = fixture("count", true);
    let outcome = check(&dir, &home);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    assert!(
        answer.contains("probe-count"),
        "a `count` reduction must resolve its own answer\n{answer}{cause}"
    );
}

#[test]
fn no_payload_prose_reaches_the_policy_input() {
    // NON-NEGOTIABLE RULE 4, asserted two ways because they fail differently: the
    // probe fires on any value carrying a space, and the payload's own text is
    // searched for on both channels in case it arrives under another name.
    //
    // The `description` row declares a `token` reduction over prose, so the
    // family's own refusal is what has to hold — not the module's discipline.
    let (dir, home) = fixture("prose", true);
    let outcome = check(&dir, &home);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    assert!(
        !answer.contains("probe-prose"),
        "no value on this document may be prose\n{answer}{cause}"
    );
    for channel in [&answer, &cause] {
        assert!(
            !channel.contains("PAYLOAD-PROSE-THAT-MUST-NOT-REACH-THE-POLICY-INPUT"),
            "a payload's prose must not reach any output channel\n{channel}"
        );
    }
}

#[test]
fn a_key_nothing_captured_is_absent_rather_than_false() {
    // COULD-NOT-LOOK at the key, told apart from a real negative by the only
    // means that discriminates: the `missing` row declares a `present` reduction,
    // which always yields an answer when a capture matches — so its ABSENCE from
    // the map is the engine saying nothing was captured, and the probe that fires
    // on `false` must stay silent.
    //
    // Collapsing them reports on a row nothing ever looked at, which is the
    // vacuous pass in its purest form.
    let (dir, home) = fixture("absent-key", true);
    let outcome = check(&dir, &home);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    assert!(
        !answer.contains("probe-absent"),
        "a key nothing captured must be absent, never a negative\n{answer}{cause}"
    );
}

#[test]
fn an_unpopulated_store_is_could_not_look() {
    // The whole fact is `null` and nothing fires — distinguishable from the
    // positive above, which fires on the same configuration once a response has
    // been captured. A board gate reporting green over a store nobody filled is
    // exactly what this keeps impossible.
    let (dir, home) = fixture("no-store", false);
    let outcome = check(&dir, &home);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    assert_ne!(
        outcome.status.code(),
        Some(2),
        "an unpopulated store must never be a policy verdict\n{answer}{cause}"
    );
    assert!(!answer.contains("probe-state"), "{answer}{cause}");
    assert!(!answer.contains("probe-count"), "{answer}{cause}");
}

#[test]
fn two_runs_over_an_unchanged_store_agree() {
    // BYTE STABILITY (§6), and the property that makes this a `Surface::Check`
    // fact at all: `capture::list` sorts by handle rather than by time, so the
    // answer is a pure function of the store's bytes. A time-ordered store would
    // make the reduction a function of when captures happened — and asserted with
    // a repeat comparison rather than a clock, which discriminates nothing.
    let (dir, home) = fixture("stable", true);
    let first = stdout(&check(&dir, &home));
    let second = stdout(&check(&dir, &home));
    assert_eq!(
        first, second,
        "two runs over an unchanged store must be byte-identical"
    );
}

// --- CLOUD-1387: the key is a subject, not a substring -------------------------

/// The row that reads through `key_at`, and its probe's two classes.
///
/// One reduction, two verdict classes keyed to the two ANSWERS — `unstarted`
/// from the record whose `id` is the key, `blocked` from the one that merely
/// cites it. Reading the answer rather than a bare "did it fire" is what makes
/// this discriminate: a case asserting only that something fired passes on
/// either document.
fn subject_config() -> String {
    format!(
        r#"version = 1

[[rule]]
id = "probe"
kind = "policy"
scope = "tree"
module = "probe.rego"
severity = "deny"

[[rule.captured]]
id = "state"
key = "{DECLARED_KEY}"
key_at = "id"
node = "status"
reduce = "token"

[[verdict]]
id = "captured subject probe"
gloss = "the reduction answered from the record the key is the subject of"
class = "A fixture class, raised only by this suite's probe module."

[[verdict.route]]
id = "probe subject probe"
kind = "document"
target = "probe.rego"

[[verdict]]
id = "captured mention probe"
gloss = "the reduction answered from a record that merely cites the key"
class = "A fixture class, raised only by this suite's probe module."

[[verdict.route]]
id = "probe mention probe"
kind = "document"
target = "probe.rego"
"#
    )
}

const SUBJECT_PROBE: &str = r#"package batten.probe

import rego.v1

rules contains "probe-subject"

rules contains "probe-mention"

violation contains {
	"rule": "probe-subject",
	"verdict": "captured subject probe",
} if {
	is_object(input.tree.captured)
	input.tree.captured.state == "unstarted"
}

violation contains {
	"rule": "probe-mention",
	"verdict": "captured mention probe",
} if {
	is_object(input.tree.captured)
	input.tree.captured.state == "blocked"
}

test_the_subjects_answer_fires if {
	some v in violation with input as {"tree": {"captured": {"state": "unstarted"}}}
	v.rule == "probe-subject"
}

test_the_mentions_answer_fires_the_other_class if {
	some v in violation with input as {"tree": {"captured": {"state": "blocked"}}}
	v.rule == "probe-mention"
}
"#;

/// Store one response and record the call row that makes it findable.
///
/// Both halves, because they answer different questions and the selector reads
/// the second: `store_in` writes the blob, and the call log is what carries the
/// tool, the fidelity and the append order. A fixture writing only the blob
/// leaves a store no `find` can resolve — which is a shape no consumer produces,
/// since `mcp call` always writes both.
fn store_call(store: &Path, tool: &str, body: &str) -> String {
    let capture = batten::capture::store_in(
        &batten::fsio::files::Disk,
        store,
        batten::capture::Stream::Response,
        body.as_bytes(),
    )
    .expect("store the response");
    batten::capture::record_call_in(
        &batten_ambient::clock::Clock::default(),
        &batten::fsio::files::Disk,
        store,
        &batten::capture::CallRow {
            order: 0,
            session: "fixture".to_owned(),
            source: "mcp".to_owned(),
            host: "claude-code".to_owned(),
            tool: tool.to_owned(),
            event: "PostToolUse".to_owned(),
            fidelity: batten::capture::Fidelity::LexicalBytes.as_str().to_owned(),
            seen_at: None,
            class: None,
            digest: Some(capture.digest.clone()),
            absent: None,
        },
    )
    .expect("record the call");
    capture.digest
}

#[test]
fn a_mentioning_document_does_not_answer_for_the_key() {
    // THE DEFECT CLOUD-1387 RECORDS, as a case. Selection was byte containment
    // over the whole response, first match in handle order — so any document
    // CITING the key competed and a digest decided between them. Measured over
    // this repository's own store: 14 captures contained `CLOUD-1188`, the one
    // read carried no `project` node, and the record that key was the subject of
    // sorted later and was never consulted.
    //
    // THE PREMISE IS ESTABLISHED, NOT ASSUMED (CLOUD-249). Handle order is
    // digest order, so "the mentioning document sorts first" is a property of
    // the bytes rather than of the writing order. A nonce is searched until it
    // holds and the search is asserted, because a case that merely hoped for it
    // would pass under the old code whenever the coin landed the other way — and
    // a test that cannot discriminate is the thing CLOUD-418 is about.
    let dir = common::Fixture::new("captured-subject").git().build();
    let home = scratch("captured-subject-home");
    write(&dir, "batten.toml", &subject_config());
    write(&dir, "probe.rego", SUBJECT_PROBE);

    let store = home
        .join("data")
        .join(env!("CARGO_PKG_NAME"))
        .join(batten::state::derive_repo_name(&dir).expect("derive the repo state segment"))
        .join("captures");
    std::fs::create_dir_all(&store).expect("create the capture store");

    // The record the key IS the subject of.
    let subject =
        batten_facts::json::json!({"id": DECLARED_KEY, "status": "unstarted"}).to_string();
    let subject_digest = store_call(&store, "get_issue", &subject);

    // A record that merely CITES the key, under a different id and a different
    // status — so which document answered is readable from the verdict.
    let mut mention = String::new();
    let mut sorts_first = false;
    for nonce in 0..512u32 {
        mention = batten_facts::json::json!({
            "id": "OTHER-2",
            "status": "blocked",
            "cites": DECLARED_KEY,
            "nonce": nonce,
        })
        .to_string();
        let probe = scratch(&format!("captured-subject-probe-{nonce}"));
        let digest = batten::capture::store_in(
            &batten::fsio::files::Disk,
            &probe,
            batten::capture::Stream::Response,
            mention.as_bytes(),
        )
        .expect("store the probe")
        .digest;
        if digest < subject_digest {
            sorts_first = true;
            break;
        }
    }
    assert!(
        sorts_first,
        "the case needs a citing document that sorts BEFORE the subject, or it \
         cannot tell containment from a subject match"
    );
    store_call(&store, "list_issues", &mention);

    let outcome = check(&dir, &home);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    assert!(
        answer.contains("probe-subject"),
        "the reduction must answer from the record the key is the subject of\n{answer}{cause}"
    );
    assert!(
        !answer.contains("probe-mention"),
        "a document that merely cites the key must not answer for it — this is \
         the containment defect (CLOUD-1387)\n{answer}{cause}"
    );
}

// --- The shipped `claim-before-code` module over a real capture ---------------

/// THE SHIPPED MODULE, read from this repository rather than restated, so a
/// mutation of its predicate reaches this case. Before it, the module's
/// `#MUTANT` row named a case that drove `input.tree.captured` through a probe
/// and never installed the module, so its row could only survive.
static CLAIM_MODULE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| common::policy_module("claim-before-code.rego"));

/// The repository's own `claim mint absent` row, over [`DECLARED_KEY`].
fn claim_config() -> String {
    format!(
        r#"version = 1

[[rule]]
id = "claim mint absent"
kind = "policy"
scope = "tree"
module = "claim-before-code.rego"
severity = "deny"

[[rule.captured]]
id = "{DECLARED_KEY}"
key = "{DECLARED_KEY}"
key_at = "id"
node = "project"
reduce = "present"

[[verdict]]
id = "claim mint absent"
gloss = "a declared row was captured and carries no project"
class = "A fixture copy of the repository's class, raised by the shipped module."

[[verdict.route]]
id = "claim module"
kind = "document"
target = "claim-before-code.rego"
"#
    )
}

/// `batten check` over the shipped module, with one `get_issue` for the key.
fn claim_check(name: &str, record: &batten_facts::json::Value) -> (String, String) {
    let dir = common::Fixture::new(&format!("captured-claim-{name}"))
        .git()
        .build();
    let home = scratch(&format!("captured-claim-{name}-home"));
    write(&dir, "batten.toml", &claim_config());
    write(&dir, "claim-before-code.rego", CLAIM_MODULE.as_str());
    let store = home
        .join("data")
        .join(env!("CARGO_PKG_NAME"))
        .join(batten::state::derive_repo_name(&dir).expect("derive the repo state segment"))
        .join("captures");
    std::fs::create_dir_all(&store).expect("create the capture store");
    store_call(&store, "get_issue", &record.to_string());
    let outcome = check(&dir, &home);
    (stdout(&outcome), stderr(&outcome))
}

#[test]
fn the_shipped_module_refuses_a_captured_row_with_no_project() {
    let (answer, cause) = claim_check(
        "unfiled",
        &batten_facts::json::json!({"id": DECLARED_KEY, "status": "unstarted"}),
    );
    assert!(
        answer.contains(&format!("claim mint absent at {DECLARED_KEY}")),
        "a captured row carrying no project is unfiled and must be refused, NAMING the \
         row rather than counting rows\n{answer}{cause}"
    );
}

/// The positive control, without which the case above is satisfied by a module
/// that refuses every captured row.
#[test]
fn the_shipped_module_passes_a_captured_row_on_a_project() {
    let (answer, cause) = claim_check(
        "filed",
        &batten_facts::json::json!({"id": DECLARED_KEY, "project": "Batten"}),
    );
    assert!(
        !answer.contains("claim mint absent"),
        "a captured row on a project is filed and must not be refused\n{answer}{cause}"
    );
}
