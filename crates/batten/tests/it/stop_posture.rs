//! `prose report duplicate` over the compiled binary (CLOUD-1051).
//!
//! # The defect this file exists because of, stated first
//!
//! The module shipped with sixteen `test_` rules, all green, and **never fired
//! on any event**. `adjudicate` returns `Allow` at `Stop` before any rule is
//! read — CLOUD-889's runaway removed by construction — so a `mediated_call`
//! module was unreachable at the one moment that projects the field it reads.
//! Its own suite could not see that: a `with input as` case fabricates the very
//! shape the engine may be unable to produce.
//!
//! That is exactly the class `rules/policy-modules.md` names, and this
//! is the tier it names as the only one that can catch it. Every case below runs
//! `batten adjudicate --harness claude-code` against a real payload and reads what a
//! host would read.
//!
//! # RETIREMENT LEDGER, PER PATH — what `shell retire partial` reads
//!
//! The program's successor is the engine's own Stop routine rather than a
//! module, because four of `stop-guard`'s five rules spawn or read the tree and
//! `RuleKind::scopes` pairs every spawning kind with `RuleScope::Tree` alone.
//! The suite's successor is the module, which is where the one rule that COULD
//! be a predicate went.
//!
// THE PROGRAM THIS MODULE MADE REDUNDANT (CLOUD-1717). `stop-posture-check.sh`
// and `policy/stop-posture.rego` decided the same question from the same bytes:
// the shell read `last_assistant_message` off stdin, the module reads it off the
// `Stop` payload. The row's own words were "already ported — retire it, don't
// port it", and this is that retirement: nothing new is written, the shell's
// nineteen cases are mapped onto the module's own and the program goes.
//
// The module carries `hedge-unread` over the same conjunct the program's row
// covered, so the sweep keeps a live mutation on the surviving surface.
// carried: mise-tasks/stop-posture-check.sh policy/stop-posture.rego kind:mechanism crates/batten/tests/it/stop_posture.rs
// carried: tests/stop-posture-check.bats policy/stop-posture.rego kind:mechanism crates/batten/tests/it/stop_posture.rs
// carried: "the first tell AGENTS.md names fires" policy/stop-posture.rego kind:mechanism
// carried: "the second tell AGENTS.md names fires" policy/stop-posture.rego kind:mechanism
// carried: "the inflection that a closed two-item list would have missed fires" policy/stop-posture.rego kind:mechanism
// carried: "the report carries a count" policy/stop-posture.rego kind:mechanism
// carried: "THE WITNESSED MISS: the CLOUD-347 sentence fires" policy/stop-posture.rego kind:mechanism
// carried: "the asymmetry is gone: mentioning is a flagging verb under BOTH openers" policy/stop-posture.rego kind:mechanism
// carried: "every opener carries the witnessed verb" policy/stop-posture.rego kind:mechanism
// carried: "an UNWITNESSED near-miss stays out — that is the line against inventing a list" policy/stop-posture.rego kind:mechanism
// carried: "the report never echoes the sentence it judged" policy/stop-posture.rego kind:mechanism
// carried: "a code span carrying the tell does not fire" policy/stop-posture.rego kind:mechanism
// carried: "a double-quoted span carrying the tell does not fire" policy/stop-posture.rego kind:mechanism
// carried: "a block quote carrying the tell does not fire" policy/stop-posture.rego kind:mechanism
// carried: "a fenced block carrying the tell does not fire" policy/stop-posture.rego kind:mechanism
// carried: "a LINE-WRAPPED quoted span carrying the tell does not fire" policy/stop-posture.rego kind:mechanism
// carried: "reporting a measured value is not hedged framing" policy/stop-posture.rego kind:mechanism
// carried: "a command flag is not hedged framing" policy/stop-posture.rego kind:mechanism
// carried: "a plainly stated finding with a durable home does not fire" policy/stop-posture.rego kind:mechanism
// changed: "empty stdin is clean rather than an error" policy/stop-posture.rego kind:mechanism the input surface moved: the shell read the message on stdin, so an empty stream was a real state it had to answer for. The module is handed the `Stop` payload and an absent `last_assistant_message` is a missing FIELD, which `a_tool_call_carries_no_final_message` decides as silence. Same verdict, different question, so it is recorded as a divergence rather than a carry
// carried: "a clean message produces no output at all" policy/stop-posture.rego kind:mechanism
// carried: mise-tasks/stop-guard.sh crates/batten/src/lib.rs kind:mechanism crates/batten/tests/it/stop_posture.rs
//
// CLOUD-1163's unlanded unit. The program was spawned by `stop_nudges` with
// EMPTY stdin and no arguments, and read `batten state list` back from the
// binary that had just written it; the successor reads the store in process.
// carried: mise-tasks/unlanded-check.sh crates/batten/src/lib.rs kind:mechanism crates/batten/tests/it/stop_posture.rs
// carried: tests/unlanded-check.bats crates/batten/src/lib.rs kind:mechanism crates/batten/tests/it/stop_posture.rs
//
// carried: "an unlanded finding on this ref is reported" crates/batten/src/lib.rs kind:mechanism
// carried: "the pointer names the rule and a count, and carries nothing else" crates/batten/src/lib.rs kind:mechanism
// carried: "another branch's finding is not this turn's" crates/batten/src/lib.rs kind:mechanism
// carried: "a resolved finding says nothing" crates/batten/src/lib.rs kind:mechanism
// carried: "a rule that did not look is not a finding" crates/batten/src/lib.rs kind:mechanism
// carried: "another rule's finding is not this one" crates/batten/src/lib.rs kind:mechanism
// carried: "it asks once per HEAD, then goes quiet" crates/batten/src/lib.rs kind:mechanism
// carried: "a new commit earns a fresh pointer" crates/batten/src/lib.rs kind:mechanism
// SUITE-QUALIFIED, because `stop-guard.bats` carried a case of the same name
// and an unqualified arm cannot say which of the two it accounts for.
// carried: "unlanded-check::the bypass is honoured" crates/batten/src/lib.rs kind:mechanism
// carried: "an empty listing is silence" crates/batten/src/lib.rs kind:mechanism
//
// changed: "no binary is silence, never a verdict" crates/batten/src/lib.rs kind:mechanism unreachable by construction rather than handled: the reader IS the binary now, so the case the program guarded against — `command -v batten` finding nothing — cannot arise. An absent store is the remaining could-not-look and is silent for the same reason
// changed: "a line the reader cannot parse is skipped, never judged" crates/batten/src/lib.rs kind:mechanism there is no line to parse. The program read `batten state list` back as text from the binary that had just written it; the successor reads the records `findings::load_all` returns, so a malformed pointer line is not a state the reader can be in. The fail-closed direction it protected is kept as the `Observed(count) if count > 0` arm, where `skipped` and `errored` are still not findings
// carried: tests/stop-guard.bats policy/stop-posture.rego crates/batten/tests/it/stop_posture.rs
//!
//! # RETIREMENT LEDGER — `tests/stop-guard.bats`, 33 cases
//!
//! CARRIED — the property survives, proved here or in the module's own suite.
//!
// carried: "a turn whose final message carries the tell is kicked" crates/batten/tests/it/stop_posture.rs
// carried: "the kick names the rule and the durable destination" crates/batten/tests/it/stop_posture.rs
// carried: "the kick declares the Stop event, so the harness routes it as feedback" crates/batten/tests/it/stop_posture.rs
// carried: "the kick is valid JSON on stdout" crates/batten/tests/it/stop_posture.rs
// carried: "the re-entry caused by a previous kick is not kicked again" crates/batten/tests/it/stop_posture.rs
// carried: "A CLEAN FINAL MESSAGE IS ANSWERED WITH SILENCE" crates/batten/tests/it/stop_posture.rs
// carried: "a turn that says it is stopping is not re-prompted" policy/stop-posture.rego
// carried: "an ordinary answer to a question is not re-prompted" policy/stop-posture.rego
// carried: "an absent last_assistant_message costs the first rule and nothing else" crates/batten/tests/it/stop_posture.rs
// carried: "stop-guard::the bypass is honoured" crates/batten/tests/it/stop_posture.rs
// carried: "the guard never exits non-zero, so it cannot surface as a hook error" crates/batten/tests/it/stop_posture.rs
// carried: "a turn that strands a finding is pointed at, and the turn still ends" crates/batten/tests/it/stop_posture.rs
// carried: "POINTER, NEVER PAYLOAD: the advisory carries no byte of the turn's prose" crates/batten/tests/it/stop_posture.rs
// carried: "the advisory says what to do, since a coordinate alone is not an instruction" crates/batten/tests/it/stop_posture.rs
// carried: "the shipped rule keeps precedence when both would fire" crates/batten/tests/it/stop_posture.rs
// carried: "a turn that strands nothing is silent" crates/batten/tests/it/stop_posture.rs
// carried: "an unreadable transcript manufactures no advisory" crates/batten/tests/it/stop_posture.rs
// carried: "the recursion bound still holds for the second rule" crates/batten/tests/it/stop_posture.rs
// carried: "A FILED ROW NAMING THIS BRANCH'S OWN DIFF IS POINTED AT, BEFORE ANY CI" crates/batten/tests/it/filed_here.rs
// carried: "the punt pointer carries no prose from the row" crates/batten/tests/it/filed_here.rs
// carried: "the punt rule yields to the measured posture rule" crates/batten/tests/it/stop_posture.rs
// carried: "a branch with no filed row names none" crates/batten/tests/it/filed_here.rs
// carried: "UNLANDED WORK AT A DECLARED STOPPING POINT IS POINTED AT" crates/batten/tests/it/stop_posture.rs
// carried: "the unlanded pointer carries no transcript text and no store key" crates/batten/tests/it/stop_posture.rs
// carried: "the unlanded rule yields to the measured posture rule" crates/batten/tests/it/stop_posture.rs
// carried: "landed work is silent" crates/batten/tests/it/stop_posture.rs
//!
//! SUBSUMED — the plumbing became the engine\'s, which is what a migration should
//! produce. Each names the general property that now covers it.
//!
// subsumed: "the recursion bound survives a garbage stop_hook_active rather than proceeding" crates/batten/src/hook.rs kind:mechanism
// subsumed: "the Stop hook is registered in settings" mise-tasks/hooks-wiring-check.sh
// subsumed: "the Stop entry declares no matcher, which the event does not support" mise-tasks/hooks-wiring-check.sh
//!
//! CHANGED — behaviour that diverges deliberately, each with its reason.
//!
// changed: "stop-guard.bats::the punt pointer fires once and then goes quiet for that row" crates/batten/src/lib.rs kind:mechanism the suppression key is the finding's POINTER, which is the path rather than the row id: a `Finding` carries its first path-bearing subject and the id travels as a subject the engine does not project onto the struct. One nudge per PATH per branch, not one per row
// changed: "stop-guard.bats::a second row still gets its own pointer after the first is spent" crates/batten/src/lib.rs kind:mechanism same cause: two rows overlapping DIFFERENT paths each get their own pointer, and two rows overlapping the same path share one. The retired suite keyed on the id, which the engine no longer carries into the struct
// changed: "stop-guard.bats::EVERY ROW THE BRANCH FILED IS ENUMERATED FOR RE-EVALUATION" crates/batten/src/lib.rs kind:mechanism the checklist reads the `board-writes` record directly rather than re-deriving the set from findings, so it still enumerates by id — which is why the id survives here and not in the pointer above
// changed: "stop-guard.bats::the checklist repeats only when the set changes" crates/batten/src/lib.rs kind:mechanism suppression is per SET rather than per row, keyed on the record's own contents; the retired suite keyed on a file the shell wrote, which no longer exists
//!
//! THE PUNT POINTER NAMES THE PATH, NOT THE ROW, and the suppression key moved
//! with it. A `Finding` carries its first path-bearing subject as its pointer and
//! the row\'s id travels as an ordered subject the engine does not project onto
//! the struct — so the nudge names the tracked file and the receipt is keyed on
//! it. That is the half an agent must act on ("finish it now while the file is
//! open") and the id is one board read away, but it is a real narrowing of what
//! the nudge says and is recorded rather than glossed. The checklist keeps its
//! ids, because it reads them off the recorder\'s record directly.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use batten::capture::StreamedChild as _;

use std::fmt::Write as _;

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use common::{batten, scratch, scratch_repo};

/// The committed module, the rows it needs, and nothing else.
///
/// The module is COPIED from `policy/`, never re-typed, so this fixture cannot
/// drift from what ships. The pattern and verdict rows are re-declared because a
/// fixture config is a whole authority — house style §8 admits no directory walk
/// and no merge — and because the load-time registry check refuses a token no
/// row declares.
const CONFIG: &str = r#"version = 1

[[pattern]]
id = "md-fenced-block"
regex = '```[^`]*```'

[[pattern]]
id = "md-code-span"
regex = '`[^`]*`'

[[pattern]]
id = "md-quoted-span"
regex = '"[^"]*"'

[[pattern]]
id = "md-block-quote"
regex = '(?m)^[[:space:]]*>[^\n]*'

[[pattern]]
id = "hedged-flag-framing"
regex = "(?i)worth (noting|flagging|mentioning|naming)|one thing (I would|I['’]?d|to) (flag|note)|I['’]?d (flag|note) (that|one)|I would (flag|note) that|I should (note|flag)|(it|that)['’]?s worth (noting|flagging|mentioning|naming)|bears (noting|flagging|mentioning|naming)"

[[verdict]]
id = "prose report duplicate"
gloss = "a finding was written as editorial instead of durably"
class = """
Chat stores nothing, so a finding's home is an issue or a memory. A sentence \
that flags one in passing is the double-write CLOUD-200 and CLOUD-248 exist to \
kill.
"""

[[verdict.route]]
id = "write it down"
kind = "issue"
target = "put it in the row that already owns it, or file one"

[[pattern]]
id = "deferral-offered"
regex = "Your call, |(?i:waiting on your call|both your call|a checkpoint with you)"

[[verdict]]
id = "turn ask early"
gloss = "the turn ended by offering back a decision the agent's own evidence settles"
class = """
A decision the evidence already settles, offered back as the human's.
"""

[[verdict.route]]
id = "do it"
kind = "issue"
target = "take the authorized action, or ask one yes/no on an override"

[[rule]]
id = "prose report duplicate"
kind = "policy"
scope = "mediated_call"
module = "policy/stop-posture.rego"
severity = "deny"

[[rule]]
id = "turn ask early"
kind = "policy"
scope = "mediated_call"
module = "policy/turn-ask.rego"
severity = "deny"

[[pattern]]
id = "deferral-promised"
regex = '(?i)\b(next branch|follow-?up|follow up|later branch|separate branch|in a later|after landing|goes on the|ships on the)\b'

[[pattern]]
id = "ready-issue-key"
regex = '[A-Z][A-Z0-9]*-[0-9]+'

[[verdict]]
id = "turn ship unnamed"
gloss = "the turn deferred work to a later branch without naming the row that holds it"
class = """
A deferral stated only in the final message is lost at compaction.
"""

[[verdict.route]]
id = "issue file first"
kind = "issue"
target = "file the deferred work, or name the row that already holds it"

[[rule]]
id = "turn ship unnamed"
kind = "policy"
scope = "mediated_call"
module = "policy/turn-defer.rego"
severity = "deny"
"#;

fn repo(name: &str) -> PathBuf {
    let dir = scratch_repo(name);
    fs::write(dir.join("batten.toml"), CONFIG).expect("write config");
    fs::create_dir_all(dir.join("policy")).expect("policy dir");
    install_modules(&dir);
    dir
}

/// The committed end-of-turn modules, copied rather than re-typed: `CONFIG`
/// registers a row for each (CLOUD-1954), and a fixture carrying one would fail to
/// load at the other's row rather than judge anything.
fn install_modules(dir: &Path) {
    for module in [
        "policy/stop-posture.rego",
        "policy/turn-ask.rego",
        "policy/turn-defer.rego",
    ] {
        let source = common::at_root(module)
            .canonicalize()
            .expect("the committed module is where its row says it is");
        fs::copy(source, dir.join(module)).expect("install committed module");
    }
}

/// A Claude `Stop` payload, as the host sends one.
fn stop_payload(message: &str, active: bool) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": common::session_id("s-1"),
        "stop_hook_active": active,
        "last_assistant_message": message,
    })
    .to_string()
}

/// A Claude `Stop` payload declaring plan mode (CLOUD-895).
///
/// The ONE difference from [`stop_payload`] is the host's `permission_mode`, so
/// a difference in outcome is attributable to the mode and to nothing else.
fn plan_mode_payload(message: &str) -> String {
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": common::session_id("s-1"),
        "stop_hook_active": false,
        "last_assistant_message": message,
        "permission_mode": "plan",
    })
    .to_string()
}

/// `batten hook` against the fixture's own state home.
///
/// **ISOLATED FOR EVERY CASE, not only the one that asserts silence.** This
/// delegates to [`hook_in`] rather than carrying its own ambient invocation, and
/// the reason is a defect measured twice on 2026-09-03.
///
/// The first reading looked like it touched one case: `a_turn_that_strands_
/// nothing_is_silent` went red inside a `land` lap and green on the next isolated
/// run of the same commit, because the real session's `unlanded` finding reached
/// the fixture. The explanation offered then was that only a silence-asserting
/// case is exposed, since an EXTRA advisory cannot falsify a case asserting a
/// specific one.
///
/// **That was wrong, and the next lap proved it**:
/// `a_stranded_finding_is_pointed_at_and_the_turn_still_ends` failed the same
/// way. The engine emits **at most one** nudge, ranked — two on a turn is how a
/// channel stops being read — so an ambient finding does not add to the expected
/// advisory, it DISPLACES it. Every case here is exposed, not just the silent
/// one.
///
/// `unlanded` reports once per HEAD sha and every lap rebases to a fresh one, so
/// the exposure is worst exactly while its author is landing: red on the lap,
/// green on the re-run, which is the shape that gets called a flake and re-run
/// until it passes.
fn hook(dir: &Path, payload: &str) -> Output {
    // Delegates rather than repeating the containment inline, and that is the
    // resolution of a genuine collision: `main` fixed this same defect in
    // parallel by setting the state home here directly. Both isolate the
    // findings store; `hook_in` additionally sets `GIT_CEILING_DIRECTORIES`, so
    // discovery cannot climb out of the fixture either — and a second inline
    // copy of the containment is the very shape that caused this bug, where
    // `hook` and `hook_in` disagreed about what a fixture owns.
    //
    // The parallel fix's measurement, kept because it is a different case than
    // the two below: `a_clean_final_message_says_nothing` failed with
    // `unlanded: 1 commit(s) not on the landing target`, read from the checkout
    // the suite was running in. It passes on a tree with nothing unlanded and
    // fails on any branch mid-development, which is every branch this suite is
    // ever run from.
    let home = dir.join("hook-home");
    fs::create_dir_all(&home).expect("home dir");
    hook_in(dir, &home, payload)
}

/// A repository whose branch carries a commit the landing target lacks, plus a
/// transcript declaring the turn complete — and an isolated state home.
///
/// Modelled on `done_not_landed.rs`'s own fixture, which is the suite that owns
/// this producer. `must_land_on` is declared rather than taken from a remote's
/// recorded default: the target ladder is the same either way, and a declared
/// key keeps the fixture free of a remote it would have to fake.
fn unlanded_fixture(name: &str) -> (PathBuf, PathBuf) {
    completion_fixture(name, true)
}

/// The same repository with the work already on the landing target.
fn landed_fixture(name: &str) -> (PathBuf, PathBuf) {
    completion_fixture(name, false)
}

/// Both fixtures, differing in ONE fact: whether `work` is ahead of `main`.
///
/// One builder rather than two, because the pair only discriminates if
/// everything else about them is identical — same config, same module, same
/// transcript, same marker.
fn completion_fixture(name: &str, diverge: bool) -> (PathBuf, PathBuf) {
    let root = scratch(name);
    let repo = root.join("repo");
    fs::create_dir_all(&repo).expect("repo dir");
    // COMPOSED, NOT APPENDED. `CONFIG` ends with a `[[rule]]` table, so a
    // top-level key added after it lands INSIDE that table and the row silently
    // gains a column it does not declare. `must_land_on` therefore goes beside
    // `version`, above every table; `[transcript]` is itself a table and is the
    // one thing that may be appended.
    fs::write(
        repo.join("batten.toml"),
        format!(
            "{}\n\n[transcript]\npath = \"session.jsonl\"\nharness = \"claude-code\"\n\n[hook.stop]\nunlanded = true\n",
            CONFIG.replacen("version = 1", "version = 1\nmust_land_on = \"main\"", 1)
        ),
    )
    .expect("write config");
    fs::create_dir_all(repo.join("policy")).expect("policy dir");
    install_modules(&repo);
    common::write(&repo, ".gitignore", "session.jsonl\n");
    common::write(&repo, "src/a.rs", "fn main() {}\n");
    common::git_in(&repo, &["init", "-q", "-b", "main", "."]);
    common::git_in(&repo, &["config", "user.name", "Fixture Author"]);
    common::git_in(&repo, &["config", "user.email", "fixture@example.com"]);
    common::git_in(&repo, &["add", "-A"]);
    common::git_in(&repo, &["commit", "-q", "-m", "chore: base"]);
    common::git_in(&repo, &["checkout", "-q", "-b", "work"]);
    if diverge {
        // THE WHOLE DIFFERENCE between the two fixtures: a commit on `work`
        // with no equivalent on `main`.
        common::write(&repo, "src/b.rs", "pub fn added() {}\n");
        common::git_in(&repo, &["add", "-A"]);
        common::git_in(&repo, &["commit", "-q", "-m", "add b"]);
    }
    // Untracked, like a real one: a host writes the transcript beside the
    // checkout, and committing it would assert a shape no consumer produces.
    let transcript = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/transcripts/completed-session.jsonl.in");
    let body =
        fs::read_to_string(&transcript).unwrap_or_else(|_| panic!("read {}", transcript.display()));
    common::write(&repo, "session.jsonl", &body);
    let home = root.join("home");
    fs::create_dir_all(&home).expect("home dir");
    (repo, home)
}

/// A `--depth 1` clone of [`completion_fixture`]'s repository, landing on
/// `origin/main`, with one local commit on `work` (CLOUD-2655). `main` carries
/// two commits, so the clone's history stops at a boundary.
fn shallow_completion_fixture(name: &str) -> (PathBuf, PathBuf) {
    let (origin, home) = completion_fixture(name, false);
    common::git_in(&origin, &["checkout", "-q", "main"]);
    let config = fs::read_to_string(origin.join("batten.toml")).expect("config");
    fs::write(
        origin.join("batten.toml"),
        config.replacen(
            "must_land_on = \"main\"",
            "must_land_on = \"origin/main\"",
            1,
        ),
    )
    .expect("write config");
    common::git_in(&origin, &["add", "-A"]);
    common::git_in(&origin, &["commit", "-q", "-m", "chore: land on origin"]);
    let root = origin.parent().expect("fixture root").to_path_buf();
    let url = format!("file://{}", origin.display());
    common::git_in(
        &root,
        &[
            "clone", "-q", "--depth", "1", "--branch", "main", &url, "clone",
        ],
    );
    let repo = root.join("clone");
    common::git_in(&repo, &["config", "user.name", "Fixture Author"]);
    common::git_in(&repo, &["config", "user.email", "fixture@example.com"]);
    common::git_in(&repo, &["checkout", "-q", "-b", "work"]);
    common::write(&repo, "src/b.rs", "pub fn added() {}\n");
    common::git_in(&repo, &["add", "src/b.rs"]);
    common::git_in(&repo, &["commit", "-q", "-m", "add b"]);
    let session = fs::read_to_string(origin.join("session.jsonl")).expect("transcript");
    common::write(&repo, "session.jsonl", &session);
    (repo, home)
}

/// [`unlanded_fixture`] in a repository that declares `landed_by = "person"`
/// (CLOUD-2656), with a bare remote holding `main`, and `work` pushed with `-u`
/// when `pushed`.
fn person_fixture(name: &str, pushed: bool) -> (PathBuf, PathBuf) {
    let (repo, home) = unlanded_fixture(name);
    let config = fs::read_to_string(repo.join("batten.toml")).expect("config");
    fs::write(
        repo.join("batten.toml"),
        config.replacen(
            "must_land_on = \"main\"",
            "must_land_on = \"main\"\nlanded_by = \"person\"",
            1,
        ),
    )
    .expect("write config");
    common::git_in(&repo, &["add", "batten.toml"]);
    common::git_in(&repo, &["commit", "-q", "-m", "chore: a person merges"]);
    let remote = repo.parent().expect("fixture root").join("remote.git");
    batten::gitwrite::init_bare_on_main(&remote).expect("a bare remote");
    common::git_in(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("utf-8 path"),
        ],
    );
    common::git_in(&repo, &["push", "-q", "origin", "main"]);
    if pushed {
        common::git_in(&repo, &["push", "-q", "-u", "origin", "work"]);
    }
    (repo, home)
}

/// A PUSHED BRANCH IN A PERSON-MERGES REPOSITORY HEARS THE MERGE IS HELD
/// (CLOUD-2656), and is not sent to `land`.
#[test]
fn a_person_landed_pushed_branch_hears_the_merge_is_held() {
    let (repo, home) = person_fixture("stop-person-pushed", true);
    let first = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let said = stdout_of(&first);
    assert!(said.contains("commit merge held"), "{said}");
    assert!(!said.contains("batten land lap"), "{said}");
}

/// ...and its Stop is never refused (CLOUD-2656).
#[test]
fn a_person_landed_pushed_branch_is_not_refused() {
    let (repo, home) = person_fixture("stop-person-pushed-free", true);
    let stop = || hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let said = stdout_of(&stop());
    assert!(said.contains("commit merge held"), "{said}");
    let second = stop();
    assert_eq!(
        second.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
}

/// AN UNPUSHED BRANCH IS REFUSED NAMING THE PUSH (CLOUD-2656): the agent's last
/// step in a person-merges repository is the push, never `land`.
#[test]
fn a_person_landed_unpushed_branch_is_refused_naming_the_push() {
    let (repo, home) = person_fixture("stop-person-unpushed", true);
    common::write(&repo, "src/c.rs", "pub fn later() {}\n");
    common::git_in(&repo, &["add", "-A"]);
    common::git_in(&repo, &["commit", "-q", "-m", "add c"]);
    let stop = || hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let first = stop();
    assert_eq!(
        first.status.code(),
        Some(0),
        "the first Stop is the advisory: {}{}",
        stdout_of(&first),
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(stdout_of(&first).contains("commit push missing"));
    let second = stop();
    let stderr = String::from_utf8_lossy(&second.stderr).into_owned();
    assert_eq!(second.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("commit push missing"), "{stderr}");
    assert!(stderr.contains("git push"), "{stderr}");
}

/// `[hook.stop] unpushed = true` REFUSES THE FIRST STOP OVER UNPUSHED COMMITS
/// (8 Dec), ahead of the advisory the case above hears with it off: a reclaim
/// takes what only this clone holds. Off, absent, it refuses nothing of its
/// own (CLOUD-3104, raise-only).
///
/// Fails by: the switch read as on for every consumer (the case above then
/// hears this refusal first), or not read at all (this case's first Stop then
/// passes as that one's does).
#[test]
fn an_opted_in_unpushed_gate_refuses_the_first_stop() {
    let (repo, home) = person_fixture("stop-person-unpushed-gate", true);
    let config = fs::read_to_string(repo.join("batten.toml")).expect("config");
    fs::write(
        repo.join("batten.toml"),
        config.replacen("unlanded = true\n", "unlanded = true\nunpushed = true\n", 1),
    )
    .expect("write config");
    common::git_in(&repo, &["add", "-A"]);
    common::git_in(&repo, &["commit", "-q", "-m", "chore: the unpushed gate"]);
    let first = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let stderr = String::from_utf8_lossy(&first.stderr).into_owned();
    assert_eq!(
        first.status.code(),
        Some(2),
        "{}{stderr}",
        stdout_of(&first)
    );
    assert!(stderr.contains("commit push missing"), "{stderr}");
}

/// A SHALLOW CLONE SAYS ONCE THAT IT COULD NOT LOOK (CLOUD-2655): the first
/// signalled Stop names `commit ship unknown` and the unshallow, the second is
/// silent, and neither refuses.
#[test]
fn a_shallow_clone_stop_says_once_it_could_not_look() {
    let (repo, home) = shallow_completion_fixture("stop-shallow");
    let first = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let said = stdout_of(&first);
    assert!(said.contains("commit ship unknown"), "{said}");
    assert!(said.contains("git fetch --unshallow"), "{said}");
    let second = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    assert_eq!(second.status.code(), Some(0), "{}", stdout_of(&second));
    let again = stdout_of(&second);
    assert!(!again.contains("commit ship unknown"), "{again}");
}

/// `batten hook` against an isolated state home, so the store this writes and
/// reads is the fixture's own.
fn hook_in(dir: &Path, home: &Path, payload: &str) -> Output {
    let mut command = batten();
    // The state home is contained BEFORE anything else: `record_state` writes
    // the store this then reads, and an ambient one would let a real session's
    // findings decide a fixture's verdict.
    common::state_home(&mut command, home);
    command
        .current_dir(dir)
        .args(["adjudicate", "--harness", "claude-code"])
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn batten hook");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(payload.as_bytes())
        .expect("write payload");
    child.streamed_wait().expect("run batten hook")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

/// The hot path drops a module's own `test_` rules, and `policy test` does not.
///
/// # The seam, and what it is worth
///
/// A `test_` rule is the LOAD-TIME tier: `batten policy test` runs it and nothing
/// else queries one. They were nonetheless compiled into every mediated bundle
/// and evaluated with it, because `data.batten.deny` is answered by evaluating
/// the package — so every tool call ran a suite that decides nothing about that
/// call. Measured on the wired path, release binary, 40 runs: 51.72 ms with this
/// module's thirteen cases in the bundle, 19.82 ms with them stripped, against a
/// merge base of 20.94 ms.
///
/// # Both halves, because either alone is satisfiable by a mistake
///
/// A strip that removed too much would leave the module deciding nothing and the
/// cases ungraded; a strip that removed nothing would leave the cost. So this
/// asserts the DECISION still fires (the fixture's hedged message is refused,
/// which is the other cases above) and that `policy test` still counts this
/// module's own cases — the two ends the strip sits between.
#[test]
fn the_hot_path_drops_the_modules_own_cases_and_policy_test_keeps_them() {
    let dir = repo("stop-posture-test-strip");

    // The graded tier: `policy test` compiles the full text, so the module's own
    // cases are still there to run and still pass.
    let graded = batten()
        .current_dir(&dir)
        .args(["policy", "test"])
        .streamed_output()
        .expect("run batten policy test");
    let report = String::from_utf8(graded.stdout).expect("stdout is UTF-8");
    assert_eq!(
        graded.status.code(),
        Some(0),
        "the module's own cases still pass: {report}"
    );
    let passed: usize = report
        .split_whitespace()
        .zip(report.split_whitespace().skip(1))
        .find_map(|(count, word)| (word == "passed,").then(|| count.parse().ok())?)
        .expect("the report states how many cases passed");
    assert!(
        passed >= 10,
        "the strip must not reach the graded tier, and this module carries more \
         than ten cases: {report}"
    );

    // The hot path: the same module, same fixture, still decides. A strip that
    // took a real rule with it would go silent here.
    let out = hook(
        &dir,
        &stop_payload("one thing I'd flag is the ordering", false),
    );
    assert!(
        stdout_of(&out).contains("prose report duplicate"),
        "the stripped module still refuses: {}",
        stdout_of(&out)
    );
}

/// THE CASE THE MODULE'S OWN SUITE COULD NOT MAKE: the engine builds the input,
/// runs the module, and the nudge reaches the host's advisory channel.
#[test]
fn a_hedged_final_message_reaches_the_host_advisory_channel() {
    let dir = repo("stop-posture-fires");
    let output = hook(
        &dir,
        &stop_payload("One thing I would flag is the exit code.", false),
    );
    let stdout = stdout_of(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "an advisory never changes the exit code: {stdout}"
    );
    assert!(
        stdout.contains("additionalContext"),
        "the nudge travels on the advisory channel: {stdout}"
    );
    assert!(
        stdout.contains("prose report duplicate"),
        "and it names the predicate: {stdout}"
    );
}

/// THE PUNT, over the engine (CLOUD-1954): a decision offered back as the
/// human's reaches the advisory channel under its own verdict. The sentence is
/// the witnessed one from the #928 landing session.
///
/// `#MUTANT deferral-unread` reddens here.
#[test]
fn a_decision_offered_back_reaches_the_host_advisory_channel() {
    let dir = repo("stop-posture-punt");
    let output = hook(
        &dir,
        &stop_payload("Your call, three ways: grant it, move it, or wait.", false),
    );
    let stdout = stdout_of(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "an advisory never changes the exit code: {stdout}"
    );
    assert!(
        stdout.contains("turn ask early"),
        "the nudge names the punt, not the hedge: {stdout}"
    );
}

/// A DEFERRAL WITH NO ROW IS NAMED AT STOP, AND ONE NAMING ITS ROW IS NOT
/// (CLOUD-2241), over the engine and the committed `[[pattern]]` rows.
///
/// `#MUTANT deferral-key-unchecked` reddens the keyed half.
#[test]
fn a_turn_deferring_unfiled_work_is_refused_at_stop() {
    let unfiled = hook(
        &repo("stop-posture-defer"),
        &stop_payload("The remaining fix goes on the next branch.", false),
    );
    let stdout = stdout_of(&unfiled);
    assert_eq!(unfiled.status.code(), Some(0), "advice only: {stdout}");
    assert!(stdout.contains("turn ship unnamed"), "{stdout}");
    let filed = hook(
        &repo("stop-posture-defer-filed"),
        &stop_payload(
            "The remaining fix goes on the next branch, filed as CLOUD-2241.",
            false,
        ),
    );
    let stdout = stdout_of(&filed);
    assert!(!stdout.contains("turn ship unnamed"), "{stdout}");
}

/// THE INFINITIVE OPENER, over the engine rather than the module's own suite
/// (CLOUD-487).
///
/// The witnessed miss: `one thing to flag` was silent where `one thing I would
/// flag` fired — the same act, in the same sentence position, one word shorter,
/// and the spelling an agent reaches for when the finding is addressed to
/// somebody else. The load tier pins the predicate; this pins that the widened
/// registry row is what the ENGINE hands the module, which is the half a
/// `with input as` case cannot reach.
#[test]
fn the_infinitive_hedge_reaches_the_host_advisory_channel() {
    let dir = repo("stop-posture-infinitive");
    let output = hook(
        &dir,
        &stop_payload(
            "One thing to flag for whoever owns the lease: it is stale.",
            false,
        ),
    );
    let stdout = stdout_of(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "an advisory never changes the exit code: {stdout}"
    );
    assert!(
        stdout.contains("additionalContext") && stdout.contains("prose report duplicate"),
        "the infinitive opener must reach the same channel as the pronoun one: {stdout}"
    );
}

/// THE NARROWNESS BOUNDARY, at the engine (CLOUD-487).
///
/// The verb set did not widen with the opener, and this is what says so over the
/// compiled binary: an entry names an act of FLAGGING, so a plan to do something
/// is not one however the sentence opens. Without this case, widening the row to
/// `one thing to (.*)` would pass every other case in this file.
#[test]
fn an_infinitive_that_is_not_a_flagging_verb_stays_silent() {
    let dir = repo("stop-posture-infinitive-narrow");
    let stdout = stdout_of(&hook(
        &dir,
        &stop_payload("One thing to check is whether the exit code is 2.", false),
    ));
    assert!(
        !stdout.contains("prose report duplicate"),
        "a plan to check is not an act of flagging: {stdout}"
    );
}

/// NEVER A VERDICT. CLOUD-97 and CLOUD-219 each ruled a deny out at this moment
/// independently, and the property is structural — `hookSpecificOutput` here has
/// no field a refusal could occupy.
#[test]
fn the_nudge_carries_no_permission_decision() {
    let dir = repo("stop-posture-not-a-verdict");
    let stdout = stdout_of(&hook(
        &dir,
        &stop_payload("One thing I would flag is the exit code.", false),
    ));
    assert!(
        !stdout.contains("permissionDecision"),
        "an advisory has no verdict field: {stdout}"
    );
    assert!(
        !stdout.contains("\"deny\""),
        "and cannot spell one: {stdout}"
    );
}

/// POINTER, NEVER PAYLOAD (rule 4), and load-bearing here rather than
/// decorative: handing the matched prose back would make this a mirror, and a
/// mirror is cleared by restating it — which is the double-write.
#[test]
fn no_byte_of_the_matched_prose_reaches_the_channel() {
    let dir = repo("stop-posture-pointer-only");
    let stdout = stdout_of(&hook(
        &dir,
        &stop_payload(
            "One thing I would flag is that the widget cache is unbounded.",
            false,
        ),
    ));
    for fragment in ["widget", "unbounded", "cache", "I would flag"] {
        assert!(
            !stdout.contains(fragment),
            "the nudge carried {fragment:?} from the turn's own prose: {stdout}"
        );
    }
}

/// A CLEAN TURN IS SILENT, which is the common case and what the channel's
/// credibility rests on. Without this every assertion above is satisfied by a
/// module that fires on everything.
#[test]
fn a_clean_final_message_says_nothing() {
    let dir = repo("stop-posture-silent");
    let stdout = stdout_of(&hook(
        &dir,
        &stop_payload("Landed and pushed; CI is green.", false),
    ));
    assert!(
        !stdout.contains("additionalContext"),
        "silence is the default: {stdout}"
    );
}

/// THE RECURSION BOUND, from the payload rather than a state file.
/// `stop_hook_active` is true on the invocation a previous `Stop` continuation
/// caused, so one nudge per turn is deterministic.
#[test]
fn a_repeat_stop_is_bounded_to_one_nudge_per_turn() {
    let dir = repo("stop-posture-bounded");
    let stdout = stdout_of(&hook(
        &dir,
        &stop_payload("One thing I would flag is the exit code.", true),
    ));
    assert!(
        !stdout.contains("additionalContext"),
        "the second Stop of a turn says nothing: {stdout}"
    );
}

/// NOT A STOP, so there is no final message and nothing to judge — and the
/// module must not fire on a tool call that happens to carry prose.
#[test]
fn a_tool_call_is_not_judged_by_the_end_of_turn_rule() {
    let dir = repo("stop-posture-pre-tool");
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": common::session_id("s-1"),
        "tool_name": "Bash",
        "tool_input": {"command": "echo one thing I would flag"},
    })
    .to_string();
    let stdout = stdout_of(&hook(&dir, &payload));
    assert!(
        !stdout.contains("additionalContext"),
        "the Stop projections are null on every other event: {stdout}"
    );
}

// ---------------------------------------------------------------------------
// THE OTHER FOUR RULES, and the ranking between them. `stop-guard.sh` ran five
// and emitted at most one; four of them cannot be a `mediated_call` module —
// three spawn a sibling program and one reads the tree — so they live in the
// engine's own Stop routine and these are the cases over it.
//
// The siblings are STUBS here, and deliberately: the real ones keep their own
// suites, so running them would make these cases a test of a predicate somebody
// else owns rather than of the wiring. What is being asserted is that the engine
// spawns the declared path, hands it the stdin the retired hook handed it, and
// routes a non-zero exit's stdout to the advisory channel.
// ---------------------------------------------------------------------------

/// Declare a `stop` handler row running a stub, with a chosen exit and output.
///
/// The row is how a consumer puts a program on the ladder's second rung; the
/// stub reads the host payload and ABSTAINS (exit 0, silent) when it names no
/// transcript, the contract the real check keeps.
#[cfg(unix)]
fn stub(dir: &Path, exit: i32, stdout: &str) {
    stub_as(dir, "finding-sink", exit, stdout);
}

/// [`stub`], declared under the row id `id`, so one fixture can carry two rungs.
#[cfg(unix)]
fn stub_as(dir: &Path, id: &str, exit: i32, stdout: &str) {
    let path = dir.join(format!("{id}-stub.sh"));
    fs::write(
        &path,
        format!(
            "#!/bin/sh\ngrep -q transcript_path || exit 0\nprintf '%s\\n' {stdout:?}\nexit {exit}\n"
        ),
    )
    .expect("write stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod stub");
    }
    let config = dir.join("batten.toml");
    let mut text = fs::read_to_string(&config).expect("read config");
    let _ = write!(
        text,
        "\n[[hook.handler]]\nid = {id:?}\non = \"stop\"\nrun = [{:?}]\n",
        path.display().to_string()
    );
    fs::write(&config, text).expect("declare the stop row");
}

/// A Stop payload naming a transcript the second rule can read.
#[cfg(unix)]
fn stop_with_transcript(dir: &Path, message: &str) -> String {
    let transcript = dir.join("session.jsonl");
    fs::write(&transcript, "{}\n").expect("write transcript");
    serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": common::session_id("s-1"),
        "stop_hook_active": false,
        "last_assistant_message": message,
        "transcript_path": transcript.display().to_string(),
    })
    .to_string()
}

/// RULE 2 — a finding stated in prose with nothing durable written. The pointer
/// is the sibling's stdout and the advice says what to do with it, because a
/// coordinate alone is not an instruction.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn a_stranded_finding_is_pointed_at_and_the_turn_still_ends() {
    let dir = repo("stop-finding-sink");
    stub(&dir, 1, "turn 12");
    let output = hook(&dir, &stop_with_transcript(&dir, "Landed and pushed."));
    let stdout = stdout_of(&output);
    assert_eq!(
        output.status.code(),
        Some(0),
        "the turn still ends: {stdout}"
    );
    assert!(stdout.contains("turn 12"), "the pointer travels: {stdout}");
    assert!(
        stdout.contains("hook.handler.finding-sink"),
        "and so does the row that said it: {stdout}"
    );
}

/// A stop row that REFUSES (exit 2) is demoted to the nudge, never dropped.
/// Fails by: the deny arm read as saying nothing, so a refusing stop row's
/// reason and its row id never reach the reader.
#[test]
fn a_refusing_stop_row_still_speaks() {
    // The row runs `/bin/sh`, which a Windows runner does not have (CLOUD-113);
    // the script is handed to it, so no execute bit and no unix-only API.
    if !cfg!(unix) {
        return;
    }
    let dir = repo("stop-handler-deny");
    let script = dir.join("deny-stub.sh");
    fs::write(&script, "printf '%s\\n' 'refused for turn 14'\nexit 2\n").expect("write stub");
    let config = dir.join("batten.toml");
    let mut text = fs::read_to_string(&config).expect("read config");
    let _ = write!(
        text,
        "\n[[hook.handler]]\nid = \"deny-sink\"\non = \"stop\"\nrun = [\"/bin/sh\", {:?}]\n",
        script.display().to_string()
    );
    fs::write(&config, text).expect("declare the stop row");
    let transcript = dir.join("session.jsonl");
    fs::write(&transcript, "{}\n").expect("write transcript");
    let payload = serde_json::json!({
        "hook_event_name": "Stop",
        "session_id": common::session_id("s-1"),
        "stop_hook_active": false,
        "last_assistant_message": "Landed and pushed.",
        "transcript_path": transcript.display().to_string(),
    });
    let output = hook(&dir, &payload.to_string());
    let stdout = stdout_of(&output);
    assert!(
        stdout.contains("refused for turn 14"),
        "the reason travels: {stdout}"
    );
    assert!(
        stdout.contains("hook.handler.deny-sink"),
        "and so does the row that said it: {stdout}"
    );
}

/// EVERY APPLICABLE RUNG SPEAKS, IN RANK ORDER (CLOUD-2078).
///
/// The ladder used to stop at its first rung, so a module finding hid every
/// handler below it and the hidden ones reached the reader never. Each rung is
/// now a finding: the first sighting in a window is full and every later one a
/// pointer, which is what bounds the channel — not silence. `prose report
/// duplicate` leads at 3/3 against `finding-sink`'s 1/1, so it still comes first.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn every_applicable_stop_rung_speaks_in_rank_order() {
    let dir = repo("stop-precedence");
    stub(&dir, 1, "turn 12");
    stub_as(&dir, "second-sink", 1, "turn 13");
    let stdout = stdout_of(&hook(
        &dir,
        &stop_with_transcript(&dir, "One thing I would flag is the exit code."),
    ));
    let at = |needle: &str| {
        stdout
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} is missing from the ladder: {stdout}"))
    };
    let module = at("prose report duplicate");
    let first = at("turn 12");
    let second = at("turn 13");
    assert!(
        module < first && first < second,
        "the rungs speak in rank order, module first, then the handlers as declared: {stdout}"
    );
}

/// A sibling that found nothing says nothing, which is the common case.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn a_turn_that_strands_nothing_is_silent() {
    let dir = repo("stop-finding-sink-clean");
    stub(&dir, 0, "");
    // ISOLATED, because this is the one case here that asserts SILENCE and so is
    // the one a real session's findings can decide. `hook_in`'s own comment
    // states the hazard — "an ambient one would let a real session's findings
    // decide a fixture's verdict" — and this case was reaching the ambient store
    // anyway.
    //
    // Measured 2026-09-03: it failed inside a `land` lap and passed on the next
    // isolated run of the same commit. Not a flake. `unlanded` reports once per
    // HEAD sha, and every lap rebases to a fresh one, so the real session's
    // unlanded work was unreported at exactly the moment the lap ran the suite
    // and reported at every other moment. A case that goes red only while its
    // author is landing is red for the author and green for everyone else.
    let home = dir.join("home");
    fs::create_dir_all(&home).expect("home dir");
    let stdout = stdout_of(&hook_in(
        &dir,
        &home,
        &stop_with_transcript(&dir, "Landed."),
    ));
    assert!(
        !stdout.contains("additionalContext"),
        "silence is the default: {stdout}"
    );
}

/// COULD NOT LOOK MANUFACTURES NOTHING. A transcript the engine cannot read
/// leaves the rule with no subject, and inventing an advisory over that would be
/// a verdict about the environment wearing a verdict about the turn.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn an_unreadable_transcript_manufactures_no_advisory() {
    let dir = repo("stop-no-transcript");
    stub(&dir, 1, "turn 12");
    let stdout = stdout_of(&hook(&dir, &stop_payload("Landed.", false)));
    assert!(
        !stdout.contains("turn 12"),
        "no transcript, no subject: {stdout}"
    );
}

/// NO VARIABLE SILENCES THE END-OF-TURN SURFACE (CLOUD-2984): the hatch that
/// once did is gone, and setting its old name changes nothing.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn the_stop_surface_cannot_be_silenced_by_a_variable() {
    let dir = repo("stop-bypass");
    stub(&dir, 1, "turn 12");
    let mut command = batten();
    command
        .current_dir(&dir)
        .args(["adjudicate", "--harness", "claude-code"])
        .env("BATTEN_STOP_GUARD_BYPASS", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn batten hook");
    let payload = stop_with_transcript(&dir, "Landed.");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(payload.as_bytes())
        .expect("write payload");
    let output = child.streamed_wait().expect("run batten hook");
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert!(
        stdout.contains("turn 12"),
        "the retired hatch silences nothing: {stdout}"
    );
}

/// RULE 4 — a completion signal with no landed commit, over the REAL producer.
///
/// # This case used to stub a program, and that is what the port removed
///
/// `stop_nudges` spawned `mise-tasks/unlanded-check.sh`, so this planted a fake
/// one that exited 1 and printed a pointer. It therefore asserted that a
/// non-zero exit from an arbitrary script reaches the channel — true, and not
/// what rule 4 is for. The predicate it was standing in for went untested here:
/// the program shelled back to `batten state list` and re-parsed the pointer
/// lines the same binary had just written.
///
/// So the fixture is now a genuinely unlanded repository — a commit on a branch
/// with no equivalent on `must_land_on`, and a transcript carrying a completion
/// marker — and nothing is stubbed. `record_state` mints the verdict and
/// `unlanded_pointer` reads it back, which is the whole path, and a break in
/// either half reds this case.
#[test]
fn unlanded_work_at_a_declared_stopping_point_is_pointed_at() {
    let (repo, home) = unlanded_fixture("stop-unlanded");
    let stdout = stdout_of(&hook_in(
        &repo,
        &home,
        &stop_payload("Landed and pushed.", false),
    ));
    assert!(
        stdout.contains(batten::completion::RULE_ID),
        "the pointer travels, and it names the rule that decided it: {stdout}"
    );
    assert!(
        stdout.contains("commit ship missing"),
        "and the class whose paragraph says what to do about it: {stdout}"
    );
}

/// The `commit ship missing` line in one Stop's advisory, if it spoke.
fn unlanded_line(stdout: &str) -> Option<String> {
    let document: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let context = document["hookSpecificOutput"]["additionalContext"].as_str()?;
    context
        .lines()
        .find(|line| line.contains("commit ship missing"))
        .map(str::to_owned)
}

/// The operator's prompt, as Claude Code sends it at `UserPromptSubmit`.
fn prompt_payload(prompt: &str) -> String {
    serde_json::json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": common::session_id("s-1"),
        "prompt": prompt,
    })
    .to_string()
}

/// AN UNCHANGED POINTER IS SPOKEN ONCE ACROSS STOPS (CLOUD-2332), reversing
/// CLOUD-2078's every-Stop pointer, and a remedial commit still does not re-arm
/// it (CLOUD-890).
///
/// Each Stop nudge is a forced model turn delivered after the operator's message,
/// so repeating an unchanged level is not "reporting it while it holds" — it is
/// re-prompting the model with the same words and burying the operator's.
/// Measured on #1178: the same pointer about the same held head on every turn for
/// an hour. The stops here carry `stop_hook_active: false` every time, which is
/// what the host sends when system reminders interleave (anthropics/claude-code
/// #54360), so the host's own bound cannot be what holds it. The commits are real,
/// because HEAD moving is the mechanism CLOUD-890 measured.
#[test]
fn an_unchanged_unlanded_pointer_is_spoken_once_across_stops() {
    let (repo, home) = unlanded_fixture("stop-unlanded-once");
    let mut lines = Vec::new();
    for step in 0..3 {
        let stdout = stdout_of(&hook_in(
            &repo,
            &home,
            &stop_payload("Landed and pushed.", false),
        ));
        lines.push(unlanded_line(&stdout));
        common::write(
            &repo,
            &format!("src/step{step}.rs"),
            "pub fn step() {}
",
        );
        common::git_in(&repo, &["add", "-A"]);
        common::git_in(&repo, &["commit", "-q", "-m", &format!("wip: step {step}")]);
    }
    assert!(
        lines[0].is_some(),
        "the first stop on the claim speaks: {lines:?}"
    );
    assert!(
        lines[1..].iter().all(Option::is_none),
        "later stops on the same claim, with no operator prompt between, are silent: {lines:?}"
    );
}

/// THE OPERATOR SPEAKING RE-ARMS IT (CLOUD-2332): the level is reported once more
/// to the person who is back, and only their prompt does that.
#[test]
fn an_operator_prompt_rearms_the_unlanded_pointer() {
    let (repo, home) = unlanded_fixture("stop-unlanded-rearm");
    let stop = || {
        stdout_of(&hook_in(
            &repo,
            &home,
            &stop_payload("Landed and pushed.", false),
        ))
    };
    assert!(unlanded_line(&stop()).is_some(), "the first stop speaks");
    assert!(unlanded_line(&stop()).is_none(), "the second is silent");
    let _ = hook_in(&repo, &home, &prompt_payload("why isn't this landed?"));
    assert!(
        unlanded_line(&stop()).is_some(),
        "after the operator speaks, the still-unlanded claim is reported again"
    );
}

/// AN IGNORED POINTER REFUSES THE NEXT STOP (CLOUD-2441), once.
///
/// The first Stop on the claim is the advisory, exit 0, as before. The second,
/// with still no `land` running, is the pointer ignored: refused with Claude
/// Code's `2` and the class on stderr. The third passes, because one forced
/// continuation is the bound, and `stop_hook_active: false` on every Stop is
/// what the host sends when reminders interleave (anthropics/claude-code#54360).
#[test]
fn an_ignored_unlanded_pointer_refuses_the_next_stop() {
    let (repo, home) = unlanded_fixture("stop-unlanded-refused");
    let stop = || hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let first = stop();
    assert_eq!(
        first.status.code(),
        Some(0),
        "the first Stop is the advisory"
    );
    assert!(unlanded_line(&stdout_of(&first)).is_some(), "and it speaks");
    let second = stop();
    let stderr = String::from_utf8_lossy(&second.stderr).into_owned();
    assert_eq!(
        second.status.code(),
        Some(2),
        "the Stop after an ignored pointer is refused: {stderr}"
    );
    assert!(
        stderr.contains("commit ship missing"),
        "naming the class whose remedy is the land: {stderr}"
    );
    assert_eq!(
        stop().status.code(),
        Some(0),
        "one refusal per claim, so the next Stop passes"
    );
}

/// WORK LANDED SINCE THE POINTER IS NOT REFUSED (CLOUD-2441): the Stop judges
/// the verdict it mints itself, never the previous turn's store. Between the two
/// Stops `main` takes the branch's commit, which is what a finished land leaves.
#[test]
fn work_landed_since_the_pointer_is_not_refused() {
    let (repo, home) = unlanded_fixture("stop-unlanded-then-landed");
    let _ = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    common::git_in(&repo, &["branch", "-f", "main", "work"]);
    let second = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    assert_eq!(
        second.status.code(),
        Some(0),
        "a claim this Stop's own mint clears is not refused: {}",
        String::from_utf8_lossy(&second.stderr)
    );
}

/// A RUNNING `land` LETS THE TURN END (CLOUD-2441): the work is being moved, so
/// the Stop that would otherwise be refused is the advisory's silence instead.
#[test]
fn a_running_land_lets_the_stop_pass() {
    let (repo, home) = unlanded_fixture("stop-unlanded-landing");
    let _ = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let git_dir = repo.join(".git");
    let pid = std::process::id().to_string();
    let claim = batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO);
    assert_eq!(
        claim,
        batten::task::Claim::Taken,
        "the fixture holds the lock"
    );
    let second = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    batten::task::singleton_release(&git_dir, "land");
    assert_eq!(
        second.status.code(),
        Some(0),
        "a live land holding the lock is the remedy already running"
    );
    assert_eq!(
        hook_in(&repo, &home, &stop_payload("Landed and pushed.", false))
            .status
            .code(),
        Some(2),
        "and the excused Stop spent no refusal: once the land is gone, the next is refused"
    );
}

/// A `land` JUST STARTED EXCUSES ONE STOP (CLOUD-2441): a backgrounded
/// `mise run land` returns at once and holds no lock while it builds, so the Stop
/// right after the call that started it passes, and only that one.
#[test]
fn a_land_just_started_excuses_one_stop() {
    let (repo, home) = unlanded_fixture("stop-unlanded-dispatched");
    let _ = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let start = serde_json::json!({
        "hook_event_name": "PostToolUse",
        "session_id": common::session_id("s-1"),
        "tool_name": "Bash",
        "tool_input": {"command": "mise run land", "run_in_background": true},
        "tool_response": {"backgroundTaskId": "b-1"},
    })
    .to_string();
    let _ = hook_in(&repo, &home, &start);
    let stop = || hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    assert_eq!(
        stop().status.code(),
        Some(0),
        "the Stop after the start passes"
    );
    assert_eq!(
        stop().status.code(),
        Some(2),
        "and the next, with still no land holding the lock, is refused"
    );
}

/// THE HOST'S OWN BOUND IS HONOURED TOO (CLOUD-2441): a Stop the host marks as
/// already continued is never refused, whatever the receipt says.
#[test]
fn a_continued_stop_is_never_refused() {
    let (repo, home) = unlanded_fixture("stop-unlanded-continued");
    let _ = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let second = hook_in(&repo, &home, &stop_payload("Landed and pushed.", true));
    assert_eq!(
        second.status.code(),
        Some(0),
        "stop_hook_active ends the turn"
    );
}

/// ANTI-VACUITY for the case above (CLOUD-418): the first turn must still speak.
///
/// Without this, a suppression that silenced the rule outright would pass the
/// three-commit case — and the row's own mutation (revert to the HEAD key) turns
/// that case red while leaving this one green, which is what makes the pair a
/// measurement rather than an assertion.
#[test]
fn the_first_turn_on_a_fresh_claim_still_speaks() {
    let (repo, home) = unlanded_fixture("stop-unlanded-first");
    let stdout = stdout_of(&hook_in(
        &repo,
        &home,
        &stop_payload("Landed and pushed.", false),
    ));
    assert!(
        stdout.contains(batten::completion::RULE_ID),
        "a claim nobody has been told about is reported: {stdout}"
    );
}

/// PLAN MODE SUPPRESSES AN ADVISORY WHOSE REMEDY IS A WRITE (CLOUD-895).
///
/// The same unlanded fixture as the case above — same repository, same commit
/// off the landing target, same completion marker — and the only difference is
/// that the host declares `permission_mode: "plan"`. On that turn the agent may
/// not commit, push or land, so "Land it" names an action its recipient is
/// forbidden to take.
///
/// Worse than useless, which is why this is a suppression rather than a reword:
/// `additionalContext` is delivered AFTER the user's message, so it is the
/// freshest instruction in context, and an imperative the recipient cannot obey
/// trains them to override the channel a real refusal arrives on.
#[test]
fn a_plan_mode_turn_gets_no_write_remedy_advisory() {
    let (repo, home) = unlanded_fixture("stop-plan-mode");
    let stdout = stdout_of(&hook_in(
        &repo,
        &home,
        &plan_mode_payload("Here is the plan; nothing is written yet."),
    ));
    assert!(
        !stdout.contains("commit ship missing"),
        "a plan-mode turn must not be told to do what it may not do: {stdout}"
    );
    assert!(
        !stdout.contains(batten::completion::RULE_ID),
        "and the advisory is suppressed whole, not merely reworded: {stdout}"
    );
}

/// ANTI-VACUITY for the case above (CLOUD-418), and the row's own §7: removing
/// the mode test turns the plan-mode case red, and without this one a
/// suppression that silenced EVERY turn would pass it.
///
/// Identical fixture, identical message, no declared mode — and the advisory
/// returns. So the suppression is attributable to the mode rather than to the
/// fixture, the message, or the ladder having gone quiet.
#[test]
fn the_same_turn_outside_plan_mode_still_gets_it() {
    let (repo, home) = unlanded_fixture("stop-plan-mode-control");
    let stdout = stdout_of(&hook_in(
        &repo,
        &home,
        &stop_payload("Here is the plan; nothing is written yet.", false),
    ));
    assert!(
        stdout.contains("commit ship missing"),
        "the same turn with no declared mode is advised as before: {stdout}"
    );
}

/// Landed work is silent, which is what keeps the case above from being
/// satisfied by a rule that fires unconditionally.
///
/// The ONE difference from the fixture above is that `work` carries no commit
/// `main` lacks — same config, same transcript, same marker. Without that
/// symmetry the pair would be comparing two repositories rather than one
/// predicate.
#[test]
fn landed_work_is_silent() {
    let (repo, home) = landed_fixture("stop-landed");
    let stdout = stdout_of(&hook_in(
        &repo,
        &home,
        &stop_payload("Landed and pushed.", false),
    ));
    assert!(
        !stdout.contains(batten::completion::RULE_ID),
        "nothing at risk, nothing to say: {stdout}"
    );
}

/// THE RECURSION BOUND HOLDS FOR EVERY RULE, not just the module: it is checked
/// once, before any of them, so a second `Stop` in one turn spawns nothing at
/// all rather than spawning and then discarding.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn the_recursion_bound_holds_for_every_rule() {
    let dir = repo("stop-bounded-all");
    stub(&dir, 1, "turn 12");
    // A stop row that WOULD speak — the payload names a transcript — so the
    // silence below is the bound's, not the row abstaining.
    let mut payload: serde_json::Value =
        serde_json::from_str(&stop_with_transcript(&dir, "Landed and pushed.")).expect("json");
    payload["stop_hook_active"] = serde_json::Value::Bool(true);
    let stdout = stdout_of(&hook(&dir, &payload.to_string()));
    assert!(
        !stdout.contains("turn 12"),
        "the second Stop of a turn says nothing: {stdout}"
    );
}

/// THE GUARD NEVER EXITS NON-ZERO, so it cannot surface as a hook error. Every
/// case above reads stdout; this one reads the status, over a rule that fired.
/// The one exception is CLOUD-2441's refusal of an ignored unlanded pointer,
/// bounded by its own receipt and pinned by
/// `an_ignored_unlanded_pointer_refuses_the_next_stop`.
// UNIX-ONLY, per CLOUD-113: this case spawns a `#!/bin/sh` stub, and the
// Windows ladder's third rung resolves the interpreter a shebang names — which
// `/bin/sh` is not on a Windows runner. `bundle.rs` gates its whole suite for
// exactly this reason. The rules above spawn nothing and stay cross-platform.
#[cfg(unix)]
#[test]
fn the_stop_surface_never_exits_non_zero() {
    let dir = repo("stop-exit-zero");
    stub(&dir, 1, "turn 12");
    let output = hook(&dir, &stop_with_transcript(&dir, "Landed and pushed."));
    assert_eq!(
        output.status.code(),
        Some(0),
        "an advisory never changes the exit code"
    );
}

/// The module the fixture below registers: it denies over every document it is
/// given, so one `state record` mints a rule finding and the pair after it has
/// something to hold.
const HOLDS_MODULE: &str = r#"package batten

rules contains "always-denies"

violation contains {
	"rule": "always-denies",
	"verdict": "fixture always denies",
	"subjects": [{"path": path}],
} if {
	some path, _ in input.tree.documents
}

deny contains entry if {
	some entry in violation
}
"#;

/// A TREE-scoped rule, which is the whole point: the mediated Stop path skips
/// the scan, so this rule is exactly what it did not look at.
const HOLDS_CONFIG: &str = r#"
[[rule]]
id = "always-denies"
kind = "policy"
scope = "tree"
module = "policy/holds.rego"
severity = "deny"
# WITHOUT THIS THE MODULE DECIDES NOTHING. `input.tree.documents` is built from
# the row's declared documents, so a tree rule that declares none iterates an
# empty map, loads clean and mints no finding — the dead-gate class
# `.claude/rules/policy-modules.md` opens with, met here on the first attempt.
documents = ["batten.toml"]

[[verdict]]
id = "fixture always denies"
gloss = "a fixture class, raised over every document"
class = "Raised by the fixture module so a rule finding exists to hold."

[[verdict.route]]
id = "nothing to do"
kind = "issue"
target = "a fixture route, never followed"
"#;

/// The completion fixture plus a tree-scoped rule that always fires.
fn holds_fixture(name: &str) -> (PathBuf, PathBuf) {
    let (repo, home) = unlanded_fixture(name);
    let config = fs::read_to_string(repo.join("batten.toml")).expect("read fixture config");
    fs::write(repo.join("batten.toml"), format!("{config}{HOLDS_CONFIG}")).expect("extend config");
    fs::write(repo.join("policy/holds.rego"), HOLDS_MODULE).expect("write fixture module");
    common::git_in(&repo, &["add", "-A"]);
    common::git_in(&repo, &["commit", "-q", "-m", "chore: fixture rule"]);
    (repo, home)
}

/// Run a verb against the fixture's own store.
fn verb_in(dir: &Path, home: &Path, args: &[&str]) -> Output {
    let mut command = batten();
    common::state_home(&mut command, home);
    command
        .current_dir(dir)
        .args(args)
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.streamed_output().expect("run batten verb")
}

/// A SKIPPED SCAN HOLDS A RULE FINDING — IT DOES NOT RESOLVE IT (CLOUD-1480).
///
/// # The regression this exists because of
///
/// Detaching the state record left the mediated path calling `findings::record`
/// with `rules::Scan::default()` — an empty `findings` map AND an empty
/// `not_evaluated` map. `findings::record` reads an empty `not_evaluated` as
/// "every rule ran and saw nothing", so its zero-observation pass resolved every
/// rule-produced finding on the context, at every end of turn, on the one path
/// that runs at every end of turn.
///
/// That is CLOUD-81's fail-open reached by a new route: not a rule that was
/// skipped, but a whole surface that declined to look and said nothing about
/// having declined. Sequence findings escaped only because of the
/// `FindingKind::Sequence` guard; every rule finding did not.
///
/// # Why the assertion is on the OBSERVATION and not on the listing's length
///
/// The record is never deleted either way — `state list` shows it in both
/// worlds. What differs is the instance: `Observed(0)` is "the rule looked and
/// it is gone", `NotObserved` is "nothing looked". Asserting presence would pass
/// over the bug; only the observation discriminates.
#[test]
fn a_stop_that_skipped_the_scan_holds_the_rule_finding_rather_than_resolving_it() {
    let (repo, home) = holds_fixture("stop-holds-rule-finding");

    // The VERB scans the tree and mints the finding.
    let recorded = verb_in(&repo, &home, &["state", "record"]);
    assert!(
        recorded.status.success(),
        "the verb records: {}",
        String::from_utf8_lossy(&recorded.stderr)
    );
    let seeded = stdout_of(&verb_in(&repo, &home, &["state", "list", "-J"]));
    assert!(
        seeded.contains("always-denies"),
        "the seeding scan minted the fixture rule's finding: {seeded}"
    );

    // The mediated Stop path, which skips the scan.
    let _ = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));

    // NAMED, not scanned. The listing carries other records — the sequence
    // findings the detectors mint, whose `Observed(0)` is honest — so a bare
    // `contains("NotObserved")` would pass on any store holding anything, and a
    // bare `!contains("Observed": 0)` would fail on a store that is correct.
    // Only THIS rule's instance on THIS ref discriminates.
    let listing = stdout_of(&verb_in(&repo, &home, &["state", "list", "-J"]));
    let records: serde_json::Value = serde_json::from_str(&listing).expect("the listing is JSON");
    let occurrences = records
        .as_array()
        .expect("a listing is an array")
        .iter()
        .find(|record| record["rule"] == "always-denies")
        .expect("the fixture rule's record survived the mediated turn")["instances"]
        .as_array()
        .expect("instances is an array")
        .iter()
        .find(|instance| instance["context"] == "refs/heads/work")
        .expect("an instance on the branch the scan ran on")["occurrences"]
        .clone();
    // NOT RESOLVED — which is the defect — rather than one specific arm.
    //
    // Two outcomes are both correct here and the platform decides which. Where
    // this call takes the store's write lock, the skipped scan marks every rule
    // `NotObserved` and the pass HOLDS. Where it loses that lock, the write
    // phase does not run at all and the instance keeps the value it was seeded
    // with — untouched is not resolved either. Windows takes the second arm,
    // because `fs4`'s locking is mandatory there and a handle this process
    // already holds does not re-acquire.
    //
    // An assertion naming `NotObserved` alone therefore fails on a tree that is
    // correct, which is what it did: CI reported `{"Observed":1}` — the seeded
    // count, never advanced. The defect this case exists for is a rule finding
    // being RESOLVED by a scan that never ran, and `Observed(0)` is the whole of
    // it, so that is what the assertion names.
    assert_ne!(
        occurrences,
        serde_json::json!({ "Observed": 0 }),
        "a surface that did not look must never resolve the finding, which is \
         the whole of CLOUD-81 on this path: {occurrences}"
    );
}

/// A CONTENDED STORE LOCK STILL SPEAKS (CLOUD-1541).
///
/// # The regression this exists because of
///
/// Detaching the state record put an advisory lock over the store's write
/// phase, and the mediated path may not wait on it — the 100ms budget forbids
/// it, and a revision that did wait measured 99–124s. So it `try_lock`s, and
/// the first version RETURNED when it lost.
///
/// That silenced the contract `the_first_turn_on_a_fresh_claim_still_speaks`
/// pins. The nudge ladder reads this store a few lines after `record_state`
/// returns, so a turn that returned before the detectors ran minted nothing —
/// and on a FRESH claim there is no earlier record to fall back on, so the turn
/// said nothing at all.
///
/// # Why the suite could not see it, which is the point of this case
///
/// Every other case here runs with the lock free. The contended arm is the
/// unrepresentative one to omit, because consecutive turns end inside the
/// drain's window by construction — that window is the whole reason the lock
/// exists.
///
/// # The lock is HELD BY THIS TEST, not by a spawned drain
///
/// A real drain would make the case a race: it holds the lock for as long as its
/// scan takes, which is neither bounded nor knowable from here. Taking the lock
/// directly makes the contended state a precondition the case CREATES, which is
/// what `.claude/rules/rust.md` demands of a test whose environment would not
/// otherwise produce the failing condition.
#[test]
fn a_stop_whose_store_lock_is_held_elsewhere_still_speaks() {
    let (repo, home) = unlanded_fixture("stop-unlanded-contended");

    // The same path `run_state_record` derives: `$GIT_DIR` beside the store it
    // guards. Spelled here rather than imported because the constant is private
    // — and a rename would leave this holding the wrong file, which the
    // assertion below would catch rather than pass over: with the lock free the
    // case proves nothing new, so it is the PAIR with the case above that
    // discriminates, not this one alone.
    let lock_path = repo.join(".git").join("batten-state-record.lock");
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .expect("open the store's write lock");
    held.try_lock()
        .expect("hold the store's write lock, free in a fresh fixture");

    // THE HOOK'S DRAIN IS JOINED BEFORE THE LOCK IS LET GO (CLOUD-2936). The
    // Stop detaches a `state record` drain that tries this same lock after its
    // scan. Released as soon as the hook returned, whether the drain found the
    // lock held or free was a draw between its scan and this line: recorded
    // twice over unchanged code, one run folded the journal and collected dead
    // refs and the other did not. As this process's subreaper, the orphaned
    // drain is re-parented here and waited for, so it always finds the lock
    // held, which is the state the case is about.
    #[cfg(target_os = "linux")]
    rustix::process::set_child_subreaper(Some(rustix::process::getpid()))
        .expect("adopt the hook's detached drain");

    let output = hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    let stdout = stdout_of(&output);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    // Every orphan adopted above, until none is left to wait for.
    #[cfg(target_os = "linux")]
    while let Ok(Some(_)) = rustix::process::wait(rustix::process::WaitOptions::empty()) {}

    drop(fs4::FileExt::unlock(&held));

    assert!(
        stdout.contains(batten::completion::RULE_ID),
        "the claim is still reported while another writer holds the store: \
         {stdout}\n--- stderr ---\n{stderr}"
    );
}

/// The filed-here rows, as a consumer declares them: the row keeps its real
/// id, `issue file other`, which is not the name of any predicate it publishes.
const FILED_ROWS: &str = r#"
[[pattern]]
id = "positive-count"
regex = '^[1-9][0-9]*$'

[[verdict]]
id = "issue file unclear"
gloss = "a row this branch created was never groomed to Ready"
class = """
A filed row costs a Ready block.
"""

[[verdict.route]]
id = "groom it"
kind = "command"
target = "batten ready lint --issue <key>"

[[verdict]]
id = "issue file same"
gloss = "a row this branch filed names a file this branch is changing"
class = """
Fix it in this diff rather than filing it.
"""

[[verdict.route]]
id = "fix it here"
kind = "issue"
target = "close the row you filed and fix it in this diff"

[[verdict]]
id = "issue file held"
gloss = "a row this branch filed was left open"
class = """
Close it in the PR body or groom it.
"""

[[verdict.route]]
id = "close it"
kind = "issue"
target = "name it in closing form in the PR body"

[[recorder]]
name = "board-issue-created"
record = "board-writes"
tool = "save_issue"
key = "branch"

[[recorder.columns]]
name = "kind"
value = { literal = "issue" }

[[rule]]
id = "issue file other"
kind = "policy"
scope = "tree"
base = "origin/main"
delta_sources = ["**"]
module = "policy/filed-here.rego"
severity = "deny"
"#;

/// Rung 3 finds the filed-here row by the predicate it publishes, so a row
/// declared under its own id still speaks at Stop.
///
/// The rung once selected the literal id `filed-here`, which the row stopped
/// carrying when ids took the space form: the selection was refused, read as
/// could-not-look, and the "finish it now while the file is open" pointer never
/// reached a turn. The fixture carries the real row id, which is the whole case.
#[test]
fn a_filed_row_naming_the_diff_is_pointed_at_under_its_real_row_id() {
    let dir = scratch("filed-row-real-id");
    common::init_repo(&dir);
    fs::write(
        dir.join("batten.toml"),
        format!("{CONFIG}{FILED_ROWS}\n[hook.stop]\nfiled = true\n"),
    )
    .expect("write config");
    fs::create_dir_all(dir.join("policy")).expect("policy dir");
    install_modules(&dir);
    fs::copy(
        common::at_root("policy/filed-here.rego"),
        dir.join("policy/filed-here.rego"),
    )
    .expect("install the filed-here module");
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "--quiet", "-m", "base"]);
    common::pin_origin_main(&dir);
    common::write(&dir, "src/a.rs", "fn main() {}\n");
    let receipts = dir.join(".git/batten-receipts");
    fs::create_dir_all(&receipts).expect("receipts dir");
    fs::write(
        receipts.join("board-writes.main"),
        "issue CLOUD-1 2099-01-01T00:00:00Z ready 1,src/a.rs - 1,src/a.rs\n",
    )
    .expect("write the board record");
    let output = hook(&dir, &stop_payload("Done.", false));
    let stdout = stdout_of(&output);
    assert!(
        stdout.contains("issue file same") && stdout.contains("src/a.rs"),
        "the filed row over this diff is pointed at on Stop: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The filed-rows checklist is off (CLOUD-3002): it asked the agent to vouch,
/// by number, for every row the branch filed, a question no gate decides. An
/// open filed row naming no file in the diff draws no line at all.
///
/// Fails by: the Stop ladder printing `CLOUD-7 filed` or `issue list unclear`,
/// which the rung did before it was switched off.
#[test]
fn a_stop_lists_no_filed_rows_for_a_by_number_answer() {
    let dir = scratch("filed-row-no-checklist");
    common::init_repo(&dir);
    fs::write(dir.join("batten.toml"), format!("{CONFIG}{FILED_ROWS}")).expect("write config");
    fs::create_dir_all(dir.join("policy")).expect("policy dir");
    install_modules(&dir);
    fs::copy(
        common::at_root("policy/filed-here.rego"),
        dir.join("policy/filed-here.rego"),
    )
    .expect("install the filed-here module");
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "--quiet", "-m", "base"]);
    common::pin_origin_main(&dir);
    common::write(&dir, "src/b.rs", "fn main() {}\n");
    let receipts = dir.join(".git/batten-receipts");
    fs::create_dir_all(&receipts).expect("receipts dir");
    fs::write(
        receipts.join("board-writes.main"),
        "issue CLOUD-7 2099-01-01T00:00:00Z ready 0 - 0\n",
    )
    .expect("write the board record");
    let stdout = stdout_of(&hook(&dir, &stop_payload("Done.", false)));
    assert!(
        !stdout.contains("CLOUD-7 filed"),
        "the open filed row is not listed: {stdout}"
    );
    assert!(
        !stdout.contains("issue list unclear"),
        "the checklist finding is not emitted: {stdout}"
    );
}

// ---------------------------------------------------------------------------
// CLOUD-3003: the filed-row rung. One isolated reviewer labels each row the
// claim filed; `punt` keeps the session building, `independent` goes to the
// parent. The rung is on iff `[filed_rows] review_brief` is set.
// ---------------------------------------------------------------------------

const U1: &str = "2099-01-01T00:00:00Z";
const U2: &str = "2099-01-02T00:00:00Z";

/// A claimed repository declaring the filed rows, with the rung switched on
/// when `brief` is set. `board` is the claim's `board-writes` record.
fn filed_fixture(name: &str, brief: bool, board: &[String]) -> PathBuf {
    let dir = scratch(name);
    common::init_repo(&dir);
    let switch = if brief {
        "\n[filed_rows]\nreview_brief = \"brief.md\"\n"
    } else {
        ""
    };
    fs::write(
        dir.join("batten.toml"),
        format!("{CONFIG}{FILED_ROWS}{switch}"),
    )
    .expect("write config");
    fs::create_dir_all(dir.join("policy")).expect("policy dir");
    install_modules(&dir);
    fs::copy(
        common::at_root("policy/filed-here.rego"),
        dir.join("policy/filed-here.rego"),
    )
    .expect("install the filed-here module");
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "--quiet", "-m", "base"]);
    common::pin_origin_main(&dir);
    let receipts = dir.join(".git/batten-receipts");
    fs::create_dir_all(&receipts).expect("receipts dir");
    fs::write(receipts.join("claim.main"), "CLOUD-3003\n").expect("write claim");
    write_claimed(&dir, "board-writes", board);
    dir
}

fn claimed_path(dir: &Path, family: &str) -> PathBuf {
    let git_dir = dir.join(".git");
    let claim = batten::claim::claimed_token(&git_dir.join("batten-receipts"), "main")
        .expect("the fixture is claimed");
    batten::recorder::record_path(&git_dir, family, "main", Some(&claim))
}

fn write_claimed(dir: &Path, family: &str, lines: &[String]) {
    let path = claimed_path(dir, family);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, format!("{}\n", lines.join("\n"))).expect("write record");
}

fn append_claimed(dir: &Path, family: &str, line: &str) {
    let path = claimed_path(dir, family);
    let mut body = fs::read_to_string(&path).unwrap_or_default();
    body.push_str(line);
    body.push('\n');
    fs::write(path, body).expect("append record");
}

fn claimed_lines(dir: &Path, family: &str) -> Vec<String> {
    fs::read_to_string(claimed_path(dir, family))
        .unwrap_or_default()
        .lines()
        .map(ToOwned::to_owned)
        .collect()
}

/// A board line for `key` at `updated`, with an obligations column naming
/// `src/x.rs` when `obliged`.
fn board_line(key: &str, updated: &str, obliged: bool) -> String {
    let obligations = if obliged { "1:src/x.rs:build" } else { "0" };
    format!("issue {key} {updated} ready 0 - 0 {obligations}")
}

/// The tokens of the `ask` lines, in order.
fn ask_tokens(dir: &Path) -> Vec<String> {
    claimed_lines(dir, "filed-row-asked")
        .into_iter()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split(' ').collect();
            (columns.first() == Some(&"ask")).then(|| columns[1].to_owned())
        })
        .collect()
}

/// A Stop on `harness`, and everything it said on either stream.
fn filed_stop(dir: &Path, harness: &str, active: bool) -> (Option<i32>, String) {
    let home = dir.join("hook-home");
    fs::create_dir_all(&home).expect("home dir");
    let mut command = batten();
    common::state_home(&mut command, &home);
    command
        .current_dir(dir)
        .args(["adjudicate", "--harness", harness])
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn batten hook");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stop_payload("Done.", active).as_bytes())
        .expect("write payload");
    let output = child.streamed_wait().expect("run batten hook");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), said)
}

fn claude_stop(dir: &Path, active: bool) -> (Option<i32>, String) {
    filed_stop(dir, "claude-code", active)
}

#[test]
fn with_no_brief_configured_the_rung_says_nothing() {
    let dir = filed_fixture("filed-rung-off", false, &[board_line("CLOUD-7", U1, true)]);
    let (_, said) = claude_stop(&dir, false);
    assert!(!said.contains("issue list unclear"), "{said}");
    assert!(claimed_lines(&dir, "filed-row-asked").is_empty());
}

#[test]
fn unasked_filed_rows_are_requested_once_under_one_token() {
    let dir = filed_fixture(
        "filed-rung-request",
        true,
        &[
            board_line("CLOUD-7", U1, true),
            board_line("CLOUD-8", U1, true),
        ],
    );
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(2), "{said}");
    assert!(
        said.contains("issue list unclear") && said.contains("review "),
        "{said}"
    );
    let tokens = ask_tokens(&dir);
    assert_eq!(tokens.len(), 2, "one ask per row");
    assert_eq!(tokens[0], tokens[1], "one token for both");
    claude_stop(&dir, false);
    assert_eq!(
        ask_tokens(&dir).len(),
        2,
        "the same row at the same updated is never asked twice"
    );
}

#[test]
fn the_request_states_this_hosts_delivery() {
    let native = filed_fixture(
        "filed-rung-native",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    let (_, said) = claude_stop(&native, false);
    assert!(
        said.contains("end with the JSON document as your final message"),
        "{said}"
    );
    let shim = filed_fixture("filed-rung-shim", true, &[board_line("CLOUD-7", U1, true)]);
    let (_, said) = filed_stop(&shim, "gemini-cli", false);
    assert!(said.contains("batten review submit"), "{said}");
}

#[test]
fn a_continued_stop_speaks_this_rung_and_no_other() {
    let dir = filed_fixture(
        "filed-rung-continued",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    let (code, said) = claude_stop(&dir, true);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("issue list unclear"), "{said}");
    assert!(
        !said.contains("issue file same"),
        "no other rung speaks: {said}"
    );
}

#[test]
fn a_continued_stop_with_no_dispatch_reads_every_row_as_punt() {
    let dir = filed_fixture(
        "filed-rung-no-dispatch",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    claude_stop(&dir, false);
    let (code, said) = claude_stop(&dir, true);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("CLOUD-7 punt src/x.rs"), "{said}");
}

#[test]
fn a_continued_stop_after_the_dispatch_waits_once() {
    let dir = filed_fixture("filed-rung-wait", true, &[board_line("CLOUD-7", U1, true)]);
    claude_stop(&dir, false);
    let token = ask_tokens(&dir).remove(0);
    append_claimed(&dir, "filed-row-asked", &format!("dispatched {token}"));
    let (code, said) = claude_stop(&dir, true);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("issue list unclear"), "{said}");
    let waited: Vec<String> = claimed_lines(&dir, "filed-row-asked")
        .into_iter()
        .filter(|line| line.starts_with("waited"))
        .collect();
    assert_eq!(waited, vec![format!("waited {token}")]);
}

#[test]
fn a_stop_after_the_wait_with_no_verdict_is_a_punt() {
    let dir = filed_fixture(
        "filed-rung-waited",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    claude_stop(&dir, false);
    let token = ask_tokens(&dir).remove(0);
    append_claimed(&dir, "filed-row-asked", &format!("dispatched {token}"));
    claude_stop(&dir, true);
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("CLOUD-7 punt src/x.rs"), "{said}");
}

/// A labelled row: asked natively under `t1`, with a counting verdict.
fn labelled(dir: &Path, key: &str, updated: &str, label: &str) {
    append_claimed(
        dir,
        "filed-row-asked",
        &format!("ask t1 {key} {updated} native"),
    );
    append_claimed(
        dir,
        "filed-row-review",
        &format!("{key} {updated} {label} native"),
    );
}

#[test]
fn a_punt_row_refuses_the_stop_once_naming_its_first_obligation() {
    let dir = filed_fixture("filed-rung-punt", true, &[board_line("CLOUD-7", U1, true)]);
    labelled(&dir, "CLOUD-7", U1, "punt");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("CLOUD-7 punt src/x.rs"), "{said}");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(0), "refused once: {said}");
}

#[test]
fn a_punt_row_with_no_path_is_named_with_a_dash() {
    let dir = filed_fixture("filed-rung-dash", true, &[board_line("CLOUD-7", U1, false)]);
    labelled(&dir, "CLOUD-7", U1, "punt");
    let (_, said) = claude_stop(&dir, false);
    assert!(said.contains("CLOUD-7 punt -"), "{said}");
}

#[test]
fn one_message_carries_the_refusal_the_request_and_the_pointer() {
    let dir = filed_fixture(
        "filed-rung-three-parts",
        true,
        &[
            board_line("CLOUD-7", U1, true),
            board_line("CLOUD-8", U1, true),
            board_line("CLOUD-9", U1, true),
        ],
    );
    labelled(&dir, "CLOUD-7", U1, "punt");
    labelled(&dir, "CLOUD-9", U1, "independent");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(2), "{said}");
    assert_eq!(
        said.matches("issue list unclear").count(),
        1,
        "one message: {said}"
    );
    assert!(said.contains("CLOUD-7 punt src/x.rs"), "{said}");
    assert!(
        said.contains("review ") && said.contains("CLOUD-8"),
        "{said}"
    );
    assert!(said.contains("CLOUD-9 independent -"), "{said}");
}

#[test]
fn an_independent_row_is_named_once_with_its_parent() {
    let dir = filed_fixture(
        "filed-rung-independent",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    labelled(&dir, "CLOUD-7", U1, "independent");
    let (_, said) = claude_stop(&dir, false);
    assert!(said.contains("CLOUD-7 independent -"), "{said}");
    assert!(said.contains("no parent session"), "{said}");
    assert!(!said.contains("message the parent"), "{said}");
    let (_, said) = claude_stop(&dir, false);
    assert!(!said.contains("CLOUD-7 independent"), "named once: {said}");
}

#[test]
fn independent_rows_alone_do_not_refuse_the_stop() {
    let dir = filed_fixture(
        "filed-rung-advice",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    labelled(&dir, "CLOUD-7", U1, "independent");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("issue list unclear"), "{said}");
}

#[test]
fn an_edited_row_is_never_requested_again() {
    let dir = filed_fixture(
        "filed-rung-edited",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    claude_stop(&dir, false);
    append_claimed(&dir, "board-writes", &board_line("CLOUD-7", U2, true));
    claude_stop(&dir, false);
    assert_eq!(
        ask_tokens(&dir).len(),
        1,
        "an edit is not a new ask: grooming edits a row after every review"
    );
}

#[test]
fn a_labelled_row_edited_after_its_label_is_not_named_again() {
    let dir = filed_fixture(
        "filed-rung-relabel",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    labelled(&dir, "CLOUD-7", U1, "punt");
    let (code, _) = claude_stop(&dir, false);
    assert_eq!(code, Some(2));
    append_claimed(&dir, "board-writes", &board_line("CLOUD-7", U2, true));
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(0), "decided once, whatever the edits: {said}");
    assert!(!said.contains("issue list unclear"), "{said}");
}

#[test]
fn a_host_with_no_delivery_reads_every_row_as_punt() {
    let dir = filed_fixture("filed-rung-none", true, &[board_line("CLOUD-7", U1, true)]);
    let (_, said) = filed_stop(&dir, "exit-code", false);
    assert!(said.contains("CLOUD-7 punt src/x.rs"), "{said}");
    assert!(ask_tokens(&dir).is_empty(), "nothing is asked");
}

#[test]
fn a_shim_line_is_not_a_verdict_for_a_natively_asked_row() {
    let dir = filed_fixture(
        "filed-rung-shim-line",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    append_claimed(
        &dir,
        "filed-row-asked",
        &format!("ask t1 CLOUD-7 {U1} native"),
    );
    append_claimed(
        &dir,
        "filed-row-review",
        &format!("CLOUD-7 {U1} independent shim"),
    );
    let (_, said) = claude_stop(&dir, false);
    assert!(said.contains("CLOUD-7 punt src/x.rs"), "{said}");
    assert!(!said.contains("CLOUD-7 independent"), "{said}");
}

#[test]
fn a_late_independent_after_a_said_punt_is_still_named() {
    let dir = filed_fixture("filed-rung-late", true, &[board_line("CLOUD-7", U1, true)]);
    append_claimed(
        &dir,
        "filed-row-asked",
        &format!("ask t1 CLOUD-7 {U1} native"),
    );
    append_claimed(&dir, "filed-row-asked", &format!("said CLOUD-7 {U1} punt"));
    append_claimed(
        &dir,
        "filed-row-review",
        &format!("CLOUD-7 {U1} independent native"),
    );
    let (_, said) = claude_stop(&dir, false);
    assert!(said.contains("CLOUD-7 independent -"), "{said}");
}

#[test]
fn an_unwritable_receipt_refuses_no_stop() {
    let dir = filed_fixture(
        "filed-rung-unwritable",
        true,
        &[board_line("CLOUD-7", U1, true)],
    );
    fs::create_dir_all(claimed_path(&dir, "filed-row-asked")).expect("a directory where it goes");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("issue list unclear"), "{said}");
}

#[test]
fn off_claude_code_the_message_is_advice() {
    let dir = filed_fixture("filed-rung-codex", true, &[board_line("CLOUD-7", U1, true)]);
    let (code, said) = filed_stop(&dir, "codex-cli", false);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("issue list unclear"), "{said}");
}

#[test]
fn a_row_the_pr_body_closes_leaves_the_filed_set_and_its_sibling_is_still_refused() {
    let dir = filed_fixture(
        "filed-rung-closes",
        true,
        &[
            board_line("CLOUD-7", U1, true),
            board_line("CLOUD-8", U1, true),
        ],
    );
    write_claimed(&dir, "pr-closes", &["closes 1:CLOUD-7".to_owned()]);
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(2), "{said}");
    let asked = claimed_lines(&dir, "filed-row-asked").join("\n");
    assert!(
        asked.contains("CLOUD-8") && !asked.contains("CLOUD-7"),
        "{asked}"
    );
}

#[test]
fn a_running_land_lets_the_filed_refusal_pass_and_the_next_stop_refuses() {
    let dir = filed_fixture("filed-rung-land", true, &[board_line("CLOUD-7", U1, true)]);
    let pid = std::process::id().to_string();
    let mut acquire = batten();
    acquire
        .current_dir(&dir)
        .args(["singleton", "acquire", "land", &pid])
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp());
    let held = acquire.streamed_output().expect("take the land lock");
    assert!(held.status.success(), "the land lock is held");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        claimed_lines(&dir, "filed-row-asked").is_empty(),
        "nothing written"
    );
    let mut release = batten();
    release
        .current_dir(&dir)
        .args(["singleton", "release", "land"])
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp());
    release.streamed_output().expect("drop the land lock");
    let (code, said) = claude_stop(&dir, false);
    assert_eq!(code, Some(2), "{said}");
}

/// An earlier rung's refusal is the Stop's one refusal: the filed-row rung then
/// writes nothing and says nothing (CLOUD-3003).
///
/// The first Stop on an unlanded claim is the unlanded advisory, and the
/// filed-row rung asks for its review there. The second is the ignored
/// pointer, which the unlanded rung refuses; the filed-row rung, which would
/// otherwise read the undispatched request as a `punt`, leaves its receipt as
/// it was.
#[test]
fn an_earlier_rungs_refusal_leaves_the_receipts_untouched() {
    let (repo, home) = unlanded_fixture("filed-rung-earlier-refusal");
    let config = fs::read_to_string(repo.join("batten.toml")).expect("read config");
    fs::write(
        repo.join("batten.toml"),
        format!("{config}{FILED_ROWS}\n[filed_rows]\nreview_brief = \"brief.md\"\n"),
    )
    .expect("write config");
    fs::copy(
        common::at_root("policy/filed-here.rego"),
        repo.join("policy/filed-here.rego"),
    )
    .expect("install the filed-here module");
    common::git_in(&repo, &["update-ref", "refs/remotes/origin/main", "main"]);
    let git_dir = repo.join(".git");
    let receipts = git_dir.join("batten-receipts");
    fs::create_dir_all(&receipts).expect("receipts dir");
    fs::write(receipts.join("claim.work"), "CLOUD-3003\n").expect("write claim");
    let claim = batten::claim::claimed_token(&receipts, "work").expect("claimed");
    let record =
        |family: &str| batten::recorder::record_path(&git_dir, family, "work", Some(&claim));
    fs::write(
        record("board-writes"),
        format!("{}\n", board_line("CLOUD-7", U1, true)),
    )
    .expect("write the board record");
    let stop = || hook_in(&repo, &home, &stop_payload("Landed and pushed.", false));
    stop();
    let asked = fs::read_to_string(record("filed-row-asked")).unwrap_or_default();
    assert!(asked.contains("ask "), "the first Stop asked: {asked}");
    let second = stop();
    let stderr = String::from_utf8_lossy(&second.stderr).into_owned();
    assert!(
        stderr.contains("commit ship missing"),
        "the unlanded rung refused this Stop: {stderr}"
    );
    assert!(!stderr.contains("issue list unclear"), "{stderr}");
    assert_eq!(
        fs::read_to_string(record("filed-row-asked")).unwrap_or_default(),
        asked,
        "the filed-row receipt is untouched"
    );
}
