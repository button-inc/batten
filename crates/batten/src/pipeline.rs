//! The landing pipeline as a DECLARED list, with the steps a stop runs declared
//! per row (CLOUD-1338, PR #848's review; CLOUD-2996).
//!
//! # What this replaces, and why a list rather than an array literal
//!
//! The driver was an array literal of [`crate::pipeline::Step`] with a compile-time
//! step→function `match`. A consumer could not add, remove, reorder or
//! re-implement a step, nor supply a fast-forward for a forge without this
//! repository's bot — so the successor still described *"consumer-specific
//! landing policy a consumer inherits and cannot tailor"*, which is the sentence the
//! whole retirement exists to falsify. A shell script can at least be forked
//! where a `match` arm needs a release.
//!
//! # A stop runs ORDERED FORWARD STEPS, declared as data (CLOUD-2996)
//!
//! A lap that leaves without landing still has effects on the forge: a ready
//! pull request, live runs, a held lease. What it does about them used to be a
//! per-step "undo" unwound newest-first and deduplicated at run time, so the
//! order a stop actually ran was a computation over the entered set rather than
//! anything a reader could see. Each row now names, as [`StepRow::on_stop`], the
//! steps a lap runs when that row is the LAST one it entered — in order, each
//! once, the lease handed back last. [`Pipeline::validate`] holds the lists to
//! that at load.
//!
//! # EVERY STOP STEP IS A DURABLE EXTERNAL WRITE, NEVER AN IN-PROCESS UNWIND
//!
//! A saga-style stack unwound in the same process does not run when the
//! container is killed — `mise-tasks/land.sh:353` records exactly that: *"a
//! trap runs on the container kill too."* The steps that survive are the ones
//! landing OUTSIDE the process: a pull request re-drafted on the forge, a lease
//! tombstone, a cancelled run. And where a stop is DEFERRED — a landing nobody
//! could confirm — what it owes is appended to the branch's lap record rather
//! than held in memory, so a kill between the two laps does not lose it.
//!
//! # The invariants the schema carries
//!
//! [`crate::pipeline::Step::FastForward`] is the commit point — irreversible by
//! definition — and the lease is the resource every later effect is taken
//! under. So a row at or after `Lease` must end its stop by handing the lease
//! back, exactly once; and a stop-only step is never a row a lap walks forward.
//! A composition breaking either fails to LOAD rather than in production.
//!
//! That is raise-only in the same spirit as the deny-only Rego surface: a
//! consumer may compose any pipeline, but not one that leaks spend.

// CLOUD-1681: dropping the `Push` row's precheck restores the path from a
// pending bet to a publish, which is the state measured twice.

/// The order every stop runs its steps in, whatever lists they came from.
///
/// **The lease last**, because releasing a resource is safe only once every
/// effect taken UNDER it is undone: handing it back before the re-draft gives
/// the next branch a landing slot while this pull request is still ready and
/// still spending. Runs are cancelled before the re-draft, so the draft is not
/// raced by a run the stop meant to end.
pub const STOP_ORDER: [Step; 3] = [Step::CancelRuns, Step::Redraft, Step::HandBackLease];

/// One step of a declared pipeline: a `[[stage]]` row (CLOUD-2998).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct StepRow {
    /// Which primitive this row dispatches.
    pub step: Step,
    /// Whether reaching this step leaves something behind on the forge that a
    /// later stop must act on.
    ///
    /// **Not derivable from the step's name**, which is why it is declared: the
    /// same primitive is effectful for a consumer whose gate posts a comment and
    /// free for one whose gate only reads.
    pub effectful: bool,
    /// Whether this row is entered as soon as it is ATTEMPTED, rather than once
    /// it has succeeded.
    ///
    /// # A step's SUCCESS is not always what creates the effect
    ///
    /// A refused ready bought no matrix, so re-drafting over it would draft a
    /// pull request the lap never made ready — `Ready` is entered on success. A
    /// wait comes back `Success` only when it is GREEN; red, stale and
    /// unanswered are the outcomes where runs are still billing against a head
    /// nothing will land (PR #848's review). So `Wait` is entered on the attempt.
    #[serde(default)]
    pub owed_on_attempt: bool,
    /// The steps a lap runs, in order and each once, when it stops without
    /// landing and this is the last row it entered.
    ///
    /// Stop-only steps ([`Step::is_stop_only`]) and nothing else, ending in
    /// [`Step::HandBackLease`] on any row at or after `Lease` — see
    /// [`Pipeline::validate`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_stop: Vec<Step>,
    /// Whether this row asks a question of its own before dispatching.
    ///
    /// This is where the driver's `step == Verify` exception goes: a per-step
    /// slot rather than an `if` in the loop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precheck: Option<Precheck>,
}

impl StepRow {
    /// Whether this row counts as entered, given how its primitive finished.
    ///
    /// **THE DRIVER'S RULE, HERE RATHER THAN IN THE LOOP**: a `step == Wait` arm
    /// in `run_land_lap` is the `step == Verify` exception this module was
    /// written to remove, reintroduced one conjunction later. A refused `Ready`
    /// and a failed `Lease` are not entered.
    #[must_use]
    pub const fn entered(&self, succeeded: bool) -> bool {
        self.effectful && (succeeded || self.owed_on_attempt)
    }
}

/// A question a row asks before its primitive runs.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Precheck {
    /// Has the base moved while the previous step ran?
    ///
    /// **The last free moment**, which is the whole reason this is a precheck
    /// rather than a step: everything after `verify` is metered, so a base that
    /// moved while the gate ran makes the push a matrix spent to learn what one
    /// ref read already knows. Fails open.
    BaseMoved,
    /// Is an outstanding speculation still worth carrying?
    ///
    /// **AT THE TOP OF THE LAP, BEFORE ANYTHING CAN PUSH**, which is the property
    /// `mise-tasks/land.sh` states in as many words: *"there is no path from a
    /// losing bet to a push, which is what makes speculating safe rather than
    /// merely fast."* A lost bet leaves this branch carrying another branch's
    /// commits, and the lap's own replay runs immediately after — so the unwind
    /// has nothing to re-linearize by hand.
    ///
    /// A precheck rather than a `Step` because it spends nothing and cannot land:
    /// it reads refs and the lease, and either keeps the tree or rewinds it.
    BetSettled,
    /// Do we still hold the lease we are about to move `main` under?
    ///
    /// **THE LEASE IS ACQUIRED ONCE AND THE TRUNK IS MOVED MINUTES LATER.** It is
    /// held from `Step::Lease` through the commit point, but the only thing that
    /// re-reads the ref in between is the heartbeat inside `Step::Wait`'s poll —
    /// so the step that actually advances `main` has never checked, and a holder
    /// whose lease was stolen or reaped mid-wait would fast-forward anyway. That
    /// is the failure a stall steal makes REACHABLE rather than one it causes:
    /// before CLOUD-1703 no holder could be stolen from at all, so nothing else
    /// had to hold.
    ///
    /// **Fails CLOSED, alone among the prechecks.** [`Self::BaseMoved`] fails open
    /// because a probe that cannot answer costs only a wasted matrix; this one is
    /// about two landers writing one trunk, so a lease it cannot read is a lease
    /// it will not move `main` under.
    ///
    /// # IT NARROWS THE WINDOW AND DOES NOT CLOSE IT, WHICH IS STATED RATHER THAN
    /// IMPLIED
    ///
    /// The commit point does not itself advance the trunk — it REQUESTS the
    /// advance, and whatever executes that request runs outside this process. A
    /// consumer's executor re-reads whatever its own configuration tells it to,
    /// and the lease is not part of that contract, so a rival acquiring the lease
    /// between this precheck and that push is refused by nothing here. What this
    /// removes is the whole width of `Step::Wait`, during which nothing re-read
    /// the ref at all; what remains is the gap between the request and the merge.
    ///
    /// Closing the rest needs a fencing token the executor revalidates, which is
    /// a change to that request protocol rather than to this row (CLOUD-1705).
    /// Named here because a precheck that reads as a guarantee is worse than one
    /// that reads as a narrowing: the next reader should find the gap written
    /// down rather than infer its absence.
    LeaseHeld,
    /// Is a speculation still outstanding on the head we are about to publish?
    ///
    /// **THE INVARIANT THIS FILE ALREADY QUOTES AND DID NOT HOLD** (CLOUD-1681).
    /// `mise-tasks/land.sh`, verbatim above: *"there is no path from a losing bet
    /// to a push, which is what makes speculating safe rather than merely fast."*
    /// [`Settle::Lost`] has no such path — [`Self::BetSettled`] unwinds it at the
    /// top of the lap. [`Settle::Pending`] does, because that precheck
    /// deliberately KEEPS a pending bet, and this row carried no precheck at all.
    ///
    /// # A PENDING BET IS EXACTLY AS UNPUBLISHABLE AS A LOST ONE
    ///
    /// A bet names the holder's SHAS, and the holder lands by rebase — which
    /// mints new ones for the same patches. So a published pending head does not
    /// merely risk going stale: the moment the holder lands it is DIVERGENT, and
    /// the fast-forward is impossible by construction rather than by race. The
    /// bet is unwinnable at the instant it is placed, so publishing it guarantees
    /// a wasted matrix rather than risking one.
    ///
    /// Measured twice — four commits of another branch published under this one
    /// on 2026-09-08, eight on 2026-09-10, the second costing a full matrix on a
    /// head that could not merge when it was graded.
    ///
    /// **It answers `Lap`, never `Stop`, and that is the design.** `Stop` strands
    /// the waiter behind CLOUD-1306's poisoned base indefinitely, trading a
    /// wasted matrix for an unbounded stall. `Lap` drops the borrowed range and
    /// re-enters: replay onto real trunk, verify the UNSPECULATED tree, publish
    /// this branch's own commits alone — one extra local verify and zero CI.
    ///
    /// **Speculation keeps its whole value.** A holder that lands during `verify`
    /// settles [`Settle::Landed`], the bet is forgotten, nothing unwinds, and the
    /// lap publishes the pre-linearized head exactly as before. This fires only
    /// where the bet failed to pay off — precisely where carrying the borrowed
    /// range is worthless AND harmful.
    ///
    /// **AND THE SECOND REASON A HEAD IS NOT FIT TO PUBLISH** (CLOUD-2436): a
    /// push that buys a run on a ready pull request owes the review receipts
    /// its ready would — [`crate::land_push_gate`] redrafts it first.
    /// One row, one slot, one question with two reasons; moving this variant
    /// off the Push row drops both.
    ///
    /// [`Settle::Lost`]: crate::speculation::Settle::Lost
    /// [`Settle::Pending`]: crate::speculation::Settle::Pending
    /// [`Settle::Landed`]: crate::speculation::Settle::Landed
    BetLive,
}

/// A declared landing pipeline.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    /// The steps, in the order a lap walks them.
    #[serde(rename = "stage")]
    pub steps: Vec<StepRow>,
}

/// Why a composition will not load.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Invalid {
    /// A stop-only step declared as a row the lap walks forward, or a forward
    /// step inside an `on_stop` list. Pointer-only: the step, never a rendering
    /// of the whole list.
    ///
    /// The forward loop would otherwise RUN a stop-only row on every lap, and a
    /// forward step in a stop would push, ready or land on the way out.
    StepOutOfPlace(Step),
    /// A row at or after `Lease` whose stop does not end in handing the lease
    /// back, or names the hand-back more than once. Names the row.
    LeaseNotHandedBackOnce(Step),
    /// The commit point is missing, so nothing can ever land.
    NoCommitPoint,
    /// The commit point is not last, so a step would run after the irreversible
    /// one.
    CommitPointNotLast(Step),
    /// One step declared twice. Which of the two a stop belongs to is then
    /// unanswerable.
    Duplicate(Step),
    /// `Ready` declared before `Push`, so the push lands a new head on a pull
    /// request the lap already readied and buys a run no review covered
    /// (CLOUD-1564). Names `Push`.
    PushAfterReady(Step),
}

/// The step that commits, after which nothing is reversible.
///
/// Named once rather than compared inline: [`Pipeline::validate`] asks several
/// separate questions about it, and several spellings of "which one is the
/// commit point" is several places for them to disagree.
pub const COMMIT_POINT: Step = Step::FastForward;

impl Pipeline {
    /// Refuse a composition that would leak spend on a stop.
    ///
    /// # Errors
    ///
    /// Every way the list is unwalkable, as [`Invalid`]. All of them are
    /// returned, not just the first: an author fixing one at a time pays a load
    /// cycle each.
    #[must_use]
    pub fn validate(&self) -> Vec<Invalid> {
        let mut found = Vec::new();

        let mut seen: Vec<Step> = Vec::new();
        for row in &self.steps {
            if seen.contains(&row.step) {
                found.push(Invalid::Duplicate(row.step));
            }
            seen.push(row.step);
            if row.step.is_stop_only() {
                found.push(Invalid::StepOutOfPlace(row.step));
            }
            for step in &row.on_stop {
                if !step.is_stop_only() {
                    found.push(Invalid::StepOutOfPlace(*step));
                }
            }
        }

        // FROM THE LEASE ON, every stop hands it back exactly once and last. A
        // composition with no `Lease` row holds nothing to hand back.
        if let Some(lease_at) = self.steps.iter().position(|row| row.step == Step::Lease) {
            for row in &self.steps[lease_at..] {
                let hand_backs = row
                    .on_stop
                    .iter()
                    .filter(|step| **step == Step::HandBackLease)
                    .count();
                if row.on_stop.last() != Some(&Step::HandBackLease) || hand_backs != 1 {
                    found.push(Invalid::LeaseNotHandedBackOnce(row.step));
                }
            }
        }

        // A PUSH NEVER FOLLOWS THE READY: it would spend on the ready pull
        // request the push gate exists to keep it off.
        let at = |step: Step| self.steps.iter().position(|row| row.step == step);
        if let (Some(ready), Some(push)) = (at(Step::Ready), at(Step::Push))
            && ready < push
        {
            found.push(Invalid::PushAfterReady(Step::Push));
        }

        let Some(commit_at) = self.steps.iter().position(|row| row.step == COMMIT_POINT) else {
            found.push(Invalid::NoCommitPoint);
            return found;
        };
        // NAMES THE STEP THAT FOLLOWS IT, not the commit point: the commit point
        // is where it belongs and the trailing row is the mistake.
        if let Some(row) = self.steps.get(commit_at + 1) {
            found.push(Invalid::CommitPointNotLast(row.step));
        }
        found
    }

    /// The steps a stop runs, given the last row the lap entered.
    ///
    /// `None` — nothing entered — owes nothing, as does a step the composition
    /// does not declare: an entered step naming one is a driver bug, and a stop
    /// is the wrong place to discover it loudly.
    #[must_use]
    pub fn on_stop(&self, last: Option<Step>) -> &[Step] {
        last.and_then(|last| self.steps.iter().find(|row| row.step == last))
            .map_or(&[], |row| row.on_stop.as_slice())
    }

    /// The composition a lap walks: a consumer's `[[stage]]` rows when there
    /// are any, which replace the default whole, and otherwise
    /// [`Pipeline::shipped`].
    ///
    /// **NOT VALIDATED HERE**: the caller runs [`Pipeline::validate`] over
    /// whichever list this returns, so a consumer's list meets every refusal the
    /// shipped one does, before any stage spends.
    #[must_use]
    pub fn load(stages: &[StepRow], shipped: &str) -> Self {
        if stages.is_empty() {
            Self::shipped(shipped)
        } else {
            Self {
                steps: stages.to_vec(),
            }
        }
    }

    /// The `landing-loop` preset's composition document, parsed.
    ///
    /// **APPLIES WHENEVER `[[stage]]` IS EMPTY, preset enabled or not**: presets
    /// are switched on per rule, with no switch for the whole repository.
    ///
    /// # Panics
    ///
    /// When the embedded document does not parse — a build defect, which
    /// `the_shipped_composition_loads_and_validates` catches before a release.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "the document is embedded at build time and parsed by a unit test"
    )]
    pub fn shipped(text: &str) -> Self {
        toml::from_str(text).expect("the shipped landing composition parses")
    }
}

/// The union of a carried stop list and this stop's own, in [`STOP_ORDER`],
/// each step once.
///
/// **ONCE, because two lists may owe the same step**: an unconfirmed landing
/// carries a hand-back and the next lap's stop owes its own, and handing a
/// lease back twice reports twice and races the next holder's acquire.
#[must_use]
pub fn merge_on_stop(carried: &[Step], own: &[Step]) -> Vec<Step> {
    STOP_ORDER
        .into_iter()
        .filter(|step| carried.contains(step) || own.contains(step))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `landing-loop` composition the catalog ships, parsed.
    fn shipped() -> Pipeline {
        Pipeline::shipped(crate::preset_catalog::LANDING_COMPOSITION)
    }

    fn row(step: Step, effectful: bool, on_stop: &[Step]) -> StepRow {
        StepRow {
            step,
            effectful,
            owed_on_attempt: false,
            on_stop: on_stop.to_vec(),
            precheck: None,
        }
    }

    /// **EACH STOPPING ROW RUNS TODAY'S UNWIND ORDER** (CLOUD-2996): one
    /// assertion per row of the row's `on_stop` table, so a list edited out of
    /// the order the newest-first unwind produced names its row.
    #[test]
    fn each_stopping_row_runs_todays_unwind_order() {
        let shipped = shipped();
        let stop = |step| shipped.on_stop(Some(step)).to_vec();
        assert!(stop(Step::Replay).is_empty());
        assert!(stop(Step::Verify).is_empty());
        assert_eq!(stop(Step::Lease), vec![Step::HandBackLease]);
        assert_eq!(stop(Step::Push), vec![Step::HandBackLease]);
        assert_eq!(stop(Step::Ready), vec![Step::Redraft, Step::HandBackLease]);
        assert_eq!(
            stop(Step::Wait),
            vec![Step::CancelRuns, Step::Redraft, Step::HandBackLease]
        );
        assert_eq!(
            stop(Step::FastForward),
            vec![Step::CancelRuns, Step::Redraft, Step::HandBackLease]
        );
        assert!(
            shipped.on_stop(None).is_empty(),
            "a lap that entered nothing owes nothing"
        );
    }

    /// **A STOP AFTER THE LEASE THAT DOES NOT HAND IT BACK ONCE IS REFUSED**,
    /// in each of its three shapes — missing, not last, twice — and the mirror
    /// is a row BEFORE the lease, which holds nothing to hand back.
    #[test]
    fn a_stop_after_the_lease_that_does_not_hand_it_back_once_is_refused() {
        for bad in [
            &[][..],
            &[Step::HandBackLease, Step::Redraft][..],
            &[Step::HandBackLease, Step::HandBackLease][..],
        ] {
            let leaks = Pipeline {
                steps: vec![
                    row(Step::Verify, false, &[]),
                    row(Step::Lease, true, &[Step::HandBackLease]),
                    row(Step::Ready, true, bad),
                    row(COMMIT_POINT, true, &[Step::HandBackLease]),
                ],
            };
            assert_eq!(
                leaks.validate(),
                vec![Invalid::LeaseNotHandedBackOnce(Step::Ready)],
                "{bad:?} on a row after the lease must not load"
            );
        }
    }

    /// **A STOP-ONLY STEP IN `steps`, OR A FORWARD STEP IN `on_stop`, IS
    /// REFUSED**: the first would run on every lap, the second would push or
    /// land on the way out.
    #[test]
    fn a_stop_only_step_in_steps_or_a_forward_step_in_on_stop_is_refused() {
        let walked = Pipeline {
            steps: vec![row(Step::Redraft, true, &[]), row(COMMIT_POINT, true, &[])],
        };
        assert_eq!(
            walked.validate(),
            vec![Invalid::StepOutOfPlace(Step::Redraft)]
        );
        let pushes_on_stop = Pipeline {
            steps: vec![
                row(Step::Ready, true, &[Step::Push]),
                row(COMMIT_POINT, true, &[]),
            ],
        };
        assert_eq!(
            pushes_on_stop.validate(),
            vec![Invalid::StepOutOfPlace(Step::Push)]
        );
        for step in STOP_ORDER {
            assert!(step.is_stop_only(), "{step:?} is stop-only");
        }
        for step in [
            Step::Replay,
            Step::Verify,
            Step::Lease,
            Step::Ready,
            Step::Push,
            Step::Wait,
            Step::FastForward,
        ] {
            assert!(!step.is_stop_only(), "{step:?} is a forward step");
        }
    }

    /// **A REFUSED READY AND A FAILED LEASE ARE NOT ENTERED**, while a wait is
    /// entered on its attempt. Each half of the conjunction can be got wrong on
    /// its own: a rule always returning `true` passes the wait cases, one that
    /// kept `&& succeeded` passes the ready ones, one ignoring `effectful`
    /// passes both.
    #[test]
    fn a_refused_ready_and_a_failed_lease_are_not_entered() {
        let shipped = shipped();
        let entered = |step: Step, succeeded: bool| {
            shipped
                .steps
                .iter()
                .find(|row| row.step == step)
                .is_some_and(|row| row.entered(succeeded))
        };
        assert!(
            !entered(Step::Ready, false),
            "a refused ready bought no matrix"
        );
        assert!(!entered(Step::Lease, false), "a failed lease holds nothing");
        assert!(entered(Step::Ready, true));
        assert!(entered(Step::Lease, true));
        assert!(
            entered(Step::Wait, false),
            "a red or stale wait leaves runs live"
        );
        assert!(entered(Step::Wait, true));
        assert!(
            !entered(Step::Verify, true),
            "a step that is not effectful is never entered, however it ended"
        );
    }

    /// The union of a carried list and a stop's own: canonical order, each once.
    #[test]
    fn a_carried_list_and_a_stops_own_merge_in_order_each_once() {
        assert_eq!(
            merge_on_stop(
                &[Step::CancelRuns, Step::Redraft, Step::HandBackLease],
                &[Step::HandBackLease]
            ),
            vec![Step::CancelRuns, Step::Redraft, Step::HandBackLease]
        );
        assert_eq!(
            merge_on_stop(&[], &[Step::Redraft, Step::HandBackLease]),
            vec![Step::Redraft, Step::HandBackLease]
        );
        assert!(merge_on_stop(&[], &[]).is_empty());
    }

    /// **THE PUBLISHING ROW ASKS BEFORE IT PUBLISHES** (CLOUD-1681), and the
    /// gate does not: gating the gate on the bet would stop a speculating lap
    /// verifying at all.
    #[test]
    fn the_push_row_asks_about_the_bet_and_the_verify_row_does_not() {
        let shipped = shipped();
        let precheck = |step: Step| {
            shipped
                .steps
                .iter()
                .find(|row| row.step == step)
                .and_then(|row| row.precheck)
        };
        assert_eq!(precheck(Step::Push), Some(Precheck::BetLive));
        assert_eq!(precheck(Step::Verify), None);
        assert_eq!(precheck(Step::Replay), Some(Precheck::BetSettled));
    }

    /// **THE BET IS SETTLED BEFORE ANYTHING IS SPENT**, and the position is the
    /// property rather than the presence.
    #[test]
    fn the_bet_settles_before_the_first_effectful_step() {
        let shipped = shipped();
        let settles = shipped
            .steps
            .iter()
            .position(|row| row.precheck == Some(Precheck::BetSettled));
        assert!(settles.is_some());
        let first_spend = shipped.steps.iter().position(|row| row.effectful);
        assert!(
            settles.is_some_and(|at| first_spend.is_none_or(|spend| at <= spend)),
            "the settle is at row {settles:?} and the first spend at {first_spend:?}"
        );
    }

    /// A step after the commit point is refused, and the finding names the
    /// trailing row rather than the commit point.
    #[test]
    fn nothing_may_be_positioned_after_the_commit_point() {
        let trailing = Pipeline {
            steps: vec![row(COMMIT_POINT, true, &[]), row(Step::Ready, true, &[])],
        };
        assert_eq!(
            trailing.validate(),
            vec![Invalid::CommitPointNotLast(Step::Ready)]
        );
    }

    /// **A COMPOSITION WITH NO COMMIT POINT CAN NEVER LAND.**
    #[test]
    fn a_composition_that_can_never_land_is_refused() {
        let never = Pipeline {
            steps: vec![row(Step::Verify, false, &[])],
        };
        assert_eq!(never.validate(), vec![Invalid::NoCommitPoint]);
    }

    /// One step declared twice makes "which row's stop is this" unanswerable.
    #[test]
    fn a_step_declared_twice_is_refused() {
        let twice = Pipeline {
            steps: vec![
                row(Step::Verify, false, &[]),
                row(Step::Verify, false, &[]),
                row(COMMIT_POINT, true, &[]),
            ],
        };
        assert_eq!(twice.validate(), vec![Invalid::Duplicate(Step::Verify)]);
    }

    /// **EVERY FINDING IS RETURNED, not just the first.**
    #[test]
    fn a_composition_with_two_faults_reports_both() {
        let two = Pipeline {
            steps: vec![row(Step::Redraft, true, &[]), row(Step::Verify, false, &[])],
        };
        assert_eq!(
            two.validate(),
            vec![
                Invalid::StepOutOfPlace(Step::Redraft),
                Invalid::NoCommitPoint
            ]
        );
    }

    /// A step the composition does not declare owes no stop rather than
    /// panicking.
    #[test]
    fn a_last_step_the_pipeline_does_not_declare_owes_nothing() {
        let pipeline = Pipeline {
            steps: vec![row(COMMIT_POINT, true, &[Step::HandBackLease])],
        };
        assert!(pipeline.on_stop(Some(Step::Ready)).is_empty());
    }

    /// **THE SHIPPED COMPOSITION LOADS AND VALIDATES**, and ends at the commit
    /// point: the embedded document is a build input, so its parse is a test.
    #[test]
    fn the_shipped_composition_loads_and_validates() {
        let shipped = shipped();
        assert_eq!(shipped.validate(), Vec::new());
        assert_eq!(shipped.steps.len(), 7);
        assert_eq!(shipped.steps.last().map(|row| row.step), Some(COMMIT_POINT));
    }

    /// **A CONSUMER'S ROWS REPLACE THE DEFAULT WHOLE**, and none of them leaks
    /// in from the shipped list.
    #[test]
    fn a_consumer_composition_replaces_the_default() {
        let own = [row(Step::Verify, false, &[]), row(COMMIT_POINT, true, &[])];
        assert_eq!(
            Pipeline::load(&own, crate::preset_catalog::LANDING_COMPOSITION).steps,
            own.to_vec()
        );
        assert_eq!(
            Pipeline::load(&[], crate::preset_catalog::LANDING_COMPOSITION),
            shipped()
        );
    }

    /// **A `compensate` KEY IS REFUSED**: the undo column went with CLOUD-2996.
    #[test]
    fn a_compensate_key_is_refused() {
        let doc =
            "[[stage]]\nstep = \"fast-forward\"\neffectful = true\ncompensate = \"redraft\"\n";
        assert!(toml::from_str::<Pipeline>(doc).is_err());
        let clean = "[[stage]]\nstep = \"fast-forward\"\neffectful = true\n";
        assert!(toml::from_str::<Pipeline>(clean).is_ok());
    }

    /// **A FORWARD STEP IN A DOCUMENT'S `on_stop` LOADS AND IS REFUSED** by the
    /// same validator the shipped list passes.
    #[test]
    fn a_forward_step_in_a_documents_on_stop_is_refused() {
        let doc = "[[stage]]\nstep = \"ready\"\neffectful = true\non_stop = [\"push\"]\n\n[[stage]]\nstep = \"fast-forward\"\neffectful = true\n";
        let loaded: Pipeline = toml::from_str(doc).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(loaded.validate(), vec![Invalid::StepOutOfPlace(Step::Push)]);
    }

    /// **A PUSH AFTER THE READY FAILS TO LOAD**, naming `Push` (CLOUD-1564);
    /// the shipped order loads.
    #[test]
    fn a_push_after_the_ready_is_refused() {
        let late = Pipeline {
            steps: vec![
                row(Step::Ready, true, &[]),
                row(Step::Push, true, &[]),
                row(COMMIT_POINT, true, &[]),
            ],
        };
        assert_eq!(late.validate(), vec![Invalid::PushAfterReady(Step::Push)]);
        let shipped = shipped();
        assert!(
            !shipped
                .validate()
                .contains(&Invalid::PushAfterReady(Step::Push))
        );
    }

    /// **A DOCUMENT NOT ENDING IN `fast-forward` IS REFUSED.**
    #[test]
    fn a_composition_not_ending_in_fast_forward_is_refused() {
        let doc = "[[stage]]\nstep = \"fast-forward\"\neffectful = true\n\n[[stage]]\nstep = \"push\"\neffectful = true\nprecheck = \"bet-live\"\n";
        let loaded: Pipeline = toml::from_str(doc).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            loaded.validate(),
            vec![Invalid::CommitPointNotLast(Step::Push)]
        );
    }
}

/// One step of the lap, named so the table below reads as a table.
///
/// Spelled in a `[[stage]]` row as [`Step::as_str`] spells it (CLOUD-2998).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Step {
    /// Advance the base and replay this branch onto it.
    Replay,
    /// Run the consumer's gate over this head.
    Verify,
    /// Take the landing lease, so one branch at a time spends a matrix.
    ///
    /// **NOTHING TOOK IT, AND THE WHOLE COMPENSATION CLUSTER ASSUMED SOMETHING
    /// DID** (review of #848). `Compensation::ReleaseLease` was declared on
    /// `Push`, `unwind_lap` computed `mine` from `lease::observe`, and
    /// `closes_the_tap` refused to re-draft unless `singleton_held` — but the
    /// only callers of `run_lease_acquire` were the `batten lease` CLI and the
    /// hand-back. So `mine` was always false, the tap never closed, and after a
    /// red wait the pull request stayed READY: every later push bought another
    /// matrix on a failure nobody had fixed, which is the exact leak
    /// `closes_the_tap`'s own header says it exists to plug.
    ///
    /// **BEFORE `Ready`, which is the predecessor's placement.** `land.sh` ran
    /// `land-lock acquire` before readying, for the reason `Ready`'s own doc
    /// gives: readying is the site that buys the matrix, so the serialisation
    /// has to be upstream of it or it serialises nothing that costs money.
    Lease,
    /// Ask the gates that read the pull request's BODY, then commit to review.
    ///
    /// **A step of its own rather than a clause inside the push**, because it is
    /// where a lap stops being free: readying is what starts CI, so it is the one
    /// site that buys a matrix and the last place a refusal costs nothing. The
    /// bash ran these three gates BEFORE its own conditional ready block, for
    /// the same reason stated the other way round: a lap that happened not to
    /// re-ready must not be a way through.
    Ready,
    /// Push under receive-pack's compare-and-swap.
    Push,
    /// Race green against stale and act on whichever answers.
    Wait,
    /// Ask the bot to land this head, and read the keyed answer.
    FastForward,
    /// **STOP-ONLY** (CLOUD-2996): cancel the forge's CI runs on the head the
    /// lap is leaving. Skipped on a `Red` or `Unread` verdict
    /// ([`crate::land::abandons_the_runs`]). Appears only in a row's `on_stop`.
    CancelRuns,
    /// **STOP-ONLY**: put the pull request back to draft, where
    /// [`crate::land::closes_the_tap`] answers yes — CI skips drafts, so the next push buys
    /// no runner while the failure is fixed locally.
    Redraft,
    /// **STOP-ONLY**: hand the landing lease back, so the next branch does not
    /// wait out a TTL. Last in every stop that names it.
    HandBackLease,
}

impl Step {
    /// The phase token this step registers under.
    ///
    /// **Written out rather than derived from `Debug`, because the registry is a
    /// STORE and a rename must not silently move what is in it** (CLOUD-425). A
    /// reader — `mise run alive`, or `lease::progress_of` comparing a phase to
    /// the one before it — is matching text another process wrote, possibly by an
    /// older build. Lower case for the same reason: it is a token, not a label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Replay => "replay",
            Self::Verify => "verify",
            Self::Lease => "lease",
            Self::Ready => "ready",
            Self::Push => "push",
            Self::Wait => "wait",
            Self::FastForward => "fast-forward",
            Self::CancelRuns => "cancel-runs",
            Self::Redraft => "redraft",
            Self::HandBackLease => "hand-back-lease",
        }
    }

    /// Whether this step runs only inside a stop, never as a row a lap walks.
    #[must_use]
    pub const fn is_stop_only(self) -> bool {
        matches!(self, Self::CancelRuns | Self::Redraft | Self::HandBackLease)
    }

    /// The stop-only step a carry line's token names.
    #[must_use]
    pub fn stop_only_from(token: &str) -> Option<Self> {
        [Self::CancelRuns, Self::Redraft, Self::HandBackLease]
            .into_iter()
            .find(|step| step.as_str() == token)
    }
}
