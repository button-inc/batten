//! The lap's replay outcome, written by the verb and read by the engine
//! (CLOUD-1335).
//!
//! # Why this tier exists and what the module's own suite cannot do
//!
//! `replay halt conflict` carries a load-time tier that pins its
//! predicate, and every case in it supplies the record with `with input as`. That
//! fabricates the very shape the engine may be unable to produce — here, the
//! COLUMN LAYOUT and the STORE the whole family turns on — so the module's suite
//! would stay green over a writer that emits three columns, or writes to a path
//! `recorder_records` never walks, or writes nothing at all.
//!
//! So these cases write through [`batten::land::record`], the real writer, and
//! read back through `batten check` over a real repository with the preset
//! enabled. The writer and the vendored module meet over the engine rather than
//! over a fixture somebody typed on both sides.
//!
//! # Why the writer rather than `land::replay`
//!
//! `replay` fetches from a remote before it replays, so reaching this writer
//! through it needs a live smart-HTTP server — which would make the case a test
//! of the network. The replay itself is already driven end to end in
//! `crates/batten/tests/it/rebase.rs`, over real fixtures and with no `git`
//! binary; what is untested until here is the join between what a lap RECORDS and
//! what a module READS.

#![cfg(unix)]

use crate::common;

use std::path::Path;

use batten::land::{self, Answered, Arm, Replay};

use common::{Fixture, scratch, spawned_batten, stderr, stdout};

/// A repository with the `landing-loop` preset enabled and nothing else.
///
/// The three sibling modules in that preset read `input.tree.forge`,
/// `input.tree.landing` and a `lease`-kind record, none of which this fixture
/// supplies — so they are silent here by construction and any finding these cases
/// see is the one under test.
fn repo(name: &str) -> std::path::PathBuf {
    Fixture::at(scratch(name).join("repo"))
        .config(
            "version = 1\n\n\
             [[rule]]\n\
             id = \"landing\"\n\
             kind = \"policy\"\n\
             scope = \"tree\"\n\
             preset = \"landing-loop\"\n\
             severity = \"deny\"\n",
        )
        .file("lib.rs", "fine\n")
        .git()
        .base_commit()
        .build()
}

/// A truncated check-runs reading is not read as a closed set (CLOUD-1870).
///
/// **The measured wedge, reproduced at the two points a case can reach.** Landing
/// PR #968: the draft-era skip set for a sha sat on page one, the live
/// `ready_for_review` matrix for the SAME sha did not, and `land` called the head
/// terminal-and-masked and exited 3 — twice, because its undo cancels the matrix
/// and `cancelled` is not an answered conclusion either. Only a new sha escaped.
///
/// **Two halves, because the walk itself needs a forge answering two pages.**
///
/// 1. *The request.* `page=` is what page one alone never asked for. Without it
///    the second request is the first request and no walk can exist, whatever the
///    fold does — so this is the half the mutation kills.
/// 2. *The decision.* Fed only page one the real `decide` returns `DeadEnd`; fed
///    the rows both pages carry it returns `Pending`. That is the whole of what
///    the extra request buys, asserted over the engine's own predicate rather
///    than over a reading this file typed on both sides.
///
/// **The anti-vacuity mirror is the first assertion of (2)**, and it is not
/// decoration: a fix that made every masked set wait would trade the wedge for an
/// wait that only a pushed fix or a fresh run can end, which this row's own
/// Acceptance names. Page one alone must still be a dead end.
///
/// **What it does not assert:** that `read` actually walks. Reaching that needs a
/// forge serving two pages, which would make the case a test of the network — the
/// same reason this file's header gives for driving the writer rather than
/// `land::replay`.
#[test]
fn a_truncated_reading_is_not_read_as_closed() {
    use batten::checks_green::{Roster, Run, Verdict, decide};

    // A PLACEHOLDER OWNER AND NAME, never this repository's own (non-negotiable
    // rule 1: a grep for a consumer identifier under `crates/batten` returns
    // zero). The subject is the query string's SHAPE, so a real slug would put a
    // consumer fact in the core for no assertion's benefit.
    let config = batten::pr_watch::Config {
        repo: String::from("owner/repo"),
        sha: String::from("5374523121128495cf20583d75bc04aeae573d86"),
        interval: 1,
        progress: None,
    };
    let second = batten::pr_watch::page(&config, 2);
    assert!(
        second.contains("page=2"),
        "the walk must ask for a page one alone never requested, got {second}"
    );
    assert!(
        second.contains("per_page=100"),
        "the page size rides every request, or page two is a different reading: {second}"
    );

    let roster = Roster {
        required: vec![String::from("ci"), String::from("final")],
        answered: [
            "success",
            "neutral",
            "failure",
            "timed_out",
            "action_required",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        absent_ok: Vec::new(),
        fanin: Some(String::from("final")),
    };

    // Page one: the draft-era skips, exactly what `land` judged on #968.
    let skip = |name: &str, id: u64| Run {
        status: String::from("completed"),
        conclusion: String::from("skipped"),
        name: String::from(name),
        started_at: String::from("2026-09-20T04:26:37Z"),
        completed_at: String::from("2026-09-20T04:26:27Z"),
        id,
    };
    let truncated = vec![skip("ci", 1), skip("final", 2)];
    let closed = decide(&truncated, &roster).expect("the roster is well formed");
    assert!(
        matches!(closed, Verdict::DeadEnd(_)),
        "page one alone is a closed set, and must stay one, got {closed:?}"
    );

    // Page two: the live `ready_for_review` matrix for the same sha.
    let live = |name: &str, id: u64| Run {
        status: String::from("in_progress"),
        conclusion: String::from("-"),
        name: String::from(name),
        started_at: String::from("2026-09-20T04:50:12Z"),
        completed_at: String::new(),
        id,
    };
    let mut whole = truncated.clone();
    whole.push(live("ci", 3));
    whole.push(live("final", 4));

    let verdict = decide(&whole, &roster).expect("the roster is well formed");
    assert!(
        !matches!(verdict, Verdict::DeadEnd(_)),
        "the rows page two carries are what make the set open, got {verdict:?}"
    );
    assert!(
        matches!(verdict, Verdict::Pending(_)),
        "a live matrix for this sha is pending, never terminal, got {verdict:?}"
    );
}

/// The branch the fixture is on, read rather than assumed.
///
/// The record is keyed by branch, so a case that hard-coded `main` would pass for
/// the wrong reason on a harness whose default changed — and would keep passing
/// if the writer stopped keying on the branch at all.
fn branch_of(repo: &Path) -> String {
    common::git_in(repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_owned()
}

/// `batten check` over the fixture: the exit code and what it said.
fn check(repo: &Path) -> (i32, String, String) {
    let output = crate::common::run_in_output(repo, ["check"]).expect("run batten check");
    (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    )
}

/// **The case the design exists for.** A conflicted lap is refused, and the
/// refusal reaches the reader through the engine rather than through a fixture.
///
/// The anti-vacuity mirror is the second half and is not optional: the first
/// alone passes over a preset that refuses everything, and over an engine that
/// reports a finding for any record at all.
#[test]
fn a_conflicted_lap_is_refused_and_a_clean_one_is_not() {
    let repo = repo("land-conflicted");
    let branch = branch_of(&repo);

    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Conflicted {
            commit: String::from("abc1234"),
            paths: vec![String::from("shared.txt")],
        },
    )
    .expect("record the conflicted lap");

    let (code, out, err) = check(&repo);
    assert_eq!(
        code, 2,
        "a conflicted lap is the policy verdict: {err}{out}"
    );
    assert!(
        format!("{out}{err}").contains("replay halt conflict"),
        "the finding names its own predicate, got {out}{err}"
    );

    // THE ANTI-VACUITY MIRROR, and it is a SECOND lap on the same branch rather
    // than a fresh fixture — which is also the assertion that the store is a
    // history and the module reads its last line. A writer that replaced instead
    // of appending would pass this; so would a module reading the whole list, and
    // that one would fail it.
    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Replayed {
            head: String::from("def5678"),
            commits: 1,
            from: String::from("abc1234"),
        },
    )
    .expect("record the resolving lap");

    let (code, out, err) = check(&repo);
    assert_eq!(
        code, 0,
        "a conflict a later lap resolved stops refusing: {err}{out}"
    );
}

/// **The property the whole family rests on, driven end to end** (CLOUD-1708).
///
/// Every other case here hands a constructed [`Replay`] to `land::record`, which
/// pins the WRITER, and `tests/it/rebase.rs` reaches a real conflict but never
/// reads the store. So the one thing `replay halt conflict` actually
/// depends on — that a REAL conflict leaves a `rebase conflicted …` line the
/// module then refuses on — was unpinned end to end, and a regression on the
/// record call inside `land::replay` would have been invisible.
///
/// The row that filed this measured `land::record` as having zero production
/// callers and concluded the store was dead. It is not: `land::replay` records
/// on all three arms and has since the feature landed. The measurement counted
/// QUALIFIED `land::record` references, and the production call is unqualified
/// from inside `land.rs` itself — so a name-resolution question answered with a
/// string scan saw only the test callers, every one of which spells it
/// `land::record`. What was missing was never the writer; it was this case.
#[test]
fn a_real_conflict_writes_the_record_the_module_refuses_on() {
    let repo = repo("land-real-conflict");
    let branch = branch_of(&repo);

    // Two sides edit one path, which is the shape a replay cannot resolve.
    common::write(&repo, "shared.txt", "base\n");
    crate::common::commit_all(&repo, "shared");
    common::git_in(&repo, &["branch", "-f", "trunk"]);

    common::write(&repo, "shared.txt", "the branch's line\n");
    crate::common::commit_all(&repo, "branch side");

    common::git_in(&repo, &["checkout", "-q", "trunk"]);
    common::write(&repo, "shared.txt", "the trunk's line\n");
    crate::common::commit_all(&repo, "trunk side");
    common::git_in(&repo, &["checkout", "-q", &branch]);

    // `replay_onto` rather than `replay`: the only difference is the FETCH, which
    // speaks the forge's HTTP protocol and would need a server rather than a
    // repository. The fetch is not what this case is about — the rebase, the
    // mapping and the record are, and they are one function.
    let outcome = land::replay_onto(
        &batten::run_cache::ParseCache::off(),
        &repo,
        "refs/heads/trunk",
        &branch,
        &[],
    )
    .expect("the replay itself must run");
    let Replay::Conflicted { .. } = outcome else {
        panic!("two sides editing one path must conflict, got {outcome:?}");
    };

    // AND THE STORE CARRIES IT. This is the half nothing asserted: the writer is
    // reached by the real path, not only by a test handing `record` a value.
    let (code, out, err) = check(&repo);
    assert_eq!(
        code, 2,
        "a real conflict must reach the module through the record: {err}{out}"
    );
    assert!(
        format!("{out}{err}").contains("replay halt conflict"),
        "the finding names its own predicate, got {out}{err}"
    );
}

/// A fixture whose `out.txt` is generated: `.gitattributes` marks it
/// `merge=generated`, and, when `declared`, `[land.generated]` regenerates it as
/// `a` then `b`. The base commit holds `a`, `b` and their output; `trunk`
/// points at it. Returns the repository and its branch.
fn generated_fixture(name: &str, declared: bool) -> (std::path::PathBuf, String) {
    let config = if declared {
        "version = 1\n\n[land.generated]\n\"out.txt\" = [\"sh\", \"-c\", \"cat a b > out.txt\"]\n"
    } else {
        "version = 1\n"
    };
    let repo = Fixture::at(scratch(name).join("repo"))
        .config(config)
        .file(".gitattributes", "out.txt merge=generated\n")
        .file("a", "a1\n")
        .file("b", "b1\n")
        .file("out.txt", "a1\nb1\n")
        .git()
        .base_commit()
        .build();
    let branch = branch_of(&repo);
    common::git_in(&repo, &["branch", "-f", "trunk"]);
    (repo, branch)
}

/// Commit `files` on whatever is checked out.
fn commit_files(repo: &Path, files: &[(&str, &str)], message: &str) {
    for (path, text) in files {
        common::write(repo, path, text);
    }
    crate::common::commit_all(repo, message);
}

/// **Both sides change the generator's inputs** (CLOUD-2904): the trunk `a`, the
/// branch `b`, and each rewrites the generated `out.txt` from its own. A replay
/// conflicts on `out.txt` only; it takes the branch's side, regenerates from
/// the merged inputs, and ends clean with the regenerated bytes committed.
///
/// Fails by: the generated path stopping the replay as a conflict, or the head
/// carrying either side's stale output instead of the regenerated one.
#[test]
fn a_generated_path_is_regenerated_after_a_replay_not_merged() {
    let (repo, branch) = generated_fixture("land-generated-regen", true);
    commit_files(
        &repo,
        &[("b", "b2\n"), ("out.txt", "a1\nb2\n")],
        "branch side",
    );
    common::git_in(&repo, &["checkout", "-q", "trunk"]);
    commit_files(
        &repo,
        &[("a", "a2\n"), ("out.txt", "a2\nb1\n")],
        "trunk side",
    );
    common::git_in(&repo, &["checkout", "-q", &branch]);

    let outcome = land::replay_onto(
        &batten::run_cache::ParseCache::off(),
        &repo,
        "refs/heads/trunk",
        &branch,
        &[],
    )
    .expect("the replay runs");
    let Replay::Replayed { head, .. } = outcome else {
        panic!("a generated path must not stop the replay, got {outcome:?}");
    };
    let shown = common::git_in(&repo, &["show", &format!("{head}:out.txt")]);
    assert_eq!(
        shown.trim_end(),
        "a2\nb2",
        "the head carries the regenerated bytes"
    );
    let subject = common::git_in(&repo, &["log", "-1", "--format=%s", &head]);
    assert_eq!(subject.trim(), "chore: regenerate out.txt");
    let status = common::git_in(&repo, &["status", "--porcelain"]);
    assert!(status.trim().is_empty(), "the tree reads clean: {status}");
}

/// A `merge=generated` path with no `[land.generated]` command is refused,
/// naming the path, before anything replays.
///
/// Fails by: the replay silently taking the replayed side of a generated path
/// that nothing will ever regenerate.
#[test]
fn a_generated_path_with_no_command_refuses_the_replay() {
    let (repo, branch) = generated_fixture("land-generated-undeclared", false);
    commit_files(&repo, &[("b", "b2\n")], "branch side");
    let refused = land::replay_onto(
        &batten::run_cache::ParseCache::off(),
        &repo,
        "refs/heads/trunk",
        &branch,
        &[],
    )
    .expect_err("an undeclared generated path refuses");
    assert!(
        format!("{refused:#}").contains("out.txt"),
        "the refusal names the path: {refused:#}"
    );
}

/// A replay whose regenerated bytes already match commits nothing more.
///
/// Fails by: an empty or redundant regenerate commit on every lap.
#[test]
fn a_regeneration_that_changes_nothing_commits_nothing() {
    let (repo, branch) = generated_fixture("land-generated-unchanged", true);
    commit_files(
        &repo,
        &[("b", "b2\n"), ("out.txt", "a1\nb2\n")],
        "branch side",
    );
    common::git_in(&repo, &["checkout", "-q", "trunk"]);
    commit_files(&repo, &[("c", "c\n")], "trunk side");
    common::git_in(&repo, &["checkout", "-q", &branch]);

    let outcome = land::replay_onto(
        &batten::run_cache::ParseCache::off(),
        &repo,
        "refs/heads/trunk",
        &branch,
        &[],
    )
    .expect("the replay runs");
    let Replay::Replayed { head, .. } = outcome else {
        panic!("a clean replay replays, got {outcome:?}");
    };
    let subject = common::git_in(&repo, &["log", "-1", "--format=%s", &head]);
    assert_eq!(
        subject.trim(),
        "branch side",
        "no regenerate commit was made"
    );
}

/// A branch that has recorded no lap at all is not refused.
///
/// The state a fresh clone is in, and the one a gate keyed on the record's
/// ABSENCE rather than on its content would get wrong — reading "no lap has run"
/// as "the last lap conflicted" would refuse every branch before its first lap.
#[test]
fn a_branch_with_no_lap_record_is_clean() {
    let repo = repo("land-no-record");
    let (code, out, err) = check(&repo);
    assert_eq!(code, 0, "a branch that has not lapped is clean: {err}{out}");
}

/// An already-current branch replayed nothing, so nothing conflicted.
#[test]
fn an_already_current_lap_is_clean() {
    let repo = repo("land-current");
    let branch = branch_of(&repo);
    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Current,
    )
    .expect("record the current lap");

    let (code, out, err) = check(&repo);
    assert_eq!(
        code, 0,
        "an already-current branch replayed nothing: {err}{out}"
    );
}

/// (CLOUD-1338) A lap that read both sides of its race is refused, over the real
/// writer and the real engine.
///
/// The sibling of the conflict case, and it exists for the same measured reason:
/// the module's own suite supplies its record with `with input as`, which
/// fabricates the column layout and the store. This drives
/// [`batten::land::record_wait`] — the writer that cannot record half a race —
/// and reads back through `batten check`.
#[test]
fn a_lap_that_read_both_answers_is_refused_and_one_answer_is_not() {
    let repo = repo("land-wait-both");
    let branch = branch_of(&repo);

    land::record_wait(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &[
            Answered {
                arm: Arm::Green,
                verdict: Some(String::from("success")),
                sha: String::from("abc1234"),
            },
            Answered {
                arm: Arm::Stale,
                verdict: Some(String::from("moved")),
                sha: String::from("abc1234"),
            },
        ],
    )
    .expect("record the doubly-answered wait");

    let (code, out, err) = check(&repo);
    assert_eq!(code, 2, "a lap that read both answers: {err}{out}");
    assert!(
        format!("{out}{err}").contains("wait read both"),
        "the finding names its own predicate, got {out}{err}"
    );
}

/// THE ANTI-VACUITY MIRROR for the race, and the reading a naive port gets
/// wrong: a VOIDED loser is the design working, so a lap that raced properly
/// must not be refused.
#[test]
fn a_lap_whose_loser_was_voided_is_clean() {
    let repo = repo("land-wait-voided");
    let branch = branch_of(&repo);

    land::record_wait(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &[
            Answered {
                arm: Arm::Green,
                verdict: Some(String::from("success")),
                sha: String::from("abc1234"),
            },
            Answered {
                arm: Arm::Stale,
                verdict: None,
                sha: String::from("abc1234"),
            },
        ],
    )
    .expect("record the raced wait");

    let (code, out, err) = check(&repo);
    assert_eq!(
        code, 0,
        "one answer beside one voided loser is the race working: {err}{out}"
    );
}

/// A CONFLICT WITH NO PATH still refuses.
///
/// The arm the module writes separately, reached over the engine: the record
/// carries `-` where the pointer would be, the module omits the `path` subject
/// rather than pointing at a file that does not exist, and the refusal stands
/// either way. A writer that emitted an empty column instead would shift every
/// column after it, the reader's length check would skip the line, and the loop's
/// one human stop would become silence — which is why this case asserts the
/// REFUSAL rather than the line.
#[test]
fn a_conflict_with_no_path_still_refuses() {
    let repo = repo("land-conflicted-pathless");
    let branch = branch_of(&repo);
    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Conflicted {
            commit: String::from("abc1234"),
            paths: Vec::new(),
        },
    )
    .expect("record the pathless conflict");

    let (code, out, err) = check(&repo);
    assert_eq!(
        code, 2,
        "a conflict with no path to name is still a conflict: {err}{out}"
    );
    assert!(
        format!("{out}{err}").contains("replay halt conflict"),
        "the finding names its own predicate, got {out}{err}"
    );
}

/// A gate program in the fixture that exits `code`, and the argv naming it.
///
/// A path rather than a bare name, because `$LAND_VERIFY` is split on whitespace
/// and run as argv with no shell: `sh -c 'exit 0'` cannot survive that split, and
/// a bare `true` would resolve against whatever the runner's `PATH` happens to
/// carry — which is the harness answering a question about the engine.
fn gate(repo: &Path, name: &str, code: i32) -> String {
    script(repo, name, &format!("exit {code}\n"))
}

/// The lap record this branch has accumulated, or an empty string where the
/// writer never reached it.
fn lap_record(repo: &Path, branch: &str) -> String {
    let dir = common::git_in(repo, &["rev-parse", "--git-dir"]);
    let path = repo
        .join(dir.trim())
        .join("batten-receipts")
        .join(format!("lap.{}", branch.replace('/', "-")));
    batten::fsio::stream::source_text(path).unwrap_or_default()
}

/// `batten land verify`, with the consumer's gate named in the environment.
fn land_verify(repo: &Path, command: &str) -> (i32, String, String) {
    let output = crate::common::in_process()
        .args(["land", "verify"])
        .env("LAND_VERIFY", command)
        .current_dir(repo)
        .streamed_output()
        .expect("run batten land verify");
    (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    )
}

/// **The verb was unreachable in every clone, and this is the pair that shows it.**
///
/// `land::verify` handed `exec::run_in` the caller's anchor — a literal `.` — and
/// `exec`'s capture store is keyed by the repository's own directory NAME, which
/// `state::derive_repo_name` cannot read off `.`. So the boundary refused before
/// starting anything, on EVERY invocation, and the `None` arm wrapped that
/// `UsageError` in a context naming the gate. Measured against the shipped
/// binary: a passing gate and a refusing gate produced byte-identical output and
/// the same exit `1`.
///
/// **The pair is what discriminates, and neither half alone does.** Asserting only
/// the clean arm passes over an engine that reports success without running
/// anything; asserting only the refusal passes over one that cannot run anything
/// at all — which is precisely the state this repairs. The record is asserted
/// too, because an exit code alone cannot tell "the gate ran and passed" from
/// "nothing ran and nobody wrote it down".
#[test]
fn a_configured_gate_is_actually_run_and_its_two_answers_are_told_apart() {
    let repo = repo("land-verify-runs");
    let branch = branch_of(&repo);

    let (code, out, err) = land_verify(&repo, &gate(&repo, "passes.sh", 0));
    assert_eq!(code, 0, "a gate that passed is exit 0: {err}{out}");
    let record = lap_record(&repo, &branch);
    assert!(
        record.contains("verify clean "),
        "the clean answer reaches the record, got {record:?}"
    );

    // THE MIRROR, on the SAME branch, so the record is a history rather than a
    // replacement — and so the two answers are told apart by their own column
    // rather than by which fixture produced them.
    let (code, out, err) = land_verify(&repo, &gate(&repo, "refuses.sh", 1));
    assert_eq!(
        code, 2,
        "a gate that refused is the policy verdict, not an error: {err}{out}"
    );
    let record = lap_record(&repo, &branch);
    assert!(
        record.contains("verify refused "),
        "the refusal reaches the record as its own token, got {record:?}"
    );
}

/// The anti-vacuity half of the pair above, and a different failure.
///
/// An unconfigured gate is a USAGE error — exit `1` — and it must stay
/// distinguishable from both answers above. Without this, the repair could be
/// "always report clean", which the pair above would not catch: `$LAND_VERIFY`
/// naming nothing is the one case where refusing to guess is the whole behaviour,
/// since a default compiled into this crate would be non-negotiable rule 1's
/// plainest violation.
#[test]
fn an_unconfigured_gate_refuses_rather_than_guessing_and_writes_no_record() {
    let repo = repo("land-verify-unconfigured");
    let branch = branch_of(&repo);

    let (code, _out, err) = land_verify(&repo, "");
    assert_eq!(code, 1, "an unconfigured gate is a usage error: {err}");
    assert!(
        err.contains("LAND_VERIFY"),
        "the refusal names the variable the caller must set, got {err}"
    );
    assert!(
        lap_record(&repo, &branch).is_empty(),
        "a lap that never ran a gate records no verdict about one"
    );
}

/// CLOUD-3044: the committed `[land] verify` is the gate when `$LAND_VERIFY`
/// is empty, so a bare `batten land lap` (the remedy hooks name) verifies the
/// way the task runner's entry does.
///
/// Fails by: the config arm unread, which is the unconfigured refusal above
/// (exit 1, no record) instead of a clean run.
#[test]
fn a_declared_land_verify_is_the_gate_when_the_variable_is_empty() {
    let repo = repo("land-verify-declared");
    let branch = branch_of(&repo);
    let passes = gate(&repo, "passes.sh", 0);
    // `[land] verify` is retired; the committed gate is `[land] groups`.
    crate::common::commit_all(&repo, "the gate program");
    common::declare_land_gate(&repo, &passes);

    let (code, out, err) = land_verify(&repo, "");
    assert_eq!(code, 0, "the declared gate ran and passed: {err}{out}");
    assert!(
        lap_record(&repo, &branch).contains("verify clean "),
        "the declared gate's answer reaches the record"
    );
}

/// A gate program in the fixture with `body` as its script.
fn script(repo: &Path, name: &str, body: &str) -> String {
    let path = repo.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).expect("write the gate");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("make the gate executable");
    }
    path.display().to_string()
}

/// Whether `pid` is a live process (a zombie is not).
fn alive(pid: &str) -> bool {
    batten::fsio::stream::source_text(format!("/proc/{pid}/stat")).is_ok_and(|body| {
        body.rfind(')')
            .and_then(|end| body[end + 1..].split_whitespace().next())
            .is_some_and(|state| state != "Z")
    })
}

/// **A SIGKILLED LAP LEAVES NOTHING RUNNING ONCE THE NEXT ONE STARTS**
/// (CLOUD-2970 part 1). The gate starts a child in a session of its own
/// (`setsid`), as nextest does for every test, so no signal to the lap's
/// process group reaches it; the verify is then `SIGKILLed` with no chance to
/// clean up, and the next start answers by the boundary it armed (CLOUD-2991).
///
/// ON `cgroup` the escaped child is dead once that start returns. ON `group`
/// (no writable cgroup2, as on non-root CI) it is still alive: the arm's known
/// gap, pinned rather than hidden, and the case ends the child itself. Every
/// wait is an event — the FIFO's write, the pidfd's readiness — never a clock.
///
/// Fails by: the lap's children reachable only through its process group on
/// a host that can make a leaf, so the escaped child outlives the next start;
/// or a start that does not name its arm.
#[test]
fn a_killed_verify_leaves_no_child_running_after_the_next_start() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let repo = repo("land-killed-verify");
    let leak = scratch("land-killed-verify-fifo").join("leak");
    let _ = std::fs::remove_file(&leak);
    common::fifo(&leak);
    let wedged = script(
        &repo,
        "wedged.sh",
        &format!(
            "setsid sh -c 'echo $$ > {}; exec sleep 600' </dev/null >/dev/null 2>&1 &\nexec sleep 600\n",
            leak.display()
        ),
    );
    // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
    let mut first = spawned_batten();
    first
        .args(["land", "verify"])
        .env_remove("MISE_TASK_PGID_MANAGED")
        .env("LAND_VERIFY", &wedged)
        .current_dir(&repo)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = first.spawn().expect("spawn batten land verify");
    // THE START IS AN EVENT: the escaped child's write, or the verify's exit.
    let pid = fifo_or_exit(&leak, &child);
    let pid = pid.trim().to_owned();
    let raw: i32 = pid.parse().expect("a pid");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(raw).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("open a pidfd on the escaped child");
    child.kill().expect("SIGKILL the verify");
    child.wait().expect("reap the verify");
    assert!(
        alive(&pid),
        "THE PREMISE: the escaped child outlives the kill"
    );
    let (code, _, said) = land_verify(&repo, &gate(&repo, "ok.sh", 0));
    assert_eq!(code, 0, "{said}");
    if said.contains("land: boundary cgroup") {
        common::await_gone_fd(&pidfd);
        assert!(!alive(&pid), "the killed verify's child still runs: {pid}");
    } else {
        assert!(
            said.contains("land: boundary group"),
            "the start names no boundary: {said}"
        );
        assert!(
            alive(&pid),
            "THE GROUP ARM'S KNOWN GAP: only a cgroup reaches the escaped child"
        );
        rustix::process::pidfd_send_signal(&pidfd, rustix::process::Signal::KILL)
            .expect("end the escaped child");
        common::await_gone_fd(&pidfd);
    }
}

/// What a gate writes to `fifo`, or a panic once `child` has exited without
/// writing it: one `poll` over the FIFO and a pidfd on the child. A lap that
/// ended before its gate (refused at the disk floor, measured 7 Dec) left the
/// blocking read waiting until nextest's 20-minute kill.
#[cfg(target_os = "linux")]
fn fifo_or_exit(fifo: &std::path::Path, child: &std::process::Child) -> String {
    use rustix::event::{PollFd, PollFlags, poll};
    use std::io::Read as _;
    let reader = rustix::fs::open(
        fifo,
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NONBLOCK,
        rustix::fs::Mode::empty(),
    )
    .expect("open the fifo");
    let lap = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(i32::try_from(child.id()).expect("a pid")).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("open a pidfd on the lap");
    let mut fds = [
        PollFd::new(&reader, PollFlags::IN),
        PollFd::new(&lap, PollFlags::IN),
    ];
    poll(&mut fds, None).expect("poll the fifo and the lap");
    let written = fds[0].revents().contains(PollFlags::IN);
    assert!(written, "the lap exited before its gate wrote the fifo");
    // BLOCKING AGAIN FOR THE READ: the writer may not have closed yet, and a
    // non-blocking read would stop short of its end.
    rustix::fs::fcntl_setfl(&reader, rustix::fs::OFlags::empty()).expect("clear O_NONBLOCK");
    let mut said = String::new();
    std::fs::File::from(reader)
        .read_to_string(&mut said)
        .expect("read the fifo");
    said
}

/// **A KILLED LAND LAP LEAVES NO PROCESS ONCE THE NEXT LAP STARTS**
/// (CLOUD-2970 part 8). As the verify case above, but through `land lap`: the
/// lap's gate starts a child outside any `step run`, in a session of its own,
/// the lap is killed with `SIGKILL`, and the next lap's start ends it by the
/// boundary it armed. On `group` the known gap is pinned, as above.
///
/// Fails by: a lap whose boundary is armed only after its gate, so the next
/// start finds no leaf holding the escaped child.
#[test]
fn a_killed_land_lap_leaves_no_process_once_the_next_lap_starts() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let clone = feature_clone_asserted("land-killed-lap", false);
    let leak = scratch("land-killed-lap-fifo").join("leak");
    let _ = std::fs::remove_file(&leak);
    common::fifo(&leak);
    let wedged = script(
        &clone,
        "wedged.sh",
        &format!(
            "setsid sh -c 'echo $$ > {}; exec sleep 600' </dev/null >/dev/null 2>&1 &\nexec sleep 600\n",
            leak.display()
        ),
    );
    // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
    let mut first = spawned_batten();
    first
        .args(["land", "lap", "refs/heads/main"])
        .env_remove("MISE_TASK_PGID_MANAGED")
        .env_remove("LAND_ENTRY_GATES")
        .env("LAND_VERIFY", &wedged)
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .current_dir(&clone)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = first.spawn().expect("spawn batten land lap");
    let pid = fifo_or_exit(&leak, &child);
    let pid = pid.trim().to_owned();
    let raw: i32 = pid.parse().expect("a pid");
    let pidfd = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(raw).expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("open a pidfd on the escaped child");
    child.kill().expect("SIGKILL the lap");
    child.wait().expect("reap the lap");
    assert!(
        alive(&pid),
        "THE PREMISE: the escaped child outlives the kill"
    );
    let (_, out, err) = land_lap(&clone, "/bin/false");
    let said = format!("{out}{err}");
    if said.contains("land: boundary cgroup") {
        common::await_gone_fd(&pidfd);
        assert!(!alive(&pid), "the killed lap's child still runs: {pid}");
    } else {
        assert!(
            said.contains("land: boundary group"),
            "the start names no boundary: {said}"
        );
        assert!(
            alive(&pid),
            "THE GROUP ARM'S KNOWN GAP: only a cgroup reaches it"
        );
        rustix::process::pidfd_send_signal(&pidfd, rustix::process::Signal::KILL)
            .expect("end the escaped child");
        common::await_gone_fd(&pidfd);
    }
}

/// `batten land verify` under a registered task, with the self-stall bound
/// and a five-millisecond beat (CLOUD-2369, CLOUD-2904).
fn land_verify_supervised(repo: &Path, gate: &str, task: &str, beats: &str) -> (i32, String) {
    land_verify_beating(repo, gate, task, beats, "5")
}

/// [`land_verify_supervised`] with the stall arm's beat set to `beat_ms`
/// milliseconds and its red slot read every millisecond: the intervals as
/// data, never waited out in real seconds (CLOUD-2904).
fn land_verify_beating(
    repo: &Path,
    gate: &str,
    task: &str,
    beats: &str,
    beat_ms: &str,
) -> (i32, String) {
    let registered =
        crate::common::run_in_output(repo, ["task", "register", "land", task, "verify"])
            .expect("register the supervising task");
    assert!(registered.status.success(), "{}", stderr(&registered));
    // NO INHERITED GROUP OWNER: under `verify` this suite runs inside a mise
    // task that exports `MISE_TASK_PGID_MANAGED`, and a gate that inherits it
    // declines to lead its own group, so the stall's cancel has none to signal.
    let output = crate::common::in_process()
        .args(["land", "verify"])
        .env_remove("MISE_TASK_PGID_MANAGED")
        .env("LAND_VERIFY", gate)
        .env("BATTEN_TASK_PID", task)
        .env("LAND_SELF_STALL_BEATS", beats)
        .env("LAND_STALL_BEAT_MS", beat_ms)
        .env("LAND_STALL_RED_MS", "1")
        .current_dir(repo)
        .streamed_output()
        .expect("run batten land verify");
    (output.status.code().expect("exit code"), stdout(&output))
}

/// **A CANCEL THAT BEATS THE GATE'S SPAWN STILL STOPS IT** (CLOUD-2904). An
/// arm that wins before the gate has registered its group found nothing to
/// cancel, and the gate, spawned a moment later, ran to its own end: measured,
/// `a_still_gate_is_cancelled_and_its_group_reclaimed_in_process` ran its
/// twelve-second wedge out under a loaded suite. The cancel now leaves a
/// tombstone the registration honours, so the gate is reaped as it starts.
///
/// Fails by: the early cancel dropped, so the gate exits 0 and reads clean.
#[test]
fn a_cancel_that_beats_the_gates_spawn_still_stops_it() {
    let repo = repo("land-cancel-before-spawn");
    let branch = branch_of(&repo);
    // THE ENVIRONMENT IS STATED ON THE RUN, NEVER INHERITED (CLOUD-2904): under
    // a managing parent (`batten step run`, mise) the harness carries
    // `MISE_TASK_PGID_MANAGED`, the gate then joins that parent's group, and
    // there is no group of its own to cancel.
    let env = batten_ambient::host::HostEnv::default().unset(batten::exec::TASK_PGID_MANAGED_ENV);
    let cache = batten::run_cache::ParseCache::off().with_host_env(env.clone());
    assert!(
        !batten::exec::cancel_owned_group(&env, &repo),
        "the premise: no gate is registered yet, so nothing is there to signal"
    );
    let gate = vec![
        String::from("sh"),
        String::from("-c"),
        String::from("sleep 5; exit 0"),
    ];
    let verified = batten::land::verify(
        (&cache, &branch),
        (&batten::mutate::schema::RunSuite::default(), &repo),
        &gate,
        &[],
        &[],
        &batten::exec::Boundary::Group,
        None,
    )
    .expect("the gate ran");
    assert!(
        matches!(verified, batten::land::Verified::Refused { .. }),
        "the gate is reaped as it registers, never read clean: {verified:?}"
    );
}

/// **A gate whose progress stands still is cancelled and reclaimed, in
/// process** (CLOUD-2369, CLOUD-2904), at a 5 ms beat the binary's
/// whole-second `LAND_LOCK_HEARTBEAT` cannot express: `verify_raced` answers
/// `Stalled` after two still beats, records the reclaimed group, and the
/// wedged gate is gone.
///
/// It replaces the binary case `a_verify_that_never_advances_stops_itself`,
/// which waited out two one-second beats. Its other assertions live in
/// `batten`'s own unit cases:
/// - exit 3 and the "verify stalled" line: `tests::a_stalled_gate_answers_exit_three_and_says_so`;
/// - the registered task's phase read as progress: `tests::a_phase_push_moves_the_stalls_progress`.
///
/// The lap record's `verify stalled <sha>` line is asserted here: `verify_raced`
/// writes it beside `gate-stalled`.
///
/// Fails by: the stall arm never firing (the gate's twelve-second wedge
/// outlives the trophy kill), the cancel not reaching the gate's group, or the
/// record not naming the reclaim.
#[test]
fn a_still_gate_is_cancelled_and_its_group_reclaimed_in_process() {
    let repo = repo("land-verify-stalls-in-process");
    let marker = repo.join("gate.pid");
    let gate = script(
        &repo,
        "wedged.sh",
        &format!("echo $$ > {}\nexec sleep 12\n", marker.display()),
    );
    let branch = branch_of(&repo);
    let stall = batten::land::Stall {
        git_dir: repo.join(".git"),
        pid: 424_242,
        beat: std::time::Duration::from_millis(5),
        red_every: batten::land::RED_EVERY,
        beats: 2,
        // A token that moved once and then stands still: the shape a gate
        // that reported its first step and wedged leaves in the registry. A
        // token that never moved is a gate that does not report, which the
        // arm never stalls (`land::stalled`), so the first reading differs.
        progress: |git_dir, _| {
            static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let read = READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // MOVING UNTIL THE GATE'S GROUP IS ON RECORD, then still: a stall
            // called before the gate registered has no group to reclaim yet,
            // which is another behaviour (the cancel is kept for the gate), and
            // two five-millisecond beats beat a slow spawn. Two distinct
            // readings first, since the seed takes one.
            let env = batten_ambient::host::HostEnv::default();
            let registered = git_dir
                .parent()
                .map(|root| batten::git::state_checkout(&env, root))
                .and_then(|root| batten::state::repo_state_dir_in(&env, &root).ok())
                .is_some_and(|dir| {
                    dir.join(format!("exec/group.{}", std::process::id()))
                        .is_file()
                });
            Some(if read < 2 || !registered {
                format!("{read} verify")
            } else {
                String::from("wedged")
            })
        },
        red: |_, _| None,
        disk: None,
    };
    // THE ENVIRONMENT IS STATED, NEVER INHERITED (CLOUD-2904): under a
    // managing parent (`batten step run`, mise) the harness carries
    // `MISE_TASK_PGID_MANAGED`, the gate then joins that parent's group, and
    // there is no group of its own to cancel.
    let run = batten::run_cache::ParseCache::off().with_host_env(
        batten_ambient::host::HostEnv::default().unset(batten::exec::TASK_PGID_MANAGED_ENV),
    );
    let verified = batten::land::verify_raced(
        (
            &run,
            (&batten_facts::unit_store::OnDisk, &batten::fsio::disk::Disk),
        ),
        (
            &batten::mutate::schema::RunSuite::default(),
            &batten::rest::RunForge::live(),
            &repo,
        ),
        &branch,
        batten::land::Gate {
            command: &[gate],
            published: &[],
            environment: &[],
        },
        None,
        (Some(&stall), None),
        &batten::exec::Boundary::Group,
    )
    .expect("the gate ran");
    assert!(
        matches!(verified, batten::land::Verified::Stalled { beats: 2, .. }),
        "two still beats stall the gate: {verified:?}"
    );
    let record = lap_record(&repo, &branch);
    assert!(
        record.contains("verify stalled "),
        "the stall reaches the lap record: {record}"
    );
    assert!(
        record.contains("gate-stalled 2 true"),
        "the cancel reclaimed the gate's group: {record}"
    );
    let gate_pid = batten::fsio::stream::source_text(&marker).expect("the gate started");
    if cfg!(target_os = "linux") {
        assert!(
            !Path::new(&format!("/proc/{}", gate_pid.trim())).exists(),
            "the wedged gate was cancelled, not left running"
        );
    }
}

/// A GATE LAND CANCELS LEAVES NOTHING IN ITS CGROUP once land returns (9 Dec).
/// The disk floor, a stall and a red sibling all end the gate by killing its
/// group, which never reaches a step's own group leaders: a lap stopped at its
/// floor left `cargo nextest` and the `strace -DD` tracing it running under
/// init for 88 minutes, writing a 20.5 GB trace nobody could sweep. The wedged
/// gate here starts a child in a session of its own first, the shape of those
/// leaders.
///
/// Fails by: `exec::end_own_lap_cgroup` dropped from land's return, so the
/// escaped child runs on in the lap's cgroup until the next land starts.
///
/// The lap cgroup and `/proc` are linux's: off it the case abstains, and its
/// body still compiles on every target (`cfg!`, CLOUD-1148).
#[test]
fn a_cancelled_gate_leaves_nothing_in_the_laps_cgroup() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let repo = repo("land-verify-cancel-reaps");
    let escaped = repo.join("escaped.pid");
    // THE ESCAPED CHILD STANDS BEFORE THE STALL'S CLOCK STARTS: at a
    // millisecond beat the cancel follows the phase push within milliseconds,
    // so the gate waits on this FIFO until the child has written its pid.
    let standing = repo.join("escaped.standing");
    common::fifo(&standing);
    let gate = script(
        &repo,
        "wedged.sh",
        &format!(
            "setsid sh -c 'echo $$ > {escaped}; echo x > {standing}; exec sleep 600' </dev/null >/dev/null 2>&1 &\n\
             read _ < {standing}\n\
             \"$BATTEN_BIN\" task phase 424242 wedged\n\
             exec sleep 12\n",
            escaped = escaped.display(),
            standing = standing.display()
        ),
    );
    let (code, out) = land_verify_supervised(&repo, &gate, "424242", "2");
    assert_eq!(code, 3, "the stall cancelled the gate: {out}");
    let pid = batten::fsio::stream::source_text(&escaped)
        .expect("the escaped child started")
        .trim()
        .to_owned();
    let groups =
        batten::fsio::stream::source_text(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    let in_lap = groups.contains("batten-lap-");
    let alive = batten::fsio::stream::source_text(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rfind(')')
            .and_then(|end| stat[end + 1..].split_whitespace().next())
            .is_some_and(|state| state != "Z")
    });
    if in_lap {
        assert!(
            !alive,
            "land returned and left the cancelled gate's escaped child in its cgroup: {groups}"
        );
    } else {
        // NO LAP CGROUP ON THIS HOST: the group kill is the only boundary, and
        // a child in a session of its own is outside it, the known gap the
        // next start's cgroup closes. Asserted, then ended.
        assert!(
            alive,
            "outside a lap cgroup the escaped child outlives the group kill: {groups}"
        );
        // rustix is a unix-only dependency: the one statement the compiler
        // refuses off unix is the one gated.
        #[cfg(unix)]
        let _ = rustix::process::kill_process(
            rustix::process::Pid::from_raw(pid.parse().expect("a pid")).expect("a pid"),
            rustix::process::Signal::KILL,
        );
    }
}

/// THE MIRROR: a gate that keeps advancing its task's phase every second runs to
/// completion under the same bound, so the stall is a count of still beats and
/// never a deadline.
///
/// IN PROCESS, BEAT BY BEAT (CLOUD-2904): the readings are folded through
/// [`batten::land::still`] and judged by [`batten::land::stalled`], the two
/// calls the supervisor makes each beat, so no case waits out a wall-clock
/// beat to show a count. That the supervisor wires them into a cancel is
/// `a_verify_that_never_advances_stops_itself`'s, over the real binary.
#[test]
fn a_verify_that_keeps_advancing_is_never_stalled() {
    let bound = 3;
    let mut run = None;
    // Far more beats than the bound, every one a fresh step.
    for step in 0..(bound * 10) {
        run = batten::land::still(run, Some(format!("step{step}")));
        assert!(
            !batten::land::stalled(run.as_ref(), bound),
            "a gate that advances every beat is never stalled (beat {step})"
        );
    }
    // The same run standing still for the bound IS stalled: the count, not
    // the bound's absence, is what kept the advancing run clear.
    let advanced = run.clone();
    for _ in 0..bound {
        run = batten::land::still(run, Some(format!("step{}", bound * 10 - 1)));
    }
    assert!(
        batten::land::stalled(run.as_ref(), bound),
        "once it stops advancing for the bound it stalls: {advanced:?} -> {run:?}"
    );
}

/// A gate that REPORTS NOTHING is no evidence of a stall: one that never moves
/// its task's stamps runs past the bound and finishes, because a still stamp
/// only counts once the gate has shown it reports at all (review of #1203).
///
/// In process, beat by beat, as `a_verify_that_keeps_advancing_is_never_stalled`
/// states. A silent gate leaves the stamp it was registered with, or none.
#[test]
fn a_verify_that_never_reports_is_never_stalled() {
    let bound = 2;
    for registered in [Some(String::from("registered")), None] {
        let mut run = None;
        for beat in 0..(bound * 10) {
            run = batten::land::still(run, registered.clone());
            assert!(
                !batten::land::stalled(run.as_ref(), bound),
                "a gate that never reports is no evidence of a stall \
                 ({registered:?}, beat {beat})"
            );
        }
    }
    // A reading that MOVES once and then stands still is evidence: what kept
    // the silent gate clear is that it never reported, not the stamp itself.
    let mut run = batten::land::still(None, Some(String::from("registered")));
    run = batten::land::still(run, Some(String::from("step1")));
    for _ in 0..bound {
        run = batten::land::still(run, Some(String::from("step1")));
    }
    assert!(batten::land::stalled(run.as_ref(), bound));
}

/// A KNOWN-RED TREE COSTS A LAP SECONDS, NOT THE FAN (CLOUD-2253). A gate step
/// answered from a failure receipt cancels the whole gate at once, though a
/// sibling of it is still running: the gate here runs the red step, then
/// wedges, standing for the rest of a fan that would run to completion.
///
/// Fails by: the receipt-answered failure not reaching the lap (the gate runs
/// on until something else ends it), the lap reading it as a stall or a lap
/// rather than a refusal of the tree, or the cancel not reclaiming the gate.
#[test]
fn a_gate_step_answered_from_a_failure_receipt_fails_the_lap_at_once() {
    known_red_gate_stops("land-verify-red", "424245", "600", "1");
}

/// THE RED READER IS NOT THE STALL BOUND (CLOUD-2253 C12): `0` beats switches
/// off the stall and nothing else, so a known-red gate still stops at once.
///
/// Fails by: `LAND_SELF_STALL_BEATS=0` dropping the red reader with the stall,
/// so the gate runs its wedge out and passes.
#[test]
fn a_zero_stall_bound_still_reads_the_red_slot() {
    known_red_gate_stops("land-verify-red-unbounded", "424246", "0", "1");
}

/// THE RED SLOT IS READ ON ITS OWN CADENCE, NOT THE LEASE'S BEAT (CLOUD-2253
/// C12). Under a thirty-second beat the arm's first reading precedes the red
/// step, and the wedge ends before a second beat would read it.
///
/// Fails by: red read once a beat, so the gate outlives its red step by up to
/// a beat and here runs its wedge out and passes.
#[test]
fn a_red_step_is_read_well_inside_a_long_beat() {
    known_red_gate_stops("land-verify-red-long-beat", "424247", "600", "30");
}

/// A gate whose first step is answered red from a failure receipt and which then
/// wedges, run under `beats` and a `beat_ms`-millisecond beat with the red slot
/// read every millisecond: the lap refuses the tree and reclaims the gate rather
/// than outliving the red step.
fn known_red_gate_stops(name: &str, task: &str, beats: &str, beat_ms: &str) {
    let repo = Fixture::at(scratch(name).join("repo"))
        .config(
            "version = 1\n\n\
             [[rule]]\n\
             id = \"landing\"\n\
             kind = \"policy\"\n\
             scope = \"tree\"\n\
             preset = \"landing-loop\"\n\
             severity = \"deny\"\n\n\
             [[step]]\n\
             id = \"red\"\n\
             inputs = [\"lib.rs\"]\n\
             tools = [[\"git\", \"--version\"]]\n",
        )
        .file("lib.rs", "fine\n")
        .git()
        .base_commit()
        .build();
    let failing = repo
        .parent()
        .expect("the fixture's scratch")
        .join("fail.sh");
    std::fs::write(&failing, "#!/bin/sh\nexit 5\n").expect("write the step");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&failing, std::fs::Permissions::from_mode(0o755))
            .expect("make the step executable");
    }
    let engine = common::batten_exe();
    let step = format!("{engine} step run red -- {}", failing.display());
    let seeded = crate::common::in_process()
        .args(["step", "run", "red", "--", &failing.display().to_string()])
        .current_dir(&repo)
        .env_remove("CI")
        .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
        .env_remove("BATTEN_TASK_PID")
        .streamed_output()
        .expect("seed the failure");
    // THE CHILD'S 5 IS FOLDED TO VIOLATION AT `step run` (235873068, rule 5's
    // one table): a seed that failed answers 2, and one that passed answers 0.
    assert_eq!(seeded.status.code(), Some(2), "{}", stderr(&seeded));
    let marker = repo.join("gate.pid");
    // THE WEDGE IS BOUNDED (CLOUD-2789): the cancel ends it within a beat of the
    // red step, long before 12 s. A red never read then ends the gate green on
    // its own, which the exit and record below refuse, instead of holding the
    // case for ten minutes until the suite's timeout.
    let gate = script(
        &repo,
        "red.sh",
        &format!(
            "echo $$ > {}\nunset CI BATTEN_STEP_RECEIPT_BYPASS\n{step}\nexec sleep 12\n",
            marker.display()
        ),
    );
    let (code, out) = land_verify_beating(&repo, &gate, task, beats, beat_ms);
    assert_eq!(code, 2, "a known-red tree is refused: {out}");
    assert!(!out.contains("verify stalled"), "{out}");
    let record = lap_record(&repo, &branch_of(&repo));
    assert!(record.contains("verify refused "), "{record}");
    // ENDED AT ONCE, NOT OUTLIVED: the record says the cancel reclaimed the
    // gate's group, and the wedge it stands for is gone — not run out on its own.
    assert!(
        record.contains("gate-red red true"),
        "the receipt's failure cancelled and reclaimed the gate: {record}"
    );
    let gate_pid = batten::fsio::stream::source_text(&marker).expect("the gate reached its wedge");
    if cfg!(target_os = "linux") {
        assert!(
            !Path::new(&format!("/proc/{}", gate_pid.trim())).exists(),
            "the wedged gate was cancelled, not left running"
        );
    }
}

/// `batten land verify` with a receipt name declared, over a gate that REFUSES —
/// so an exit `0` can only have come from the receipt.
fn land_verify_receipted(repo: &Path, gate: &str) -> (i32, String, String) {
    let output = crate::common::in_process()
        .args(["land", "verify"])
        .env("LAND_VERIFY", gate)
        .env("LAND_VERIFY_RECEIPT", "verify")
        .current_dir(repo)
        .streamed_output()
        .expect("run batten land verify");
    (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    )
}

/// Record a passing `verify` receipt for the fixture's current HEAD.
fn record_verify_receipt(repo: &Path) {
    let output = crate::common::run_in_output(repo, ["receipt", "record", "verify"])
        .expect("run batten receipt record");
    assert!(
        output.status.success(),
        "the fixture's receipt must record: {}",
        stderr(&output)
    );
}

/// A head the gate already proved is answered from its receipt, and the gate
/// does not run (CLOUD-1891).
///
/// The gate here REFUSES, so exit `0` is reachable only through the receipt —
/// which is what makes the case about the skip rather than about a passing gate.
#[test]
fn a_head_with_a_valid_verify_receipt_is_not_verified_twice() {
    let repo = repo("land-verify-receipted");
    let branch = branch_of(&repo);
    record_verify_receipt(&repo);

    let (code, out, err) = land_verify_receipted(&repo, &gate(&repo, "refuses.sh", 1));
    assert_eq!(code, 0, "a receipted head is not re-proved: {err}{out}");
    assert!(
        lap_record(&repo, &branch).contains("verify clean "),
        "the answer still reaches the lap record"
    );
}

/// THE MIRROR: a receipt for ANOTHER head does not answer for this one.
///
/// MUTANT: `head_receipt_valid` ignoring the head comparison answers this case
/// from the stale receipt and exits `0`, so it goes red.
#[test]
fn a_receipt_for_an_earlier_head_runs_the_gate() {
    let repo = repo("land-verify-receipt-stale");
    let branch = branch_of(&repo);
    record_verify_receipt(&repo);
    std::fs::write(repo.join("lib.rs"), "moved\n").expect("edit the fixture");
    common::git_in(&repo, &["commit", "-qam", "move HEAD"]);

    let (code, out, err) = land_verify_receipted(&repo, &gate(&repo, "refuses.sh", 1));
    assert_eq!(
        code, 2,
        "a moved head is proved by the gate, which refuses: {err}{out}"
    );
    assert!(
        lap_record(&repo, &branch).contains("verify refused "),
        "the gate's own answer reaches the record"
    );
}

/// `batten land lap` under the gate `gate`.
///
/// `$LAND_VERIFY` is a gate that always REFUSES, which is what makes the stop
/// arm reachable without a real gate; the mirror below passes one that succeeds.
fn land_lap(repo: &Path, gate: &str) -> (i32, String, String) {
    let output = crate::common::in_process()
        .args(["land", "lap", "refs/heads/main"])
        .env("LAND_VERIFY", gate)
        .env("LAND_WORKFLOW", "fast-forward.yml")
        // NO ENTRY GATES. `mise.toml`'s `[env]` declares this repository's own,
        // and a `mise`-run suite inherits them, so the lap would read the forge
        // for a pull request before its first lap (CLOUD-2589). The fixture is
        // not that consumer.
        .env_remove("LAND_ENTRY_GATES")
        .current_dir(repo)
        .streamed_output()
        .expect("run batten land lap");
    (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    )
}

/// A `feature` clone of [`common::feature_origin`], shallow or full, with its
/// premise asserted before any case reads a conclusion from it
/// (`rules/rust.md`): `git rev-parse --is-shallow-repository` says which.
fn feature_clone_asserted(name: &str, shallow: bool) -> std::path::PathBuf {
    let dir = scratch(name);
    let origin = common::feature_origin(&dir);
    let clone = common::feature_clone(&dir, &origin, "clone", shallow);
    assert_eq!(
        common::git_in(&clone, &["rev-parse", "--is-shallow-repository"]),
        if shallow { "true" } else { "false" },
        "the premise: the clone's depth is the one this case names"
    );
    clone
}

/// `batten land replay main` under a `[prune]` band no volume meets, so
/// `disk_admits` refuses anything that reaches it (CLOUD-2589).
fn replay_under_a_refusing_disk(clone: &Path) -> (i32, String) {
    std::fs::write(
        clone.join("batten.toml"),
        "version = 1\n\n[prune]\nroot = \"target\"\nkeep = 2\nmin_free_mb = 100\nmax_free_mb = 200\n\n[[prune.class]]\nreader = \"cargo-graph\"\n\n[[prune.class]]\nreader = \"cargo-mutants-copy\"\n",
    )
    .expect("write batten.toml");
    let output = crate::common::in_process()
        .args(["land", "replay", "main"])
        .env("TARGET_PRUNE_FREE_MB", "5")
        .current_dir(clone)
        .streamed_output()
        .expect("run batten land replay");
    (output.status.code().expect("exit code"), stderr(&output))
}

/// **A shallow clone is refused before the replay admits or fetches**
/// (CLOUD-2589): exit 3 naming the remedy, and `disk_admits` never ran, so a
/// guard placed after it, or none, reddens here on `disk-collected`.
#[test]
fn a_shallow_clone_is_refused_before_the_replay_admits_or_fetches() {
    let clone = feature_clone_asserted("land-replay-shallow", true);
    let (code, err) = replay_under_a_refusing_disk(&clone);
    assert_eq!(code, batten::exit::ExitCode::Internal.code(), "{err}");
    assert!(err.contains("land replay: this clone is shallow"), "{err}");
    assert!(err.contains("git fetch --unshallow"), "{err}");
    assert!(
        !err.contains("disk-collected"),
        "nothing after the guard runs: {err}"
    );
}

/// The mirror: a full clone reaches the replay's disk admission, so a guard that
/// refuses every clone reddens here.
#[test]
fn a_full_clone_reaches_the_replay_disk_admission() {
    let clone = feature_clone_asserted("land-replay-full", false);
    let (code, err) = replay_under_a_refusing_disk(&clone);
    assert_eq!(code, batten::exit::ExitCode::Violation.code(), "{err}");
    assert!(err.contains("min_free_mb 100"), "{err}");
    assert!(!err.contains("--unshallow"), "{err}");
}

/// **A shallow lap is refused at its entry, before its first lap**
/// (CLOUD-2589): the bet precheck runs before the replay, so a guard in
/// `run_land_replay` alone prints `land: lap 1` first and reddens here.
#[test]
fn a_shallow_lap_is_refused_before_its_first_lap() {
    let clone = feature_clone_asserted("land-lap-shallow", true);
    let (code, out, err) = land_lap(&clone, "/bin/true");
    assert_eq!(code, batten::exit::ExitCode::Internal.code(), "{out}{err}");
    assert!(err.contains("land lap: this clone is shallow"), "{err}");
    assert!(err.contains("git fetch --unshallow"), "{err}");
    assert!(!out.contains("land: lap "), "no lap opens: {out}");
}

/// The mirror: a full clone opens its first lap.
#[test]
fn a_full_clone_opens_its_first_lap() {
    let clone = feature_clone_asserted("land-lap-full", false);
    let (code, out, err) = land_lap(&clone, "/bin/true");
    assert!(out.contains("land: lap 1"), "{out}{err}");
    assert!(!err.contains("--unshallow"), "{err}");
    assert_ne!(code, batten::exit::ExitCode::Internal.code(), "{out}{err}");
}

/// **The loop reaches a clone it cannot read and stops carrying that step's own
/// code**, rather than lapping toward an answer no lap can produce.
///
/// # What this tier can and cannot assert, stated rather than implied
///
/// A lap begins with `replay`, which fetches over smart-HTTP — so driving the
/// whole loop in-tree needs a live git server, which this suite does not stand
/// up. What IS assertable here is the wiring and the failure posture: the verb
/// parses, resolves its branch, reaches the first step, and reports the clone's
/// own could-not-look instead of spinning.
///
/// **The decision the loop encodes is tested where it lives** — `land::progress`
/// is a pure table with its own exhaustive cases in `crates/batten/src/land.rs`,
/// including the discriminating pair (a refusal a rebase would clear laps; one
/// it would not stops) and both anti-vacuity mirrors. Asserting that here would
/// need the server; asserting it there needs nothing, and it is the same claim.
#[test]
fn a_lap_over_a_clone_with_no_remote_stops_rather_than_lapping_toward_nothing() {
    let repo = repo("land-lap-no-remote");

    let (code, out, err) = land_lap(&repo, "true");
    assert_eq!(
        code, 3,
        "a clone with no remote is could-not-look: {out} {err}"
    );
    assert_ne!(
        code, 2,
        "exit 2 would be a verdict about the branch, and nothing here judged one"
    );
    assert!(
        out.matches("land: lap ").count() <= 1,
        "it must not spend its whole count on a remote that will not resolve: {out}"
    );
}

/// A lap over a dirty checkout runs, and leaves the edit exactly as it was
/// (CLOUD-2971): the lap judges a committed head in its own worktree, so an
/// edit in the checkout reaches no stage and is no reason to stop.
///
/// Fails by: the retired dirty-tree refusal back in front of the lap, or a lap
/// that writes over the checkout's uncommitted edit.
#[test]
fn a_lap_over_a_dirty_checkout_runs_and_keeps_the_edit() {
    let repo = repo("land-lap-dirty");
    // A REMOTE TO RESOLVE, since the lap names its base before it opens.
    let url = repo.display().to_string();
    common::git_in(&repo, &["remote", "add", "origin", &url]);
    std::fs::write(repo.join("lib.rs"), "edited\n").unwrap();
    // A FORGE-LESS LAP LAPS FOR GOOD: Ready could not look, and land stops on
    // a conflict, a failed verify or red CI, never on a lap count. So the case
    // reads until the SECOND lap opens, which is the first one over the dirty
    // tree done, and stops land with `SIGTERM` (`every_stop_ends_land_and_its_
    // stage_tree` proves that stop). Every wait is a line, never a clock.
    // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
    let mut child = spawned_batten()
        .args(["land", "lap", "refs/heads/main"])
        .env("LAND_VERIFY", "true")
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .env_remove("LAND_ENTRY_GATES")
        .current_dir(&repo)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run batten land lap");
    let mut stderr_pipe = child.stderr.take().expect("land's stderr");
    let stdout_pipe = child.stdout.take().expect("land's stdout");
    // STDERR DRAINED BESIDE the stdout read, both joined: the drain ends with
    // land's exit, which the stdout side causes once lap 2 opens.
    let (err, out) = batten_ambient::thread::both(
        move || {
            let mut said = String::new();
            let _ = std::io::Read::read_to_string(&mut stderr_pipe, &mut said);
            said
        },
        || {
            let mut out = String::new();
            for line in std::io::BufRead::lines(std::io::BufReader::new(stdout_pipe)) {
                let line = line.expect("read land's stdout");
                out.push_str(&line);
                out.push('\n');
                if line.contains("land: lap 2") {
                    break;
                }
            }
            rustix::process::kill_process(
                rustix::process::Pid::from_raw(i32::try_from(child.id()).expect("a pid"))
                    .expect("a pid"),
                rustix::process::Signal::TERM,
            )
            .expect("stop land");
            let _ = child.wait().expect("reap land");
            out
        },
    );
    assert!(out.contains("land: lap 1"), "the lap opens: {out} {err}");
    assert!(
        out.contains("land: lap 2"),
        "the first lap ends: {out} {err}"
    );
    assert!(
        !err.contains("differs from HEAD"),
        "no dirty-tree refusal: {err}"
    );
    assert_eq!(
        batten::fsio::stream::source_text(repo.join("lib.rs")).unwrap(),
        "edited\n",
        "the checkout's edit survives the lap"
    );
}

/// A land lapping outside its gate ends when its parent is killed (9 Dec): a
/// `mise run land` stopped from above left `land lap` under init, lapping and
/// holding the land singleton. Inside a gate the gate's own ancestor watch
/// (`exec::end_with_starter`) already ends the lap; between gates — Ready,
/// the CI wait, the receipt pull — only land's own parent watch does. A
/// forge-less fixture laps there for good, so it is the window under test.
///
/// Fails by: `watch_parent_as("land")` removed from `run_land`: land laps on
/// and this case never sees it exit. Every wait is a line or a pidfd.
///
/// The pidfd and `/proc` children list are linux's: off it the case abstains,
/// and the gate sits on [`land_ends_when_its_parent_is_killed`], the subject the compiler refuses
/// elsewhere (`cfg!`, CLOUD-1148).
#[test]
fn a_lapping_land_ends_when_its_parent_is_killed() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let repo = repo("land-lap-orphaned");
    let url = repo.display().to_string();
    common::git_in(&repo, &["remote", "add", "origin", &url]);
    // A NON-BATTEN PARENT over land, waiting on it as `sh -c '…; :'` did.
    let exe = common::batten_exe();
    let mut parent = common::parent_of(&[
        exe.as_ref(),
        "land".as_ref(),
        "lap".as_ref(),
        "refs/heads/main".as_ref(),
    ])
    .env("LAND_VERIFY", "true")
    .env("LAND_WORKFLOW", "fast-forward.yml")
    .env_remove("LAND_ENTRY_GATES")
    .current_dir(&repo)
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null())
    .spawn()
    .expect("spawn the shell over land");
    let lines = std::io::BufRead::lines(std::io::BufReader::new(
        parent.stdout.take().expect("land's stdout"),
    ));
    // LAPPING BETWEEN GATES: the second lap opens only after the first's
    // Ready could not look.
    let mut seen = false;
    let mut lines = lines;
    for line in lines.by_ref() {
        if line.expect("read land's stdout").contains("land: lap 2") {
            seen = true;
            break;
        }
    }
    assert!(seen, "land laps");
    land_ends_when_its_parent_is_killed(&mut parent, lines);
}

/// The linux half of [`a_lapping_land_ends_when_its_parent_is_killed`]: a pidfd
/// on the shell's land child, the parent killed, and land seen gone with
/// nothing here signalling it.
#[cfg(target_os = "linux")]
fn land_ends_when_its_parent_is_killed(
    parent: &mut std::process::Child,
    lines: impl Iterator<Item = std::io::Result<String>> + Send + 'static,
) {
    // EVERY TASK'S LIST, NOT THE MAIN ONE'S: the parent is a libtest helper,
    // which forks land from the thread its case runs on.
    let child: String = std::fs::read_dir(format!("/proc/{}/task", parent.id()))
        .expect("read the parent's tasks")
        .flatten()
        .filter_map(|task| batten::fsio::stream::source_text(task.path().join("children")).ok())
        .collect::<Vec<_>>()
        .join(" ");
    let land = rustix::process::pidfd_open(
        rustix::process::Pid::from_raw(
            child
                .split_whitespace()
                .next()
                .expect("the shell runs land")
                .parse()
                .expect("a pid"),
        )
        .expect("a pid"),
        rustix::process::PidfdFlags::empty(),
    )
    .expect("a pidfd on land");
    parent.kill().expect("SIGKILL land's parent");
    parent.wait().expect("reap land's parent");
    // DRAINED BESIDE THE WAIT so land never blocks writing a line nobody
    // reads; LAND ENDS ITSELF, nothing here signals it, and its exit ends the
    // drain.
    let ((), ()) = batten_ambient::thread::both(
        move || lines.for_each(drop),
        || common::await_gone_fd(&land),
    );
}

/// Off linux the case returned before it spawned anything.
#[cfg(not(target_os = "linux"))]
fn land_ends_when_its_parent_is_killed(
    _parent: &mut std::process::Child,
    _lines: impl Iterator<Item = std::io::Result<String>> + Send + 'static,
) {
    unreachable!("the case abstains off linux before spawning land");
}

/// The one-lap-at-a-time property, read where it broke (#1276): a second
/// `land` re-provisioned the shared lap tree at its own head before the lock
/// refused it, so the live lap's later stages ran under the new commit's pin.
///
/// Fails by: the entry push (`lap_tree::provision`) put back in front of
/// `run_land_singleton`.
#[test]
fn a_refused_second_land_does_not_move_the_live_laps_tree() {
    let repo = repo("land-lap-held-tree");
    let url = repo.display().to_string();
    common::git_in(&repo, &["remote", "add", "origin", &url]);
    let first = crate::common::head(&repo).trim().to_owned();
    let (tree, _) = batten::lap_tree::provision(
        &batten_fsio::disk::Disk,
        &batten_ambient::host::HostEnv::default().sealed(),
        &repo,
        &first,
    )
    .expect("provision the live lap's tree");
    let abandon = batten::lap_tree::Abandon::new(tree);
    // A LIVE HOLDER: this test process, standing for the lap that tree belongs to.
    let lock = repo.join(".git").join("batten-singleton").join("land");
    std::fs::create_dir_all(&lock).unwrap();
    std::fs::write(lock.join("pid"), format!("{}\n", std::process::id())).unwrap();
    // THE CHECKOUT MOVES ON, as it did when the second lap's head carried a new pin.
    std::fs::write(repo.join("moved.txt"), "moved\n").unwrap();
    common::git_in(&repo, &["add", "moved.txt"]);
    common::git_in(&repo, &["commit", "-qm", "move on"]);

    let output = crate::common::in_process()
        .args(["land", "lap", "refs/heads/main"])
        .env("LAND_VERIFY", "true")
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .current_dir(&repo)
        .streamed_output()
        .expect("run batten land lap");
    let held = common::git_in(&abandon.tree().dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    assert!(
        stderr(&output).contains("a landing already runs here"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        held, first,
        "the live lap's tree stays at the commit it froze"
    );
}

/// **A lap meeting a held landing lock is refused before it spends anything**
/// (CLOUD-3050). The lock used to be taken after the receipt carry and the entry
/// gates, so a second lap pulled the whole store — minutes warm, most of an hour
/// cold — and only then learned a landing already ran, while the first ran
/// unregistered and `alive` could not see it. Here an entry gate is declared and
/// no forge answers it: the old order reached it and exited could-not-look on
/// "cannot be asked"; the singleton first refuses with the holder instead.
///
/// Fails by: any spending step (carry, retention, entry gates) put back in front
/// of `run_land_singleton`.
#[test]
fn a_held_landing_lock_refuses_before_any_entry_work() {
    let repo = repo("land-lap-held");
    let url = repo.display().to_string();
    common::git_in(&repo, &["remote", "add", "origin", &url]);
    // A LIVE HOLDER: this test process, which outlives the lap it spawns.
    let lock = repo.join(".git").join("batten-singleton").join("land");
    std::fs::create_dir_all(&lock).unwrap();
    std::fs::write(lock.join("pid"), format!("{}\n", std::process::id())).unwrap();

    let output = crate::common::in_process()
        .args(["land", "lap", "refs/heads/main"])
        .env("LAND_VERIFY", "true")
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .env("LAND_ENTRY_GATES", "true")
        .current_dir(&repo)
        .streamed_output()
        .expect("run batten land lap");
    let (code, out, err) = (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    );
    assert_eq!(
        code,
        batten::exit::ExitCode::Violation.code(),
        "a live holder is a refusal: {out}{err}"
    );
    assert!(err.contains("a landing already runs here"), "{err}");
    assert!(
        !err.contains("entry gate") && !out.contains("entry gate"),
        "no entry gate is asked under someone else's lock: {out}{err}"
    );
    assert!(!out.contains("land: lap "), "no lap opens: {out}");
}

/// `batten land fast-forward`, with the workflow named in the environment.
fn land_fast_forward(repo: &Path, workflow: &str) -> (i32, String, String) {
    let output = crate::common::in_process()
        .args(["land", "fast-forward"])
        .env("LAND_WORKFLOW", workflow)
        // NO FORGE, deliberately. Both arms below resolve before any request is
        // made, which is what makes them assertable at all — a case that needed a
        // live pull request would be a test of the forge's availability.
        .env("PATH", "/nonexistent")
        .current_dir(repo)
        .streamed_output()
        .expect("run batten land fast-forward");
    (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    )
}

/// **An unconfigured workflow refuses rather than guessing, and that is rule 1.**
///
/// The bash lander defaults `$LAND_WORKFLOW` to `fast-forward.yml`. That filename
/// is THIS consumer's, so compiling it in here would put a consumer's vocabulary
/// inside `crates/batten` — and the failure it would buy is the quiet one: a
/// repository whose bot lives in a differently-named workflow reads an empty runs
/// list on every lap and reports a silent bot forever, which is exactly the
/// diagnosis CLOUD-413 spent 24 laps reaching wrongly.
///
/// The mirror is the case below: unconfigured is `1`, and a configured workflow
/// with nothing to ask is `3`. Without the pair, "always refuse" passes.
#[test]
fn an_unconfigured_workflow_refuses_rather_than_guessing_a_filename() {
    let repo = repo("land-ff-unconfigured");

    let (code, _out, err) = land_fast_forward(&repo, "");
    assert_eq!(code, 1, "an unconfigured workflow is a usage error: {err}");
    assert!(
        err.contains("LAND_WORKFLOW"),
        "the refusal names the variable the caller must set, got {err}"
    );
}

/// The anti-vacuity mirror: configured, but there is nothing to ask.
///
/// `3` and never `2`. A lap that could not find a pull request has not been
/// REFUSED by anybody — reading it as a refusal would tell the caller its head is
/// no longer a direct descendant, which is a claim about the branch that nothing
/// here established. Exit `2` is reserved for the bot actually saying no.
#[test]
fn no_pull_request_to_ask_is_could_not_look_and_never_a_refusal() {
    let repo = repo("land-ff-no-pr");

    let (code, _out, err) = land_fast_forward(&repo, "fast-forward.yml");
    assert_eq!(
        code, 3,
        "no pull request is a could-not-look, not a refusal: {err}"
    );
    assert_ne!(
        code, 2,
        "exit 2 would claim the bot refused this head, which nothing established"
    );
}

// ---------------------------------------------------------------------------
// The stop names a route that exists (CLOUD-1586's mechanism, CLOUD-1050's rule)
// ---------------------------------------------------------------------------

/// The conflict refusal and the gate that denies the hand rebase agree, and both
/// name a route this engine actually has.
///
/// **Measured on this branch rather than imagined.** The verb's conflict line
/// reported the commit and the FIRST path and stopped there; the
/// `patch run loose` row then told the reader the way out was
/// `--continue`, `--abort` or `--skip`. The replay is STATELESS — nothing is
/// half-replayed, so no rebase is ever in progress — and none of those three can
/// apply to it. A session followed both, concluded the landing loop was
/// defective, and was one step from cherry-picking around it, which completes
/// the replay while writing no lap record at all: `replay halt conflict`
/// would then read clean over a conflict that happened, which is the false green
/// this whole family exists to catch.
///
/// Two authorities for one route is the drift, so this asserts they AGREE rather
/// than checking either alone. Text over the committed files, because that is
/// what a reader meets: driving the verb to a conflict needs a live remote, and
/// `crates/batten/tests/it/rebase.rs` already owns the mechanism end to end.
#[test]
fn the_conflict_stop_and_its_gate_name_a_route_that_exists() {
    // THE MESSAGE MOVED, AND THIS FOLLOWS IT. It was written inline in the
    // dispatch arm when this case was; `land_conflict_stop` (in `lib.rs`, since CLOUD-2078 kept `land` plumbing) owns it now,
    // precisely so a case that cannot stand up a serving remote can still assert
    // the text. Reading the arm would leave this asserting about a `writeln!`
    // loop and passing for nothing.
    let source = batten::fsio::stream::source_text(common::at_root("crates/batten/src/lib.rs"))
        .expect("the module is readable");
    let after = source
        .split_once("pub fn land_conflict_stop")
        .expect("the function that renders the stop is where the message lives")
        .1;
    let arm = &after[..after.find("\nfn ").unwrap_or(after.len())];

    assert!(
        arm.contains("--resolve"),
        "the conflict refusal must name the route it has, or a reader reaches for one it does not"
    );
    assert!(
        arm.contains("=<file>"),
        "and the per-conflict spelling, because a path conflicting twice is the common case and is \
         unguessable from a bare --resolve"
    );
    // NAMING `--continue` IS RIGHT HERE, and the first draft of this case
    // asserted its absence — which would have refused the very sentence that
    // stops a reader reaching for it. What matters is that the text says WHY it
    // cannot apply, so the reader stops looking rather than concluding the loop
    // is broken.
    assert!(
        arm.contains("STATELESS"),
        "the refusal must say why there is nothing to continue, or its absence reads as a defect"
    );

    let config = batten::fsio::stream::source_text(common::committed_config_file("land"))
        .expect("the committed authority is readable");
    let row = config
        .split_once("id = \"patch run loose\"")
        .expect("the row is declared")
        .1;
    let reason = &row[..row.find("\n\n").unwrap_or(row.len())];

    assert!(
        reason.contains("--resolve"),
        "the gate that denies the hand rebase must name the route that replaces it"
    );
    assert!(
        reason.contains("STATELESS"),
        "and must say why the rebase-in-progress exits cannot apply, rather than offering them"
    );
}

fn skipped(name: &str, id: u64) -> batten::checks_green::Run {
    batten::checks_green::Run {
        status: String::from("completed"),
        conclusion: String::from("skipped"),
        name: name.to_owned(),
        started_at: String::new(),
        completed_at: String::new(),
        id,
    }
}

/// The #928 reading. A lap readied the pull request and its wait's first look
/// found only the draft-era runs, every one `skipped` and terminal: a closed set
/// with a masked name, so the wait stopped with "no verdict is coming" and
/// re-drafted the pull request while the ready's own eleven runs were starting.
///
/// After a fresh ready, that reading is not believed until EVERY name the dead
/// end masks has registered a run the first look did not hold. The
/// `dead-end-believed-before-the-ready-registers` row above makes the predicate believe every reading, and is killed here (inert
/// under the sweep, which rewrites this file; applied to `land.rs` by hand).
#[test]
fn a_dead_end_after_a_fresh_ready_waits_for_the_ready_s_own_runs() {
    let finding = |check: &str| batten::checks_green::Finding {
        check: check.to_owned(),
        conclusion: String::from("skipped"),
    };
    let masked = [finding("ci"), finding("final")];
    let drafted = [skipped("ci", 1), skipped("final", 2)];
    let before: std::collections::BTreeSet<u64> = drafted.iter().map(|run| run.id).collect();

    assert!(
        land::registered_since(None, &drafted, &masked),
        "a wait no ready preceded believes the reading as it is"
    );
    assert!(
        !land::registered_since(Some(&before), &drafted, &masked),
        "the draft-era skips alone are not the ready's answer"
    );
    let unrelated = [
        skipped("ci", 1),
        skipped("final", 2),
        skipped("lint-bot", 9),
    ];
    assert!(
        !land::registered_since(Some(&before), &unrelated, &masked),
        "a run outside the masked names is not the ready's answer either"
    );
    let answered = [
        skipped("ci", 1),
        skipped("final", 2),
        skipped("ci", 3),
        skipped("final", 4),
    ];
    assert!(
        land::registered_since(Some(&before), &answered, &masked),
        "every masked name re-registered since the ready is the ready's answer"
    );
}

/// A consumer's fan-in (CLOUD-2189): the ready's fast jobs register within seconds,
/// but the fan-in `final` registers only once every job it needs has finished.
/// A dead end masking `final` is not confirmed by a sibling's new run: until a
/// `final` the ready bought exists, the newest `final` is the draft-era skip, and
/// stopping on it re-drafts the pull request under its own live matrix.
#[test]
fn a_sibling_s_new_run_does_not_confirm_a_dead_end_on_the_fan_in() {
    let masked = [batten::checks_green::Finding {
        check: String::from("final"),
        conclusion: String::from("skipped"),
    }];
    let drafted = [skipped("ci", 1), skipped("final", 2)];
    let before: std::collections::BTreeSet<u64> = drafted.iter().map(|run| run.id).collect();

    let siblings_only = [skipped("ci", 1), skipped("final", 2), skipped("ci", 3)];
    assert!(
        !land::registered_since(Some(&before), &siblings_only, &masked),
        "only a final the ready bought can confirm a dead end on final"
    );

    let both = [
        masked[0].clone(),
        batten::checks_green::Finding {
            check: String::from("ci"),
            conclusion: String::from("skipped"),
        },
    ];
    assert!(
        !land::registered_since(Some(&before), &siblings_only, &both),
        "one masked name re-registered does not confirm the other"
    );
}

/// A RED HEAD'S OTHER RUNS FINISH; EVERY OTHER STOP CANCELS THEM.
///
/// Measured on #928: `windows` went red and the undo cancelled the run carrying
/// `musl` and `macos` mid-flight, so the next lap bought a whole matrix to learn
/// what they would have said minutes later. A red head needs a fix and a fresh
/// matrix either way, so its siblings' remaining tail is the cheap half and
/// their verdicts are the valuable one. Every verdict is enumerated, so a new
/// arm that should not cancel cannot slip through by default. The second
/// exception is an unread wait (CLOUD-1215): nobody read its runs, so nothing
/// says they are waste.
#[test]
fn a_red_head_s_other_runs_finish_and_every_other_stop_cancels() {
    use land::TapVerdict;
    assert!(
        !land::abandons_the_runs(Some(TapVerdict::Red)),
        "a red head keeps its other runs, so every verdict it paid for arrives"
    );
    assert!(
        !land::abandons_the_runs(Some(TapVerdict::Unread)),
        "an unread wait keeps its runs: no reading says they are waste"
    );
    for seen in [
        None,
        Some(TapVerdict::Green),
        Some(TapVerdict::Pending),
        Some(TapVerdict::DeadEnd),
    ] {
        assert!(
            land::abandons_the_runs(seen),
            "{seen:?}: nothing on this head will be read, so its runs are cancelled"
        );
    }
}

/// A commit on HEAD's own line, or on a line `reset` returns from: what a
/// sibling clone or a pre-rebase head looks like to this clone.
fn commit_on(repo: &Path, subject: &str) -> String {
    common::git_in(repo, &["commit", "-q", "--allow-empty", "-m", subject]);
    crate::common::head(repo)
}

fn reset_to(repo: &Path, sha: &str) {
    common::git_in(repo, &["reset", "-q", "--hard", sha]);
}

/// THE HAZARD (CLOUD-2056): a commit somebody else pushed to the branch, which
/// this clone never saw, is never a value a push may replace. The mirror is a
/// plain fast-forward, which is.
#[test]
fn a_sibling_commit_on_the_branch_is_never_admitted() {
    let repo = repo("land-admit-sibling");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let sibling = commit_on(&repo, "sibling: pushed by another clone");
    reset_to(&repo, &base);
    let head = commit_on(&repo, "ours");
    assert!(
        !land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &sibling,
            &head
        ),
        "a sibling's commit must not be overwritten"
    );
    assert!(
        land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &base,
            &head
        ),
        "a remote this head descends from is a fast-forward"
    );
}

/// A commit that changes `file` to `body`, so it carries a patch identity.
fn change_on(repo: &Path, file: &str, body: &str, subject: &str) -> String {
    std::fs::write(repo.join(file), body).expect("write the change");
    common::git_in(repo, &["add", file]);
    common::git_in(repo, &["commit", "-q", "-m", subject]);
    crate::common::head(repo)
}

/// CLOUD-2089: a head pushed by hand and then replayed onto a moved trunk. No
/// lap record names it, so only patch identity can say it is this clone's own
/// work — and without it every lap's push was refused while the gate passed.
#[test]
fn a_hand_pushed_head_replayed_onto_trunk_is_admitted() {
    let repo = repo("land-admit-hand-pushed");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let pushed = change_on(&repo, "ours.txt", "the fix\n", "ours, pushed by hand");
    reset_to(&repo, &base);
    change_on(&repo, "trunk.txt", "someone else's\n", "trunk moved");
    let after = change_on(&repo, "ours.txt", "the fix\n", "ours, replayed");
    assert!(
        land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &pushed,
            &after
        ),
        "every commit on the remote is a change the head already carries"
    );
}

/// The mirror: patch identity admits nothing it cannot prove. A sibling's
/// EMPTY commit has no identity, and a sibling's real change is not ours.
#[test]
fn an_empty_sibling_commit_is_never_admitted_by_patch_identity() {
    let repo = repo("land-admit-empty-sibling");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let empty = commit_on(&repo, "sibling: empty");
    reset_to(&repo, &base);
    let different = change_on(&repo, "theirs.txt", "theirs\n", "sibling: a change");
    reset_to(&repo, &base);
    let head = change_on(&repo, "ours.txt", "ours\n", "ours");
    assert!(
        !land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &empty,
            &head
        ),
        "an empty commit proves nothing about what it carried"
    );
    assert!(
        !land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &different,
            &head
        ),
        "a change the head does not carry is a sibling's work"
    );
}

/// The lap's own case: the remote holds the head the replay rewrote.
#[test]
fn a_rebased_branch_replaces_its_own_pre_rebase_head() {
    let repo = repo("land-admit-rebased");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let before = commit_on(&repo, "ours, before the replay");
    reset_to(&repo, &base);
    let after = commit_on(&repo, "ours, replayed");
    assert!(
        !land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &before,
            &after
        ),
        "with no replay on record the old head is unseen work"
    );
    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Replayed {
            head: after.clone(),
            commits: 1,
            from: before.clone(),
        },
    )
    .expect("record the replay");
    assert!(land::head_admitted(
        &batten_ambient::host::HostEnv::default(),
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &before,
        &after
    ));
}

/// Replays chain: a branch replayed twice before it pushes still replaces the
/// head the FIRST replay rewrote. Measured on #1073, replayed three times with
/// the remote still reading its original head.
#[test]
fn a_branch_replayed_twice_replaces_its_first_pre_rebase_head() {
    let repo = repo("land-admit-replayed-twice");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let pushed = commit_on(&repo, "ours, pushed");
    reset_to(&repo, &base);
    let middle = commit_on(&repo, "ours, replayed once");
    reset_to(&repo, &base);
    let sibling = commit_on(&repo, "sibling: pushed by another clone");
    reset_to(&repo, &base);
    let after = commit_on(&repo, "ours, replayed twice");
    for (head, from) in [(&middle, &pushed), (&after, &middle)] {
        land::record(
            &batten_ambient::host::HostEnv::default(),
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &Replay::Replayed {
                head: head.clone(),
                commits: 1,
                from: from.clone(),
            },
        )
        .expect("record the replay");
    }
    assert!(
        land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &pushed,
            &after
        ),
        "the first replay's pre-rebase head is this clone's own work"
    );
    assert!(
        !land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &sibling,
            &after
        ),
        "following the chain admits nothing it does not reach"
    );
}

/// A row pulled onto the branch re-mints its claim and so moves the lap record
/// to a fresh partition. The replay recorded before that is still this clone's
/// own work, so the lease still admits the head it rewrote. Measured on #1073.
#[test]
fn a_replay_recorded_before_a_re_claim_still_admits_its_pre_rebase_head() {
    let repo = repo("land-admit-reclaimed");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let before = commit_on(&repo, "ours, before the replay");
    reset_to(&repo, &base);
    let after = commit_on(&repo, "ours, replayed");
    let receipts = repo.join(".git").join("batten-receipts");
    std::fs::create_dir_all(&receipts).expect("receipts dir");
    let claim = receipts.join(format!("claim.{}", branch.replace('/', "-")));
    std::fs::write(&claim, "CLOUD-1\n").expect("write the first claim");
    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Replayed {
            head: after.clone(),
            commits: 1,
            from: before.clone(),
        },
    )
    .expect("record the replay");
    std::fs::write(&claim, "CLOUD-1 CLOUD-2\n").expect("write the re-minted claim");
    assert!(
        land::head_admitted(
            &batten_ambient::host::HostEnv::default(),
            &batten::fsio::disk::Disk,
            &repo,
            &branch,
            &before,
            &after
        ),
        "a re-claim hides the replay from the lap, never from the lease"
    );
}

/// The remote is behind the pre-rebase head: it carries nothing the replay did
/// not rewrite.
#[test]
fn an_unpushed_commit_on_top_still_lands() {
    let repo = repo("land-admit-unpushed");
    let branch = branch_of(&repo);
    let base = crate::common::head(&repo);
    let pushed = commit_on(&repo, "ours, pushed");
    let before = commit_on(&repo, "ours, not yet pushed");
    reset_to(&repo, &base);
    let after = commit_on(&repo, "ours, replayed");
    land::record(
        &batten_ambient::host::HostEnv::default(),
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &Replay::Replayed {
            head: after.clone(),
            commits: 2,
            from: before,
        },
    )
    .expect("record the replay");
    assert!(land::head_admitted(
        &batten_ambient::host::HostEnv::default(),
        &batten::fsio::disk::Disk,
        &repo,
        &branch,
        &pushed,
        &after
    ));
}

/// A full `feature` clone whose COMMITTED `batten.toml` declares `stages` and
/// whose committed gate passes, with origin's `main` one commit ahead of it
/// (CLOUD-2998). Returns the clone and the head it starts at.
fn staged_clone(name: &str, stages: &str) -> (std::path::PathBuf, String) {
    let clone = feature_clone_asserted(name, false);
    std::fs::write(
        clone.join("batten.toml"),
        format!("version = 1\n\n{stages}"),
    )
    .expect("write batten.toml");
    let _gate = gate(&clone, "pass", 0);
    common::git_in(&clone, &["add", "batten.toml", "pass"]);
    common::git_in(&clone, &["commit", "-q", "-m", "stages"]);
    let head = crate::common::head(&clone);
    let seed = clone.parent().expect("the scratch dir").join("seed");
    let origin = clone.parent().expect("the scratch dir").join("origin");
    let url = format!("file://{}", origin.display());
    common::git_in(&seed, &["checkout", "-q", "main"]);
    common::git_in(&seed, &["commit", "-q", "--allow-empty", "-m", "moved"]);
    common::git_in(&seed, &["push", "-q", &url, "main"]);
    (clone, head)
}

/// `batten land lap --hold`, with no entry gates and the committed gate.
fn held_lap(clone: &Path) -> (i32, String, String) {
    let output = crate::common::in_process()
        .args(["land", "lap", "refs/heads/main", "--hold"])
        .env("LAND_VERIFY", clone.join("pass").display().to_string())
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .env_remove("LAND_ENTRY_GATES")
        .current_dir(clone)
        .streamed_output()
        .expect("run batten land lap");
    (
        output.status.code().expect("exit code"),
        stdout(&output),
        stderr(&output),
    )
}

/// **A SECOND REPOSITORY LAPS WITH ITS OWN TABLE** (CLOUD-2998): its
/// `[[stage]]` rows `verify` then `fast-forward` replace the shipped list, so
/// the held lap verifies and never replays onto origin's moved `main`.
#[test]
fn a_second_repository_laps_with_its_own_table() {
    let (clone, head) = staged_clone(
        "land-own-stages",
        "[[stage]]\nstep = \"verify\"\neffectful = false\n\n[[stage]]\nstep = \"fast-forward\"\neffectful = true\n",
    );
    let (code, out, err) = held_lap(&clone);
    assert_eq!(code, 0, "{out}{err}");
    let record = lap_record(&clone, "feature");
    let held_line = record
        .lines()
        .find(|line| line.starts_with(&format!("held {head}")))
        .unwrap_or_else(|| panic!("a held line for {head}: {record}"));
    assert!(held_line.contains("verify-ms="), "{held_line}");
    assert!(
        !held_line.contains("replay-ms="),
        "no replay ran: {held_line}"
    );
    assert_eq!(crate::common::head(&clone), head);
}

/// **AN INVALID COMPOSITION REFUSES BEFORE ANY STAGE**: `verify` then `push`
/// has no commit point, so the lap exits `Usage` naming it, records nothing and
/// moves nothing.
#[test]
fn an_invalid_composition_refuses_before_any_stage() {
    let (clone, head) = staged_clone(
        "land-bad-stages",
        "[[stage]]\nstep = \"verify\"\neffectful = false\n\n[[stage]]\nstep = \"push\"\neffectful = true\n",
    );
    let (code, out, err) = held_lap(&clone);
    assert_eq!(code, batten::exit::ExitCode::Usage.code(), "{out}{err}");
    assert!(err.contains("NoCommitPoint"), "{err}");
    assert_eq!(lap_record(&clone, "feature"), "");
    assert_eq!(crate::common::head(&clone), head);
}

/// `STEP RUN` IS THE LAP FILTERED TO ONE STEP (#1276): from the checkout it
/// runs `land lap --hold` with the gate narrowed to that step, so it judges
/// the commit in the frozen tree, never an edit made around it, and stores the
/// step's words behind the gate log as a lap does.
///
/// Fails by: the step reading the uncommitted edit (it ran in the checkout),
/// or no gate log named (it ran outside the lap's path).
#[test]
fn a_step_run_is_the_lap_filtered_to_one_step() {
    let clone = feature_clone_asserted("step-run-as-lap", false);
    let config = batten::fsio::stream::source_text(clone.join("batten.toml"))
        .unwrap_or_else(|_| String::from("version = 1\n"));
    std::fs::write(
        clone.join("batten.toml"),
        format!(
            "must_land_on = \"origin/main\"\n{config}\n[[step]]\nid = \"show\"\ninputs = [\"f.txt\"]\n\
             tools = [[\"batten\", \"step\", \"untraced\"]]\n\
             run = [\"sh\", \"-c\", \"cat f.txt >&2; exit 1\"]\n"
        ),
    )
    .expect("declare the step");
    std::fs::write(clone.join("f.txt"), "committed\n").expect("the committed input");
    crate::common::commit_all(&clone, "a step");
    std::fs::write(clone.join("f.txt"), "edited\n").expect("edit the checkout");
    let ran = crate::common::in_process()
        .args(["step", "run", "show"])
        .env_remove("LAND_ENTRY_GATES")
        .current_dir(&clone)
        .streamed_output()
        .expect("run the step");
    let said = format!("{}{}", stdout(&ran), stderr(&ran));
    let log = said
        .lines()
        .find(|line| line.starts_with("land: gate log "))
        .unwrap_or_else(|| panic!("the lap names its gate log: {said}"));
    let view = log.rsplit_once("; read ").map_or_else(
        || panic!("the log names its view: {log}"),
        |(_, path)| path.trim(),
    );
    let stored = batten::fsio::stream::source_text(view).expect("the view reads");
    assert!(stored.contains("committed"), "{stored}");
    assert!(!stored.contains("edited"), "{stored}");
}
