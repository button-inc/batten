//! `[tasks.released]` — which issues a release tag shipped (CLOUD-174), and the
//! two refusals that make shipping necessary but not sufficient for Done: the
//! hold marker (CLOUD-257) and `batten board check`'s verdict (CLOUD-309).
//!
//! The task's body retired under CLOUD-843: the reading is `batten record derive
//! released` (`crate::released`) and the decision the `tracker-hygiene`
//! preset's `shipping-is-not-sufficient` module, checked by the one committed
//! row. Every case runs the committed TASK through `mise`, in a fixture clone
//! with two tags — `v0.0.1` naming CLOUD-1, and `v0.0.2` adding CLOUD-2 and
//! CLOUD-3 — whose `batten.toml` enables that row and carries this repository's
//! `[[pattern]]` rows and `[board]` table, so the task's own wiring answers. The
//! exit table is the engine's: `0` clean, `2` held or refused, `1` could not
//! look (the reading refused and recorded nothing).
//!
//! # RETIREMENT LEDGER, PER PATH — what `shell retire partial` reads
//!
// ported: mise-tasks/released.sh subject:mise.toml crates/batten/tests/it/released.rs
// ported: tests/released.bats subject:mise.toml crates/batten/tests/it/released.rs
// carried: "with no stdin it reports what the tag shipped" crates/batten/src/released.rs kind:mechanism
// carried: "an In Review issue the tag shipped is movable" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "an issue in any other state is left alone, never touched" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "THE REFUSAL: an issue holding itself open is HELD, not movable" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// changed: "the refusal says why shipping is not enough, not merely that it refused" crates/batten/src/preset.rs the words moved from the body's stderr into the vendored `issue ship held` class, which `batten policy explain` renders; the refusal itself is the id pointer
// carried: "a held issue does not suppress the movable ones beside it" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "the marker only holds an In Review issue — a Done one is already past it" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "an issue with no marker and no description still moves" crates/batten/src/released.rs kind:mechanism
// carried: "THE SECOND WAY IN: no ref in the range, but a commit the tag contains" crates/batten/src/released.rs kind:mechanism
// carried: "a commit shipped by an EARLIER tag is not new in this one" crates/batten/src/released.rs kind:mechanism
// carried: "a commit the tag does not contain is not movable" crates/batten/src/released.rs kind:mechanism
// carried: "a commit does not buy a way past the hold" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "an unknown or malformed commit is ignored, not fatal" crates/batten/src/released.rs kind:mechanism
// carried: "an issue matched BOTH ways is reported once" crates/batten/src/released.rs kind:mechanism
// carried: "a payload with no commit field behaves exactly as before" crates/batten/src/released.rs kind:mechanism
// carried: "a tag naming no issue still reports cleanly when no commit matches either" crates/batten/src/released.rs kind:mechanism
// carried: "a chore-only tag still matches an issue by commit" crates/batten/src/released.rs kind:mechanism
// changed: "a tag that does not exist is exit 2, not an empty release" crates/batten/src/released.rs still never an empty release; the reading refuses, records nothing and the task exits 1, the engine's could-not-look
// changed: "stdin that is not a payload set is exit 2, distinct from a stale board" crates/batten/src/released.rs still distinct from a verdict; exit 1, the engine's could-not-look, with nothing recorded
// carried: "THE SECOND REFUSAL: an In Review issue with no PR is REFUSED, not movable" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "the refusal names the rule that rejected it, not a generic failure" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "the same issue WITH a PR attachment still sweeps" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "a non-PR attachment is not a linked PR" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "a refused issue does not suppress the movable ones beside it" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "HELD and REFUSED are both reported, so one refusal never hides the other" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// carried: "the gate only judges In Review — a Done issue with no PR is left alone" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// changed: "COULD NOT LOOK: an In Review payload with no attachments KEY is exit 2" crates/batten/src/released.rs still could-not-look, naming the ids and the re-fetch; exit 1 on the engine's table
// changed: "a missing key on an issue this transition does not touch is not exit 2" crates/batten/src/released.rs still never could-not-look for a row outside the review column; the could-not-look exit is 1 now
// carried: "a blocker outside the piped set is NOT a refusal" crates/batten/src/policy/presets/tracker-hygiene/shipping-is-not-sufficient.rego kind:mechanism
// changed: "the ordering is composed, not copied — no second in-review-no-pr predicate" crates/batten/src/released.rs the reading composes `board_check::graph_findings` in process, and the case reads the reading's source for a pull-request spelling rather than the retired body
// changed: "the marker is stated once, in the task, not spread across issue prose" batten.toml the one authority is the `released-hold-marker` `[[pattern]]` row the task names by id; the case counts that row and reads the reading's source for the literal
// carried: "an In Review payload with no description is refused, and the ids are named" crates/batten/src/released.rs kind:mechanism
// carried: "an In Review payload with no relations is refused, and the ids are named" crates/batten/src/released.rs kind:mechanism
// carried: "PRESENCE, NOT TRUTHINESS: an empty description and an empty blockedBy are judged" crates/batten/src/released.rs kind:mechanism
// carried: "a key this transition does not read is not demanded of a non-In-Review issue" crates/batten/src/released.rs kind:mechanism

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::PathBuf;

const PR: &str = r#"[{"url":"https://github.com/o/r/pull/1"}]"#;

/// The one row every tracker question is checked under — the committed one.
const ROW: &str = "issue state other";

/// The predicate id the module's refusals carry, which `check` prints last.
const RULE: &str = "issue ship other";

/// A history written in process with gix: `v0.0.1` naming CLOUD-1, `v0.0.2`
/// adding CLOUD-2 and CLOUD-3, then `more` commits each carrying its
/// lightweight tags. No git process, so the case pays for no spawn.
fn tagged(name: &str, more: &[(&str, &[&str])]) -> PathBuf {
    let dir = common::scratch(&format!("released-{name}"));
    let repo = gix::init(&dir).expect("init");
    let who = gix::actor::Signature {
        name: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        time: gix::date::Time::new(1_700_000_000, 0),
    };
    let tree = repo.empty_tree().id;
    let mut parent: Option<gix::ObjectId> = None;
    let base: [(&str, &[&str]); 3] = [
        ("feat: the first thing\n\nRefs: CLOUD-1\n", &["v0.0.1"]),
        ("feat: the second thing\n\nRefs: CLOUD-2\n", &[]),
        ("fix: the third thing\n\nRefs: CLOUD-3\n", &["v0.0.2"]),
    ];
    for (message, tags) in base.iter().chain(more) {
        let id = repo
            .write_object(&gix::objs::Commit {
                tree,
                parents: parent.iter().copied().collect(),
                author: who.clone(),
                committer: who.clone(),
                encoding: None,
                message: (*message).into(),
                extra_headers: Vec::new(),
            })
            .expect("commit")
            .detach();
        parent = Some(id);
        for tag in *tags {
            repo.reference(
                format!("refs/tags/{tag}"),
                id,
                gix::refs::transaction::PreviousValue::Any,
                "fixture",
            )
            .expect("ref");
        }
    }
    dir
}

/// An authority enabling the preset under [`ROW`], declaring the `released`
/// family, with `board` and this repository's `[[pattern]]` rows appended.
fn authority(board: &str) -> String {
    format!(
        "version = 1\nscope = [\"**\"]\n\n[[rule]]\nid = \"{ROW}\"\nkind = \"policy\"\n\
         scope = \"tree\"\npreset = \"tracker-hygiene\"\nseverity = \"deny\"\n\n\
         [[record]]\nrecord = \"released\"\nwriter = \"mise run released\"\n\n{board}\n{}",
        common::declared_patterns()
    )
}

/// One issue carrying every key the gate decides on; `extra` is spliced in raw.
fn issue(id: &str, status: &str, description: &str, attachments: &str, extra: &str) -> String {
    format!(
        r#"{{"id":"{id}","status":"{status}","description":"{description}","attachments":{attachments},"relations":{{"blockedBy":[]}}{extra}}}"#
    )
}

fn set(issues: &[String]) -> String {
    format!("[{}]", issues.join(","))
}

fn in_review(id: &str) -> String {
    issue(id, "In Review", "", PR, "")
}

fn with_commit(id: &str, sha: &str, description: &str) -> String {
    issue(
        id,
        "In Review",
        description,
        PR,
        &format!(r#","commit":"{sha}""#),
    )
}

/// The record line a shipped, piped row carries.
fn row(id: &str, column: &str, hold: &str) -> String {
    format!("issue\t{id}\t{column}\t{hold}\n")
}

#[test]
fn with_no_stdin_it_reports_what_the_tag_shipped() {
    let (code, text) = decided("v0.0.2", "");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("range\tv0.0.1..v0.0.2\n"), "{text}");
    assert!(
        text.contains("shipped\tCLOUD-2\n") && text.contains("shipped\tCLOUD-3\n"),
        "{text}"
    );
    // Scoped to the range, so the previous tag's issue is not re-reported.
    assert!(!text.contains("CLOUD-1\n"), "{text}");
    assert!(text.contains("census\tissues=0\n"), "{text}");
}

/// EVERY RELEASE TAG HERE IS ANNOTATED, and the walk once started from the tag
/// object itself: every release since v0.0.200 failed "could not walk the commit
/// history" and turned the release job red after the release had shipped.
#[test]
fn an_annotated_tag_reports_what_it_shipped() {
    // The walk itself is this case's subject, so it reads a real history: three
    // commits and two tags written in process with gix, the newest ANNOTATED,
    // then the git half of the reading run over them.
    let dir = common::scratch("released-annotated");
    let repo = gix::init(&dir).expect("init");
    let who = gix::actor::Signature {
        name: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        time: gix::date::Time::new(1_700_000_000, 0),
    };
    let tree = repo.empty_tree().id;
    let mut parent: Option<gix::ObjectId> = None;
    let mut write = |message: &str| {
        let id = repo
            .write_object(&gix::objs::Commit {
                tree,
                parents: parent.iter().copied().collect(),
                author: who.clone(),
                committer: who.clone(),
                encoding: None,
                message: message.into(),
                extra_headers: Vec::new(),
            })
            .expect("commit")
            .detach();
        parent = Some(id);
        id
    };
    let first = write("feat: the first thing\n\nRefs: CLOUD-1\n");
    let fourth = write("fix: the fourth thing\n\nRefs: CLOUD-4\n");
    let tag = repo
        .write_object(&gix::objs::Tag {
            target: fourth,
            target_kind: gix::objs::Kind::Commit,
            name: "v0.0.3".into(),
            tagger: Some(who.clone()),
            message: "v0.0.3\n".into(),
            signature: None,
        })
        .expect("tag")
        .detach();
    for (name, id) in [("refs/tags/v0.0.2", first), ("refs/tags/v0.0.3", tag)] {
        repo.reference(
            name,
            id,
            gix::refs::transaction::PreviousValue::Any,
            "fixture",
        )
        .expect("ref");
    }
    let declared = declared();
    let inputs: std::collections::BTreeMap<String, String> = [
        ("hold".to_owned(), "released-hold-marker".to_owned()),
        ("tag".to_owned(), "v0.0.3".to_owned()),
    ]
    .into();
    let text = batten::released::reading(
        &inputs,
        declared.config.board().as_ref(),
        declared.config.patterns(),
        &dir,
        "",
    )
    .expect("an annotated tag walks");
    assert!(text.contains("range\tv0.0.2..v0.0.3\n"), "{text}");
    assert!(text.contains("shipped\tCLOUD-4\n"), "{text}");
}

#[test]
fn an_in_review_issue_the_tag_shipped_is_movable_and_others_are_left_alone() {
    let (code, text) = decided("v0.0.2", &set(&[in_review("CLOUD-2")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&row("CLOUD-2", "review", "free")), "{text}");
    assert!(text.contains("census\tissues=1\n"), "{text}");
    // A payload with no commit field behaves exactly as it always did.
    let done = issue("CLOUD-2", "Done", "", PR, "");
    let (code, text) = decided("v0.0.2", &set(&[done]));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&row("CLOUD-2", "other", "free")), "{text}");
}

#[test]
fn an_issue_holding_itself_open_is_held() {
    let held = issue(
        "CLOUD-2",
        "In Review",
        "blocked, DO-NOT-CLOSE until the matrix is green",
        PR,
        "",
    );
    let (code, text) = decided("v0.0.2", &set(std::slice::from_ref(&held)));
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains(&row("CLOUD-2", "review", "held")), "{text}");
    assert!(points_at(&text, "CLOUD-2"), "{text}");
    // A held issue does not suppress the movable one beside it.
    let (code, text) = decided("v0.0.2", &set(&[held, in_review("CLOUD-3")]));
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains(&row("CLOUD-3", "review", "free")), "{text}");
    assert!(!points_at(&text, "CLOUD-3"), "{text}");
}

#[test]
fn the_marker_holds_only_in_review_and_is_opt_in() {
    let done = issue("CLOUD-2", "Done", "DO-NOT-CLOSE", PR, "");
    let (code, text) = decided("v0.0.2", &set(&[done]));
    assert_eq!(code, Some(0), "{text}");
    assert!(!points_at(&text, "CLOUD-2"), "{text}");
    // No marker and an empty description still moves.
    let (code, text) = decided("v0.0.2", &set(&[in_review("CLOUD-2")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&row("CLOUD-2", "review", "free")), "{text}");
}

#[test]
fn a_commit_the_tag_contains_is_a_second_way_in() {
    let (code, text) = decided("v0.0.2", &set(&[with_commit("CLOUD-9", TIP, "")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&row("CLOUD-9", "review", "free")), "{text}");
    // A tag the commit is not in does not ship it.
    let (code, text) = decided("v0.0.1", &set(&[with_commit("CLOUD-9", TIP, "")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("CLOUD-9"), "{text}");
    // And a second way to be FOUND is never a way past being HELD.
    let held = with_commit("CLOUD-9", TIP, "DO-NOT-CLOSE");
    let (code, text) = decided("v0.0.2", &set(&[held]));
    assert_eq!(code, Some(2), "{text}");
    assert!(points_at(&text, "CLOUD-9"), "{text}");
}

#[test]
fn a_commit_an_earlier_tag_shipped_is_not_new() {
    let (code, text) = decided("v0.0.2", &set(&[with_commit("CLOUD-9", sha(1), "")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("CLOUD-9"), "{text}");
}

#[test]
fn an_unknown_commit_is_ignored_and_a_double_match_is_reported_once() {
    let bad = with_commit("CLOUD-9", "not-a-sha", "");
    let (code, text) = decided("v0.0.2", &set(&[bad, in_review("CLOUD-2")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&row("CLOUD-2", "review", "free")) && !text.contains("CLOUD-9"),
        "{text}"
    );
    let (code, text) = decided("v0.0.2", &set(&[with_commit("CLOUD-2", TIP, "")]));
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(text.matches("shipped\tCLOUD-2\n").count(), 1, "{text}");
    assert_eq!(
        text.matches(&row("CLOUD-2", "review", "free")).count(),
        1,
        "{text}"
    );
}

#[test]
fn a_chore_only_tag_reports_cleanly_and_still_matches_by_commit() {
    // `v0.0.3` is the modelled chore-only release, tipped by commit 4.
    let (code, text) = decided("v0.0.3", &set(&[in_review("CLOUD-9")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(!text.contains("shipped\t"), "{text}");
    assert!(text.contains("census\tissues=0\n"), "{text}");
    let (code, text) = decided("v0.0.3", &set(&[with_commit("CLOUD-9", sha(4), "")]));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&row("CLOUD-9", "review", "free")), "{text}");
}

#[test]
fn an_absent_tag_or_unreadable_stdin_is_could_not_look() {
    // The tag's existence is the one git read this case pays for: against this
    // checkout, a tag no release ever carried.
    let declared = declared();
    let read = |tag: Option<&str>| {
        let mut inputs: std::collections::BTreeMap<String, String> =
            [("hold".to_owned(), "released-hold-marker".to_owned())].into();
        if let Some(tag) = tag {
            inputs.insert("tag".to_owned(), tag.to_owned());
        }
        batten::released::reading(
            &inputs,
            declared.config.board().as_ref(),
            declared.config.patterns(),
            &common::at_root("."),
            "",
        )
        .map_err(|why| format!("{why:#}"))
    };
    let why = read(Some("v9.9.9")).expect_err("an absent tag records nothing");
    assert!(why.contains("no such tag"), "{why}");
    assert!(read(None).is_err());
    assert_eq!(decided("v0.0.2", "not json").0, Some(1));
}

#[test]
fn an_in_review_issue_with_no_pr_is_refused_by_rule() {
    let bare = issue("CLOUD-2", "In Review", "", "[]", "");
    let (code, text) = decided("v0.0.2", &set(std::slice::from_ref(&bare)));
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("refusal\tCLOUD-2\tin-review-no-pr\n"),
        "{text}"
    );
    assert!(points_at(&text, "CLOUD-2"), "{text}");
    // A non-PR attachment is not a linked PR.
    let doc = issue(
        "CLOUD-2",
        "In Review",
        "",
        r#"[{"url":"https://example.com/notes"}]"#,
        "",
    );
    let (code, text) = decided("v0.0.2", &set(&[doc]));
    assert_eq!(code, Some(2), "{text}");
    assert!(points_at(&text, "CLOUD-2"), "{text}");
    // A refused issue does not suppress the movable one beside it.
    let (code, text) = decided("v0.0.2", &set(&[bare, in_review("CLOUD-3")]));
    assert_eq!(code, Some(2), "{text}");
    assert!(text.contains(&row("CLOUD-3", "review", "free")), "{text}");
    assert!(!points_at(&text, "CLOUD-3"), "{text}");
}

#[test]
fn held_and_refused_are_both_reported() {
    let refused = issue("CLOUD-2", "In Review", "x", "[]", "");
    let held = issue("CLOUD-3", "In Review", "DO-NOT-CLOSE", PR, "");
    let (code, text) = decided("v0.0.2", &set(&[refused, held]));
    assert_eq!(code, Some(2), "{text}");
    assert!(
        points_at(&text, "CLOUD-2")
            && text.contains("refusal\tCLOUD-2\tin-review-no-pr\n")
            && points_at(&text, "CLOUD-3")
            && text.contains(&row("CLOUD-3", "review", "held")),
        "{text}"
    );
}

#[test]
fn a_done_issue_is_never_judged_nor_asked_for_keys() {
    let (code, text) = decided(
        "v0.0.2",
        r#"[{"id":"CLOUD-2","status":"Done","attachments":[],"relations":{"blockedBy":[]}}]"#,
    );
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&row("CLOUD-2", "other", "free")) && !points_at(&text, "CLOUD-2"),
        "{text}"
    );
    let (code, text) = decided("v0.0.2", r#"[{"id":"CLOUD-2","status":"Done"}]"#);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        !text.contains("description") && !text.contains("relations"),
        "{text}"
    );
}

#[test]
fn an_in_review_payload_with_no_attachments_key_is_could_not_look() {
    let (code, text) = decided(
        "v0.0.2",
        r#"[{"id":"CLOUD-2","status":"In Review","description":"","relations":{"blockedBy":[]}}]"#,
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("CLOUD-2") && text.contains("attachments"),
        "{text}"
    );
}

#[test]
fn an_in_review_payload_with_no_description_is_refused_and_named() {
    let (code, text) = decided(
        "v0.0.2",
        &format!(
            r#"[{{"id":"CLOUD-2","status":"In Review","attachments":{PR},"relations":{{"blockedBy":[]}}}}]"#
        ),
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("CLOUD-2") && text.contains("description") && text.contains("re-fetch"),
        "{text}"
    );
}

#[test]
fn an_in_review_payload_with_no_relations_is_refused_and_named() {
    let (code, text) = decided(
        "v0.0.2",
        &format!(
            r#"[{{"id":"CLOUD-2","status":"In Review","attachments":{PR},"description":"x"}}]"#
        ),
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("CLOUD-2") && text.contains("includeRelations"),
        "{text}"
    );
}

#[test]
fn a_blocker_outside_the_piped_set_is_not_a_refusal() {
    let dangling = format!(
        r#"{{"id":"CLOUD-2","status":"In Review","description":"","attachments":{PR},"relations":{{"blockedBy":[{{"id":"CLOUD-999"}}]}}}}"#
    );
    let (code, text) = decided("v0.0.2", &set(&[dangling]));
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&row("CLOUD-2", "review", "free")), "{text}");
    assert!(!points_at(&text, "CLOUD-2"), "{text}");
}

/// A GATE THAT DID NOT RUN IS NEVER A PASS. The retired body refused a child
/// `board check` that exited outside its own verdicts; the gate is composed in
/// process now, and its equivalent is a board vocabulary it cannot resolve — a
/// `[board]` naming the review column and nothing else the gate needs. An empty
/// report read as "nothing refused" would pass every shipped row.
#[test]
fn a_board_check_that_did_not_run_is_could_not_look() {
    let (code, text) = decided_with(
        "[board]\nreview = \"In Review\"\n",
        "v0.0.2",
        &set(&[in_review("CLOUD-2")]),
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("could not run") && !text.contains("issue\tCLOUD-2"),
        "{text}"
    );
}

/// THE CENSUS CLOSES THE RECORD: one written without it is torn, and refused as
/// torn rather than judged as though it were the whole release.
#[test]
fn a_released_record_without_its_census_is_torn() {
    let found =
        batten::released::refusals("issue\tCLOUD-2\treview\tfree\n").expect("the preset decides");
    let pointers: Vec<String> = found
        .iter()
        .filter(|violation| violation.rule.as_deref() == Some(RULE))
        .map(|violation| batten::verdict::render_subjects(&violation.subjects))
        .collect();
    assert!(
        pointers
            .iter()
            .any(|pointer| pointer == "0" || pointer.starts_with("0 ")),
        "the census count is the pointer: {pointers:?}"
    );
}

/// The conjunction is composed, never copied, and the marker has one authority:
/// the reading spells no pull request, and names no marker literal — the task
/// hands it the one `[[pattern]]` row by id.
#[test]
fn the_reading_carries_no_pr_predicate_and_the_marker_has_one_authority() {
    let source = include_str!("../../src/released.rs");
    let pull = ["pull", "/"].concat();
    assert!(
        !source.contains(&pull),
        "a second in-review-no-pr predicate"
    );
    let marker = ["DO-NOT", "-CLOSE"].concat();
    assert!(
        !source.contains(&marker),
        "the marker is the row's, not the reading's"
    );
    let config =
        std::fs::read_to_string(common::committed_config_file("released")).expect("the config");
    assert_eq!(
        config
            .lines()
            .filter(|line| *line == "id = \"released-hold-marker\"")
            .count(),
        1
    );
    let body = common::task_body("released");
    assert!(body.contains("--input hold=released-hold-marker"), "{body}");
}

/// The committed task records its family, then checks the one row, as every
/// sibling tracker gate does — and carries no shell of its own.
#[test]
fn the_committed_task_records_then_checks_the_one_row() {
    let block = common::task_block_template("released").expect("[tasks.released]");
    let argv = common::task_value(&block, "run");
    assert!(argv.contains("record derive released"), "{argv}");
    assert!(argv.contains(&format!("check --rule '{ROW}'")), "{argv}");
    assert_eq!(argv.matches("{{vars.batten}} ").count(), 2, "{argv}");
    assert_eq!(common::task_value(&block, "dir"), "{{cwd}}");
    assert!(common::task_value(&block, "shell").is_empty(), "{argv}");
}

/// THE CALL SHAPE BEFORE THE RELEASE GLOB EXISTED (CLOUD-2906): `tag` and
/// `hold` alone still record, the glob read from the tag's own prefix. A
/// consumer task written against that shape must not start exiting 1.
#[test]
fn the_tag_and_hold_call_shape_still_records() {
    let dir = tagged("old-shape", &[]);
    let declared = declared();
    let inputs: std::collections::BTreeMap<String, String> = [
        ("tag".to_owned(), "v0.0.2".to_owned()),
        ("hold".to_owned(), "released-hold-marker".to_owned()),
    ]
    .into();
    let text = batten::released::reading(
        &inputs,
        declared.config.board().as_ref(),
        declared.config.patterns(),
        &dir,
        "",
    )
    .expect("the old call shape records");
    assert!(text.contains("range\tv0.0.1..v0.0.2\n"), "{text}");
}

/// `batten release previous` (CLOUD-2906): the nearest ancestor RELEASE under
/// the glob. A pre-release and a `dev/` tag nearer the head are never the
/// predecessor; the first release has none (an empty line); a tag that is not
/// a release is exit 2.
#[test]
fn release_previous_names_the_nearest_ancestor_release_only() {
    let dir = tagged(
        "previous",
        &[
            ("feat: a candidate\n\nRefs: CLOUD-4\n", &["v0.0.3-rc.1"][..]),
            (
                "feat: a dev build\n\nRefs: CLOUD-5\n",
                &[
                    "dev/v0.0.3-dev.pr1.20261124050057",
                    "v0.0.3-dev.pr1.20261124050057",
                ][..],
            ),
            ("fix: the release\n\nRefs: CLOUD-6\n", &["v0.0.3"][..]),
        ],
    );
    let previous = |tag: &str| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = batten::release::run_previous(&dir, tag, "v[0-9]*", &mut out, &mut err)
            .expect("the streams take a write");
        (code, String::from_utf8_lossy(&out).into_owned())
    };
    let (code, text) = previous("v0.0.3");
    assert_eq!(
        (code, text.as_str()),
        (batten::exit::ExitCode::Success, "v0.0.2\n")
    );
    let (code, text) = previous("v0.0.1");
    assert_eq!(
        (code, text.as_str()),
        (batten::exit::ExitCode::Success, "\n")
    );
    let (code, _) = previous("v0.0.3-rc.1");
    assert_eq!(code, batten::exit::ExitCode::Violation);
}

// ---------------------------------------------------------------------------
// THE DECISION, IN PROCESS (CLOUD-2904). Every case above the line below calls
// `batten::released::judge` over an already-read release — the history the
// fixture clone's two tags would hand it — and decides the record with the
// preset the committed row loads (`batten::released::refusals`). The git half
// is the task's, proved wired by the `mise` cases further down.
// ---------------------------------------------------------------------------

/// A full sha the modelled history carries, one per commit.
const fn sha(n: u8) -> &'static str {
    match n {
        1 => "1111111111111111111111111111111111111111",
        2 => "2222222222222222222222222222222222222222",
        3 => "3333333333333333333333333333333333333333",
        _ => "4444444444444444444444444444444444444444",
    }
}

/// The tip of `v0.0.2`, the commit `rev-parse HEAD` named in the clone.
const TIP: &str = "3333333333333333333333333333333333333333";

/// What each modelled tag ships: its range, its messages, its commits. The
/// shape of the fixture clone: `v0.0.1` naming CLOUD-1; `v0.0.2` adding
/// CLOUD-2 and CLOUD-3; `v0.0.3` a chore-only release.
fn history(tag: &str) -> (&'static str, &'static str, &'static [u8]) {
    match tag {
        "v0.0.1" => ("v0.0.1", "feat: the first thing\n\nRefs: CLOUD-1\n", &[1]),
        "v0.0.2" => (
            "v0.0.1..v0.0.2",
            "feat: the second thing\n\nRefs: CLOUD-2\n\nfix: the third thing\n\nRefs: CLOUD-3\n",
            &[2, 3],
        ),
        _ => ("v0.0.2..v0.0.3", "chore: release v0.0.3\n", &[4]),
    }
}

/// The committed authority's board, patterns and hold marker, loaded once.
struct Declared {
    config: batten::config_model::Config,
}

fn declared() -> Declared {
    declared_with(&common::declared_board())
}

fn declared_with(board: &str) -> Declared {
    // ONE DIRECTORY PER CASE: every case reaches this through `decided`, and
    // a shared name let two cases write one authority at once.
    let case = std::thread::current()
        .name()
        .unwrap_or("main")
        .replace("::", "-");
    let dir = common::scratch(&format!("released-declared-{case}"));
    common::write(&dir, "batten.toml", &authority(board));
    let config = batten::loader::config::load(&dir.join("batten.toml")).expect("the authority");
    Declared { config }
}

/// `judge` over the modelled `tag`, then the preset over its record:
/// `(exit, record + one `batten deny` line per refusal)` on the task's table.
fn decided(tag: &str, stdin: &str) -> (Option<i32>, String) {
    decided_with(&common::declared_board(), tag, stdin)
}

/// [`decided`] under `board` in place of the committed `[board]` table.
fn decided_with(board: &str, tag: &str, stdin: &str) -> (Option<i32>, String) {
    use std::fmt::Write as _;
    let declared = declared_with(board);
    let patterns = declared.config.patterns();
    let board = declared.config.board().as_ref();
    let inputs: std::collections::BTreeMap<String, String> =
        [("hold".to_owned(), "released-hold-marker".to_owned())].into();
    let hold = batten::released::held_by(patterns, &inputs).expect("the hold row");
    let grammar = batten::ready::Grammar::resolve(patterns).expect("the grammar");
    let (range, messages, shas) = history(tag);
    let commits: std::collections::BTreeSet<String> =
        shas.iter().map(|n| sha(*n).to_owned()).collect();
    let resolve = |given: &str| {
        (1..=4)
            .map(sha)
            .find(|full| *full == given)
            .map(str::to_owned)
    };
    let release = batten::released::Release {
        range,
        messages,
        commits: &commits,
        resolve: &resolve,
    };
    let root = common::at_root(".");
    let record =
        match batten::released::judge(&release, &hold, &grammar, board, patterns, &root, stdin) {
            Ok(record) => record,
            Err(why) => return (Some(1), format!("{why:#}")),
        };
    let found = batten::released::refusals(&record).expect("the preset decides");
    let mut text = record;
    for violation in &found {
        let rule = violation.rule.as_deref().unwrap_or_default();
        let pointer = batten::verdict::render_subjects(&violation.subjects);
        let _ = writeln!(text, "batten deny {rule} at {pointer}");
    }
    (Some(if found.is_empty() { 0 } else { 2 }), text)
}

/// Whether any refusal points at `id`.
fn points_at(text: &str, id: &str) -> bool {
    text.lines()
        .filter_map(|line| line.strip_prefix(&format!("batten deny {RULE} at ")))
        .any(|pointer| pointer == id || pointer.starts_with(&format!("{id} ")))
}
