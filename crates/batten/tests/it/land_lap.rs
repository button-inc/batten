//! The lap, and where `mise-tasks/land.sh`'s 146 cases went (CLOUD-1148).
//!
//! # What this file is
//!
//! `mise-tasks/land.sh` was 2250 lines of consumer-specific landing policy and
//! `tests/land.bats` pinned it with 146 cases. Both are retired here. This file
//! carries the ledger `policy/shell-retirement.rego` reads — two file-level arms
//! and one row per `@test` title — plus the cases that answer the one title no
//! single engine assertion already covers.
//!
//! # The per-title rows are not what the gate counts, and that is the point
//!
//! `shell retire partial` counts `arms_for(path)` and stops: two arms, one per
//! deleted path. The 146 rows below are invisible to it. They exist because
//! reading titles has produced a live defect once per suite across this whole
//! campaign, every one in code written the same session and green under its own
//! tests — an empty base reported as trunk movement, an unset fan-in cancelling
//! the fan-in's own run, `lease check` naming the holder while dropping the
//! successor, and here **four cases whose behaviour the engine did not carry at
//! all**: a refusal over a borrowed tree, a refusal caused by the machine, and
//! each one's anti-vacuity twin. Those are built rather than dispositioned;
//! `crates/batten/tests/it/land_verify_advice.rs` is where they landed.
//!
//! # Reading the arms
//!
//! `carried` — the behaviour is in the engine, at the named source. `changed` —
//! conserved with a stated difference, and the difference is the point of the
//! row. `subsumed` — folded into a broader assertion, named. `withdrawn` — the
//! declared subject died and nothing replaced it, with the reason; admissible
//! only because `mise-tasks/land.sh` dies in this same change (CLOUD-1268).
//!
//! **Ten withdrawals, and nine of them are one class**: the predecessor's own
//! process management. It forked watcher subshells, synchronised them on a FIFO,
//! tracked their pids and escalated TERM to KILL, and nine cases pinned that
//! machinery. The engine races two polls inside one process with no children, so
//! there is nothing to reap, nothing to signal and no rendezvous to create — the
//! properties are held by construction rather than by mechanism. A `carried` row
//! claiming otherwise would name a successor that does not exist, which is the
//! laundering the ledger exists to refuse.
//!
//! The tenth is the conclusion-literal sensor, whose two declared subjects are
//! both already retired.
//!
//! # Keyed by the TITLE, never by the path
//!
//! A row whose first field is the retired path is indexed as another arm FOR
//! that path, and the deletion then reads `shell retire unclear` — two arms
//! where the gate wants one. `bot_lane.rs` is the shape and `trunk_watch.rs` the
//! landed example.

// carried: mise-tasks/land.sh crates/batten/src/lib.rs kind:verb crates/batten/tests/it/land_lap.rs
// carried: tests/land.bats crates/batten/src/lib.rs kind:verb crates/batten/tests/it/land_lap.rs
//
// AND ONE CASE FROM A SUITE THAT LIVES ON. `tests/reclaim-census.bats` read the
// retired lander for its stop note; its own subject is alive, so the case is
// `ported` rather than `withdrawn` (CLOUD-1268).
// ported: "land records the stop it causes itself, or every clean landing reads as a reclaim" crates/batten/tests/it/land_lap.rs subject:mise.toml
//
// The 146 titles, one row each.
//
// carried: "a refusal starts the next lap instead of ending the run" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a cancelled run is the bot failing to DECIDE, not a refusal" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a SIBLING PR's refusal is not this lap's verdict (CLOUD-409)" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a keyed refusal IS still read — the filter did not stop reading" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "this lap's own run is read even when it fell off the first page (CLOUD-456)" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "paging stops at the short page instead of walking history (CLOUD-456)" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a /fast-forward the API refused is never reported as posted (CLOUD-408)" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "CLOUD-413: a refused comment waits the retry-after the response STATES" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "CLOUD-413: with no retry-after it waits until x-ratelimit-reset" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "CLOUD-413: a response stating no limit headers still waits a floor" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "CLOUD-413: exhausting the budget names the LIMIT, not a moving main" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a 403 from the runs query is not an answer (CLOUD-414)" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "an unreadable answer re-asks without buying a CI run" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "the fast-forward verdict is KEYED, not merely windowed" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a lap rebases onto the main that moved, then re-verifies the new SHA" crates/batten/src/land.rs kind:mechanism
// carried: "a conflicting rebase is the one stop, and it aborts what it started" crates/batten/src/land.rs kind:mechanism
// carried: "a failing verify stops before CI is ever asked" crates/batten/src/lib.rs kind:mechanism
// withdrawn: "CLOUD-510: a racer land killed on purpose delivers no verdict" a bash-only property: the predecessor forked a racer per lap and the case asserted a killed subshell published nothing. The engine runs one process with no children, so there is no racer to kill and no verdict channel for it to write to
// carried: "CLOUD-510: a genuine ci-wait failure still stops the lap" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-407: a refused tree stops on lap 1 and carries the gate's own pointers" crates/batten/src/lib.rs kind:mechanism
// carried: "a verify that failed only because main moved laps instead of stopping" crates/batten/src/land.rs kind:mechanism
// carried: "the lap cap's refusal states what its own accounting supports" crates/batten/src/land.rs kind:mechanism
// carried: "the two exhaustions give imperatives consistent with their costs" crates/batten/src/land.rs kind:mechanism
// carried: "a verify that keeps losing the race exhausts laps rather than spinning" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-399: the two exhaustions are told apart by CODE, not by prose" crates/batten/src/land.rs kind:mechanism
// carried: "a body that defers a decision with no ticket stops before review is asked for" crates/batten/src/lib.rs kind:mechanism
// carried: "a row this branch filed without grooming it stops before review is asked for" crates/batten/src/lib.rs kind:mechanism
// carried: "THE PR BODY REACHES filed-here-check, or its exemption is inert" crates/batten/src/lib.rs kind:mechanism
// carried: "CLOUD-995: a gate that exits before reading stdin is not a refusal" crates/batten/src/land.rs kind:mechanism
// carried: "a body that names its issue but never closes it stops before review is asked for" crates/batten/src/lib.rs kind:mechanism
// carried: "a diff ship early branch stops before review is asked for" crates/batten/src/lib.rs kind:mechanism
// carried: "a missing verify receipt stops the lap" crates/batten/src/lib.rs kind:mechanism
// carried: "red CI stops the lap without asking for the merge" crates/batten/src/land.rs kind:mechanism
// carried: "a run CI DECLINED is a stop, not a red — the agent is told to rebase" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-470: the declination is asked of land-lock, not re-derived" crates/batten/src/land.rs kind:mechanism
// carried: "a verdict that could not be READ is not a red one" crates/batten-base/src/checks_green.rs kind:mechanism
// carried: "an unset required roster stops rather than readying (CLOUD-467)" crates/batten-base/src/checks_green.rs kind:mechanism
// carried: "CLOUD-376: an unset ANSWERED set stops rather than readying, for the same reason" crates/batten-base/src/checks_green.rs kind:mechanism
// withdrawn: "CLOUD-376: no conclusion name is written in mise-tasks outside the manifest" both declared subjects are retired — `mise-tasks/land.sh` dies in this change and `mise-tasks/checks-green.sh` is already gone — so the case has no source to read. The property is structural in the engine: a conclusion literal inside `crates/batten` is non-negotiable rule 1's own violation, which `document_facts.rs` refuses
// carried: "a rejected push stops rather than clobbering someone else's branch" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-345: a branch ABSENT from the remote is a stale ref, not a rival" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-345: every fetch prunes, so a deleted upstream leaves no expectation" crates/batten/src/land.rs kind:mechanism
// carried: "an unfetchable origin stops instead of lapping on a stale main" crates/batten/src/land.rs kind:mechanism
// carried: "endless refusals hit the lap cap rather than lapping forever" crates/batten/src/lib.rs kind:mechanism
// carried: "land refuses to run from main" crates/batten/src/lib.rs kind:mechanism
// carried: "a merged PR exits 0" crates/batten/src/lib.rs kind:mechanism
// carried: "a PR that closed without merging exits non-zero" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a run still in progress concludes neither way, and the poll continues" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a run that predates this lap is not read as a verdict on it" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "the merge is what it waits for, not the comment" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "the poll carries no wall-clock timeout" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "a branch with no OPEN PR has nothing to land" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "THE MERGED-NAME CASE: a branch whose old PR merged binds the OPEN one (CLOUD-465)" crates/batten-base/src/fast_forward.rs kind:mechanism
// carried: "an already-proven HEAD is not proven again" crates/batten/src/lib.rs kind:mechanism
// carried: "main moving mid-wait starts the next lap instead of paying out the run" crates/batten/src/land.rs kind:mechanism
// carried: "a red CI re-drafts the PR before stopping" crates/batten/src/land.rs kind:mechanism
// carried: "a landing interrupted on an ungraded head re-drafts, not only a red one" crates/batten/src/land.rs kind:mechanism
// carried: "the same interruption over a green head leaves it ready" crates/batten/src/land.rs kind:mechanism
// carried: "a head whose verdict could not be read is left ready, never stranded" crates/batten/src/land.rs kind:mechanism
// carried: "a landing that merges leaves the PR alone" crates/batten/src/lib.rs kind:mechanism
// carried: "a refused second land does not re-draft the live one's PR" crates/batten/src/land.rs kind:mechanism
// carried: "a re-draft that cannot happen does not change the exit code" crates/batten/src/lib.rs kind:mechanism
// carried: "a draft PR is readied, which is the event that spends the run" crates/batten/src/land.rs kind:mechanism
// carried: "nothing is readied when the head already carries a graded run" crates/batten/src/land.rs kind:mechanism
// carried: "a ready PR whose head carries only skipped runs has its ready re-fired" crates/batten/src/land.rs kind:mechanism
// carried: "a ready PR whose head carries only cancelled runs has its ready re-fired" crates/batten/src/land.rs kind:mechanism
// carried: "the re-drafted PR a cancelled set left behind is readied, not stuck" crates/batten/src/land.rs kind:mechanism
// carried: "a DRAFT whose push moves nothing readies once, not once and then again" crates/batten/src/land.rs kind:mechanism
// carried: "THE RACE: the ready precedes the push, so one event carries the run" crates/batten/src/pipeline.rs kind:mechanism
// carried: "a lap that pushed does not also buy a second event" crates/batten/src/land.rs kind:mechanism
// carried: "a landing that succeeds says nothing that reads as a failure" crates/batten/src/lib.rs kind:mechanism
// carried: "the receipt guard still has its voice when it is the real failure" crates/batten/src/lib.rs kind:mechanism
// carried: "a silent bot with main moved ends the lap instead of polling" crates/batten-core/src/main_watch.rs kind:mechanism
// carried: "a silent bot with main unmoved keeps polling" crates/batten-core/src/main_watch.rs kind:mechanism
// withdrawn: "the watcher does not outlive a merged landing" the predecessor backgrounded a watcher subshell and reaped it on the merged path. `land::wait` races in-process and returns, so nothing outlives the call and there is no reaper to assert
// carried: "a re-draft that fails stops the lap rather than waiting on a run nobody started" crates/batten/src/lib.rs kind:mechanism
// carried: "a ready that fails stops before the push rather than pushing into silence" crates/batten/src/lib.rs kind:mechanism
// subsumed: "every way a lap can end is exercised above" crates/batten/src/pipeline.rs crates/batten/tests/it/land_lap.rs
// changed: "main moving during verify ends the lap at the poll, never at the end of the gate" crates/batten/src/land.rs kind:mechanism — the engine asks `Precheck::BaseMoved` BEFORE the ready rather than racing the gate, so a base that moves mid-gate is caught at the next step rather than aborting the run in flight — CLOUD-423's metered half, with the early abort stated as a shortfall rather than absorbed
// carried: "a verify race with no verdict laps and re-proves rather than guessing" crates/batten/src/lib.rs kind:mechanism
// carried: "a merged PR's branch is deleted from the remote" crates/batten/src/land.rs kind:mechanism
// carried: "a delete the remote refuses does not change land's exit code" crates/batten/src/land.rs kind:mechanism
// carried: "a run that stops instead of merging deletes nothing" crates/batten/src/lib.rs kind:mechanism
// carried: "a second land in this clone is refused before anything is spent (CLOUD-428)" crates/batten/src/lib.rs kind:mechanism
// carried: "the lease is taken before the push, so no run starts unheld" crates/batten-core/src/lease.rs kind:mechanism
// carried: "a lease held by someone else waits instead of pushing, and says so" crates/batten-core/src/lease.rs kind:mechanism
// carried: "a lost lease is caught BEFORE the merge is asked for" crates/batten-core/src/lease.rs kind:mechanism
// carried: "the lease is released on the merged path" crates/batten/src/lib.rs kind:mechanism
// carried: "the lease is released on a die path too — a leak would wedge the fleet" crates/batten/src/pipeline.rs kind:mechanism
// withdrawn: "the CI race waits on ITS OWN pids, never on every background job" the predecessor tracked its own background pids to avoid `wait`ing on every job in the shell. One process, no jobs, nothing to disambiguate
// withdrawn: "a watcher that shrugs off the TERM is escalated, never left to outlive the lap" a TERM-then-KILL escalation over a subshell that ignored the first signal. The engine spawns no watcher, and `exec`'s own process-group handling is `policy/spawn-adapters.rego`'s subject rather than the lander's
// withdrawn: "a detached descendant cannot hold bats' output stream — fd 3 is closed beneath the program under test" a bats harness property — fd 3 is the runner's output stream, and the case asserted a detached descendant could not hold it open. There is no descendant and no bats
// withdrawn: "a land killed mid-race takes its watchers with it — the trap reaps the races too" the predecessor's EXIT trap reaped its race subshells so a killed lander took them with it. Nothing is backgrounded, so the trap has no subject
// carried: "a head whose LATEST required run is a skip has no answer, so the ready is fired" crates/batten-base/src/checks_green.rs kind:mechanism
// carried: "a skip its own re-run superseded is an answer, so nothing buys a second run" crates/batten-base/src/checks_green.rs kind:mechanism
// carried: "a run main moved under is CANCELLED, not left to bill for an answer nobody reads" crates/batten/src/land.rs kind:mechanism
// carried: "a lap that CI answered cancels nothing — only a voided run is void" crates/batten/src/land.rs kind:mechanism
// carried: "a waiter linearizes onto the HOLDER's head, not onto the main it is replacing" crates/batten/src/lib.rs kind:mechanism
// carried: "a lease naming no head leaves the branch linearized on main, and says nothing" crates/batten/src/lib.rs kind:mechanism
// carried: "A CONFLICTING SPECULATION FALLS BACK — it is information, not a stop" crates/batten/src/lib.rs kind:mechanism
// carried: "THE BET CANNOT BE PUSHED WHEN IT LOSES: a stale speculation is unwound first" crates/batten/src/lib.rs kind:mechanism
// carried: "an unwind the tree refuses is a stop, not a lap onto an unknown HEAD" crates/batten/src/lib.rs kind:mechanism
// carried: "THE SECOND MATRIX: an admitted successor readies and pushes without the lease" crates/batten-core/src/lease.rs kind:mechanism
// carried: "a verify failure on a SPECULATIVE tree names the borrowed base" crates/batten/src/lib.rs kind:mechanism
// carried: "a verify failure with NO speculation still gets the original advice" crates/batten/src/lib.rs kind:mechanism
// carried: "A WAITER THAT IS NOT ADMITTED STAYS IN DRAFT — this is what bounds the cost" crates/batten-core/src/lease.rs kind:mechanism
// carried: "the successor reserves only once, however many laps it waits" crates/batten-core/src/lease.rs kind:mechanism
// carried: "MAIN MOVING DURING THE WAIT: the winner laps rather than confirming a doomed head" crates/batten/src/land.rs kind:mechanism
// carried: "a lap whose main did not move confirms and proceeds — the negative of the case above" crates/batten/src/land.rs kind:mechanism
// carried: "the successor's run is bought ONCE, not re-pushed on every lap it waits" crates/batten/src/land.rs kind:mechanism
// carried: "AN ABANDONED HOLDER IS NOT A PENDING BET: the lease freed unwinds it" crates/batten/src/speculation.rs kind:mechanism
// carried: "the lease passing to a branch that does not carry our base unwinds it" crates/batten/src/speculation.rs kind:mechanism
// carried: "A LIVE BET IS LEFT ALONE — without this, the unwind fires every lap" crates/batten/src/speculation.rs kind:mechanism
// carried: "a liveness read that fails is stale, never live — the fetch fails closed" crates/batten/src/lib.rs kind:mechanism
// carried: "WINNING THE LEASE SETTLES THE BET FIRST: no borrowed tree is readied, pushed or merged" crates/batten/src/pipeline.rs kind:mechanism
// carried: "a bet already PUSHED is re-drafted before its remote is rewound" crates/batten/src/lib.rs kind:mechanism
// changed: "CLOUD-483: a run that died before any mise step is re-run, not reported red" crates/batten/src/land.rs kind:mechanism — `land::rerun_failed` exists and the lap does not yet reach it: telling a run that died before any step from one that reached a verdict needs the job-level reading, which is CLOUD-483's own row. `lib.rs` states the gap at the site rather than hiding it
// changed: "CLOUD-483: a job that reached a verdict is red, and is never re-run" crates/batten/src/land.rs kind:mechanism — the mirror of the row above, and the same gap: with no job-level reading the engine treats every red as a verdict, which is the SAFE direction — it never re-runs a genuine failure, it only fails to absorb a transient
// carried: "CLOUD-900: a genuine red abandons the rest of the matrix" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-900: a run CI DECLINED abandons nothing — it is not a verdict" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-900: a provisioning transient abandons nothing — the jobs get re-run" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-900: a lap CI answered green abandons nothing" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-483: EMPTY IS NOT UNANIMOUS — no records is red, not absorbed" crates/batten-base/src/checks_green.rs kind:mechanism
// carried: "CLOUD-483: the retry budget is a COUNT, and exhausting it stops" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-483: a re-run the API refuses stops, naming the command" crates/batten/src/land.rs kind:mechanism
// withdrawn: "CLOUD-383: a rendezvous that cannot be created stops, rather than guessing" a bash rendezvous — a FIFO the racing subshells synchronised on. The engine's race is two polls in one process and needs no rendezvous to create or fail to create
// withdrawn: "CLOUD-383: the CI wait's rendezvous stops too, at top level" the same rendezvous at the CI wait's own level, and gone for the same reason
// withdrawn: "CLOUD-383: the races carry no bash-4 construct" a portability assertion over the predecessor's own source: no bash-4 construct in the race code. There is no bash and no race code
// carried: "CLOUD-518: a session that has not dropped the subscription cannot land" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-518: the check runs against THIS PR, not some other" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-790: the landing makes the unsubscribe call itself, for THIS PR" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-790: a drop that could not happen does not stop the landing itself" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-518: a dropped subscription lets the landing proceed untouched" crates/batten/src/land.rs kind:mechanism
// carried: "CLOUD-369 clause b1-neg — a holder whose CI answers RED admits nobody" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-369 clause b1-neg — a holder whose CI has NOT ANSWERED admits nobody" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-369 clause b1-neg — a holder whose CI COULD NOT BE READ admits nobody" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-369 clause b1-neg — a lease naming no head admits nobody" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-369 clause b1-pos — a GREEN holder still admits exactly one waiter" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-369 clause e — a waiter whose base CONFLICTS is not admitted" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-369 clause e — a waiter whose base APPLIES CLEANLY still is admitted" crates/batten-core/src/lease.rs kind:mechanism
// carried: "CLOUD-861: an ENOSPC during verify is reported as the environment, not as a defect to reproduce" crates/batten/src/land.rs kind:mechanism
// carried: "an ordinary verify failure still says reproduce it locally" crates/batten/src/lib.rs kind:mechanism
// carried: "CLOUD-862: a bet left by a dead run is adopted and unwound before anything is pushed" crates/batten/src/speculation.rs kind:mechanism
// carried: "CLOUD-862: an adopted bet whose base LANDED keeps the tree and just drops the ref" crates/batten/src/speculation.rs kind:mechanism
// carried: "CLOUD-862: a bet ref naming a commit this tree is not built on is dropped, not acted on" crates/batten/src/speculation.rs kind:mechanism
// carried: "a run with no bet ref is untouched by the recovery path" crates/batten/src/speculation.rs kind:mechanism

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use batten::exit::ExitCode;
use batten::land::{self, Progress, TapVerdict};
use batten::pipeline::Step;
use batten::pipeline::{COMMIT_POINT, Pipeline};

/// **EVERY WAY A LAP CAN END, and the table is total.**
///
/// The successor to *"every way a lap can end is exercised above"*, which counted
/// the predecessor's own arms. The engine's equivalent is stronger and cheaper:
/// `land::progress_of` is a total function of (step, code, verdict), so the
/// question is not whether a suite remembered to exercise each ending but whether
/// each ending is REACHABLE — a variant nothing can produce is a dead arm, and a
/// pair that produced nothing would be a lap with no answer.
#[test]
fn every_lap_ending_is_reachable_from_some_step_and_code() {
    let codes = [
        ExitCode::Success,
        ExitCode::Usage,
        ExitCode::Violation,
        ExitCode::Internal,
    ];
    let steps = [
        Step::Replay,
        Step::Verify,
        Step::Ready,
        Step::Push,
        Step::Wait,
        Step::FastForward,
    ];

    let mut seen: Vec<Progress> = Vec::new();
    for step in steps {
        for code in codes {
            for verdict in [
                None,
                Some(TapVerdict::Green),
                Some(TapVerdict::Red),
                Some(TapVerdict::Pending),
                Some(TapVerdict::DeadEnd),
            ] {
                for basis in [land::Basis::Own, land::Basis::Borrowed] {
                    let progress = land::progress_of(step, code, verdict, basis);
                    if !seen.contains(&progress) {
                        seen.push(progress);
                    }
                }
            }
        }
    }

    // ALL FOUR, and the assertion names which is missing rather than a count —
    // a bare `assert_eq!(seen.len(), 4)` reports a number where a reader needs
    // the arm.
    for ending in [
        Progress::Proceed,
        Progress::Lap,
        Progress::Landed,
        Progress::Stop,
    ] {
        assert!(
            seen.contains(&ending),
            "{ending:?} is unreachable from every (step, code, verdict): a lap can never end that way"
        );
    }
}

/// **CLOUD-497: A DEAD END STOPS THE LAP, AND AN UNANSWERED WAIT STILL LAPS.**
///
/// The half the exit code cannot carry, and the whole reason `Waited::DeadEnd` is
/// its own variant. `(Wait, Internal)` is `Progress::Lap` — correctly, for an
/// unanswered wait, whose next lap is how it learns. A dead end arrives at the
/// SAME code with the opposite fact: the wait learned something conclusive, and
/// lapping re-asks a question that is closed.
///
/// Measured cost of getting it wrong, from the row: `land` holds
/// `refs/heads/batten-land-lock` for the lap's duration and its rolling TTL
/// renews from a live process rather than from progress, so a branch lapping
/// forever in an unrecognised dead end stopped EVERY other session from landing
/// for as long as its process stayed alive. `Progress::Stop` is what unwinds
/// through `Compensation::ReleaseLease`, so the stop is also the release.
///
/// The two mirrors are what make this a statement about the verdict rather than
/// about the step: same step, same code, three readings, and only one stops.
/// AN UNREAD WAIT NEITHER RE-DRAFTS NOR CANCELS (CLOUD-1215).
///
/// The forge answered none of the first asks, so no reading was taken. Read as
/// `Pending` it re-drafted a ready head and cancelled its runs on a forge nobody
/// could read. And it is a FAULT, named, never a wait outcome (CLOUD-2253 A2):
/// the landing stops rather than lapping onto the same forge.
#[test]
fn an_unread_wait_neither_re_drafts_nor_cancels() {
    let seen = land::tap_verdict(&land::Waited::Unread);
    assert_eq!(seen, Some(TapVerdict::Unread));
    let tap = land::Tap {
        landed: false,
        singleton_held: true,
        is_draft: Some(false),
        verdict: seen,
    };
    assert!(
        !land::closes_the_tap(&tap),
        "a ready head stays ready on no reading"
    );
    assert!(
        !land::abandons_the_runs(seen),
        "and its runs are left alone"
    );
    for basis in [land::Basis::Own, land::Basis::Borrowed] {
        assert_eq!(
            land::progress_of(Step::Wait, ExitCode::Internal, seen, basis),
            Progress::Stop,
            "a forge fault stops the landing ({basis:?})"
        );
    }
}

#[test]
fn a_dead_end_wait_stops_the_lap_where_an_unanswered_one_laps() {
    use ExitCode::Internal;

    for basis in [land::Basis::Own, land::Basis::Borrowed] {
        assert_eq!(
            land::progress_of(Step::Wait, Internal, Some(TapVerdict::DeadEnd), basis),
            Progress::Stop,
            "a closed masked set is not a question another lap can answer ({basis:?})"
        );
        // MIRROR ONE: the ran-out-of-asks reading, which is the same code and is
        // right to lap. Collapsing the two is the defect, so they are asserted
        // together rather than in separate cases a reader can meet apart.
        assert_eq!(
            land::progress_of(Step::Wait, Internal, Some(TapVerdict::Pending), basis),
            Progress::Lap,
            "an unanswered wait has learned nothing, and the next lap is how it learns"
        );
        // MIRROR TWO: a reading nobody took. Never a stop — stranding a branch on
        // a failure to look is the posture `closes_the_tap` refuses one door over.
        assert_eq!(
            land::progress_of(Step::Wait, Internal, None, basis),
            Progress::Lap,
            "a could-not-look must not end a landing"
        );
    }

    // AND IT REACHES EXACTLY ONE CELL. The verdict is a discriminator on the
    // wait's own refusal, never a veto the driver can carry into another step:
    // `seen` is whatever the LAST wait saw, so a dead end still in hand during a
    // later push must not stop that push. This is the defect `progress_of`'s own
    // comment records for the red cell, asserted for this one.
    for step in [
        Step::Replay,
        Step::Verify,
        Step::Ready,
        Step::Push,
        Step::FastForward,
    ] {
        assert_eq!(
            land::progress_of(
                step,
                ExitCode::Success,
                Some(TapVerdict::DeadEnd),
                land::Basis::Own
            ),
            land::progress_of(step, ExitCode::Success, None, land::Basis::Own),
            "{step:?} at Success must read the same with a stale dead end in hand"
        );
    }
}

/// **THE LANDING'S OWN STOP IS STILL RECORDED, so a clean finish does not read
/// as a container death.**
///
/// `tests/reclaim-census.bats` carried this as *"land records the stop it causes
/// itself"*, reading `mise-tasks/land.sh` for the note. The note moved rather
/// than died: the lander used to spawn it inline, and the engine spawns what
/// `$LEASE_STOP_NOTE` names wherever a holder CHOSE to stop — the landing where
/// it returns (never where a lap hands its lease back and laps), and `lease
/// release` — since CLOUD-843 the argv of `batten record census note x`, the
/// census having retired off its task. So the case is PORTED here rather than
/// withdrawn; the engine's spawn is `a_landing_notes_its_start_and_every_chosen_end`.
///
/// **The declaration is the subject, not the spawn.** The note's text is this
/// consumer's — a census program's argv — so `crates/batten` may not carry it
/// (non-negotiable rule 1) and what this can assert is that the consumer still
/// declares one. A lap that stopped and recorded nothing leaves its last census
/// record an `h`, and every successful landing then reads as *the container died
/// under active work*.
#[test]
fn the_landings_own_stop_note_is_still_declared() {
    let manifest =
        std::fs::read_to_string("../../mise.toml").expect("read the consumer's manifest");
    let declared: Vec<&str> = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("LEASE_STOP_NOTE"))
        .collect();
    assert_eq!(
        declared.len(),
        1,
        "exactly one stop note is declared, or the lease spawns an ambiguous one"
    );
    // THE COUNT AND THE CONTENT, because a row declared empty would satisfy the
    // count alone — and an empty note is a lease that records nothing, which is
    // byte-identical to the defect this case exists to catch.
    assert!(
        declared[0].contains("land-stopped"),
        "the declared note must still mark a landing's own stop: {}",
        declared[0]
    );
    // AND ITS PAIR, the beat that opens the landing's census window (CLOUD-843,
    // `land_census_window`). A stop with no beat before it can only ever answer
    // "stopped on purpose", which is how the census's positive reading was
    // unreachable in production. This pins the DECLARATION; the engine's spawn
    // of it is `a_landing_notes_its_start_and_every_chosen_end`.
    let beats: Vec<&str> = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("LEASE_BEAT_NOTE"))
        .collect();
    assert_eq!(beats.len(), 1, "exactly one beat note is declared");
    assert!(
        beats[0].contains("note h"),
        "the declared beat must write an h: {}",
        beats[0]
    );
}

/// **THE LAP'S READY ASKS THE RECEIPTS `gh pr ready` ASKS** (CLOUD-2293).
///
/// Through `land_ready_owes`, the call `spend_the_matrix` makes before any ready
/// it fires: a whole lap needs a serving remote this tier does not stand
/// up (`land.rs`' `a_lap_over_a_clone_with_no_remote_…` says why). On `main` the
/// lap's ready asked no receipt at all.
///
/// The fixture also declares a `head`-keyed row over an agent-sourced fact that
/// is never recorded, so the final admission is also the case that the lap does
/// not ask what only an agent's read of the forge can mint.
#[test]
fn the_laps_ready_is_refused_by_a_missing_review_receipt() {
    let dir = common::Fixture::new("land-lap-ready-receipt")
        .config(
            r#"version = 1

[[mint]]
name = "code-review"
tool = "Skill"
selects_at = "skill"
selects = "code-review"
key = "delta"
key_base = "refs/remotes/origin/main"
mode = "replace"
body = "{git:HEAD} {now}"

[[fact]]
name = "review-happened"
returns = "json-array"
tool = "pull_request_read"
when = { method = "get_reviews" }
counts = "."

[[fact]]
name = "review-threads-clear"
returns = "json-array"
tool = "pull_request_read"
when = { method = "get_review_comments" }
counts = "."

[[rule]]
id = "review list unread"
kind = "receipt"
scope = "mediated_call"
severity = "deny"
pattern = "gh pr ready"
checks = ["review-happened"]
key = "head"
reason = "read the reviews"

# A ROW MIXING A FACT WITH A MINTED RECEIPT: the fact is the hand route's, and
# the receipt is still the lap's to ask.
[[rule]]
id = "review ask missing"
kind = "receipt"
scope = "mediated_call"
severity = "deny"
pattern = "gh pr ready"
checks = ["review-threads-clear", "code-review"]
key = "delta"
key_base = "refs/remotes/origin/main"
reason = "dispatch the code-review skill"
"#,
        )
        .file("README.md", "base\n")
        .git()
        .base_commit()
        .build();
    std::fs::write(dir.join("lib.rs"), "fn a() {}\n").expect("the change");
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(&dir, &["commit", "-q", "-m", "change"]);
    // nextest runs each case in its own process, so the move is this case's:
    // the receipt store is read from the working directory, as on a lap.
    std::env::set_current_dir(&dir).expect("enter the fixture");
    // No row here declares a `max_age`, so the instant decides nothing; a fixed
    // one keeps the clock out of the assertion.
    let now = std::time::UNIX_EPOCH;

    let owed = batten::land_ready_owes(&dir, now)
        .expect("the authority resolves")
        .expect("an unreviewed change owes its review");
    assert_eq!(owed.rule(), "review ask missing");
    let line = owed.render_finding(batten::refusal::Arm::Full);
    assert!(
        line.contains(" at code-review") && line.contains("dispatch the code-review skill"),
        "{line}"
    );

    common::dispatch_skill(&dir, "code-review");
    assert!(
        batten::land_ready_owes(&dir, now)
            .expect("the authority resolves")
            .is_none(),
        "a reviewed change owes the lap nothing"
    );
}

/// **A PUSH NEVER LANDS A NEW HEAD ON A READY PULL REQUEST** (CLOUD-1564).
///
/// Through `land_push_gate`, the question the Push row's precheck asks: a whole
/// lap needs a forge this tier does not stand up, so the forge read is handed
/// in. A ready pull request at another head is redrafted, receipts on file or
/// not; only a forge that could not say asks the ready's receipts.
#[test]
fn the_laps_push_redrafts_a_ready_pull_request_at_another_head() {
    let dir = common::Fixture::new("land-lap-push-redraft")
        .config(
            r#"version = 1

[[mint]]
name = "code-review"
tool = "Skill"
selects_at = "skill"
selects = "code-review"
key = "delta"
key_base = "refs/remotes/origin/main"
mode = "replace"
body = "{git:HEAD} {now}"

[[rule]]
id = "review ask missing"
kind = "receipt"
scope = "mediated_call"
severity = "deny"
pattern = "gh pr ready"
checks = ["code-review"]
key = "delta"
key_base = "refs/remotes/origin/main"
reason = "dispatch the code-review skill"
"#,
        )
        .file("README.md", "base\n")
        .git()
        .base_commit()
        .file("lib.rs", "fn a() {}\n")
        .work_commit()
        .build();
    std::env::set_current_dir(&dir).expect("enter the fixture");
    let now = std::time::UNIX_EPOCH;
    let local = "local-head";
    let found = |draft: bool, head: &str| batten::PushRead::Found {
        pr: "7".to_owned(),
        readiness: batten::land::Readiness {
            draft,
            node: "PR_node".to_owned(),
            head: head.to_owned(),
        },
    };
    let gate = |read: batten::PushRead| {
        batten::land_push_gate(&dir, now, Some(local), read).expect("the authority resolves")
    };
    let redrafts = |read: batten::PushRead| matches!(gate(read), batten::PushGate::Redraft { pr, node } if pr == "7" && node == "PR_node");
    let goes = |read: batten::PushRead| matches!(gate(read), batten::PushGate::Go);

    assert!(
        redrafts(found(false, "an-older-head")),
        "a new head on a ready pull request redrafts it first"
    );
    assert!(
        goes(found(true, "an-older-head")),
        "a draft push buys no run"
    );
    assert!(
        goes(batten::PushRead::NoPullRequest),
        "a branch with no pull request buys no run"
    );
    assert!(
        goes(found(false, local)),
        "a ready pull request already at this head buys nothing"
    );
    match gate(batten::PushRead::Unreadable) {
        batten::PushGate::Owed(owed) => assert_eq!(owed.rule(), "review ask missing"),
        other => panic!("a forge that cannot say asks the receipts, got {other:?}"),
    }

    common::dispatch_skill(&dir, "code-review");
    assert!(
        redrafts(found(false, "an-older-head")),
        "a receipt on file does not license a push onto a ready pull request"
    );
    assert!(
        goes(batten::PushRead::Unreadable),
        "an unreadable forge over a reviewed head owes nothing"
    );
}

/// **A LAP NEVER RUNS FROM THE TRUNK.**
///
/// Over the compiled binary, because this is the one property in the file whose
/// subject is the verb rather than a function: *"land refuses to run from main"*
/// is about what a person typing the command gets back.
#[test]
fn a_lap_refuses_to_run_from_the_trunk() {
    let dir = common::scratch("land-lap-from-trunk");
    common::init_repo(&dir);

    let output = common::batten()
        .arg("land")
        .arg("lap")
        .arg("main")
        .current_dir(&dir)
        .streamed_output()
        .expect("the compiled binary runs");
    let said = String::from_utf8_lossy(&output.stderr);

    assert_ne!(
        output.status.code(),
        Some(0),
        "landing from the trunk must not succeed: {said}"
    );
}

/// **A RED STOP NAMES WHAT IT ABANDONED STILL RUNNING** (CLOUD-2270).
///
/// The incident: the lap stopped on one failure while another required check
/// still ran, the stop named only the failure, and the other's verdict was
/// never seen. Both directions, so a renderer that always printed the phrase
/// would fail the second half.
#[test]
fn land_names_checks_still_running_when_it_stops_red() {
    use batten::refusal::Arm;

    let failed = ["macos failure".to_owned()];
    let running = batten::land_red_refusal_running("deadbeef", &failed, &["windows".to_owned()])
        .render_finding(Arm::Full);
    assert!(
        running.contains("windows") && running.contains("still running"),
        "a check the stop abandoned is named: {running}"
    );

    let settled =
        batten::land_red_refusal_running("deadbeef", &failed, &[]).render_finding(Arm::Full);
    assert!(
        settled.contains("macos failure") && !settled.contains("still running"),
        "and with nothing running, nothing is said to be: {settled}"
    );
}

/// A bench registering ONLY `path write held`, from its committed bytes, so no
/// other row's refusal can stand in for this one's.
fn lap_tree_bench(name: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let module = std::fs::read_to_string(root.join("policy/lap-tree-held.rego"))
        .expect("the module is readable");
    common::Fixture::new(name)
        .config(
            "version = 1\n\n\
             [[rule]]\nid = \"path write held\"\nkind = \"policy\"\n\
             scope = \"mediated_call\"\nmodule = \"policy/lap-tree-held.rego\"\n\
             severity = \"deny\"\n",
        )
        .file("policy/lap-tree-held.rego", &module)
        .git()
        .base_commit()
        .build()
}

/// `dir`'s lap tree at its head (CLOUD-2971): the tree a live lap holds, which
/// shares `dir`'s store and so its `land` lock. Removed when the guard drops.
fn lap_of(dir: &std::path::Path) -> (std::path::PathBuf, batten::lap_tree::Abandon) {
    let _ = common::scratch_state_root();
    let tip = common::git_in(dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let (tree, _) = batten::lap_tree::provision(dir, &tip).expect("provision the lap tree");
    let abandon = batten::lap_tree::Abandon::new(tree);
    (abandon.tree().dir.clone(), abandon)
}

/// A Claude Code `PreToolUse` Write of `path`, judged in `dir`; whether it was
/// refused under `path write held`.
fn held(dir: &std::path::Path, path: &str) -> bool {
    held_as(dir, path, None)
}

/// [`held`], judged as a call from inside the gate of the lap whose pid is
/// `lap`, as every process that lap's gate spawns is.
fn held_as(dir: &std::path::Path, path: &str, lap: Option<&str>) -> bool {
    held_on(dir, path, lap, "PreToolUse")
}

/// [`held_as`] on the hook event `event`.
fn held_on(dir: &std::path::Path, path: &str, lap: Option<&str>, event: &str) -> bool {
    let payload = serde_json::json!({
        "hook_event_name": event,
        "tool_name": "Write",
        "tool_input": {"file_path": path, "content": "x\n"},
    })
    .to_string();
    // NOT THE LAP'S OWN GATE (CLOUD-2783): under a real lap this suite inherits
    // that lap's pid, which is not this case's holder, so the hold still fires.
    let mut command = common::batten();
    if let Some(lap) = lap {
        command.env(batten::land::LAP_PID, lap);
    }
    let answer = common::stdin_run(
        &mut command,
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer)).contains("path write held")
}

/// **A LIVE LAP HOLDS NO WRITE INTO THE CHECKOUT THAT STARTED IT** (8 Dec).
///
/// The live lap is this test process itself, holding the checkout's `land`
/// singleton with its own pid, before any lap tree exists: the start of every
/// lap (pull, build), when nothing reads the checkout.
///
/// Fails by: the owner checkout held while no lap tree is running, so the
/// agent's writes and `git` calls are refused for minutes protecting nothing.
#[test]
fn a_write_into_the_checkout_is_not_held_before_the_lap_tree_runs() {
    let dir = lap_tree_bench("land-lap-tree-held");
    let inside = dir.join("src/a.rs").to_string_lossy().into_owned();
    let git_dir = batten::git::git_dir(&dir).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    assert!(
        !held(&dir, &inside),
        "a write inside the checkout is admitted while the lap starts"
    );
    assert!(
        !bash_held(&dir, "git apply x.patch"),
        "an index-moving git call in the checkout is admitted while the lap starts"
    );
    batten::task::singleton_release(&git_dir, "land");
}

/// **A LAP IN ITS OWN WORKTREE HOLDS THAT TREE, NEVER THE CHECKOUT THAT
/// STARTED IT** (CLOUD-2971).
///
/// The lap tree shares the owner's store, so the `land` lock is read the same
/// from both; the hold follows the tree the lap's stages read.
///
/// Fails by: the hold keyed on the shared lock alone, so every write and commit
/// in the owner checkout is refused for the whole lap.
#[test]
fn a_lap_in_its_own_tree_holds_that_tree_and_not_the_checkout() {
    let dir = lap_tree_bench("land-lap-tree-held-own-tree");
    let _ = common::scratch_state_root();
    let tip = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision the lap tree");
    let abandon = batten::lap_tree::Abandon::new(tree);
    let lap = abandon.tree().dir.clone();
    let git_dir = batten::git::git_dir(&dir).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    let in_checkout = dir.join("src/a.rs").to_string_lossy().into_owned();
    let in_lap = lap.join("src/a.rs").to_string_lossy().into_owned();
    assert!(
        !held(&dir, &in_checkout),
        "a write in the checkout is admitted while the lap runs in its own tree"
    );
    assert!(
        !bash_held(&dir, "git commit -qm work"),
        "a commit in the checkout is admitted while the lap runs in its own tree"
    );
    assert!(
        held(&dir, &in_lap),
        "a write into the lap's own tree is still held"
    );
    // ONLY BEFORE IT RUNS (CLOUD-2789): a `PostToolUse` reports a write already
    // made, so liveness is never read for it and nothing is held.
    assert!(
        !held_on(&dir, &in_lap, None, "PostToolUse"),
        "a write already made is reported, never held"
    );
    assert!(
        !held_as(&dir, &in_lap, Some(&pid)),
        "a call from inside the holder's own gate is the lap, never held by it"
    );
    assert!(
        held_as(&dir, &in_lap, Some("1")),
        "another lap's gate is held like any other caller"
    );
    batten::task::singleton_release(&git_dir, "land");
    assert!(
        !held(&dir, &in_lap),
        "the same write is admitted once the lap has ended"
    );
}

/// A `cd` through a variable the same command assigned literally is placed
/// (CLOUD-3056): `S=<other> && cd $S && git commit` writes the other
/// repository, so a lap live in this checkout does not hold it.
///
/// Fails by: the assignment not recorded or `$S` not expanded, so the `cd`
/// is unplaced and the commit is judged against the lap's checkout.
#[test]
fn a_cd_through_a_variable_assigned_in_the_same_command_is_placed() {
    let dir = lap_tree_bench("land-lap-cd-variable");
    let other = common::Fixture::new("land-lap-cd-variable-other")
        .file("a.txt", "a\n")
        .git()
        .base_commit()
        .build();
    let git_dir = batten::git::git_dir(&dir).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    let assigned = format!("S={} && cd $S && git commit -qm work", other.display());
    let braced = format!("S={} && cd ${{S}} && git commit -qm work", other.display());
    let placed = (bash_held(&dir, &assigned), bash_held(&dir, &braced));
    let unassigned = bash_held(&dir, "cd $UNSET_CLOUD_3056 && git commit -qm work");
    batten::task::singleton_release(&git_dir, "land");
    assert_eq!(
        placed,
        (false, false),
        "a commit in the other repository is admitted"
    );
    assert!(
        unassigned,
        "a `cd` through an unassigned variable still falls back and is held"
    );
}

/// A `cd` through a variable the command never assigned, or assigned from
/// an expansion, still cannot be placed (CLOUD-3056), so the write is judged
/// against the lap's checkout and held.
///
/// Fails by: an unknown name expanded to empty, so `cd $X` reads as `cd`
/// into the start directory's parent or elsewhere and is placed.
#[test]
fn a_cd_through_an_unassigned_variable_still_falls_back() {
    let dir = lap_tree_bench("land-lap-cd-unassigned");
    let git_dir = batten::git::git_dir(&dir).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    let from_expansion = bash_held(&dir, "S=$(pwd)/x && cd $S && git commit -qm work");
    let piped = bash_held(&dir, "S=/tmp | true; cd $S && git commit -qm work");
    batten::task::singleton_release(&git_dir, "land");
    assert!(
        from_expansion,
        "an assignment from a substitution places nothing"
    );
    assert!(piped, "an assignment that does not hand on places nothing");
}

/// Whether `answer` refused under `path write held`: the row named AND a deny
/// on the host's contract, so an advisory naming the row is not read as a hold.
fn held_answer(answer: &std::process::Output) -> bool {
    let named =
        format!("{}{}", common::stdout(answer), common::stderr(answer)).contains("path write held");
    if named {
        assert!(
            common::stdout(answer).contains(r#""permissionDecision":"deny""#),
            "a hold refuses: {answer:?}"
        );
    }
    named
}

/// The exit code `adjudicate --harness exit-code` gives a Bash call of
/// `command` in `dir`: `2` is a refusal.
fn bash_exit(dir: &std::path::Path, command: &str) -> Option<i32> {
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": {"command": command},
    })
    .to_string();
    common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "exit-code"],
        &payload,
    )
    .status
    .code()
}

/// A Claude Code `PreToolUse` Bash call of `command`, judged in `dir`; whether
/// it was refused under `path write held`.
fn bash_held(dir: &std::path::Path, command: &str) -> bool {
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": {"command": command},
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    held_answer(&answer)
}

/// **A SHELL READ IS NOT A WRITE BECAUSE IT REDIRECTS** (#1276): while a lap is
/// live, a read that discards its stderr or reads its stdin from a file is
/// admitted, and a redirect into the checkout is still held.
///
/// Measured on lap 6: `cat a 2>/dev/null` was refused as a write into the
/// checkout, because the module read the raw token `2>/dev/null` as a relative
/// target.
#[test]
fn a_redirecting_read_is_not_held_while_a_lap_is_live() {
    let bench = lap_tree_bench("land-lap-redirect-read");
    let git_dir = batten::git::git_dir(&bench).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    // THE LAP'S OWN TREE IS WHAT IT HOLDS (CLOUD-2971).
    let (dir, _abandon) = lap_of(&bench);
    assert!(
        !bash_held(&dir, "cat src/a.rs 2>/dev/null"),
        "a read discarding its stderr is no write"
    );
    assert!(
        !bash_held(&dir, "wc -l < src/a.rs"),
        "an input redirection is no write"
    );
    assert!(
        bash_held(&dir, "echo x > out.txt"),
        "a redirect into the checkout is held"
    );
    batten::task::singleton_release(&git_dir, "land");
}

/// **ONE CALL, EVERY SURFACE** (CLOUD-2789): the same board and PR-body writes
/// made through `batten mcp call` on a shell are judged while a lap is live
/// exactly as the raw connector tool's are: admitted, as a mediated read is.
#[test]
fn mediated_filing_and_body_edits_are_admitted_as_the_direct_tool_is() {
    let dir = lap_tree_bench("land-lap-mediated-writes");
    let mediated = |server: &str, method: &str, arguments: &serde_json::Value| {
        format!("batten mcp call {server} {method} '{arguments}'")
    };
    let file = serde_json::json!({"title": "t", "team": "CLOUD"});
    let body =
        serde_json::json!({"owner": "o", "repo": "r", "pullNumber": 1, "body": "Closes CLOUD-1"});
    let read = serde_json::json!({"owner": "o", "repo": "r", "pullNumber": 1});
    assert!(
        !bash_held(&dir, &mediated("Linear", "save_issue", &file)),
        "the premise: no lap, no hold"
    );
    let git_dir = batten::git::git_dir(&dir).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    assert!(
        !tool_held(&dir, "mcp__Linear__save_issue", &file),
        "the direct filing is admitted while a lap runs"
    );
    assert!(
        !bash_held(&dir, &mediated("Linear", "save_issue", &file)),
        "the mediated filing is admitted as the direct one is"
    );
    assert!(
        !tool_held(&dir, "mcp__github__update_pull_request", &body),
        "the direct body edit is admitted"
    );
    assert!(
        !bash_held(&dir, &mediated("github", "update_pull_request", &body)),
        "the mediated body edit is admitted as the direct one is"
    );
    assert_eq!(
        bash_exit(&dir, &mediated("github", "pull_request_read", &read)),
        Some(0),
        "a mediated read is allowed on the exit-code contract"
    );
    assert!(
        !bash_held(&dir, &mediated("github", "pull_request_read", &read)),
        "a mediated read is not held"
    );
    batten::task::singleton_release(&git_dir, "land");
}

/// **THE LAP IS JUDGED IN THE REPOSITORY THE COMMAND TARGETS, NOT THE SHELL'S
/// CWD** (CLOUD-2789, measured on #1276): with a lap live in A, a `git -C <B>
/// commit` run from A was refused while the same commit after `cd <B>` passed.
/// Held in A by every spelling that targets A, from either checkout; admitted
/// by every spelling that targets B.
#[test]
fn a_git_command_is_judged_by_the_repository_it_targets() {
    let bench = lap_tree_bench("land-lap-target-a");
    let git_dir = batten::git::git_dir(&bench).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    // A IS THE LAP'S OWN TREE, which is what a live lap holds (CLOUD-2971); B
    // is a clone beside it, so the relative spellings name each by its parent.
    let (a, _abandon) = lap_of(&bench);
    let other = lap_tree_bench("land-lap-target-b");
    let b = a
        .parent()
        .expect("a lap tree has a parent")
        .join("land-lap-target-b");
    let _ = std::fs::remove_dir_all(&b);
    common::git_in(
        a.parent().expect("a lap tree has a parent"),
        &[
            "clone",
            "-q",
            &other.to_string_lossy(),
            &b.to_string_lossy(),
        ],
    );
    let (a_dir, b_dir) = (a.to_string_lossy(), b.to_string_lossy());
    // The chained and relative spellings name each checkout by its parent and
    // its own name; the two benches share a parent.
    let parent = a.parent().expect("a bench has a parent").to_string_lossy();
    let name = |dir: &std::path::Path| {
        dir.file_name()
            .expect("a bench has a name")
            .to_string_lossy()
            .into_owned()
    };
    let (a_name, b_name) = (name(&a), name(&b));
    assert_eq!(b.parent(), a.parent(), "the benches share a parent");
    assert!(
        bash_held(&a, "git commit -m wip"),
        "a commit in the lap's checkout is held"
    );
    for command in [
        format!("git -C {a_dir} commit -m wip"),
        format!("cd {a_dir} && git commit -m wip"),
        format!("git --git-dir={a_dir}/.git --work-tree={a_dir} commit -m wip"),
        format!("git -C {parent} -C {a_name} commit -m wip"),
        format!("git --git-dir={a_dir}/.git commit -m wip"),
        format!("git --git-dir {a_dir}/.git commit -m wip"),
        format!("git -C ../{a_name} commit -m wip"),
    ] {
        assert!(
            bash_held(&b, &command),
            "`{command}` from B targets A, so it is held"
        );
    }
    for command in [
        format!("git -C {b_dir} commit -m wip"),
        format!("cd {b_dir} && git commit -m wip"),
        format!("git --git-dir={b_dir}/.git --work-tree={b_dir} commit -m wip"),
        format!("git -C {b_dir} add -A && git -C {b_dir} commit -m wip"),
        format!("git -C {parent} -C {b_name} commit -m wip"),
        format!("git --git-dir={b_dir}/.git commit -m wip"),
        format!("git --git-dir {b_dir}/.git commit -m wip"),
        format!("git -C ../{b_name} commit -m wip"),
        // CLOUD-2832, measured: a head-moving `git -C` into another repository
        // outside the lap's checkout was refused while the lap ran.
        format!("git -C {b_dir} checkout -b scratch"),
    ] {
        assert!(
            !bash_held(&a, &command),
            "`{command}` from A targets B, so it is admitted"
        );
    }
    // A CALL ACTING IN SEVERAL CHECKOUTS IS HELD IF ANY HAS A LIVE LAP: the
    // second program acts in A, whatever the first does in B.
    for command in [
        format!("git -C {b_dir} add -A && git commit -m wip"),
        format!("git -C {b_dir} add -A && git -C {a_dir} commit -m wip"),
    ] {
        assert!(
            bash_held(&a, &command),
            "`{command}` acts in A too, so it is held"
        );
    }
    batten::task::singleton_release(&git_dir, "land");
}

/// **EVERY PROGRAM IS JUDGED BY THE CHECKOUT IT WRITES** (CLOUD-2789): a
/// non-git program's own directory option, an absolute redirect target and a
/// write tool's `file_path` each name the checkout the call writes, and the lap
/// is judged there rather than in the shell's directory.
///
/// Fails by: a non-git program read as acting in the shell's directory (A's
/// lap then holds the `git -C <B>` commit beside it); an absolute redirect or
/// write-tool target in A, made from B, judged under B, which has no lap.
#[test]
fn a_non_git_write_is_judged_by_the_checkout_it_writes() {
    let bench = lap_tree_bench("land-lap-written-a");
    let b = lap_tree_bench("land-lap-written-b");
    let git_dir = batten::git::git_dir(&bench).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    // A IS THE LAP'S OWN TREE, which is what a live lap holds (CLOUD-2971).
    let (a, _abandon) = lap_of(&bench);
    let (a_dir, b_dir) = (a.to_string_lossy(), b.to_string_lossy());
    // A program's own directory option moves where it acts: run from A into B,
    // nothing it chains with is held by A's lap.
    for option in [
        format!("make -C {b_dir}"),
        format!("make --directory={b_dir}"),
        format!("cargo build --manifest-path {b_dir}/Cargo.toml"),
        format!("cargo --manifest-path={b_dir}/Cargo.toml build"),
        format!("mise -C {b_dir} run build"),
        format!("mise --cd {b_dir} run build"),
        format!("mise --cd={b_dir} run build"),
    ] {
        let command = format!("{option} && git -C {b_dir} commit -m wip");
        assert!(
            !bash_held(&a, &command),
            "`{command}` from A writes B, so it is admitted"
        );
    }
    // THE PREMISE: the same chain into A is held.
    assert!(
        bash_held(
            &b,
            &format!("make -C {a_dir} && git -C {a_dir} commit -m wip")
        ),
        "the same chain into A is held"
    );
    // An absolute redirect target names the checkout it writes.
    assert!(
        bash_held(&b, &format!("echo x > {a_dir}/out.txt")),
        "a redirect from B into A is held"
    );
    assert!(
        bash_held(&a, &format!("echo x > {a_dir}/out.txt")),
        "an absolute redirect into the lap's own checkout is held"
    );
    assert!(
        !bash_held(&a, &format!("echo x > {b_dir}/out.txt")),
        "a redirect from A into B is admitted"
    );
    assert!(
        !bash_held(&a, "cat src/a.rs 2>/dev/null"),
        "a target in no checkout is admitted"
    );
    // A write tool's target names the checkout it writes.
    assert!(
        held(&b, &format!("{a_dir}/src/new.rs")),
        "a write from B into A is held"
    );
    assert!(
        !held(&a, &format!("{b_dir}/src/new.rs")),
        "a write from A into B is admitted"
    );
    // THE FALLBACK STAYS: a `cd` that cannot be placed judges in the judging
    // root, so A's lap holds the commit after it.
    assert!(
        bash_held(&a, "cd \"$(mktemp -d)\" && git commit -m wip"),
        "an unplaceable `cd` keeps the judging root"
    );
    batten::task::singleton_release(&git_dir, "land");
}

/// Whether `adjudicate` holds a host MCP call `tool` with `arguments` in `dir`.
fn tool_held(dir: &std::path::Path, tool: &str, arguments: &serde_json::Value) -> bool {
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": arguments,
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    held_answer(&answer)
}

/// **NO TRACKER OR FORGE WRITE IS HELD WHILE A LAP RUNS** (2026-12-05): filing,
/// a body edit, an edit to a row and a comment are all admitted. Laps 6 and 10
/// on #1276 were two tracker writes racing each other, not a write racing the
/// lap, and `land` reads the body once, live, in its ready phase.
#[test]
fn no_tracker_or_forge_write_is_held_while_a_lap_is_live() {
    let dir = lap_tree_bench("land-lap-tracker-writes");
    let file = serde_json::json!({"title": "t", "team": "CLOUD"});
    let body =
        serde_json::json!({"owner": "o", "repo": "r", "pullNumber": 1, "body": "Closes CLOUD-1"});
    assert!(
        !tool_held(&dir, "mcp__Linear__save_issue", &file),
        "the premise: no lap, no hold"
    );
    let git_dir = batten::git::git_dir(&dir).expect("the bench has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    assert!(
        !tool_held(&dir, "mcp__Linear__save_issue", &file),
        "filing is admitted"
    );
    assert!(
        !tool_held(&dir, "mcp__github__update_pull_request", &body),
        "a body edit is admitted"
    );
    assert!(
        !tool_held(
            &dir,
            "mcp__Linear__save_issue",
            &serde_json::json!({"id": "CLOUD-1", "state": "Done"})
        ),
        "editing an existing row is not"
    );
    assert!(
        !tool_held(
            &dir,
            "mcp__Linear__save_comment",
            &serde_json::json!({"issueId": "CLOUD-1", "body": "x"})
        ),
        "a comment is not"
    );
    batten::task::singleton_release(&git_dir, "land");
}

/// **A LIVE LAP HOLDS EXACTLY ITS OWN CHECKOUT** (CLOUD-2832): with a lap live
/// in A and the session's directory in A,
/// (a) a write into another clone B is admitted — `cd B && git commit`,
///     `git -C B cherry-pick`, an `Edit` of `B/x` — and so is the same write
///     into a clone nested inside A's directory, which is B's checkout, not A's;
/// (b) from B, `git -C A commit` is refused;
/// (c) an `Edit` or a `Write` of `A/x` is refused, from A or from B.
#[test]
fn a_live_lap_holds_exactly_its_own_checkout() {
    let bench = lap_tree_bench("land-lap-exact-a");
    let b = lap_tree_bench("land-lap-exact-b");
    let git_dir = batten::git::git_dir(&bench).expect("the bench has a git dir");
    // A IS THE LAP'S OWN TREE, which is what a live lap holds (CLOUD-2971).
    let (a, _abandon) = lap_of(&bench);
    let nested = a.join("nested-clone");
    std::fs::create_dir_all(&nested).expect("a nested directory");
    common::init_repo(&nested);
    common::git_in(&nested, &["commit", "-q", "--allow-empty", "-m", "base"]);
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    let edit = |path: &std::path::Path| serde_json::json!({"file_path": path.to_string_lossy(), "old_string": "a", "new_string": "b"});
    let write = |path: &std::path::Path| serde_json::json!({"file_path": path.to_string_lossy(), "content": "x"});
    for clone in [&b, &nested] {
        let dir = clone.to_string_lossy();
        for command in [
            format!("cd {dir} && git commit -m wip"),
            format!("git -C {dir} cherry-pick HEAD"),
            format!("echo x > {dir}/x"),
        ] {
            assert!(
                !bash_held(&a, &command),
                "(a) `{command}` from A writes {dir}, so it is admitted"
            );
        }
        assert!(
            !tool_held(&a, "Edit", &edit(&clone.join("x"))),
            "(a) an Edit of {dir}/x from A is admitted"
        );
        assert!(
            !tool_held(&a, "Write", &write(&clone.join("x"))),
            "(a) a Write of {dir}/x from A is admitted"
        );
    }
    let a_dir = a.to_string_lossy();
    assert!(
        bash_held(&b, &format!("git -C {a_dir} commit -m wip")),
        "(b) `git -C A commit` from B is held"
    );
    for from in [&a, &b] {
        assert!(
            tool_held(from, "Edit", &edit(&a.join("x"))),
            "(c) an Edit of A/x from {} is held",
            from.display()
        );
        assert!(
            tool_held(from, "Write", &write(&a.join("x"))),
            "(c) a Write of A/x from {} is held",
            from.display()
        );
    }
    batten::task::singleton_release(&git_dir, "land");
}

/// A forge read naming one pull request, `draft` or ready, at `head`.
fn entry_found(draft: bool, head: &str) -> batten::PushRead {
    batten::PushRead::Found {
        pr: String::from("1"),
        readiness: land::Readiness {
            draft,
            node: String::from("node"),
            head: head.to_owned(),
        },
    }
}

/// **EVERY COMMIT IS ON THE REMOTE BEFORE ANY LAP VERIFIES** (CLOUD-1353).
///
/// Through `land_entry_push`, the decision a landing takes at entry: the push
/// needs a smart-HTTP remote for a whole lap, which this tier does not stand up,
/// so the forge read is handed in. A missing call in `run_land_lap` passes this.
///
/// Fails by: `entry-push-skips-a-draft`, which skips a draft at another head.
#[test]
fn a_landing_pushes_its_own_commits_before_any_lap_verifies() {
    use batten::{EntryPush, PushRead, land_entry_push};
    let local = Some("local-head");
    let decide = |read: &PushRead| land_entry_push(false, local, read, || false);

    assert_eq!(
        decide(&entry_found(true, "an-older-head")),
        EntryPush::Push,
        "a draft behind this clone is pushed: its jobs are draft-gated"
    );
    assert_eq!(
        decide(&PushRead::NoPullRequest),
        EntryPush::Push,
        "no pull request, no run"
    );
    for (read, why) in [
        (
            entry_found(true, "local-head"),
            "a draft already at this head",
        ),
        (
            entry_found(false, "an-older-head"),
            "a ready pull request would buy a run",
        ),
        (
            entry_found(false, "local-head"),
            "a ready pull request already at this head",
        ),
        (PushRead::Unreadable, "a forge that could not say"),
    ] {
        assert!(
            matches!(decide(&read), EntryPush::Skip(_)),
            "{why} is not pushed at entry"
        );
    }
    assert!(
        matches!(
            land_entry_push(true, local, &entry_found(true, "an-older-head"), || false),
            EntryPush::Skip(_)
        ),
        "a recorded speculation may carry another branch's commits"
    );
    assert!(
        matches!(
            land_entry_push(false, local, &entry_found(true, "an-older-head"), || true),
            EntryPush::Skip(_)
        ),
        "another clone landing this branch keeps its head"
    );
}

/// The live facts a stop reads, for a lap that holds the lease on a ready pull
/// request.
fn held_ready(seen: Option<TapVerdict>, head: &str) -> land::StopFacts {
    land::StopFacts {
        seen,
        live_head: Some(head.to_owned()),
        tap: land::Tap {
            landed: false,
            singleton_held: true,
            is_draft: Some(false),
            verdict: seen,
        },
    }
}

/// **A RED WAIT CANCELS NOTHING, THEN RE-DRAFTS, THEN HANDS THE LEASE BACK**
/// (CLOUD-2996), the three acts in the order the `Wait` row's `on_stop`
/// declares: the cancel skipped with its reason printed, the re-draft, the
/// hand-back last.
#[test]
fn a_red_wait_cancels_nothing_then_redrafts_then_hands_back_the_lease() {
    let shipped = Pipeline::shipped(batten::preset_catalog::LANDING_COMPOSITION);
    let own = shipped.on_stop(Some(Step::Wait));
    let acts = land::stop_plan(own, &[], &held_ready(Some(TapVerdict::Red), "a1"));
    assert_eq!(
        acts,
        vec![
            land::StopAct::CancelSkippedRed,
            land::StopAct::Redraft,
            land::StopAct::HandBackLease,
        ]
    );
    assert!(
        acts[0]
            .line()
            .is_some_and(|line| line.starts_with("land: cancel skipped — the head is red")),
        "the skip says why: {:?}",
        acts[0].line()
    );
    assert!(
        acts.iter()
            .filter_map(land::StopAct::line)
            .all(|line| !line.contains("undo")),
        "the stop's lines lose the word undo"
    );
}

/// **AN UNCONFIRMED LANDING CARRIES ITS OWED STEPS INTO THE NEXT LEASE-ONLY
/// STOP** (CLOUD-2996). The first lap's landing was answered `Unconfirmed`
/// after a green wait, so it carried the `FastForward` row's stop under its
/// head and verdict. The next lap stops after `Lease`, and the merge re-read
/// says not merged: the stop cancels the FIRST lap's head from the record,
/// prints no re-draft (the carried verdict is `Green`; this lap took no
/// reading), and hands the lease back once.
#[test]
fn an_unconfirmed_landing_carries_its_owed_steps_into_the_next_lease_only_stop() {
    let pipeline = Pipeline::shipped(batten::preset_catalog::LANDING_COMPOSITION);
    let carry = land::Carry {
        sha: String::from("f1rst"),
        verdict: Some(TapVerdict::Green),
        steps: pipeline.on_stop(Some(COMMIT_POINT)).to_vec(),
    };
    let record = vec![String::from("push landed f1rst x"), carry.line()];
    let open = land::open_carries(&record);
    assert_eq!(
        open,
        vec![carry.clone()],
        "the record round-trips the carry"
    );

    assert_eq!(
        land::carry_fate(&batten::fast_forward::Merged::No),
        land::CarryFate::Run,
        "not merged runs the carried stop"
    );
    let own = pipeline.on_stop(Some(Step::Lease));
    let acts = land::stop_plan(own, &open, &held_ready(None, "s3cond"));
    assert_eq!(
        acts,
        vec![
            land::StopAct::Cancel(String::from("f1rst")),
            land::StopAct::RedraftDeclined,
            land::StopAct::HandBackLease,
        ],
        "the first lap's head is cancelled, nothing re-drafts, the lease goes back once"
    );

    let mut spent = record;
    spent.push(carry.spent_line());
    assert!(
        land::open_carries(&spent).is_empty(),
        "and the carry is spent once run"
    );
}

/// **AN UNREAD MERGE STATE RUNS NO CARRIED STEP** (CLOUD-2996 Q1): a carried
/// cancel aimed at a head that may already be trunk's tip is not run on a
/// could-not-look, and the carry stays open for the next stop. A merge that
/// did happen retires it instead.
#[test]
fn an_unread_merge_state_runs_no_carried_step() {
    let carry = land::Carry {
        sha: String::from("f1rst"),
        verdict: Some(TapVerdict::Green),
        steps: vec![Step::CancelRuns, Step::Redraft, Step::HandBackLease],
    };
    let record = vec![carry.line()];
    assert_eq!(
        land::carry_fate(&batten::fast_forward::Merged::Unreadable(502)),
        land::CarryFate::Keep
    );
    // KEEP means the stop runs its own list alone: no cancel line for the
    // carried head.
    let shipped = Pipeline::shipped(batten::preset_catalog::LANDING_COMPOSITION);
    let own = shipped.on_stop(Some(Step::Lease));
    let acts = land::stop_plan(own, &[], &held_ready(None, "s3cond"));
    assert!(
        !acts
            .iter()
            .any(|act| matches!(act, land::StopAct::Cancel(_))),
        "{acts:?}"
    );
    assert_eq!(
        land::open_carries(&record),
        vec![carry],
        "and the carry is still open"
    );
    assert_eq!(
        land::carry_fate(&batten::fast_forward::Merged::Yes),
        land::CarryFate::Retire
    );
}

// ---- CLOUD-2971: the lap runs in its own worktree at a frozen commit ----

/// A checkout on `work` one commit past a base `origin/main` has moved on from,
/// with an untracked file and an unstaged edit, so a replay that wrote the
/// checkout would show in every field [`checkout_snapshot`] takes.
fn lap_fixture(name: &str) -> (std::path::PathBuf, String) {
    let _ = common::scratch_state_root();
    let dir = common::scratch(name);
    common::init_repo(&dir);
    std::fs::write(dir.join("tracked.txt"), "base\n").expect("write the tracked file");
    common::git_in(&dir, &["add", "tracked.txt"]);
    common::git_in(&dir, &["commit", "-q", "-m", "base"]);
    let base = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    std::fs::write(dir.join("trunk.txt"), "trunk\n").expect("write the trunk file");
    common::git_in(&dir, &["add", "trunk.txt"]);
    common::git_in(&dir, &["commit", "-q", "-m", "trunk"]);
    let trunk = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", &trunk]);
    common::git_in(&dir, &["checkout", "-q", "-B", "work", &base]);
    std::fs::write(dir.join("work.txt"), "work\n").expect("write the work file");
    common::git_in(&dir, &["add", "work.txt"]);
    common::git_in(&dir, &["commit", "-q", "-m", "work"]);
    std::fs::write(dir.join("tracked.txt"), "edited, not committed\n").expect("edit");
    std::fs::write(dir.join("untracked.txt"), "loose\n").expect("write untracked");
    let tip = common::git_in(&dir, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    (dir, tip)
}

/// Every byte §2 compares: HEAD, the branch ref, the index, and each file.
fn checkout_snapshot(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut taken = vec![
        (
            String::from("HEAD"),
            common::git_in(dir, &["rev-parse", "HEAD"]).into_bytes(),
        ),
        (
            String::from("refs/heads/work"),
            common::git_in(dir, &["rev-parse", "refs/heads/work"]).into_bytes(),
        ),
        (
            String::from(".git/index"),
            std::fs::read(dir.join(".git/index")).expect("read the index"),
        ),
    ];
    for file in ["tracked.txt", "work.txt", "untracked.txt", "trunk.txt"] {
        taken.push((
            file.to_owned(),
            std::fs::read(dir.join(file)).unwrap_or_else(|_| b"<absent>".to_vec()),
        ));
    }
    taken
}

/// `init_on_main` with a committer configured, as a replay needs, in process.
fn init_with_committer(dir: &std::path::Path) {
    batten::gitwrite::init_on_main(dir).expect("init in process");
    let config = dir.join(".git/config");
    let mut text = std::fs::read_to_string(&config).expect("read the config");
    text.push_str("[user]\n\tname = lap\n\temail = lap@localhost\n");
    std::fs::write(&config, text).expect("write the committer");
}

/// Write `files` under `dir` and commit exactly them on `HEAD`, in process,
/// answering the new commit: the relink cases' fixture spawns no git, so each
/// stays inside the trophy's 10 ms (CLOUD-3126).
fn commit_files(dir: &std::path::Path, files: &[(&str, &str)], message: &str) -> String {
    for (path, text) in files {
        std::fs::write(dir.join(path), text).expect("write a fixture file");
    }
    let paths: Vec<String> = files.iter().map(|(path, _)| (*path).to_owned()).collect();
    batten::gitwrite::commit_paths(dir, &paths, message).expect("commit in process");
    batten::git::head_commit(dir).expect("the new head")
}

/// [`lap_fixture`]'s shape, in process: `main` at a work commit on `base`, and
/// `origin/main` at a trunk commit on the same base. Answers the checkout, the
/// work tip and the trunk.
fn quick_lap_fixture(name: &str) -> (std::path::PathBuf, String, String) {
    let _ = common::scratch_state_root();
    let dir = common::scratch(name);
    init_with_committer(&dir);
    let base = commit_files(&dir, &[("tracked.txt", "base\n")], "base");
    let trunk = commit_files(
        &dir,
        &[("tracked.txt", "base\n"), ("trunk.txt", "trunk\n")],
        "trunk",
    );
    batten::gitwrite::set_ref(&dir, "refs/remotes/origin/main", &trunk).expect("origin/main");
    batten::gitwrite::set_ref(&dir, "refs/heads/main", &base).expect("main back at base");
    let tip = commit_files(
        &dir,
        &[("tracked.txt", "base\n"), ("work.txt", "work\n")],
        "work",
    );
    (dir, tip, trunk)
}

/// A LAP TREE PROVISIONED TWICE IN ONE PROCESS STILL OPENS (CLOUD-2904, filed
/// as CLOUD-3126). The entry push provisions the tree at the local head to
/// publish from it, then lap 1 provisions it again at the head the push
/// produced: a `RUNNING` tree, so it is removed and relinked at the same path.
/// The replay's first question of it — is it shallow — answered "is not a git
/// repository" on every lap that followed an entry push.
///
/// Fails by: the second provision leaving a tree the replay cannot open.
#[test]
fn a_tree_provisioned_again_at_another_commit_still_opens() {
    let (dir, tip, trunk) = quick_lap_fixture("land-lap-tree-twice");
    let (first, _) = batten::lap_tree::provision(&dir, &tip).expect("provision at the tip");
    assert!(
        batten::git::shallow(&first.dir).is_ok(),
        "the first provision opens"
    );
    let (second, _) =
        batten::lap_tree::provision(&dir, &trunk).expect("provision again at another commit");
    assert_eq!(second.dir, first.dir, "the same tree, relinked");
    let opened = batten::git::shallow(&second.dir);
    assert!(
        matches!(opened, Ok(false)),
        "the relinked tree opens as a complete clone: {opened:?}"
    );
    assert_eq!(
        batten::git::head_commit(&second.dir).expect("its head reads"),
        trunk,
        "the relinked tree is at the commit asked for"
    );
}

/// THE ENTRY-PUSH SEQUENCE, AS TRACED (CLOUD-2904, filed as CLOUD-3126): the
/// entry push provisions the tree at the local head and REPLAYS inside it
/// (`land::publish_at_entry` advances and replays onto the remote's tip before
/// pushing), then lap 1 provisions it again at the head that replay produced
/// and the replay's first question — is the tree shallow — is asked of it.
/// The single-reprovision case above does nothing inside the first tree, so it
/// never reached the state every lap after an entry push failed in.
///
/// Fails by: the tree lap 1 relinks after an in-tree replay not opening.
#[test]
fn a_tree_relinked_after_a_replay_inside_it_still_opens() {
    let (dir, tip, _) = quick_lap_fixture("land-lap-tree-entry-push");
    let (first, _) = batten::lap_tree::provision(&dir, &tip).expect("provision at the tip");
    let replayed = land::replay_onto(&first.dir, "refs/remotes/origin/main", "main", &[])
        .expect("replay inside the tree, as the entry push does");
    assert!(
        matches!(replayed, land::Replay::Replayed { .. }),
        "{replayed:?}"
    );
    let pushed = batten::git::head_commit(&first.dir).expect("the replayed head");
    let (lap, _) =
        batten::lap_tree::provision(&dir, &pushed).expect("lap 1 provisions at the pushed head");
    let opened = batten::git::shallow(&lap.dir);
    assert!(
        matches!(opened, Ok(false)),
        "lap 1's tree opens as a complete clone: {opened:?}"
    );
}

/// THE ENTRY PUSH THROUGH THE LEASE, THEN LAP 1 (CLOUD-3126): `land` takes the
/// early tree with its lock, provisions it again for the entry push and runs
/// `land::publish_at_entry` in it — a push the remote's sibling commit refuses,
/// the fetch that advances the tracking ref, the replay and the push that
/// lands — then lap 1 provisions the tree again at the pushed head over its
/// `RUNNING` marker, and `the_lap_tree` drops the early guard on return. The
/// remote is a local repository the lease answers in process (CLOUD-2993).
///
/// Fails by: the early guard removing lap 1's relinked tree, which then answers
/// "is not a git repository" (the `still_ours` check, `b69113b17`).
#[test]
fn a_tree_relinked_after_the_entry_push_still_opens() {
    batten::lease::supply_local_writes(batten::lease::LocalWrites {
        write_objects: batten::gitwrite::write_objects,
        compare_and_swap_ref: batten::gitwrite::compare_and_swap_ref,
    });
    let _ = common::scratch_state_root();
    let top = common::scratch("land-lap-tree-after-entry");
    let remote = top.join("remote");
    let work = top.join("work");
    std::fs::create_dir_all(&remote).expect("the remote's directory");
    std::fs::create_dir_all(&work).expect("the clone's directory");
    init_with_committer(&remote);
    let c0 = commit_files(&remote, &[("base.txt", "c0\n")], "C0");
    let url = remote.display().to_string();
    init_with_committer(&work);
    let fetched = batten::lease::fetch(&url, &work, "refs/heads/main").expect("clone C0");
    batten::gitwrite::write_objects(&work, &fetched.objects).expect("C0's objects");
    batten::gitwrite::set_ref(&work, "refs/heads/main", &c0).expect("main at C0");
    let local = commit_files(&work, &[("base.txt", "c0\n"), ("c1.txt", "c1\n")], "C1");
    commit_files(
        &remote,
        &[("base.txt", "c0\n"), ("sibling.txt", "sibling\n")],
        "sibling",
    );
    // THE EARLY TREE `land` TAKES WITH ITS LOCK (CLOUD-3105), guarded until
    // lap 1 has provisioned its own.
    let (early, _) = batten::lap_tree::provision(&work, &local).expect("the early tree");
    let early = batten::lap_tree::Abandon::new(early);
    let (entry, _) = batten::lap_tree::provision(&work, &local).expect("the entry's tree");
    let published = land::publish_at_entry(&entry.dir, &url, "main").expect("the entry push");
    let land::EntryPublish::Pushed(pushed) = published else {
        panic!("the entry push answered {published:?}");
    };
    assert_ne!(pushed, local, "the push replayed onto the sibling");
    let (lap, _) =
        batten::lap_tree::provision(&work, &pushed).expect("lap 1 provisions at the pushed head");
    let lap = batten::lap_tree::Abandon::new(lap);
    drop(early);
    let lap = lap.tree().clone();
    assert_eq!(lap.dir, entry.dir, "the same tree, relinked");
    let opened = batten::git::shallow(&lap.dir);
    assert!(
        matches!(opened, Ok(false)),
        "lap 1's tree opens as a complete clone: {opened:?}"
    );
    assert_eq!(
        batten::git::head_commit(&lap.dir).expect("its head reads"),
        pushed,
        "lap 1's tree is at the pushed head"
    );
}

/// Fails by: a replay or a gate that writes the checkout, or a red or killed
/// lap whose worktree the checkout still sees (CLOUD-2971).
#[test]
fn a_red_or_killed_lap_leaves_the_checkout_byte_identical() {
    let (dir, tip) = lap_fixture("land-lap-tree-identical");
    let before = checkout_snapshot(&dir);
    // RED: the replay onto the moved trunk, then a refusing gate.
    {
        let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
        let abandon = batten::lap_tree::Abandon::new(tree);
        let at = &abandon.tree().dir;
        let replayed =
            land::replay_onto(at, "refs/remotes/origin/main", "work", &[]).expect("replay");
        assert!(
            matches!(replayed, land::Replay::Replayed { .. }),
            "{replayed:?}"
        );
        let red = vec![
            String::from("sh"),
            String::from("-c"),
            String::from("exit 1"),
        ];
        let verified = land::verify(
            at,
            "work",
            &red,
            &[],
            &[],
            &batten::exec::Boundary::Group,
            None,
        )
        .expect("gate");
        assert!(
            matches!(verified, land::Verified::Refused { .. }),
            "{verified:?}"
        );
    }
    assert_eq!(
        checkout_snapshot(&dir),
        before,
        "a red lap left the checkout as it was"
    );
    // KILLED: the guard never runs.
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    land::replay_onto(&tree.dir, "refs/remotes/origin/main", "work", &[]).expect("replay");
    std::mem::forget(batten::lap_tree::Abandon::new(tree));
    assert_eq!(
        checkout_snapshot(&dir),
        before,
        "a killed lap left the checkout as it was"
    );
}

/// Fails by: the gate run from the checkout, at any commit but the frozen
/// one, or building into the worktree a removal would delete (CLOUD-2971).
#[test]
fn a_lap_runs_its_gate_in_the_worktree_at_the_frozen_commit() {
    let (dir, tip) = lap_fixture("land-lap-tree-gate");
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    let abandon = batten::lap_tree::Abandon::new(tree);
    let at = abandon.tree().dir.clone();
    land::replay_onto(&at, "refs/remotes/origin/main", "work", &[]).expect("replay");
    let frozen = common::git_in(&at, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let out = dir.with_extension("gate-saw");
    let gate = vec![
        String::from("sh"),
        String::from("-c"),
        format!(
            "{{ pwd -P; git rev-parse HEAD; echo \"$CARGO_TARGET_DIR\"; echo \"$BATTEN_LAP_BRANCH\"; }} > {}",
            out.display()
        ),
    ];
    let verified = land::verify(
        &at,
        "work",
        &gate,
        &[],
        &[],
        &batten::exec::Boundary::Group,
        None,
    )
    .expect("gate");
    assert!(matches!(verified, land::Verified::Clean(_)), "{verified:?}");
    let saw = std::fs::read_to_string(&out).expect("the gate wrote what it saw");
    let lines: Vec<&str> = saw.lines().collect();
    assert_eq!(
        std::path::Path::new(lines[0]),
        at.canonicalize().expect("canonical").as_path()
    );
    assert_eq!(lines[1], frozen);
    assert_ne!(
        frozen, tip,
        "the frozen commit is the replay onto the moved trunk"
    );
    let owner = dir.canonicalize().expect("canonical");
    assert_eq!(
        std::path::Path::new(lines[2]),
        batten::lap_tree::lap_target(&owner)
    );
    // THE TARGET IS THE OWNER'S OWN `target/` (CLOUD-2904): one cache per
    // workspace. The hazard the old out-of-checkout target guarded against,
    // fixtures discovering the owner's `.git`, is closed where it lives: the
    // suites' scratch (`BATTEN_TEST_TMPDIR`) is outside every checkout.
    assert!(
        !batten::lap_tree::lap_scratch(&owner).starts_with(&owner),
        "a lap's fixture scratch inside the checkout lets its cases discover it"
    );
    assert_eq!(lines[3], "work");
}

/// Fails by: an edit or a commit in the checkout mid-lap reaching the frozen
/// worktree (CLOUD-2971).
#[test]
fn a_write_into_the_checkout_mid_lap_reaches_no_stage_and_voids_nothing() {
    let (dir, tip) = lap_fixture("land-lap-tree-write");
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    let abandon = batten::lap_tree::Abandon::new(tree);
    let at = abandon.tree().dir.clone();
    let gate = vec![
        String::from("sh"),
        String::from("-c"),
        format!(
            "echo moved > {checkout}/work.txt && git -C {checkout} -c core.hooksPath=/dev/null commit -qam moved && test \"$(cat work.txt)\" = work",
            checkout = dir.display()
        ),
    ];
    let verified = land::verify(
        &at,
        "work",
        &gate,
        &[],
        &[],
        &batten::exec::Boundary::Group,
        None,
    )
    .expect("gate");
    assert!(
        matches!(verified, land::Verified::Clean(ref sha) if *sha == tip),
        "{verified:?}"
    );
}

/// Fails by: a dirty checkout refusing the lap's tree, or its edit reaching it.
#[test]
fn a_dirty_checkout_does_not_stop_a_lap() {
    let (dir, tip) = lap_fixture("land-lap-tree-dirty");
    assert!(
        !common::git_in(&dir, &["status", "--porcelain"])
            .trim()
            .is_empty()
    );
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("a dirty checkout provisions");
    assert_eq!(
        std::fs::read_to_string(tree.dir.join("tracked.txt")).expect("read"),
        "base\n"
    );
    assert!(!tree.dir.join("untracked.txt").exists());
}

/// Fails by: the lap's record kept in the worktree, so the checkout's own read
/// of the same commit misses it and a removal deletes it (CLOUD-2971).
#[test]
fn a_receipt_minted_in_the_lap_tree_hits_in_the_checkout() {
    let (dir, tip) = lap_fixture("land-lap-tree-receipt");
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    let abandon = batten::lap_tree::Abandon::new(tree);
    let at = abandon.tree().dir.clone();
    let green = vec![String::from("true")];
    land::verify(
        &at,
        "work",
        &green,
        &[],
        &[],
        &batten::exec::Boundary::Group,
        None,
    )
    .expect("gate");
    assert_eq!(
        batten::git::store_git_dir(&at).expect("resolve"),
        batten::git::git_dir(&dir).expect("git dir")
    );
    drop(abandon);
    assert_eq!(
        land::last_verified(&dir, "work").as_deref(),
        Some(tip.as_str())
    );
}

/// Fails by: a killed lap's admin entry or directory left for the next lap to
/// trip on, or the next lap linked at the killed lap's commit (CLOUD-2971).
#[test]
fn the_next_lap_prunes_a_killed_laps_worktree_and_links_its_own() {
    let (dir, tip) = lap_fixture("land-lap-tree-killed");
    let base = common::git_in(&dir, &["rev-parse", "HEAD~1"])
        .trim()
        .to_owned();
    let (killed, _) = batten::lap_tree::provision(&dir, &base).expect("provision");
    // The kill: the directory is gone, the admin entry is not.
    std::fs::remove_dir_all(&killed.dir).expect("the kill");
    assert!(killed.admin().exists());
    let (next, provisioned) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    assert_eq!(provisioned, batten::lap_tree::Provisioned::Linked);
    assert_eq!(
        common::git_in(&next.dir, &["rev-parse", "HEAD"]).trim(),
        tip
    );
    let marker = next.marker().expect("a marker");
    assert_eq!(
        (marker.state.as_str(), marker.commit.as_str()),
        ("running", tip.as_str())
    );
}

/// Fails by: a lap that did not retire leaving a reusable worktree, or a
/// retired one not marked green (CLOUD-2971).
#[test]
fn the_marker_is_green_only_after_a_confirmed_retirement() {
    let (dir, tip) = lap_fixture("land-lap-tree-green");
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    let kept = tree.clone();
    drop(batten::lap_tree::Abandon::new(tree));
    assert!(
        !kept.dir.exists() && kept.marker().is_none(),
        "an exit that is not a retirement abandons"
    );
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    let kept = tree.clone();
    let retired = batten::lap_tree::Abandon::new(tree);
    retired.green(&tip).expect("green");
    drop(retired);
    assert_eq!(kept.marker().expect("a marker").state, "green");
    assert!(kept.dir.exists());
}

/// Fails by: a green lap's worktree relinked, rewriting files whose content
/// did not change and so cargo's fingerprints (CLOUD-2971).
#[test]
fn a_green_laps_worktree_is_reused_and_keeps_unchanged_mtimes() {
    let (dir, tip) = lap_fixture("land-lap-tree-reuse");
    let base = common::git_in(&dir, &["rev-parse", "HEAD~1"])
        .trim()
        .to_owned();
    let (tree, _) = batten::lap_tree::provision(&dir, &base).expect("provision");
    let mtime = |tree: &batten::lap_tree::LapTree| {
        std::fs::metadata(tree.dir.join("tracked.txt"))
            .and_then(|meta| meta.modified())
            .expect("mtime")
    };
    // BACKDATED rather than slept past: a rewrite on reuse stamps now, which
    // can never equal this.
    let before = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1);
    std::fs::File::options()
        .write(true)
        .open(tree.dir.join("tracked.txt"))
        .and_then(|file| file.set_modified(before))
        .expect("backdate");
    assert_eq!(mtime(&tree), before);
    batten::lap_tree::Abandon::new(tree)
        .green(&base)
        .expect("green");
    let (tree, provisioned) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    assert_eq!(provisioned, batten::lap_tree::Provisioned::Reused);
    assert_eq!(mtime(&tree), before);
    assert!(tree.dir.join("work.txt").is_file());
}

/// Fails by: a green worktree with an edit in it reused, so the lap judges a
/// tree no commit holds (CLOUD-2971).
#[test]
fn a_dirty_green_worktree_is_removed_and_relinked() {
    let (dir, tip) = lap_fixture("land-lap-tree-dirty-green");
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    let at = tree.dir.clone();
    batten::lap_tree::Abandon::new(tree)
        .green(&tip)
        .expect("green");
    std::fs::write(at.join("tracked.txt"), "left behind\n").expect("dirty it");
    let (tree, provisioned) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    assert_eq!(provisioned, batten::lap_tree::Provisioned::Linked);
    assert_eq!(
        std::fs::read_to_string(tree.dir.join("tracked.txt")).expect("read"),
        "base\n"
    );
}

/// `batten land head-is` with the workflow's two inputs, from a scratch dir.
fn head_is(body: &str, head: &str) -> (i32, String) {
    let dir = common::scratch_repo("head-is");
    let output = common::batten()
        .args(["land", "head-is"])
        .env("COMMENT_BODY", body)
        .env("HEAD_SHA", head)
        .env("PR_NUMBER", "7")
        .current_dir(&dir)
        .output()
        .expect("run batten land head-is");
    (
        output.status.code().expect("exit code"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// **A HEAD THAT MOVED AFTER GREEN IS NOT FAST-FORWARDED** (CLOUD-2970 part 12).
///
/// The workflow calls this verb after reading the pull request's head; any
/// non-zero exit fails the job before a check is read or a push made. Exit `1`
/// cannot pass this by accident: a moved head must answer `2`, an equal one `0`.
#[test]
fn a_head_moved_after_green_is_not_fast_forwarded() {
    let graded = "0123456789abcdef0123456789abcdef01234567";
    let moved = "fedcba9876543210fedcba9876543210fedcba98";
    let body = format!("/fast-forward {graded}");

    let (code, line) = head_is(&body, moved);
    assert_eq!(
        code,
        ExitCode::Violation as i32,
        "a moved head is refused: {line}"
    );
    assert!(
        line.contains(graded) && line.contains(moved) && line.contains("#7"),
        "{line}"
    );

    assert_eq!(
        head_is(&body, graded).0,
        ExitCode::Success as i32,
        "the graded head passes"
    );
    assert_eq!(
        head_is("/fast-forward", graded).0,
        ExitCode::Violation as i32,
        "a body naming none"
    );
    assert_eq!(
        head_is(&body, "").0,
        ExitCode::Internal as i32,
        "an unread head"
    );
}

/// The lap record under `clone`'s git dir: the one file holding a line that
/// starts `wait singleton`, which a lap writes before its first phase.
fn lap_record_file(clone: &std::path::Path) -> Option<std::path::PathBuf> {
    fn walk(path: &std::path::Path) -> Option<std::path::PathBuf> {
        let Ok(entries) = std::fs::read_dir(path) else {
            let text = std::fs::read_to_string(path).ok()?;
            return text
                .lines()
                .any(|line| line.starts_with("wait singleton"))
                .then(|| path.to_path_buf());
        };
        entries.flatten().find_map(|entry| walk(&entry.path()))
    }
    walk(&clone.join(".git"))
}

/// How many lines of the lap record start `phase <phase> `.
fn phase_lines(record: &std::path::Path, phase: &str) -> usize {
    let prefix = format!("phase {phase} ");
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with(&prefix))
        .count()
}

/// `batten land lap` over `clone`'s `file://` origin, one lap, the gate
/// passing and the forge answering from `forge`, its output piped.
///
/// THE GATE RUNS ONE STEP, as every real gate does: a lap that counted
/// nothing reads as unread against a re-lap's ceiling (`Counts::sum`), and
/// stops there for a reason no kill caused.
fn file_lap(clone: &std::path::Path, forge: &std::path::Path) -> common::Batten {
    let gate = clone.join(".git").join("gate.sh");
    std::fs::write(
        &gate,
        format!(
            "#!/bin/sh\nexec {} step run probe -- true\n",
            common::batten_exe()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut lap = common::batten();
    lap.args(["land", "lap", "refs/heads/main"])
        .env("LAND_VERIFY", &gate)
        .env("LAND_WORKFLOW", "fast-forward.yml")
        .env("GH_REPO", "acme/widgets")
        .env("BATTEN_REST_FIXTURE", forge)
        .env_remove("LAND_ENTRY_GATES")
        .current_dir(clone);
    lap
}

/// **A LAP KILLED AT EACH PHASE RESUMES, REDOING THAT PHASE** (CLOUD-2970
/// part 1). Over a `file://` origin and a fixture forge with no pull request,
/// a lap reaches `lease`, `push` and `ready`. For each, the lap is killed with
/// `SIGKILL` the moment its `phase <name>` line lands, and the next lap enters
/// that phase again: nothing the killed lap held stops it short.
///
/// `wait` and `fast-forward` are reached only over an open pull request, which
/// this fixture does not serve; their kill cases are the CI-wait and
/// fast-forward-poll cases in `land_forge_reads.rs`.
///
/// Fails by: a lease the killed lap held refusing the next lap before its
/// push, or a phase entered with no line naming it.
#[test]
fn a_lap_killed_at_each_phase_resumes_redoing_only_that_phase() {
    use std::io::BufRead as _;
    if !cfg!(target_os = "linux") {
        return;
    }
    for phase in ["lease", "push", "ready"] {
        let dir = common::scratch(&format!("land-lap-killed-{phase}"));
        let origin = common::feature_origin(&dir);
        let clone = common::feature_clone(&dir, &origin, "clone", false);
        // AN AUTHORITY THAT LOADS: a re-lap's ceiling with none reads unread
        // (`lap_ceiling`), and stops for a reason no kill caused.
        common::write(&clone, "batten.toml", "version = 1\n");
        common::git_in(&clone, &["add", "batten.toml"]);
        common::git_in(&clone, &["commit", "-qm", "an authority"]);
        let forge = dir.join("forge");
        std::fs::create_dir_all(&forge).unwrap();
        std::fs::write(
            forge.join("resp.last"),
            "HTTP/2 200\ncontent-type: application/json\n\n[]\n",
        )
        .unwrap();
        let mut child = file_lap(&clone, &forge)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn the lap");
        let mut said = std::io::BufReader::new(child.stdout.take().expect("stdout")).lines();
        assert!(
            said.by_ref()
                .map_while(Result::ok)
                .any(|line| line.starts_with("land: lap 1")),
            "{phase}: the lap never opened"
        );
        // THE PIPE IS DRAINED WHILE THE CASE WAITS (9 Dec): unread, a lap that
        // printed past the pipe's buffer blocked on its own write before it
        // reached the phase, and the case waited forever on the record.
        let drained = std::thread::spawn(move || said.for_each(drop));
        let record = lap_record_file(&clone).expect("the lap record");
        await_line(&record, &format!("phase {phase} "), &mut child);
        child.kill().expect("SIGKILL the lap");
        let _ = child.wait();
        let _ = drained.join();
        assert_eq!(phase_lines(&record, phase), 1, "{phase}: killed in it");
        let again = file_lap(&clone, &forge)
            .streamed_output()
            .expect("run the next lap");
        assert_eq!(
            phase_lines(&record, phase),
            2,
            "{phase}: the next lap enters it again\n{}\n{}",
            common::stdout(&again),
            common::stderr(&again)
        );
    }
}

#[cfg(target_os = "linux")]
/// Wait, on inotify and never a clock, until `record` holds a line starting
/// `prefix`; a `child` that exits first fails the case.
fn await_line(record: &std::path::Path, prefix: &str, child: &mut std::process::Child) {
    use rustix::fs::inotify;
    let watch = inotify::init(inotify::CreateFlags::CLOEXEC).expect("inotify");
    inotify::add_watch(&watch, record, inotify::WatchFlags::MODIFY).expect("watch the record");
    let mut events = [0_u8; 4096];
    loop {
        let text = std::fs::read_to_string(record).unwrap_or_default();
        if text.lines().any(|line| line.starts_with(prefix)) {
            return;
        }
        assert!(
            child.try_wait().ok().flatten().is_none(),
            "the lap ended before `{prefix}`: {text}"
        );
        let mut fds = [rustix::event::PollFd::new(
            &watch,
            rustix::event::PollFlags::IN,
        )];
        let _ = rustix::event::poll(&mut fds, None);
        let _ = rustix::io::read(&watch, &mut events);
    }
}

/// **A LAP KILLED IN THE DISK WAIT RESUMES AT ITS ENTRY** (CLOUD-2970 part
/// 9). Below a `[prune]` band no volume can meet, with the build tree held by
/// another collector, `land verify` waits on that holder; it is killed with
/// `SIGKILL` there, and the next start writes the same `wait disk` entry and
/// waits on the same holder, which kept its lock throughout.
///
/// Fails by: a disk wait with no entry line, or a killed waiter that took or
/// broke the collector's lock.
#[test]
fn a_lap_killed_in_the_disk_wait_resumes_at_its_entry() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = common::scratch("land-disk-wait");
    let origin = common::feature_origin(&dir);
    let clone = common::feature_clone(&dir, &origin, "clone", false);
    common::write(
        &clone,
        "batten.toml",
        "version = 1\n\n[prune]\nroot = \".\"\nmin_free_mb = 1000000000000\nmax_free_mb = 2000000000000\n",
    );
    common::git_in(&clone, &["add", "batten.toml"]);
    common::git_in(&clone, &["commit", "-qm", "a band no volume meets"]);
    let tree = clone.join("target");
    std::fs::create_dir_all(&tree).unwrap();
    let held = std::fs::File::open(&tree).expect("open the tree");
    held.try_lock().expect("hold it as another collector would");
    for round in 1..=2 {
        let mut child = common::batten()
            .args(["land", "verify"])
            .env("LAND_VERIFY", "/bin/true")
            .current_dir(&clone)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn land verify");
        await_entry(&clone, "wait disk", round, &mut child);
        child.kill().expect("SIGKILL the waiter");
        let _ = child.wait();
        assert_eq!(
            lap_record_entries(&clone, "wait disk"),
            round,
            "round {round}"
        );
        assert!(
            std::fs::File::open(&tree).unwrap().try_lock().is_err(),
            "round {round}: the collector still holds its tree"
        );
    }
    drop(held);
}

/// How many lines under `clone`'s git dir start with `prefix`.
fn lap_record_entries(clone: &std::path::Path, prefix: &str) -> usize {
    fn walk(path: &std::path::Path, prefix: &str) -> usize {
        let Ok(entries) = std::fs::read_dir(path) else {
            return std::fs::read_to_string(path).map_or(0, |text| {
                text.lines().filter(|line| line.starts_with(prefix)).count()
            });
        };
        entries
            .flatten()
            .map(|entry| walk(&entry.path(), prefix))
            .sum()
    }
    walk(&clone.join(".git"), prefix)
}

#[cfg(target_os = "linux")]
/// Wait, on inotify over every directory under `clone`'s git dir and never a
/// clock, until `count` lines there start with `prefix`; a `child` that exits
/// first fails the case.
fn await_entry(
    clone: &std::path::Path,
    prefix: &str,
    count: usize,
    child: &mut std::process::Child,
) {
    use rustix::fs::inotify;
    fn dirs(path: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(path) {
            out.push(path.to_path_buf());
            for entry in entries.flatten() {
                dirs(&entry.path(), out);
            }
        }
    }
    let watch = inotify::init(inotify::CreateFlags::CLOEXEC).expect("inotify");
    let mut watched = std::collections::BTreeSet::new();
    let mut events = [0_u8; 4096];
    loop {
        let mut found = Vec::new();
        dirs(&clone.join(".git"), &mut found);
        for dir in found {
            if watched.insert(dir.clone()) {
                let _ = inotify::add_watch(
                    &watch,
                    &dir,
                    inotify::WatchFlags::CREATE | inotify::WatchFlags::MODIFY,
                );
            }
        }
        if lap_record_entries(clone, prefix) >= count {
            return;
        }
        assert!(
            child.try_wait().ok().flatten().is_none(),
            "the process ended before `{prefix}` #{count}"
        );
        let mut fds = [rustix::event::PollFd::new(
            &watch,
            rustix::event::PollFlags::IN,
        )];
        let _ = rustix::event::poll(&mut fds, None);
        let _ = rustix::io::read(&watch, &mut events);
    }
}

/// Off Linux there is no inotify; the cases that call this return first.
#[cfg(not(target_os = "linux"))]
fn await_line(_: &std::path::Path, _: &str, _: &mut std::process::Child) {
    unreachable!("a Linux-only case calls this")
}

/// Off Linux there is no inotify; the cases that call this return first.
#[cfg(not(target_os = "linux"))]
fn await_entry(_: &std::path::Path, _: &str, _: usize, _: &mut std::process::Child) {
    unreachable!("a Linux-only case calls this")
}

/// Fails by: the entry sync replaying a trunk replay of the remote branch back
/// onto that branch once a sibling moved it — the trunk's own commits copied
/// onto the stale branch, so the head no longer descends from the trunk — or
/// a caught-up head the push's lease will not admit over the new tip.
#[test]
fn a_trunk_replay_catches_up_a_moved_branch_without_leaving_the_trunk() {
    let (dir, pushed) = lap_fixture("land-trunk-replay-catch-up");
    common::git_in(&dir, &["checkout", "-q", "--", "tracked.txt"]);
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/work", &pushed]);
    let replayed =
        land::replay_onto(&dir, "refs/remotes/origin/main", "work", &[]).expect("trunk replay");
    assert!(
        matches!(replayed, land::Replay::Replayed { .. }),
        "{replayed:?}"
    );
    // A sibling pushes the branch past what the trunk replay started from.
    let sibling = common::git_in(
        &dir,
        &[
            "commit-tree",
            &format!("{pushed}^{{tree}}"),
            "-p",
            &pushed,
            "-m",
            "sibling",
        ],
    )
    .trim()
    .to_owned();
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/work", &sibling]);
    let trunk = common::git_in(&dir, &["rev-parse", "refs/remotes/origin/main"])
        .trim()
        .to_owned();

    let caught = land::catch_up(&dir, "refs/remotes/origin/work", "work").expect("catch up");
    assert!(
        matches!(caught, land::Replay::Replayed { .. }),
        "{caught:?}"
    );
    let head = common::git_in(&dir, &["rev-parse", "refs/heads/work"])
        .trim()
        .to_owned();
    let on =
        |ancestor: &str| common::git_in(&dir, &["merge-base", &head, ancestor]).trim() == ancestor;
    assert!(
        on(&trunk),
        "the caught-up head still descends from the trunk"
    );
    let log = common::git_in(&dir, &["log", "--format=%s", &head]);
    assert!(log.lines().any(|subject| subject == "sibling"), "{log}");
    assert_eq!(
        log.lines().filter(|subject| *subject == "trunk").count(),
        1,
        "the trunk's commit is carried once, not copied: {log}"
    );
    assert!(
        land::admitted(&dir, "work", &sibling, &head),
        "the lease admits the caught-up head over the moved tip"
    );
}
