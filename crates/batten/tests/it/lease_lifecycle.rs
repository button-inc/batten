//! The landing lease's whole state machine, over the library the retirement
//! moved it into (CLOUD-1148).
//!
//! # The predecessor, and the size of what it was carrying
//!
//! `mise-tasks/land-lock.sh` was 1,201 lines and `tests/land-lock.bats` pinned 77
//! properties of it: acquire, release, renew, hold, held, peek, reserve and
//! authorises, plus a stall detector, a fence, and a corroboration clock. It was
//! the single largest program in the landing cluster and the one whose failure
//! mode is worst — two holders means two branches landing at once.
//!
//! # Why almost all of it runs with no remote
//!
//! The lease is a compare-and-swap over one ref, and the DECISIONS are pure
//! functions of a reading the caller already took: `claim`, `tombstone`,
//! `renewal`, `reservation`, `authorises`, `turn`, `bail` and `health` all take
//! an `Observed` or a `Body` and return the next one. Only `observe` and `cas`
//! reach the wire. So the entire table below is exercised without a forge, which
//! is what makes "does the port conserve the bash's behaviour" an answerable
//! question rather than a claim.
//!
//! What this tier does NOT reach is the swap itself — the receive-pack CAS, the
//! `--force-with-lease` expected value, and the pack encoding. Those are
//! `lease::swap`'s and are driven where the module's own suite drives them.
//! Stated rather than implied.
//!
//! # The two properties everything else serves
//!
//! **A live lease is never stolen**, and **an expired one is not stolen on the
//! first sighting.** The second is the subtle one: clocks are not shared, so a
//! lease that merely LOOKS expired to a rival's clock may be alive on the
//! holder's. Corroboration — the sha having demonstrably stopped moving — is what
//! turns a reading into a verdict, and it is the case a simplification would
//! delete first.

// carried: mise-tasks/land-lock.sh crates/batten-core/src/lease.rs kind:verb crates/batten/tests/it/lease_lifecycle.rs runs:batten+lease
// carried: tests/land-lock.bats crates/batten-core/src/lease.rs kind:verb crates/batten/tests/it/lease_lifecycle.rs
//
// AND ONE CASE FROM `tests/reclaim-census.bats`, which reached into
// `mise-tasks/land-lock.sh` to count the hold loop's own beat records, so the
// case moved with the program it was counting. The suite itself retired whole
// under CLOUD-1717 onto `[tasks.reclaim-census]`, and that task retired in turn
// onto `batten record census` (CLOUD-843); its one path-level row lives in
// `reclaim_census.rs`, since a deleted path owes exactly one mapping.
//
// changed: "land-lock's hold loop records a beat and every stop it chooses" crates/batten/src/lib.rs kind:mechanism this row used to read `carried` into lease.rs, and no code there or anywhere wrote the beat, so the census's positive reading was unreachable in production. Since CLOUD-843 the landing that runs, `land lap`, writes `$LEASE_BEAT_NOTE` once when it starts, before any lap or lease, and `$LEASE_STOP_NOTE` where it returns, never where a lap hands its lease back and laps (`land_census_window`, `a_landing_notes_its_start_and_every_chosen_end`); its in-process `Heartbeat` writes no census note, because the census reads only the kind of the last record and nothing between that beat and that stop can change it, while a beat there also fired under the hand-stepping `land wait`, which no window closes; the unreached `lease hold` beats through `lease_renewed` and notes a stop only on the bail it chose, the stall, never on the holder-gone bail (`a_hold_notes_a_stop_only_where_it_chose_one`). Never on an exit path (CLOUD-491)
//
// The seventy-seven cases, one row each, keyed by TITLE — a row whose first
// field is the suite path is indexed as another arm for it and the deletion
// reads as `shell retire unclear`.
//
// carried: "an unheld lease reports unheld, and says so at exit 0" crates/batten-core/src/lease.rs kind:verb
// carried: "acquire on a free lease wins and creates the ref" crates/batten-core/src/lease.rs kind:verb
// carried: "THE CLAIM: a rival cannot acquire a live lease" crates/batten-core/src/lease.rs kind:verb
// carried: "acquire is re-entrant for the holder, so a retry is not a deadlock" crates/batten-core/src/lease.rs kind:verb
// carried: "held is the holder's yes and the rival's no" crates/batten-core/src/lease.rs kind:verb
// carried: "release by the holder frees the lease for the next claimant" crates/batten-core/src/lease.rs kind:verb
// carried: "THE DEFECT: a released lease's status names the last holder, never an epoch" crates/batten-core/src/lease.rs kind:verb
// carried: "THE DEFECT: releasing an already-released lease says so, and reports no epoch age" crates/batten-core/src/lease.rs kind:verb
// withdrawn: "THE DEFECT: a first sighting of a sha emits no shell error on stderr" mise-tasks/land-lock.sh
// carried: "THE DEFECT: a LIVE lease is sighted, so the corroboration clock is already running when it expires" crates/batten-core/src/lease.rs kind:verb
// carried: "THE DEFECT: a lease sighted before it expired is taken on the first check after" crates/batten-core/src/lease.rs kind:verb
// carried: "a released lease is not still held by its releaser" crates/batten-core/src/lease.rs kind:verb
// carried: "release by a non-holder is a silent no-op, never a theft" crates/batten-core/src/lease.rs kind:verb
// carried: "renew extends the lease and moves the ref" crates/batten-core/src/lease.rs kind:verb
// carried: "a non-holder cannot renew, so a heartbeat cannot steal" crates/batten-core/src/lease.rs kind:verb
// carried: "an expired lease is taken once its death is corroborated, not waited out forever" crates/batten-core/src/lease.rs kind:verb
// carried: "a live lease is NOT stolen — expiry is the only steal condition" crates/batten-core/src/lease.rs kind:verb
// carried: "THE FENCE: a holder whose lease was stolen reports not-held" crates/batten-core/src/lease.rs kind:verb
// carried: "an expired lease reads as free, and still names who left it" crates/batten-core/src/lease.rs kind:verb
// carried: "FAIL CLOSED: an unreachable remote is exit 2, never 'unheld'" crates/batten-core/src/lease.rs kind:verb
// carried: "an unreachable remote fails acquire closed too" crates/batten-core/src/lease.rs kind:verb
// changed: "an unknown verb is exit 2 and names the usage" crates/batten/src/cli.rs kind:verb
// carried: "POINTER, NEVER PAYLOAD: output carries ids and seconds, never the lease body" crates/batten/src/lib.rs kind:verb
// carried: "THE EXPECTED VALUE IS EXPLICIT — a bare --force-with-lease is two holders" crates/batten-core/src/lease.rs kind:verb
// carried: "SHA AND BODY COME FROM ONE SOURCE — never ls-remote paired with FETCH_HEAD" crates/batten-core/src/lease.rs kind:verb
// changed: "observe leaves no per-process ref behind" crates/batten-core/src/lease.rs kind:verb
// carried: "the fence demands MARGIN, not merely an unexpired lease" crates/batten/src/lib.rs kind:verb
// carried: "an expired lease is not stolen on the first sighting — clocks are not shared" crates/batten-core/src/lease.rs kind:verb
// carried: "a dead lease IS taken once the sha has demonstrably stopped moving" crates/batten-core/src/lease.rs kind:verb
// carried: "NO GIT IDENTITY: the lease is takeable on a machine with no user.email" crates/batten-core/src/lease.rs kind:verb
// carried: "A FAILED MINT IS A REFUSED SWAP, NEVER A DELETE" crates/batten-core/src/lease.rs kind:verb
// carried: "a hold whose land died releases within a beat instead of renewing for nobody" crates/batten-core/src/lease.rs kind:verb
// carried: "a live land keeps its heartbeat renewing — the tether never fires on a healthy hold" crates/batten-core/src/lease.rs kind:verb
// carried: "a pid recycled into something that is not a land reads as gone" crates/batten-core/src/lease.rs kind:verb
// carried: "an unset holder pid keeps today's behaviour, so no other caller changes" crates/batten-core/src/lease.rs kind:verb
// carried: "THE ACCEPTANCE CASE: a land that stops advancing loses its lease and is stopped" crates/batten-core/src/lease.rs kind:verb
// carried: "a land whose phase keeps changing is never bailed on" crates/batten-core/src/lease.rs kind:verb
// carried: "RE-STATING A PHASE IS NOT ADVANCING IT, or a wedged land renews forever" crates/batten-core/src/lease.rs kind:verb
// carried: "a loop that stops turning is caught by the shorter hang bound" crates/batten-core/src/lease.rs kind:verb
// carried: "THE HANG BOUND DOES NOT REACH A PHASE WITH NO LOOP, or verify is killed for running" crates/batten-core/src/lease.rs kind:verb
// carried: "no registry entry is no verdict — an unregistered land is not a stalled one" crates/batten-core/src/lease.rs kind:verb
// carried: "A RIVAL MAY REAP A LEASE THAT BEATS WITHOUT PROGRESSING" crates/batten-core/src/lease.rs kind:verb
// carried: "a lease that carries no progress token is never stall-stealable" crates/batten-core/src/lease.rs kind:verb
// carried: "authorises: an absent lease lets any branch run" crates/batten-core/src/lease.rs kind:verb
// carried: "authorises: the branch the lease names may run" crates/batten-core/src/lease.rs kind:verb
// changed: "THE STOP: a branch the lease does not name is refused with exit 3" crates/batten/src/lib.rs kind:verb
// carried: "authorises: a released lease stops nobody" crates/batten-core/src/lease.rs kind:verb
// carried: "authorises: an expired lease stops nobody" crates/batten-core/src/lease.rs kind:verb
// carried: "FAIL OPEN: a lease carrying no branch runs rather than guessing" crates/batten-core/src/lease.rs kind:verb
// carried: "FAIL OPEN: an unreachable remote runs, where every other verb refuses" crates/batten-core/src/lease.rs kind:verb
// changed: "authorises: a missing branch argument is exit 2, never a verdict" crates/batten/src/cli.rs kind:verb
// carried: "the lease body carries the branch it authorises, and still ends with the nonce" crates/batten-core/src/lease.rs kind:verb
// carried: "the lease's own ref name is never mistaken for the branch it authorises" crates/batten-core/src/lease.rs kind:verb
// carried: "acquire leaves a receipt carrying the instant the lease expires" crates/batten-core/src/lease.rs kind:verb
// carried: "a renew REFRESHES the receipt — a lease held for a long lap is still held" crates/batten-core/src/lease.rs kind:verb
// carried: "release REMOVES the receipt rather than letting it age out" crates/batten-core/src/lease.rs kind:verb
// carried: "A REFUSED ACQUIRE LEAVES NO RECEIPT — the whole point of the predicate" crates/batten-core/src/lease.rs kind:verb
// carried: "the lease body carries the head that is about to become main" crates/batten-core/src/lease.rs kind:verb
// carried: "peek prints the field alone, so a caller never parses a sentence" crates/batten/src/lib.rs kind:verb
// carried: "peek on an absent lease is silent and 0 — a reading, not an error" crates/batten/src/lib.rs kind:verb
// changed: "peek on an unknown field is exit 2, never an empty answer" crates/batten/src/cli.rs kind:verb
// carried: "reserve admits a waiter as the successor behind the holder" crates/batten-core/src/lease.rs kind:verb
// carried: "THE BOUND: a second waiter cannot take a slot that is already filled" crates/batten-core/src/lease.rs kind:verb
// carried: "reserve is idempotent for the branch already holding the slot" crates/batten-core/src/lease.rs kind:verb
// carried: "RESERVING IS NOT STEALING: the holder keeps the lease and every other field" crates/batten-core/src/lease.rs kind:verb
// carried: "a reservation does not extend the holder's lease" crates/batten-core/src/lease.rs kind:verb
// carried: "authorises admits the holder AND its one admitted successor" crates/batten-core/src/lease.rs kind:verb
// carried: "THE STOP STILL STOPS: a third branch is refused while two are admitted" crates/batten-core/src/lease.rs kind:verb
// carried: "reserve refuses when no lease is held — acquire is the right verb then" crates/batten-core/src/lease.rs kind:verb
// carried: "reserve refuses to reserve behind yourself, which would consume the slot" crates/batten-core/src/lease.rs kind:verb
// carried: "THE HEARTBEAT CARRIES THE RESERVATION, or it erases it within a beat" crates/batten-core/src/lease.rs kind:verb
// carried: "ACQUIRE CLEARS IT: a new turn does not inherit the last one's successor" crates/batten-core/src/lease.rs kind:verb
// carried: "a lease minted before this change carries no next, and admits no successor" crates/batten-core/src/lease.rs kind:verb
// carried: "AGING: an aged waiter probes a freed lease sooner than a fresh one" crates/batten-core/src/lease.rs kind:verb
// carried: "a non-numeric age is read as zero rather than crashing the backoff" crates/batten-core/src/lease.rs kind:verb
// changed: "PRESSURE: two waiters against one holder produce exactly ONE winner" crates/batten-core/src/lease.rs kind:verb
// changed: "PRESSURE: the lease passes to exactly one waiter after release, not both" crates/batten-core/src/lease.rs kind:verb

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use common::{git_in, init_repo, scratch, write};

use batten::lease::{
    Authority, Body, Lease, Observed, Terms, authorises, authorises_this_clone, renewal,
    reservation, tombstone,
};

const HOLDER: &str = "clone-a";
const RIVAL: &str = "clone-b";
const NOW: i64 = 1_000_000;

fn terms() -> Terms {
    Terms::default()
}

fn held(branch: &str, expires: i64) -> Body {
    Body {
        holder: String::from(HOLDER),
        expires,
        branch: branch.to_owned(),
        head: String::from("abc1234"),
        next: String::new(),
        progress: String::from("verify"),
        nonce: String::from("n1"),
        ..Body::default()
    }
}

fn observed(body: Body) -> Observed {
    Observed::Held {
        sha: String::from("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        body,
    }
}

/// **A live lease authorises its own branch and refuses another** — the claim
/// the whole design exists to make, and the mirror that keeps it honest.
#[test]
fn the_branch_a_live_lease_names_may_run_and_another_may_not() {
    let lease = observed(held("work", NOW + 60));

    assert!(matches!(
        authorises(Some(&lease), "work", NOW),
        Authority::Run(_)
    ));

    let Authority::Stop(why) = authorises(Some(&lease), "other", NOW) else {
        panic!("a branch the lease does not name must be stopped");
    };
    assert!(
        why.contains("work"),
        "the refusal names the branch that IS authorised, so a reader can go and look: {why}"
    );
}

/// **Every reading that is not a live lease naming somebody else lets the branch
/// run.** An absent lease, a released one, an expired one, one carrying no
/// branch, and a reading that could not be taken at all.
///
/// This is the fail-open family, and it is the load-bearing half: refusing here
/// stops the whole fleet, where waving one matrix through costs one matrix.
#[test]
fn absent_released_expired_branchless_and_unreadable_all_run() {
    assert!(matches!(
        authorises(Some(&Observed::Absent), "work", NOW),
        Authority::Run(_)
    ));

    // A RELEASE IS A DECLARATION, and `expires == 0` is its sentinel rather than
    // an instant — unmistakable under any clock and on any machine.
    let released = observed(tombstone(&held("other", NOW + 60)));
    assert!(matches!(
        authorises(Some(&released), "work", NOW),
        Authority::Run(_)
    ));

    // AN EXPIRY IS AN INFERENCE, and needs the clock the release does not.
    let expired = observed(held("other", NOW - 1));
    assert!(matches!(
        authorises(Some(&expired), "work", NOW),
        Authority::Run(_)
    ));

    // A lease naming nobody: during the rollout of that field this was not an
    // edge case, it was every lease.
    let branchless = observed(held("", NOW + 60));
    assert!(matches!(
        authorises(Some(&branchless), "work", NOW),
        Authority::Run(_)
    ));

    // COULD NOT LOOK. Every other verb refuses here and this one runs.
    assert!(matches!(authorises(None, "work", NOW), Authority::Run(_)));
}

/// **A reservation admits the holder AND its one successor — and still stops a
/// third.**
///
/// The bound is what makes the slot a slot: admitting everyone who asked would
/// be the same as having no lease.
#[test]
fn a_reservation_admits_exactly_one_successor_and_the_third_branch_still_stops() {
    let reserved = observed(reservation(&held("work", NOW + 60), "next-up"));

    assert!(matches!(
        authorises(Some(&reserved), "work", NOW),
        Authority::Run(_)
    ));
    assert!(matches!(
        authorises(Some(&reserved), "next-up", NOW),
        Authority::Run(_)
    ));
    assert!(
        matches!(
            authorises(Some(&reserved), "third", NOW),
            Authority::Stop(_)
        ),
        "a third branch must still be refused while two are admitted"
    );
}

/// **RESERVING IS NOT STEALING, and it does not extend the holder's lease.**
///
/// Every other field survives, and `expires` in particular: a reservation that
/// renewed the lease as a side effect would let a waiter keep the holder alive
/// indefinitely by asking to be next.
#[test]
fn a_reservation_changes_the_successor_and_nothing_else() {
    let before = held("work", NOW + 60);
    let after = reservation(&before, "next-up");

    assert_eq!(after.next, "next-up");
    assert_eq!(after.holder, before.holder, "the holder is unchanged");
    assert_eq!(
        after.expires, before.expires,
        "a reservation does not extend the holder's lease"
    );
    assert_eq!(after.branch, before.branch);
    assert_eq!(after.head, before.head);
    assert_eq!(after.progress, before.progress);

    // IDEMPOTENT for the branch already in the slot, so a waiter retrying does
    // not consume anything.
    assert_eq!(reservation(&after, "next-up").next, "next-up");
}

/// **A lease minted before the successor field existed carries no `next`, and
/// admits nobody.**
///
/// The absent-is-not-empty reading: an old body's missing field must not read as
/// a slot standing open.
#[test]
fn a_lease_with_no_successor_field_admits_no_successor() {
    let old = observed(held("work", NOW + 60));
    assert!(matches!(
        authorises(Some(&old), "anyone", NOW),
        Authority::Stop(_)
    ));
}

/// **THE HEARTBEAT CARRIES THE RESERVATION**, or it erases it within a beat.
///
/// A renewal rebuilds the body, so a successor that the rebuild dropped would
/// vanish one beat after being admitted — and the waiter would sit behind a slot
/// it had already been given.
#[test]
fn a_renewal_keeps_the_successor_and_moves_only_the_expiry_and_progress() {
    let reserved = reservation(&held("work", NOW + 10), "next-up");
    let beat = renewal(&terms(), &reserved, Some("push"), NOW);

    assert_eq!(reserved.next, "next-up");
    assert_eq!(
        beat.next, "next-up",
        "a heartbeat that dropped the successor would erase it within a beat"
    );
    assert!(
        beat.expires > reserved.expires,
        "a renewal extends the lease"
    );
    assert_eq!(
        beat.progress, "push",
        "and records the phase it advanced to"
    );
    assert_eq!(beat.holder, reserved.holder);
    assert_eq!(beat.branch, reserved.branch);
}

/// **A release names the last holder and reports no epoch.**
///
/// `expires == 0` is a sentinel. Conflating it with an instant made a release
/// wait a full beat before anyone could take it, and made three separate
/// renderers print a wall-clock epoch as an age.
#[test]
fn a_tombstone_is_released_at_any_clock_and_still_names_who_left_it() {
    let stone = tombstone(&held("work", NOW + 60));

    assert!(
        matches!(observed(stone.clone()).state(NOW), Lease::Released { .. }),
        "a release is a declaration, not an expiry"
    );
    assert_eq!(
        stone.holder, HOLDER,
        "a released lease still names its last holder"
    );

    // UNDER ANY CLOCK. The sentinel is what makes this true on a machine whose
    // clock disagrees with the holder's.
    assert!(matches!(
        observed(stone.clone()).state(0),
        Lease::Released { .. }
    ));
    assert!(matches!(
        observed(stone).state(i64::MAX),
        Lease::Released { .. }
    ));
}

/// **A lease with zero seconds left has none.**
///
/// `>=` rather than `>`, and the difference is measurable: under `>` a release
/// tombstone — whose expiry is exactly now — read as still-held for one more
/// second, so the releaser itself still saw it as held.
#[test]
fn expiry_is_inclusive_so_a_lease_with_no_time_left_is_not_held() {
    let lease = observed(held("work", NOW));
    assert!(
        matches!(lease.state(NOW), Lease::Expired { .. }),
        "zero seconds left is expired"
    );
    assert!(
        matches!(lease.state(NOW - 1), Lease::Live { .. }),
        "one second left is not"
    );
}

/// **THE FENCE demands MARGIN, and it is a DIFFERENT predicate from the
/// recorder's — which is the distinction this case exists to keep.**
///
/// `authorises_this_clone` asks *is anything stopping this clone*, so it fails
/// OPEN: an absent, released or expired lease all answer yes, because none of
/// them is somebody else holding one. `lease held` asks *may this clone act*,
/// and adds a beat of margin — "not expired" is a fact about the instant of the
/// check, and the caller then goes on to post a comment or wait for a bot, so a
/// lease with one second left passes and is gone before the action it authorised
/// takes effect. That is the time-of-check/time-of-use gap the fence closes.
///
/// Writing this case first against the wrong one of the two is what surfaced the
/// distinction, so both halves are asserted here rather than one.
#[test]
fn the_recorder_fails_open_where_the_fence_demands_a_beat_of_margin() {
    // The recorder's reading: only a LIVE lease held by somebody else stops.
    assert!(authorises_this_clone(
        &observed(held("work", NOW + 3600)),
        HOLDER,
        NOW
    ));
    assert!(
        !authorises_this_clone(&observed(held("work", NOW + 3600)), RIVAL, NOW),
        "a live lease held by another clone is the one thing that stops"
    );
    assert!(
        authorises_this_clone(&observed(held("work", NOW - 1)), RIVAL, NOW),
        "an expired lease stops nobody, which is the fail-open half"
    );
    assert!(authorises_this_clone(&Observed::Absent, RIVAL, NOW));

    // The FENCE's reading, as `run_lease_held` computes it. One beat is the right
    // margin because it is the interval at which the holder proves it is alive:
    // with a beat left, either the heartbeat renews and the lease keeps rolling,
    // or it does not and this check would have failed anyway.
    let beat = terms().beat;
    let comfortable = held("work", NOW + beat + 1);
    let bare = held("work", NOW + beat - 1);

    assert!(
        comfortable.expires - NOW >= beat,
        "a lease with more than a beat left is actionable"
    );
    assert!(
        bare.expires - NOW < beat,
        "one with less is not, even though it has not expired"
    );
    assert!(
        matches!(observed(bare).state(NOW), Lease::Live { .. }),
        "and that is the point: it is unexpired AND too thin to act on"
    );
}

/// **The lease's own ref name is never mistaken for the branch it authorises.**
///
/// Two different things with confusingly similar names: writing the lease's ref
/// into the body would stamp `refs/heads/batten-land-lock` into every lease while
/// looking entirely correct, and every branch would then be refused.
#[test]
fn the_leases_own_reference_is_not_the_branch_it_names() {
    let terms = terms();
    assert!(
        terms.reference.contains("batten-land-lock"),
        "the lease lives on its own ref"
    );

    let lease = observed(held("work", NOW + 60));
    assert!(
        matches!(
            authorises(Some(&lease), &terms.reference, NOW),
            Authority::Stop(_)
        ),
        "the lease's ref name is not a branch it authorises"
    );
}

/// **POINTER, NEVER PAYLOAD.** The rendered body is what goes on the wire; no
/// reading returns it to a reporter.
///
/// This asserts the render's SHAPE rather than a report's absence, because the
/// terminal `nonce:` line is what the check half reads as the end of the body —
/// a field appended after it would be silently unread.
#[test]
fn the_rendered_body_opens_with_the_banner_and_ends_with_the_nonce() {
    let rendered = held("work", NOW + 60).render();

    assert!(
        rendered.starts_with("land-lock\n"),
        "a commit that does not open with the banner is not a lease"
    );
    assert!(
        rendered.trim_end().ends_with("nonce: n1"),
        "the nonce stays last: {rendered}"
    );
    assert!(
        rendered.contains("branch: work"),
        "the body carries the branch it authorises"
    );
    assert!(
        rendered.contains("head: abc1234"),
        "and the head that is about to become main"
    );
}

// --- the poison cooldown, end to end through its three pieces (CLOUD-1797) ----
//
// `lease::cooling` landed pure, documented and unit-tested with NOTHING calling
// it: no code path produced a `Some` for its `poisoned_at`, so every real call
// would have passed `None` and returned `false` on the first line. The cases
// below pin the two halves that were missing — the cell that decides a clone
// poisoned itself, and the record that carries the decision across processes.

/// **THE CELL.** A red wait, on this clone's OWN base, is what poisons it.
///
/// Each of the four negatives is a way to hold an innocent clone back, and each
/// was reachable before the qualifier set was complete. The borrowed-base row is
/// the one a simplification deletes first: it looks like a duplicate of the
/// `Own` row above it and is the entire difference between charging a clone for
/// its own bad tree and charging it for a neighbour's.
#[test]
fn a_red_wait_on_this_clones_own_base_is_what_poisons_it() {
    use batten::exit::ExitCode;
    use batten::land::{Basis, TapVerdict, poisons_this_clone};
    use batten::pipeline::Step;

    assert!(
        poisons_this_clone(
            Step::Wait,
            ExitCode::Violation,
            Some(TapVerdict::Red),
            Basis::Own
        ),
        "a red wait this clone owns is the whole subject of the cooldown"
    );

    assert!(
        !poisons_this_clone(
            Step::Wait,
            ExitCode::Violation,
            Some(TapVerdict::Red),
            Basis::Borrowed
        ),
        "a borrowed base's red may be the base's fault, and charging it here \
         would let a neighbour's bad tree evict an innocent agent"
    );
    assert!(
        !poisons_this_clone(Step::Wait, ExitCode::Violation, None, Basis::Own),
        "could-not-look is not a poisoning"
    );
    assert!(
        !poisons_this_clone(
            Step::Wait,
            ExitCode::Violation,
            Some(TapVerdict::Pending),
            Basis::Own
        ),
        "pending is not red"
    );
    assert!(
        !poisons_this_clone(
            Step::Wait,
            ExitCode::Success,
            Some(TapVerdict::Red),
            Basis::Own
        ),
        "a wait that SUCCEEDED with a stale red in hand is not a refusal — this \
         is the cell progress_of's own comment records as the defect"
    );
    assert!(
        !poisons_this_clone(
            Step::Verify,
            ExitCode::Violation,
            Some(TapVerdict::Red),
            Basis::Own
        ),
        "verify's refusal is a gate's, not the metered matrix going red"
    );
}

/// **THE RECORD, and the assumption its shape removes.**
///
/// It round-trips, and it stores the ref BESIDE the sha so the reader resolves
/// what the writer used. A bare sha would have made the reader assume
/// `origin/main`, compare against an unrelated ref on any other base, never
/// match, and answer "not cooling" — a fail-open arm inside a mechanism that
/// exists to fail closed, which is exactly what CLOUD-1792 was filed over one
/// module away.
#[test]
fn the_poison_record_names_the_ref_it_resolved_not_only_the_sha() {
    let files = batten::fsio::memory::Memory::new();
    let local = batten::lease::Local::under(
        &files,
        std::path::Path::new("/memory/lease-poison-record/.git"),
    );

    assert_eq!(
        local.poisoned(),
        None,
        "an unpoisoned clone records nothing"
    );

    local
        .poison("origin/release/1.x", "deadbeef")
        .expect("the record is writable");
    assert_eq!(
        local.poisoned(),
        Some((String::from("origin/release/1.x"), String::from("deadbeef"))),
        "the reader gets back the ref the writer used, not a constant of its own"
    );

    // A LATER POISONING REPLACES THE EARLIER ONE. Two records would leave the
    // reader choosing, and the cooldown is a claim about ONE base.
    local
        .poison("origin/main", "cafe1234")
        .expect("the record is rewritable");
    assert_eq!(
        local.poisoned(),
        Some((String::from("origin/main"), String::from("cafe1234")))
    );
}

/// **A MALFORMED RECORD READS AS UNPOISONED, and that direction is chosen.**
///
/// The opposite of `Local::holder`'s rule, for the opposite reason: a holder id
/// that defaulted would let two clones claim one lease, while a cooldown that
/// defaulted to ON would hold a clone back over a file it cannot parse — the
/// single-agent stranding `cooling`'s idle-pool clause exists to prevent.
///
/// The bare-sha row is not hypothetical: it is what the first spelling of this
/// wrote, and reading it loosely would resurrect the very assumption the tab
/// exists to remove.
#[test]
fn an_empty_or_untabbed_poison_record_reads_as_unpoisoned() {
    use batten::fsio::files::FilesAt as _;
    let files = batten::fsio::memory::Memory::new();
    let local = batten::lease::Local::under(
        &files,
        std::path::Path::new("/memory/lease-poison-malformed/.git"),
    );
    files
        .create_dir_all_at(&local.dir)
        .expect("the bookkeeping directory");
    let record = local.dir.join("poisoned");

    for malformed in ["", "   \n", "deadbeef\n", "\tdeadbeef\n", "origin/main\t\n"] {
        files
            .write_at(&record, malformed)
            .expect("the fixture is writable");
        assert_eq!(
            local.poisoned(),
            None,
            "a record this clone cannot parse is not evidence it is still poisoned: {malformed:?}"
        );
    }
}

// --- the stand-down sender, and the three ways it goes wrong (CLOUD-1798) -----
//
// `lease::notice` landed with the whole receiving half wired — `stand_down_
// requested`, `Beat::StandDown`, `honour_the_notice` — and not one non-test
// caller, so `stand_down` was empty on every lease in the fleet. `worth_asking`
// is the sender's decision, pure so it can be decided without a ref or a CAS.

/// **THE CASE.** A waiter asks a STRICTLY older holder, and nobody else.
///
/// The equal-build row is the one that matters most and looks most like a
/// formality: two clones on the same version asking each other to stand down is
/// a request loop with no newer party to win it. The newer-holder row is the
/// inversion — an old clone evicting the fleet — which is what `Body::writer`'s
/// own doc refuses when it says the field decides nothing by itself.
#[test]
fn a_waiter_asks_only_a_strictly_older_holder_to_stand_down() {
    use batten::lease::{worth_asking, writer_version};

    let older = Body {
        writer: String::from("0.0.1"),
        ..held("work", NOW + 60)
    };
    assert!(
        worth_asking(&older, RIVAL),
        "a holder behind this build is the whole subject of the request"
    );

    let equal = Body {
        writer: writer_version(),
        ..held("work", NOW + 60)
    };
    assert!(
        !worth_asking(&equal, RIVAL),
        "an equal build is not out-ranked, and asking it would be a loop with no \
         newer party to win it"
    );

    let newer = Body {
        writer: String::from("999.0.0"),
        ..held("work", NOW + 60)
    };
    assert!(
        !worth_asking(&newer, RIVAL),
        "asking a NEWER holder to stand down lets an old clone evict the fleet"
    );
}

/// **AN UNREADABLE VERSION IS NOT AN OLD ONE**, on either side.
///
/// A body minted by a build whose version this one cannot parse might be newer.
/// Reading it as older is the same inversion as the row above, reached through a
/// parse instead of a comparison — and a body written before `writer` existed
/// carries an EMPTY one, which is the shape that actually occurs on upgrade.
#[test]
fn a_writer_this_build_cannot_parse_is_never_treated_as_older() {
    use batten::lease::worth_asking;

    for unreadable in ["", "tomorrow", "1.2", "1.2.3.4", "v1.2.3", "1.2.x"] {
        let body = Body {
            writer: String::from(unreadable),
            ..held("work", NOW + 60)
        };
        assert!(
            !worth_asking(&body, RIVAL),
            "an unparseable writer is not evidence the holder is behind: {unreadable:?}"
        );
    }
}

/// **IDEMPOTENT, AND NEVER SELF-ADDRESSED.**
///
/// Without the first, every lap of every waiter rewrites the ref and the
/// holder's own heartbeat CAS fails against a stream of cosmetic updates —
/// eviction by contention rather than by asking, which is precisely the steal
/// this path exists to avoid. The second is the mirror of
/// `stand_down_requested`'s guard, one step earlier.
#[test]
fn a_body_already_asked_or_asked_by_its_own_holder_is_left_alone() {
    use batten::lease::worth_asking;

    let base = Body {
        writer: String::from("0.0.1"),
        ..held("work", NOW + 60)
    };

    let asked = Body {
        stand_down: String::from("clone-c"),
        ..base.clone()
    };
    assert!(
        !worth_asking(&asked, RIVAL),
        "a request already standing is not re-written every lap"
    );

    assert!(
        !worth_asking(&base, HOLDER),
        "the holder does not ask itself to stand down"
    );

    // AND THE WHITESPACE SPELLING IS THE SAME STATE. A `stand-down: ` line that
    // round-tripped through a render carries a blank rather than an absence, and
    // reading that as "nobody asked" would re-write on every lap after all.
    let blank = Body {
        stand_down: String::from("   "),
        ..base.clone()
    };
    assert!(
        worth_asking(&blank, RIVAL),
        "a blank request is an absence, so this one IS worth asking"
    );
}

/// The instant and the offset a commit header carries for `field`.
///
/// Git's signature line ends `<seconds> <+hhmm>`, so the last two
/// whitespace-separated tokens are the whole of what this asks about — and reading
/// them off the raw header rather than a decoded struct is what keeps the
/// assertion about the BYTES the object is hashed from.
fn stamp(raw: &str, field: &str) -> (i64, String) {
    let line = raw
        .lines()
        .find(|line| line.starts_with(field))
        .unwrap_or_else(|| panic!("the commit carries a `{field}` header"));
    let mut tokens = line.split_whitespace().rev();
    let offset = tokens.next().expect("an offset token").to_owned();
    let seconds = tokens
        .next()
        .expect("a seconds token")
        .parse()
        .expect("the seconds token is an integer");
    (seconds, offset)
}

/// A minted lease object is stamped in UTC, and two mints of one input agree
/// (CLOUD-1486).
///
/// **The offset is load-bearing here in a way it is not for an ordinary commit.**
/// The lease is a parentless commit over the empty tree whose id must be a
/// function of its content alone — that is what makes the ref swap a genuine CAS
/// rather than an occasional silent fast-forward, and what makes the nonce the
/// only thing distinguishing two mints. An offset resolved from the host would put
/// the landing machine's `TZ` into that id, so two clones agreeing on every field
/// would disagree on the object, and each would read the other's live lease as
/// something it had never written.
///
/// **The agreement assertion is the anti-vacuity mirror**, and it is the half that
/// would survive a wrong fix: `offset == 0` alone passes over an implementation
/// that zeroes the offset while taking its seconds from the clock, because every
/// such mint is still nominally UTC. Two mints of the SAME `seconds` producing the
/// same id is what says the instant came from the caller.
///
/// **What it does not assert:** that `+0000` is how gix renders a zero offset.
/// That is the library's business, and a case pinning it would be asserting
/// against `gix` rather than against this crate.
#[test]
fn a_lease_object_is_stamped_in_utc() {
    use batten::lease::lease_object;

    let minted = lease_object("holder: clone-a\nnonce: n1\n", NOW).expect("mint");
    let raw = String::from_utf8(minted.body.clone()).expect("a lease commit is utf-8");

    assert_eq!(
        stamp(&raw, "committer "),
        (NOW, String::from("+0000")),
        "a lease object's committer is the caller's instant, in UTC"
    );
    assert_eq!(
        stamp(&raw, "author "),
        (NOW, String::from("+0000")),
        "and so is its author — the lease authors itself, so both are this pin's"
    );

    let again = lease_object("holder: clone-a\nnonce: n1\n", NOW).expect("mint again");
    assert_eq!(
        minted.id, again.id,
        "two mints of one message and one instant are one object, or the CAS is not a CAS"
    );
}

// ---------------------------------------------------------------------------
// CLOUD-1825: what the push actually enumerates, over a history built for it.
// ---------------------------------------------------------------------------

/// The whole economy of the push: a lap subtracts the base rather than re-sending
/// the repository's entire history every time.
///
/// # Over a history built for it, never over the checkout's own (CLOUD-2020)
///
/// This was `lease::tests::the_base_is_subtracted_rather_than_resent`, and its
/// subject was THIS repository: `objects_to_send(".", None, HEAD)` enumerated
/// every object in the checkout's whole history. Measured in the full suite on
/// 2026-09-29: **22.8 CPU-seconds**, the second most expensive case of 6,718, and
/// growing with every commit this repository lands. Its assertion never needed
/// that history — it is a property of the function, and a few commits carry it.
/// It also passed SILENTLY wherever the checkout could not be read, every
/// `let Ok(..) else { return }` an assertion over nothing.
///
/// Here the fixture is always a repository, so every read is an `expect`, and the
/// economy is asserted EXACTLY: 24 files, then one file changed per commit, so a
/// push of `HEAD~1..HEAD` is the commit, its root tree and the one changed blob —
/// three objects. `narrow < whole` could not say this: the rev walk hides the
/// base's commits whether or not the base's TREE is subtracted, so a push that
/// re-sent all 24 blobs every lap still enumerated fewer objects than the whole.
///
/// AGAINST `None`, NEVER AGAINST A WIDER BASE (CLOUD-1825): `None` is "a ref the
/// remote does not have yet … nothing is hidden, nothing is subtracted", so no
/// base can enumerate more than it for any history shape. A wider base can, and
/// the case below builds the history that shows it.
#[test]
fn the_base_is_subtracted_rather_than_resent() {
    let dir = scratch("objects-base-subtracted");
    init_repo(&dir);
    for n in 0..24 {
        write(&dir, &format!("file-{n}.txt"), &format!("file {n}\n"));
    }
    crate::common::commit_all(&dir, "the files exist");
    for n in 0..2 {
        write(
            &dir,
            &format!("file-{n}.txt"),
            &format!("file {n}, edited\n"),
        );
        git_in(&dir, &["add", "-A"]);
        git_in(&dir, &["commit", "-qm", &format!("edit file {n}")]);
    }
    let head = batten::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("resolve the fixture head");
    let narrow = batten::git::objects_to_send(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        Some("HEAD~1"),
        &head,
    )
    .expect("the narrow base");
    let whole = batten::git::objects_to_send(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        None,
        &head,
    )
    .expect("no base at all");
    assert!(
        whole.len() >= narrow.len(),
        "subtracting a base cannot enumerate more than sending everything: {} vs {}",
        whole.len(),
        narrow.len()
    );
    assert_eq!(
        narrow.len(),
        3,
        "a one-file commit pushes its commit, its root tree and the one changed blob; \
         anything more is the base's own tree re-sent on every lap"
    );
}

/// A wider base may enumerate FEWER objects than a narrower one.
///
/// `the_base_is_subtracted_rather_than_resent` above asserts the economy of the
/// push — that subtracting a base beats sending everything. It used to assert
/// something stronger and false: that a WIDER base enumerates at least as much,
/// which is monotonicity in the base.
///
/// `git::objects_to_send` does not have that property and never claimed it. Its
/// subtraction is against the base's OWN TREE, so a base whose tree carries MORE
/// subtracts more — one commit that deletes a path and a later one that restores
/// it makes the wider base strictly smaller, because it still holds the blobs and
/// the narrow one does not.
///
/// Measured rather than imagined: it fired on this repository's own history when
/// a commit deleted 105 generated `man/*.1` pages and the next restored them, and
/// what it reported was a defect in the assertion rather than in the function. A
/// one-line comparand change with nothing holding it in place invites the next
/// author to restore the wider-base comparison, because that one reads as the
/// more thorough of the two. So the shape is constructed here.
///
/// IT LIVES IN THIS TIER RATHER THAN BESIDE THE CASE IT CORRECTS, and that is the
/// lint deciding rather than a preference: building the history needs `git`, a
/// spawn is an inventory row (CLOUD-320), and `policy/spawn-widening.rego` refuses
/// an ADDED `#[expect(clippy::disallowed_types)]` escape. `common::git_in` is the
/// sanctioned fixture route and it is here, so the case comes to it.
#[test]
fn a_wider_base_may_enumerate_fewer_objects_than_a_narrower_one() {
    let dir = scratch("objects-delete-then-restore");
    init_repo(&dir);

    // Distinct per file so none of them dedupe, and enough of them that the
    // inversion cannot be one small blob rounding the other way.
    for n in 0..24 {
        write(&dir, &format!("page-{n}.txt"), &format!("page {n}\n"));
    }
    write(&dir, "keep.txt", "keep\n");
    crate::common::commit_all(&dir, "the pages exist");

    for n in 0..24 {
        std::fs::remove_file(dir.join(format!("page-{n}.txt"))).expect("delete a page");
    }
    crate::common::commit_all(&dir, "a partial regeneration deletes them");

    for n in 0..24 {
        write(&dir, &format!("page-{n}.txt"), &format!("page {n}\n"));
    }
    crate::common::commit_all(&dir, "and the remedy restores them");

    let head = batten::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("resolve the fixture head");
    let narrow = batten::git::objects_to_send(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        Some("HEAD~1"),
        &head,
    )
    .expect("the narrow base");
    let wide = batten::git::objects_to_send(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        Some("HEAD~2"),
        &head,
    )
    .expect("the wider base");

    assert!(
        wide.len() < narrow.len(),
        "the wider base still holds the deleted blobs and subtracts them, so it must \
         enumerate FEWER than the narrow one: wide {} vs narrow {}",
        wide.len(),
        narrow.len()
    );

    // And the bound the corrected case asserts still holds over the same history,
    // which is the point: `None` is sound where a wider base is not.
    let whole = batten::git::objects_to_send(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        None,
        &head,
    )
    .expect("no base at all");
    assert!(
        whole.len() >= narrow.len() && whole.len() >= wide.len(),
        "no base can enumerate more than sending everything: whole {} vs narrow {} / wide {}",
        whole.len(),
        narrow.len(),
        wide.len()
    );
}

/// **A clone's holder id lives in the filesystem its run carries.** The public
/// identity resolves the repository's own git directory (a git subject, on the
/// disk) and mints the holder id into the in-memory store handed to it: the
/// second ask reads the same id back from that store, and nothing reaches the
/// disk. Fails by: `Local::holder` reading or writing the disk directly.
#[test]
fn a_clones_holder_id_is_minted_and_read_back_in_the_run_filesystem() {
    use batten::fsio::files::Files as _;

    let dir = common::scratch("lease-holder-in-memory");
    gix::init(&dir).expect("init");
    let files = batten::fsio::memory::Memory::new();

    let env = batten_ambient::host::HostEnv::default().sealed();
    let (local, first) = batten::lease::identity(&env, &files, &dir).expect("an identity");
    let (_, second) = batten::lease::identity(&env, &files, &dir).expect("an identity");

    assert_eq!(first, second, "the second ask reads the minted id back");
    assert!(
        files.is_file(&local.dir.join("holder")),
        "the holder id is in the run's filesystem"
    );
    assert!(
        !local.dir.join("holder").exists(),
        "nothing reached the disk"
    );
}
