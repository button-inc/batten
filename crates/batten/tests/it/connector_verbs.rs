//! CLOUD-312 row 4: the three connector verbs AGENTS.md rules on, as config
//! rather than as `connector-verb-guard.sh`.
//!
//! A `.claude/settings.json` permission rule must name its server as a LITERAL,
//! and a claude.ai connector's exposed name is chosen per registration episode by
//! the host — readable at session start, a UUID after a reconnect. The literal
//! that would match the second is an account-specific identifier, which
//! non-negotiable rule 1 keeps out of committed config. So the verdict has to key
//! on the tool's final segment, which is what `Rule::selects_tool` does.
//!
//! **THE SUBSTRING HAZARD IS STRUCTURAL, NOT DEFENDED.**
//! `unsubscribe_pr_activity` ends with `subscribe_pr_activity`; the guard needed a
//! hand-rolled left bound on `__` to stop an unbounded suffix test denying a verb
//! it had no verdict on. `strip_suffix` leaves `un`, which does not end in `__`, so
//! the row cannot reach the wrong verb at all.
//!
//! ─── CLOUD-908's MAPPING, row 4 ──────────────────────────────────────────────
//!
//! `tests/connector-verb-guard.bats`, eighteen cases, every one placed.
//!
// carried: "connector-verb-guard.bats::a subscribe under the readable name is denied" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::send_later under the readable name is denied" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::create_trigger under the readable name is denied" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::a subscribe under a UUID server name is denied" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::send_later under a UUID server name is denied" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::an unsubscribe under the readable name is left undecided" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::an unsubscribe under a UUID server name is left undecided" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::the unsubscribe suffix is not swallowed by the subscribe suffix" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::a verb with no server prefix is still decided" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::a tool merely CONTAINING a decided verb is not decided" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::an unrelated tool gets no decision" crates/batten/tests/it/connector_verbs.rs
// carried: "connector-verb-guard.bats::every deny rule in the committed settings names a covered suffix" crates/batten/tests/it/mcp_allow.rs
//!
//! SUBSUMED — the plumbing became the engine's, which is what a migration should
//! produce.
//!
// subsumed: "connector-verb-guard.bats::a payload with no tool_name gets no decision" crates/batten/tests/it/cli.rs
// subsumed: "connector-verb-guard.bats::unparseable stdin gets no decision rather than a deny" crates/batten/tests/it/cli.rs
//!
//! CHANGED — four, and three of them are one cause: the coverage flags are gone,
//! because the fact they published is the engine's now (`batten policy tools`).
//!
// changed: "connector-verb-guard.bats::--covers prints every suffix the guard decides, and nothing else" crates/batten/tests/it/cli.rs the guard's `--covers` is `batten policy tools`, which reads the committed rows rather than a script's `case` arms — one authority for the fact instead of two. Asserted over the real config in `policy_tools_names_every_mediated_selector`
// changed: "connector-verb-guard.bats::--covers-allow publishes the arm a connector control can override" crates/batten/tests/it/mcp_allow.rs the engine has no allow arm to publish: a row is `deny` or `warn`, so the set this flag existed to expose is empty BY CONSTRUCTION rather than by measurement. `mcp-allow-check` still probes any surviving guard for it, and its own stand-in case is what keeps that half exercised
// changed: "connector-verb-guard.bats::no suffix is published as pre-approved and denied at once" crates/batten/tests/it/cli.rs unconstructible now, for the reason above: with no allow arm there is no second set to contradict the deny set. The property it protected — one verdict per verb — is the rule table's own, since two rows cannot both select one tool and disagree about severity without `config-lint` reporting it
// changed: "connector-verb-guard.bats::the bypass silences every arm" crates/batten/tests/it/guardrail_bypass.rs BATTEN_CONNECTOR_VERB_BYPASS is gone; a mediated deny takes the engine's own hatch, the consolidation rows 1-3 and 6 record
//!
//! THE SURVIVING GATE'S OWN RENAME OWES AN ARM, for the reason row 3's block
//! records: a renamed case is a deleted case to anything reading names.
//!
// changed: "mcp-allow-check.bats::a deny whose suffix a guard covers passes under any server spelling" crates/batten/tests/it/mcp_allow.rs what backs the coverage is a `tool`-keyed row rather than a guard now, so the case says so — and it doubles as the seam's end-to-end assertion, passing only if `batten policy tools` reaches that gate. The predicate is untouched
//!
//! ─── CLOUD-909's REPLAY, row 4 ───────────────────────────────────────────────
//!
// THE BASE REV WAS UNRESOLVABLE, and the class is worth naming rather than
// just repairing. It read `bdb2af6`, which is in no branch and no tag in this
// repository — a PRE-REBASE sha, written while the retiring branch was still on
// its own history and invalidated the moment `land` rebased it onto `main`. The
// row then points at a commit that will never exist again, so `mise run replay`
// exits 2 for every row in the tree, not only this one. Nothing catches that:
// `replay` is off the landing path by design, so a declaration can rot between
// runs with every gate green.
//
// `01e9534` is `773a8fc^` — the commit before the one that retired this guard —
// and both the dying suite and the dying program are present there, checked.
// replay-call: tests/connector-verb-guard.bats 01e9534 mise-tasks/connector-verb-guard.sh review watch refused deny=2 allow=0

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::PathBuf;

use common::{run, stderr};

/// This repository's own rows, as committed — never a fixture rewriting them.
/// This repository's three decided rows, as committed — copied out of
/// `batten.toml` by id, never a fixture rewriting them (CLOUD-2904).
fn repo(name: &str) -> PathBuf {
    let rows: Vec<(&str, &str, &str)> = DECIDED
        .iter()
        .map(|(_, rule)| ("rule", "id", *rule))
        .collect();
    common::rows_repo(name, &common::committed_rows(&rows), "main", &[])
}

fn payload(tool: &str) -> String {
    let tool = batten_facts::json::to_string(tool).expect("a tool name is encodable");
    format!("{{\"hook_event_name\":\"PreToolUse\",\"tool_name\":{tool},\"tool_input\":{{}}}}")
}

/// The three verbs, and the rows that decide them.
const DECIDED: &[(&str, &str)] = &[
    ("subscribe_pr_activity", "review watch refused"),
    ("send_later", "timer mint refused"),
    ("create_trigger", "event mint refused"),
];

/// CARRIES: every "is denied" case, under the readable name, under a UUID, and
/// with no server prefix at all.
///
/// MEASURED 2026-08-19 (CLOUD-178): the committed file allowed two connectors by
/// name while the host exposed both under UUIDs, so two calls answered "requires
/// approval" from inside an allow list that reads as covering them. A second
/// literal spelling is still a literal, which is why the verdict keys on the final
/// segment and never on the server.
#[test]
fn every_spelling_of_a_decided_verb_is_refused() {
    let repo = repo("row4-spellings");
    for (verb, rule) in DECIDED {
        for tool in [
            format!("mcp__Claude_Code_Remote__{verb}"),
            format!("mcp__bf7c680d-5fdc-5ef4-b4a0-abadb619bf0a__{verb}"),
            format!("mcp__claude_ai_Remote__{verb}"),
            // No server prefix at all, which is a shape a host may expose.
            (*verb).to_owned(),
        ] {
            let refusal =
                common::adjudicate_output(&repo, &["--harness", "exit-code"], &payload(&tool));
            assert_eq!(
                refusal.status.code(),
                Some(2),
                "whatever name the host minted, this verb is denied: {tool}"
            );
            let text = stderr(&refusal);
            // CLOUD-1286 took the `Refused by` framing off the line; the rule id
            // is still the engine's attribution and ends the HEAD, which is the
            // stricter read of the same question.
            //
            // The head rather than the whole line since CLOUD-1637: a first
            // sighting appends `— <gloss>; <routes>`, so the line ends with a
            // route target. On a repeat the head IS the line.
            assert!(
                crate::common::refusing_rule(&text).as_deref() == Some(rule),
                "{tool} must be refused by {rule}, got: {text}"
            );
        }
    }
}

/// CARRIES: "an unsubscribe … is left undecided" (both spellings), "the
/// unsubscribe suffix is not swallowed by the subscribe suffix", "a tool merely
/// CONTAINING a decided verb is not decided", and "an unrelated tool gets no
/// decision".
///
/// **THE CASE THIS ROW COULD MOST EASILY GET WRONG.**
/// `unsubscribe_pr_activity` ends with `subscribe_pr_activity`, so an unbounded
/// suffix test denies a verb this policy has no verdict on — and it fails as the
/// INVERSE of the author's intent rather than as a refusal, which is the silent
/// direction. The guard carried a hand-rolled `__` bound for it; `selects_tool`
/// makes it structural.
#[test]
fn a_verb_merely_containing_a_decided_one_is_untouched() {
    let repo = repo("row4-bounds");
    for tool in [
        // The measured hazard, under both spellings.
        "mcp__Claude_Code_Remote__unsubscribe_pr_activity",
        "unsubscribe_pr_activity",
        "mcp__bf7c680d-5fdc-5ef4-b4a0-abadb619bf0a__unsubscribe_pr_activity",
        // Neighbours on the other side of the boundary.
        "mcp__x__resubscribe_pr_activity",
        "mcp__x__subscribe_pr_activity_v2",
        "mcp__x__send_later_maybe",
        "mcp__x__create_trigger_draft",
        // And an ordinary unrelated verb.
        "mcp__Linear__list_issues",
        "Read",
    ] {
        let output = common::adjudicate_output(&repo, &["--harness", "exit-code"], &payload(tool));
        let text = stderr(&output);
        for (_, rule) in DECIDED {
            assert!(
                !text.contains(rule),
                "{rule} has no verdict on {tool}, got: {text}"
            );
        }
        assert_eq!(
            output.status.code(),
            Some(0),
            "and nothing else in the committed policy decides it either: {tool}"
        );
    }
}

/// Each refusal names the remedy for the verb it refused, not a generic one.
///
/// CLOUD-437's clause: a migrated gate's refusal text must still name its remedy,
/// and a deny reaches the model as the entire explanation (CLOUD-122). Per row
/// rather than one phrase for all three, because that is what caught this test
/// being wrong: it demanded `mise run land` from the `send_later` refusal, where
/// that verb's actual remedy is to background the command and read its exit. A
/// generic assertion would have passed over the mismatch.
#[test]
fn each_refusal_names_its_own_remedy() {
    let repo = repo("row4-remedy");
    for (verb, remedy) in [
        // A subscription is what `land` replaces, so the loop is the remedy.
        ("subscribe_pr_activity", "batten land lap"),
        // A timer is what a backgrounded task's exit replaces.
        ("send_later", "act on its exit"),
        ("create_trigger", "act on its exit"),
    ] {
        let refusal = common::adjudicate_output(
            &repo,
            &["--harness", "exit-code"],
            &payload(&format!("mcp__Claude_Code_Remote__{verb}")),
        );
        assert_eq!(refusal.status.code(), Some(2), "{verb} is refused");
        let text = stderr(&refusal);
        // CLOUD-1286: the remedy is one hop from the rule id on the line, and
        // this case asserts it PER ROW. CLOUD-2075 labels the id, so it is read
        // off the line rather than guessed from word positions.
        let id = crate::common::refusing_rule(&text)
            .unwrap_or_else(|| panic!("{verb}: a deny labels its rule: {text}"));
        // The row's own text, as the resolved authority carries it (what
        // `policy rule <id>` prints), read in process.
        let resolved = batten::loader::resolve::resolve(
            &batten::loader::config::ParseCache::off(),
            &repo,
            &batten::Overrides::default(),
        )
        .expect("the fixture resolves");
        let explained_text = resolved
            .rules
            .iter()
            .find(|rule| rule.id == id)
            .and_then(|rule| rule.reason.clone())
            .unwrap_or_else(|| panic!("{verb}: the row {id} resolves with a reason"));
        assert!(
            explained_text.contains(remedy),
            "{verb}'s refusal must reach its own remedy ({remedy}), got: {explained_text}"
        );
    }
}

/// `batten policy tools` names every `mediated_call` row's `tool` from the
/// committed config — the fact the guard's `--covers` used to restate.
///
/// Fails by: the scope filter inverted, which lists the tools of every row
/// that is NOT a mediated call and drops the three decided verbs.
#[test]
fn policy_tools_names_every_mediated_selector() {
    let dir = repo("connector-verbs-policy-tools");
    let output = run(&dir, &["policy", "tools"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    let names: Vec<&str> = said.lines().collect();
    for (verb, _) in DECIDED {
        assert!(names.contains(verb), "{verb} missing: {said}");
    }
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(names, sorted, "one sorted, deduplicated list");
}

/// A row the census never sees, planted before the committed rows: one
/// refusing `subscribe_pr_activity` under another id, one deciding a neighbour.
const PLANTED: &str = "[[rule]]\nid = \"review watch other\"\nkind = \"shape\"\nscope = \"mediated_call\"\nseverity = \"deny\"\ntool = \"{tool}\"\nreason = \"planted\"\n\n";

/// THE CENSUS CAN FAIL, BOTH WAYS (CLOUD-2904): the fast, in-process proof for
/// the whole-config census the `shape-census` step runs at verify
/// (`cli::the_committed_shape_rules_fire_on_every_banned_shape` and
/// `cli::the_committed_config_decides_no_allowed_call`). A conflicting row
/// takes the attribution from the committed one, which the deny arm's
/// `refusing_rule` check reads; a row deciding a neighbour refuses a call the
/// allow arm requires to pass.
#[test]
fn a_planted_row_trips_the_census_both_ways() {
    let rows: Vec<(&str, &str, &str)> = DECIDED
        .iter()
        .map(|(_, rule)| ("rule", "id", *rule))
        .collect();
    let committed = common::committed_rows(&rows);
    let with = |tool: &str| {
        let planted = PLANTED.replace("{tool}", tool);
        // Planted after the header lines and before the committed rows, so it is
        // declared first.
        committed.replacen("\n\n", &format!("\n\n{planted}"), 1)
    };
    // The deny arm: the committed row no longer attributes the refusal.
    let dir = common::rows_repo(
        "census-planted-deny",
        &with("subscribe_pr_activity"),
        "main",
        &[],
    );
    let refusal = common::adjudicate_output(
        &dir,
        &["--harness", "exit-code"],
        &payload("mcp__Claude_Code_Remote__subscribe_pr_activity"),
    );
    let text = stderr(&refusal);
    assert_ne!(
        crate::common::refusing_rule(&text).as_deref(),
        Some("review watch refused"),
        "a conflicting row must move the attribution the census reads: {text}"
    );
    // The allow arm: a neighbour is now decided.
    let dir = common::rows_repo(
        "census-planted-allow",
        &with("resubscribe_pr_activity"),
        "main",
        &[],
    );
    let decided = common::adjudicate_output(
        &dir,
        &["--harness", "exit-code"],
        &payload("mcp__x__resubscribe_pr_activity"),
    );
    assert_eq!(
        decided.status.code(),
        Some(2),
        "a row deciding a neighbour must refuse it: {}",
        stderr(&decided)
    );
}
