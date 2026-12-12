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
//!
//! # What these cases prove, one decider each (CLOUD-2904's trophy)
//!
//! Each behaviour is proved by calling the one function that decides it, over
//! the smallest fixture that shows it. A whole lap runs only where the run is
//! the subject.
//!
//! - **The lap's endings and waits** (`land::progress_of`, `land::tap_verdict`,
//!   `land::closes_the_tap`, `land_ready_owes`, `land_push_gate`): every
//!   ending is reachable; an unread or dead-end wait stops where an unanswered
//!   one laps; the landing's stop note stays declared; the ready is refused by a
//!   missing review receipt; a push redrafts a ready PR at another head; checks
//!   still running are named when the lap stops red.
//! - **A live lap holds writes into its own tree and nothing else**:
//!   - which writes the module holds, given a live lap — `lap-tree-held`,
//!     `the_module_holds_only_writes_into_the_live_laps_checkout`;
//!   - where each call acts — `hook::acting_dirs`, `hook::write_sites`,
//!     `every_call_is_placed_in_the_directory_it_acts_in`;
//!   - which checkout a live lap holds — `land_live_at`,
//!     `a_lap_in_its_own_tree_holds_that_tree_and_not_the_checkout`;
//!   - that the hook asks at all — `adjudicate_payload`,
//!     `the_hook_holds_a_write_into_a_live_laps_tree`.
//! - **The entry push and carried steps** (`land_entry_push`, `land::stop_plan`,
//!   `land::open_carries`, `land::carry_fate`):
//!   the landing's own commits reach the remote before any lap verifies; a red
//!   wait cancels nothing, redrafts and hands back the lease; owed steps carry
//!   into the next lease-only stop; an unread merge state runs none.
//! - **The lap tree** (`lap_tree::provision`, `Abandon`, `land::verify`): it
//!   opens when provisioned again at another commit, when an early guard
//!   drops, and after a power loss; it leaves the checkout byte-identical; the
//!   gate runs in it at the frozen commit; checkout writes never reach it; a
//!   dirty checkout does not stop it; its receipt hits in the checkout; a
//!   killed lap's tree is pruned; it is green only after retirement, reused
//!   unchanged when green, relinked when dirtied.
//! - **The fast-forward's head check** (`run_land_head_is`): a head moved after
//!   green is refused.
//! - **A killed lap resumes** (`batten land lap`, PROCESS-BOUNDARY: a `SIGKILL`
//!   lands only on a process): at each phase and in the disk wait, redoing only
//!   what the kill interrupted.
//! - **The trunk replay** (`land::replay_onto`): it catches up a moved branch
//!   without leaving the trunk.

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

/// The verdict a hold refuses under.
const HELD: &str = "path write held";

/// The committed `lap-tree-held` module, loaded once as the hook path loads it.
fn lap_hold_module() -> &'static batten::policy::Bundle {
    static BUNDLE: std::sync::OnceLock<batten::policy::Bundle> = std::sync::OnceLock::new();
    BUNDLE.get_or_init(|| {
        common::scratch_state_root();
        let row: batten::config_model::Rule = serde_json::from_value(serde_json::json!({
            "id": HELD,
            "kind": "policy",
            "scope": "mediated_call",
            "module": "policy/lap-tree-held.rego",
            "severity": "deny",
        }))
        .expect("the row the committed config declares");
        batten::policy::load(
            &common::at_root("."),
            &[row],
            batten::policy::Vocabulary::EMPTY,
            batten::policy::ModuleChecks::SkipOnHotPath,
            None,
        )
        .expect("the module loads")
        .remove(0)
    })
}

/// A Claude Code `PreToolUse` of `tool` with `input`, made from `cwd`.
fn call(cwd: &str, tool: &str, input: &serde_json::Value) -> batten::hook::Envelope {
    batten::hook::decode_value(
        batten::config_model::Harness::ClaudeCode,
        &serde_json::json!({
            "hook_event_name": "PreToolUse",
            "cwd": cwd,
            "tool_name": tool,
            "tool_input": input,
        }),
    )
    .expect("the payload decodes")
}

/// A Bash call of `command` from `cwd`.
fn shell(cwd: &str, command: &str) -> batten::hook::Envelope {
    call(cwd, "Bash", &serde_json::json!({"command": command}))
}

/// Whether the committed module holds `envelope`, given the live lap's root
/// `live` and the call's writes that land in it `held`: the module's own
/// decision, over facts handed in, with no repository.
fn module_holds(
    envelope: &batten::hook::Envelope,
    live: Option<&str>,
    held: Option<&[serde_json::Value]>,
) -> bool {
    let live = live.map(str::to_owned);
    let stop = batten::stop::StopFacts::default();
    let held = held.map(<[_]>::to_vec);
    let facts = batten::hook::Facts::none(&stop).with_land_live(&live, &held);
    let input = batten::hook::module_input(envelope, &facts).expect("the document");
    match batten::policy::deny(lap_hold_module(), &input) {
        batten::facts::Look::Is(violations) => {
            violations.iter().any(|violation| violation.verdict == HELD)
        }
        _ => panic!("the module could not judge:\n{input}"),
    }
}

/// The live lap's checkout every hold case below decides against.
const LAP: Option<&str> = Some("/w/lap");

/// **WHAT THE MODULE HOLDS, GIVEN A LIVE LAP** (CLOUD-2781, CLOUD-2832,
/// 2026-12-05), where the engine PLACED the call's writes: exactly the writes
/// it placed in the lap's checkout, and nothing with no lap live.
#[test]
fn the_module_holds_only_writes_placed_in_the_live_laps_checkout() {
    let write = call(
        "/w/lap",
        "Write",
        &serde_json::json!({"file_path": "/w/lap/x", "content": "x"}),
    );
    assert!(
        module_holds(
            &write,
            LAP,
            Some(&[serde_json::json!({"path": "/w/lap/x"})])
        ),
        "a placed write into the lap's checkout is held"
    );
    assert!(
        module_holds(
            &shell("/w/lap", "git commit -m wip"),
            LAP,
            Some(&[serde_json::json!({"git": "commit"})])
        ),
        "a placed head-moving git program is held"
    );
    assert!(
        !module_holds(
            &shell("/w/lap", "git status"),
            LAP,
            Some(&[serde_json::json!({"git": "status"})])
        ),
        "a placed git program that moves nothing is not"
    );
    assert!(
        !module_holds(&write, LAP, Some(&[])),
        "a write placed in no lap's checkout is admitted"
    );
    assert!(
        !module_holds(
            &write,
            None,
            Some(&[serde_json::json!({"path": "/w/lap/x"})])
        ),
        "with no lap live nothing is held"
    );
}

/// Where no write could be PLACED, the call's own paths decide: a relative
/// write target or an index-moving `git` call is held; a read or an fd
/// duplication never is.
///
/// Measured on #1276 lap 6: `cat a 2>/dev/null` was refused, the raw token read
/// as a relative target.
#[test]
fn an_unplaced_call_is_held_by_its_own_write_targets() {
    for (command, holds) in [
        ("echo x > out.txt", true),
        ("echo x > /w/lap/out.txt", true),
        ("git apply x.patch", true),
        ("cat src/a.rs 2>/dev/null", false),
        ("wc -l < src/a.rs", false),
        ("echo x > /w/other/out.txt", false),
        ("echo x 2>&1", false),
    ] {
        assert_eq!(
            module_holds(&shell("/w/lap", command), LAP, None),
            holds,
            "unplaced `{command}`"
        );
    }
    assert!(
        module_holds(
            &call(
                "/w/lap",
                "Write",
                &serde_json::json!({"file_path": "src/a.rs", "content": "x"})
            ),
            LAP,
            None
        ),
        "an unplaced relative write is held"
    );
}

/// No tracker or forge write is held while a lap runs, direct or mediated.
///
/// Measured on #1276: laps 6 and 10 were two tracker writes racing each other,
/// not a write racing the lap.
#[test]
fn no_tracker_or_forge_write_is_held_while_a_lap_runs() {
    let mediated = |server: &str, method: &str, arguments: &serde_json::Value| {
        format!("batten mcp call {server} {method} '{arguments}'")
    };
    let file = serde_json::json!({"title": "t", "team": "CLOUD"});
    let body =
        serde_json::json!({"owner": "o", "repo": "r", "pullNumber": 1, "body": "Closes CLOUD-1"});
    let read = serde_json::json!({"owner": "o", "repo": "r", "pullNumber": 1});
    for (tool, arguments) in [
        ("mcp__Linear__save_issue", &file),
        ("mcp__github__update_pull_request", &body),
        (
            "mcp__Linear__save_issue",
            &serde_json::json!({"id": "CLOUD-1", "state": "Done"}),
        ),
        (
            "mcp__Linear__save_comment",
            &serde_json::json!({"issueId": "CLOUD-1", "body": "x"}),
        ),
    ] {
        assert!(
            !module_holds(&call("/w/lap", tool, arguments), LAP, None),
            "`{tool}` is admitted while a lap runs"
        );
    }
    for command in [
        mediated("Linear", "save_issue", &file),
        mediated("github", "update_pull_request", &body),
        mediated("github", "pull_request_read", &read),
    ] {
        assert!(
            !module_holds(&shell("/w/lap", &command), LAP, None),
            "`{command}` is admitted as the direct tool is"
        );
    }
}

/// The directories `command`, run from `start`, acts in.
fn acting(start: &str, command: &str) -> Option<Vec<std::path::PathBuf>> {
    batten::hook::acting_dirs(&shell(start, command), std::path::Path::new(start)).map(|dirs| {
        // `..` FOLDED BY NAME: the hook resolves it on disk, and these paths
        // name no disk.
        dirs.iter()
            .map(|dir| {
                let mut folded = std::path::PathBuf::new();
                for part in dir.components() {
                    if part == std::path::Component::ParentDir {
                        folded.pop();
                    } else {
                        folded.push(part);
                    }
                }
                folded
            })
            .collect()
    })
}

/// **EVERY PROGRAM IS PLACED IN THE DIRECTORY IT ACTS IN** (CLOUD-2789,
/// CLOUD-3056): a git directory option, a `cd` (through a variable the same
/// command assigned literally), a non-git program's own directory option, an
/// absolute redirect target and a write tool's target each name where the call
/// writes, and a call acting in several places names each. Where a `cd` cannot
/// be placed — an unassigned variable, one assigned from an expansion or not
/// handed on, a substitution — nothing is placed, so the judging root stands.
///
/// Measured on #1276: with a lap live in A, `git -C <B> commit` run from A was
/// refused while the same commit after `cd <B>` passed.
#[test]
fn every_call_is_placed_in_the_directory_it_acts_in() {
    let (a, b) = (std::path::Path::new("/w/a"), std::path::Path::new("/w/b"));
    for command in [
        "git -C /w/b commit -m wip",
        "cd /w/b && git commit -m wip",
        "git --git-dir=/w/b/.git --work-tree=/w/b commit -m wip",
        "git -C /w -C b commit -m wip",
        "git --git-dir=/w/b/.git commit -m wip",
        "git --git-dir /w/b/.git commit -m wip",
        "git -C ../b commit -m wip",
        "git -C /w/b checkout -b scratch",
        "S=/w/b && cd $S && git commit -qm work",
        "S=/w/b && cd ${S} && git commit -qm work",
        "make -C /w/b && git -C /w/b commit -m wip",
        "make --directory=/w/b",
        "cargo build --manifest-path /w/b/Cargo.toml",
        "cargo --manifest-path=/w/b/Cargo.toml build",
        "mise -C /w/b run build",
        "mise --cd /w/b run build",
        "mise --cd=/w/b run build",
    ] {
        let placed = acting("/w/a", command).unwrap_or_else(|| panic!("`{command}` is placed"));
        assert!(
            !placed.is_empty() && placed.iter().all(|dir| dir.starts_with(b)),
            "`{command}` from A acts in B: {placed:?}"
        );
    }
    // A REDIRECT WRITES WHERE IT POINTS, whatever directory its program runs
    // in: `write_sites` answers which writes land where.
    let sites = batten::hook::write_sites(&shell("/w/a", "echo x > /w/b/out.txt"), a)
        .expect("a redirect is placed");
    assert!(
        !sites.is_empty() && sites.iter().all(|(_, at)| at.starts_with(b)),
        "a redirect from A into B writes B: {sites:?}"
    );
    // AN ASSIGNMENT THAT ALSO REDIRECTS STILL WRITES its target: only a bare
    // assignment is recorded and skipped.
    let assigned = batten::hook::write_sites(&shell("/w/a", "S=1 > /w/b/out.txt"), a)
        .expect("an assignment's redirect is placed");
    assert!(
        assigned.iter().any(|(_, at)| at.starts_with(b)),
        "`S=1 > /w/b/out.txt` writes B: {assigned:?}"
    );
    // A GIT PROGRAM IS REPORTED BY ITS SUBCOMMAND, which is what the module
    // judges as moving the head or the index.
    let committed = batten::hook::write_sites(&shell("/w/a", "git -C /w/b commit -m wip"), a)
        .expect("a git program is placed");
    assert_eq!(
        committed
            .iter()
            .map(|(subject, _)| subject.clone())
            .collect::<Vec<_>>(),
        vec![serde_json::json!({"git": "commit"})],
        "the program's subcommand: {committed:?}"
    );
    let written = batten::hook::acting_dirs(
        &call(
            "/w/a",
            "Write",
            &serde_json::json!({"file_path": "/w/b/src/new.rs", "content": "x"}),
        ),
        a,
    )
    .expect("a write tool is placed");
    assert!(
        written.iter().all(|dir| dir.starts_with(b)),
        "a write tool acts at its target: {written:?}"
    );
    for command in [
        "git -C /w/b add -A && git commit -m wip",
        "git -C /w/b add -A && git -C /w/a commit -m wip",
    ] {
        let placed = acting("/w/a", command).expect("placed");
        assert!(
            placed.iter().any(|dir| dir.starts_with(a))
                && placed.iter().any(|dir| dir.starts_with(b)),
            "`{command}` acts in both: {placed:?}"
        );
    }
    for command in [
        "cd $UNSET_CLOUD_3056 && git commit -qm work",
        "S=$(pwd)/x && cd $S && git commit -qm work",
        "S=/tmp | true; cd $S && git commit -qm work",
        "cd \"$(mktemp -d)\" && git commit -m wip",
    ] {
        assert_eq!(
            acting("/w/a", command),
            None,
            "`{command}` cannot be placed"
        );
    }
}

/// A checkout with a lap tree beside it, both written in process: the lap tree
/// is a linked worktree of the checkout's store whose own git directory carries
/// a `running` marker, which is all [`batten::lap_tree::holds`] reads. Answers
/// the checkout and the lap tree.
fn live_lap_bench(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let _ = common::scratch_state_root();
    let root = common::scratch(name);
    let (owner, lap) = (root.join("owner"), root.join("lap"));
    quick_checkout(&owner);
    let head = batten::git::head_commit(&owner).expect("read HEAD");
    let admin = owner.join(".git/worktrees/lap");
    std::fs::create_dir_all(&admin).expect("the worktree's admin directory");
    std::fs::create_dir_all(&lap).expect("the lap tree");
    for (file, text) in [
        ("HEAD", format!("{head}\n")),
        ("commondir", String::from("../..\n")),
        ("gitdir", format!("{}\n", lap.join(".git").display())),
        (
            batten::git::MARKER,
            format!("running {head} {}\n", owner.display()),
        ),
    ] {
        std::fs::write(admin.join(file), text).expect("an admin file");
    }
    std::fs::write(lap.join(".git"), format!("gitdir: {}\n", admin.display()))
        .expect("the lap tree's link");
    std::fs::write(lap.join("a.txt"), "a\n").expect("the lap tree's file");
    (owner, lap)
}

/// Whether a write of `path`, made from `cwd` inside the gate of the lap whose
/// pid is `ours` (if any), is held: the live-lap facts resolved as the hook
/// resolves them ([`batten::land_live_at`]) and the committed module judging
/// them.
fn write_held(cwd: &std::path::Path, path: &std::path::Path, ours: Option<&str>) -> bool {
    let envelope = call(
        &cwd.to_string_lossy(),
        "Write",
        &serde_json::json!({"file_path": path.to_string_lossy(), "content": "x"}),
    );
    let (live, held) = batten::land_live_at(&envelope, cwd, ours);
    module_holds(&envelope, live.as_deref(), held.as_deref())
}

/// **A LIVE LAP HOLDS ITS OWN TREE AND NOTHING ELSE** (CLOUD-2971, CLOUD-2789,
/// CLOUD-2832): with the checkout's `land` lock held by a live pid, a write into
/// the lap's tree is held from either checkout; a write into the checkout that
/// started it, or into a clone nested inside the lap's directory, is not. A
/// write already made, a call from the holder's own gate, and any call once the
/// lock is released are never held.
///
/// Fails by: the hold keyed on the shared lock alone, so every write and commit
/// in the owner checkout is refused for the whole lap.
#[test]
fn a_lap_in_its_own_tree_holds_that_tree_and_not_the_checkout() {
    let (owner, lap) = live_lap_bench("land-lap-held");
    let nested = lap.join("nested-clone");
    quick_checkout(&nested);
    let git_dir = batten::git::git_dir(&owner).expect("the checkout has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    let into_lap = lap.join("x");
    let answers = (
        write_held(&lap, &into_lap, None),
        write_held(&owner, &into_lap, None),
        write_held(&lap, &owner.join("src/a.rs"), None),
        write_held(&lap, &nested.join("x"), None),
        write_held(&lap, &into_lap, Some(&pid)),
        write_held(&lap, &into_lap, Some("1")),
        {
            let mut after = call(
                &lap.to_string_lossy(),
                "Write",
                &serde_json::json!({"file_path": into_lap.to_string_lossy(), "content": "x"}),
            );
            after.event = batten::config_model::Event::PostTool;
            batten::land_live_at(&after, &lap, None).0.is_some()
        },
    );
    batten::task::singleton_release(&git_dir, "land");
    let released = write_held(&lap, &into_lap, None);
    assert_eq!(
        answers,
        (true, true, false, false, false, true, false),
        "held: into the lap, from the lap and from the checkout; not: into the \
         checkout, into a nested clone, from the holder's own gate; held from \
         another lap's gate; a write already made reads no lap"
    );
    assert!(!released, "nothing is held once the lap has ended");
}

/// **THE HOOK HOLDS A WRITE INTO A LIVE LAP'S TREE, END TO END** (CLOUD-2781):
/// the one case through the whole decision (`batten adjudicate`, in process),
/// where the hook reads liveness only for a call some registered module judges.
/// The deciders' own cases above prove what is held; this proves the hook asks.
///
/// Fails by: the live-lap read skipped where the module IS registered, so no
/// write is ever held.
#[test]
fn the_hook_holds_a_write_into_a_live_laps_tree() {
    let (owner, lap) = live_lap_bench("land-lap-held-hook");
    let module = std::fs::read_to_string(common::at_root("policy/lap-tree-held.rego"))
        .expect("the module is readable");
    std::fs::create_dir_all(lap.join("policy")).expect("the policy directory");
    std::fs::write(lap.join("policy/lap-tree-held.rego"), module).expect("the module");
    std::fs::write(
        lap.join("batten.toml"),
        "version = 1\n\n[[rule]]\nid = \"path write held\"\nkind = \"policy\"\n\
         scope = \"mediated_call\"\nmodule = \"policy/lap-tree-held.rego\"\n\
         severity = \"deny\"\n",
    )
    .expect("the config");
    let git_dir = batten::git::git_dir(&owner).expect("the checkout has a git dir");
    let pid = std::process::id().to_string();
    assert!(matches!(
        batten::task::singleton_acquire(&git_dir, "land", &pid, std::time::Duration::ZERO),
        batten::task::Claim::Taken | batten::task::Claim::Reclaimed(_)
    ));
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "cwd": lap.to_string_lossy(),
        "tool_name": "Write",
        "tool_input": {"file_path": lap.join("x").to_string_lossy(), "content": "x"},
    })
    .to_string();
    let (code, _, err) = common::adjudicate_as(&lap, &["--harness", "exit-code"], &payload);
    batten::task::singleton_release(&git_dir, "land");
    assert_eq!(code, Some(2), "the write is refused: {err}");
    assert!(err.contains(HELD), "under `{HELD}`: {err}");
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
    let (dir, tip, _) = quick_lap_fixture(name);
    (dir, tip)
}

/// Every byte §2 compares: HEAD, the branch ref, the index, and each file.
fn checkout_snapshot(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut taken = vec![
        (
            String::from("HEAD"),
            batten::git::head_commit(dir)
                .expect("read HEAD")
                .into_bytes(),
        ),
        (
            String::from("refs/heads/work"),
            batten::git::resolve_ref(dir, "refs/heads/work")
                .expect("read the branch")
                .unwrap_or_default()
                .into_bytes(),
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

/// The lap fixture, in process (CLOUD-2904's trophy): `work` checked out at a
/// work commit on `base`, `origin/main` at a trunk commit on the same base, a
/// tracked file edited and an untracked one. Answers the checkout, the work tip
/// and the trunk.
fn quick_lap_fixture(name: &str) -> (std::path::PathBuf, String, String) {
    let _ = common::scratch_state_root();
    let dir = common::scratch(name);
    if let Some(template) = lap_fixture_template() {
        common::copy_tree(template, &dir);
    } else {
        write_lap_fixture(&dir);
    }
    // THE FIXTURE'S REFS ARE LOOSE FILES IT WROTE ITSELF: read as text, not
    // through an open, which cost more than the copy.
    let read = |reference: &str| {
        std::fs::read_to_string(dir.join(".git").join(reference))
            .expect("the ref exists")
            .trim()
            .to_owned()
    };
    let (tip, trunk) = (read("refs/heads/work"), read("refs/remotes/origin/main"));
    (dir, tip, trunk)
}

/// The lap fixture's shape, versioned: a change to [`write_lap_fixture`] bumps
/// it, so no case copies a template an older shape published.
const LAP_FIXTURE: &str = "lap-fixture-v1";

/// The lap fixture, built once per target directory and copied into each case
/// (CLOUD-2904's trophy): building it is three commits and four objects through
/// gix, 73% of a one-provision case's instructions; copying it is a dozen small
/// files. Published by rename from a per-process staging directory, as
/// `common::git_init_template` is; `None` where this process could not
/// establish it, so the case builds its own.
fn lap_fixture_template() -> Option<&'static std::path::Path> {
    static TEMPLATE: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            // BESIDE THE POLICY CACHE, NOT IN THE RUN SCRATCH: `target_tmp` is
            // this process's own directory, so a template there was rebuilt by
            // every case, and the run reaper collects whatever else sits in
            // the scratch parent.
            let root = common::scratch_parent()
                .parent()
                .map(std::path::Path::to_path_buf)?;
            let published = root.join(LAP_FIXTURE);
            if !common::is_template(&published.join(".git")) {
                let staging = root.join(format!("{LAP_FIXTURE}.staging-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&staging);
                write_lap_fixture(&staging);
                // A LOST RACE LEAVES THE WINNER'S COPY; any other failure leaves
                // none, and the check below answers which.
                let _ = std::fs::rename(&staging, &published);
                let _ = std::fs::remove_dir_all(&staging);
            }
            // A READ IS A USE THE DISK COLLECTOR CANNOT SEE: date it as used now
            // (`common`'s `mark_in_use`, #1276).
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .open(published.join(".git/HEAD"))
                .and_then(|head| head.set_modified(std::time::SystemTime::now()));
            common::is_template(&published.join(".git")).then_some(published)
        })
        .as_deref()
}

/// Write the lap fixture into `dir`: `work` checked out at a work commit on
/// `base`, `origin/main` at a trunk commit on the same base, a tracked file
/// edited and an untracked one.
fn write_lap_fixture(dir: &std::path::Path) {
    // A HAND-WRITTEN `.git` AND ONE HANDLE: `gix::init` and a reopen per commit
    // were 6 of a case's 8 ms (CLOUD-2904's trophy).
    let git = dir.join(".git");
    for sub in ["objects", "refs/heads", "refs/remotes/origin"] {
        std::fs::create_dir_all(git.join(sub)).expect("the git directory");
    }
    std::fs::write(git.join("HEAD"), "ref: refs/heads/work\n").expect("HEAD on work");
    std::fs::write(
        git.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\
         [user]\n\tname = lap\n\temail = lap@localhost\n",
    )
    .expect("the config, with a committer as a replay needs");
    let repo = gix::open(dir).expect("open the fixture");
    let blob = |text: &str| repo.write_blob(text).expect("a blob").detach();
    let tree = |files: &[(&str, gix::ObjectId)]| {
        let entries = files
            .iter()
            .map(|(path, id)| gix::objs::tree::Entry {
                mode: gix::objs::tree::EntryKind::Blob.into(),
                filename: (*path).into(),
                oid: *id,
            })
            .collect();
        repo.write_object(gix::objs::Tree { entries })
            .expect("a tree")
            .detach()
    };
    let commit =
        |reference: &str, message: &str, at: gix::ObjectId, parents: Vec<gix::ObjectId>| {
            repo.commit(reference, message, at, parents)
                .expect("a commit")
                .detach()
        };
    let tracked = blob("base\n");
    let base_tree = tree(&[("tracked.txt", tracked)]);
    let base = commit("refs/heads/work", "base", base_tree, Vec::new());
    let trunk_tree = tree(&[("tracked.txt", tracked), ("trunk.txt", blob("trunk\n"))]);
    let trunk = commit("refs/remotes/origin/main", "trunk", trunk_tree, vec![base]);
    let work_tree = tree(&[("tracked.txt", tracked), ("work.txt", blob("work\n"))]);
    let tip = commit("refs/heads/work", "work", work_tree, vec![base]);
    repo.index_from_tree(&work_tree)
        .expect("the index")
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .expect("write the index");
    std::fs::write(dir.join("work.txt"), "work\n").expect("the work file");
    std::fs::write(dir.join("tracked.txt"), "edited, not committed\n").expect("edit");
    std::fs::write(dir.join("untracked.txt"), "loose\n").expect("write untracked");
    let _ = (tip, trunk);
}

/// The lap fixture's base commit: the work tip's parent.
fn base_of(dir: &std::path::Path) -> String {
    gix::open(dir)
        .expect("open the fixture")
        .rev_parse_single("HEAD~1")
        .expect("the base")
        .to_string()
}

/// A checkout of its own at `dir`, written in process: one commit holding
/// `a.txt` on `main`, checked out. What the hold cases need of a repository
/// beside or inside the lap's: that it is a separate checkout.
fn quick_checkout(dir: &std::path::Path) {
    let git = dir.join(".git");
    for sub in ["objects", "refs/heads"] {
        std::fs::create_dir_all(git.join(sub)).expect("the git directory");
    }
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD on main");
    std::fs::write(
        git.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tbare = false\n",
    )
    .expect("the config");
    let repo = gix::open(dir).expect("open the checkout");
    let blob = repo.write_blob("a\n").expect("a blob").detach();
    let tree = repo
        .write_object(gix::objs::Tree {
            entries: vec![gix::objs::tree::Entry {
                mode: gix::objs::tree::EntryKind::Blob.into(),
                filename: "a.txt".into(),
                oid: blob,
            }],
        })
        .expect("a tree")
        .detach();
    repo.commit("refs/heads/main", "base", tree, Vec::<gix::ObjectId>::new())
        .expect("a commit");
    std::fs::write(dir.join("a.txt"), "a\n").expect("the file");
}

/// **A LAP TREE IS REUSED ONLY GREEN, LINKED AND CLEAN** (CLOUD-2971):
/// `lap_tree::reusable`, the decision `provision` takes before it touches the
/// tree. A red, killed or unmarked tree, a directory that is not a linked
/// worktree, an edit left in it, or a dirty read that failed: each is relinked.
///
/// Fails by: a green worktree with an edit in it reused, so the lap judges a
/// tree no commit holds; or a green one relinked, rewriting cargo's
/// fingerprints.
#[test]
fn a_lap_tree_is_reused_only_green_linked_and_clean() {
    let marker = |state: &str| batten::git::Marker {
        state: state.to_owned(),
        commit: String::from("c"),
        owner: std::path::PathBuf::from("/w/owner"),
    };
    let (green, running) = (marker("green"), marker("running"));
    let reusable = batten::lap_tree::reusable;
    assert!(
        reusable(Some(&green), true, Some(0)),
        "green, linked, clean"
    );
    for (marker, linked, dirty, why) in [
        (Some(&running), true, Some(0), "a running tree"),
        (None, true, Some(0), "an unmarked tree"),
        (Some(&green), false, Some(0), "not a linked worktree"),
        (Some(&green), true, Some(1), "an edit left in it"),
        (Some(&green), true, None, "a dirty read that failed"),
    ] {
        assert!(!reusable(marker, linked, dirty), "{why} is relinked");
    }
}

/// **A DROPPED GUARD REMOVES ONLY A TREE STILL ITS OWN** (CLOUD-3126):
/// `lap_tree::abandons`. The entry push's early guard, dropped after lap 1
/// relinked the tree at the same path at another commit, leaves it: the marker
/// names lap 1's commit, not the guard's.
///
/// Fails by: the early guard removing lap 1's relinked tree, which then answers
/// "is not a git repository" (the `still_ours` check, `b69113b17`).
#[test]
fn a_dropped_guard_removes_only_a_tree_still_its_own() {
    let abandons = batten::lap_tree::abandons;
    assert!(
        abandons(false, Some("a"), Some("a")),
        "its own red tree goes"
    );
    assert!(
        !abandons(false, Some("b"), Some("a")),
        "a tree another lap re-provisioned stays"
    );
    assert!(
        !abandons(false, None, Some("a")),
        "an unmarked tree is not its own"
    );
    assert!(
        !abandons(true, Some("a"), Some("a")),
        "a green tree is kept"
    );
}

/// `dir`'s lap tree written by hand at the path and id `lap_tree::of` names, as
/// a lap left it: checked out at `commit` with a matching index, its marker
/// `state` at `commit`. What a provision finds there decides whether it reuses
/// or relinks, so a case reaches that branch with ONE provision, or none.
fn hand_lap_tree(dir: &std::path::Path, state: &str, commit: &str) -> batten::lap_tree::LapTree {
    let tree = batten::lap_tree::of(dir).expect("the lap tree's place");
    let admin = tree.common.join("worktrees").join(&tree.id);
    std::fs::create_dir_all(&admin).expect("the tree's admin directory");
    std::fs::create_dir_all(&tree.dir).expect("the tree");
    for (file, text) in [
        ("HEAD", format!("{commit}\n")),
        ("commondir", String::from("../..\n")),
        ("gitdir", format!("{}\n", tree.dir.join(".git").display())),
        (
            batten::git::MARKER,
            format!("{state} {commit} {}\n", dir.display()),
        ),
    ] {
        std::fs::write(admin.join(file), text).expect("an admin file");
    }
    std::fs::write(
        tree.dir.join(".git"),
        format!("gitdir: {}\n", admin.display()),
    )
    .expect("the tree's link");
    let repo = gix::open(&tree.dir).expect("open the hand-written tree");
    let at = repo
        .rev_parse_single(commit)
        .expect("the commit")
        .object()
        .expect("its object")
        .peel_to_tree()
        .expect("its tree");
    for entry in at.iter() {
        let entry = entry.expect("a tree entry");
        let blob = repo.find_object(entry.oid()).expect("the blob");
        std::fs::write(tree.dir.join(entry.filename().to_string()), &blob.data)
            .expect("check the file out");
    }
    repo.index_from_tree(&at.id)
        .expect("the index")
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .expect("write the index");
    tree
}

/// **A LINK REFUSES A BAD ID OR A TREE ALREADY THERE** (CLOUD-2971):
/// `gitwrite::link_detached`'s guards, each condition alone. An id that is not
/// one path segment (empty, holding a `/`, `.` or `..`) would write the admin
/// entry outside `worktrees/`; an existing directory or admin entry would be
/// written over. Each refuses before the store is opened, so no repository is
/// needed.
///
/// Fails by: any one condition dropped from either guard.
#[test]
fn a_link_refuses_a_bad_id_or_a_tree_already_there() {
    let root = common::scratch("land-lap-link-guards");
    let common = root.join("common");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let link = |dir: &std::path::Path, id: &str| {
        batten::gitwrite::link_detached(&common, dir, commit, id).is_err()
    };
    for id in ["", "a/b", ".", ".."] {
        assert!(link(&root.join("tree"), id), "the id {id:?} is refused");
    }
    let existing = root.join("existing");
    std::fs::create_dir_all(&existing).expect("an existing directory");
    assert!(link(&existing, "fresh"), "an existing directory is refused");
    std::fs::create_dir_all(common.join("worktrees/taken")).expect("an existing admin entry");
    assert!(
        link(&root.join("absent"), "taken"),
        "an existing admin entry is refused"
    );
    assert!(
        !root.join("absent").exists(),
        "a refused link writes nothing"
    );
}

/// **A LAP TREE RELINKED OVER A RUNNING ONE OPENS** (CLOUD-3126). The entry
/// push provisions the tree at the local head; lap 1 provisions it again at
/// the head the push produced, finds it `RUNNING`, and removes and relinks it
/// at the same path. The replay's first question of it, whether it is shallow,
/// answered "is not a git repository" on every lap after an entry push.
///
/// // PROCESS-BOUNDARY: a worktree relink is filesystem work no pure decision
/// holds. ONE provision: the `RUNNING` tree it relinks over is written by hand
/// at the path and id `lap_tree::of` names. Which tree a dropped guard may
/// remove is `a_dropped_guard_removes_only_a_tree_still_its_own`.
///
/// Fails by: the relink leaving a tree the replay cannot open, or one at
/// another commit or path.
#[test]
fn a_tree_relinked_over_a_running_one_opens() {
    let (dir, tip, trunk) = quick_lap_fixture("land-lap-tree-relinked");
    let tree = hand_lap_tree(&dir, "running", &tip);
    // THE RUNNING TREE CARRIES AN EDIT the relink must not keep.
    std::fs::write(tree.dir.join("tracked.txt"), "left behind\n").expect("dirty it");
    let opened = batten::git::opens_on_this_thread();
    let (relinked, provisioned) =
        batten::lap_tree::provision(&dir, &trunk).expect("provision over the running tree");
    // ONE OPEN PER PROVISION (CLOUD-2904): the linked tree's, which checks the
    // commit out. The store's common directory and the commit's id are read
    // without one.
    assert_eq!(
        batten::git::opens_on_this_thread() - opened,
        1,
        "a relink opens the repository once"
    );
    assert_eq!(
        provisioned,
        batten::lap_tree::Provisioned::Linked,
        "relinked"
    );
    assert_eq!(relinked.dir, tree.dir, "the same tree, relinked");
    let opened = batten::git::shallow(&relinked.dir);
    assert!(
        matches!(opened, Ok(false)),
        "the relinked tree opens as a complete clone: {opened:?}"
    );
    assert_eq!(
        batten::git::head_commit(&relinked.dir).expect("its head reads"),
        trunk,
        "the relinked tree is at the commit asked for"
    );
    assert_eq!(
        std::fs::read_to_string(relinked.dir.join("tracked.txt")).expect("read"),
        "base\n",
        "the relink checks out the commit, not what the old tree held"
    );
}

/// A TREE A POWER LOSS LEFT HALF-WRITTEN STILL RELINKS (CLOUD-3126). The lap
/// tree's admin files and marker are written without `fsync`, because
/// provisioning is crash-only: a power loss can leave a marker that still reads
/// GREEN over an admin `HEAD` that is empty. The next provision must not reuse
/// that tree; it removes it and links a fresh one.
///
/// Fails by: a GREEN marker over a broken tree read as reusable, so the move
/// fails and no lap starts.
#[test]
fn a_tree_left_torn_by_a_power_loss_still_relinks() {
    let (dir, tip, trunk) = quick_lap_fixture("land-lap-tree-torn");
    let (tree, _) = batten::lap_tree::provision(&dir, &tip).expect("the first tree");
    tree.mark(batten::lap_tree::GREEN, &tip)
        .expect("a green marker");
    std::fs::write(tree.admin().join("HEAD"), "").expect("tear the admin HEAD");
    let (again, _) = batten::lap_tree::provision(&dir, &trunk).expect("provision over the tear");
    let opened = batten::git::shallow(&again.dir);
    assert!(
        matches!(opened, Ok(false)),
        "the relinked tree opens as a complete clone: {opened:?}"
    );
    assert_eq!(
        batten::git::head_commit(&again.dir).expect("its head reads"),
        trunk,
        "the relinked tree is at the commit asked for"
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
    let frozen = batten::git::head_commit(&at).expect("the frozen head");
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
    assert_eq!(
        std::fs::read_to_string(dir.join("tracked.txt")).expect("read"),
        "edited, not committed\n",
        "the premise: the checkout carries an edit"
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
    let base = base_of(&dir);
    let (killed, _) = batten::lap_tree::provision(&dir, &base).expect("provision");
    // The kill: the directory is gone, the admin entry is not.
    std::fs::remove_dir_all(&killed.dir).expect("the kill");
    assert!(killed.admin().exists());
    let (next, provisioned) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    assert_eq!(provisioned, batten::lap_tree::Provisioned::Linked);
    assert_eq!(
        batten::git::head_commit(&next.dir).expect("its head reads"),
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
    // NO PROVISION: what a guard does with the tree it holds is the subject, so
    // the tree is written as a lap leaves it (`hand_lap_tree`).
    let (dir, tip) = lap_fixture("land-lap-tree-green");
    let tree = hand_lap_tree(&dir, "running", &tip);
    let kept = tree.clone();
    drop(batten::lap_tree::Abandon::new(tree));
    assert!(
        !kept.dir.exists() && kept.marker().is_none(),
        "an exit that is not a retirement abandons"
    );
    let tree = hand_lap_tree(&dir, "running", &tip);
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
    // ONE PROVISION, over the green tree a retired lap leaves at the base.
    let (dir, tip) = lap_fixture("land-lap-tree-reuse");
    let tree = hand_lap_tree(&dir, "green", &base_of(&dir));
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
    let (tree, provisioned) = batten::lap_tree::provision(&dir, &tip).expect("provision");
    assert_eq!(provisioned, batten::lap_tree::Provisioned::Reused);
    assert_eq!(mtime(&tree), before);
    assert!(tree.dir.join("work.txt").is_file());
}

/// `land head-is` with the workflow's two inputs, decided in process
/// ([`batten::run_land_head_is`]): its exit code and the line it printed.
fn head_is(body: &str, head: &str) -> (i32, String) {
    let mut out = Vec::new();
    let code = batten::run_land_head_is(body, head, "7", &mut out).expect("write the line");
    (code as i32, String::from_utf8_lossy(&out).into_owned())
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
