//! The landing lap, in-process (CLOUD-1335).
//!
//! # What this owns and what it deliberately does not
//!
//! A lap is fetch → replay → verify → push → wait → fast-forward, and a refusal
//! starts the next one by itself. This module owns the **git and record** work:
//! bring the base forward, replay the branch onto it, and write down what the
//! replay and the wait did. It stands beside the consumer's lander rather than
//! replacing it — the same shape `batten lease` took beside `land-lock`.
//!
//! # It DECIDES nothing, and that separation is the whole design
//!
//! Two policy questions arise in a lap and neither is answered here. *May a lap
//! continue past a conflicted replay?* is `replay halt conflict`'s.
//! *Which answer may a lap act on when its wait raced two questions?* is
//! `wait read both`'s. Both are `landing-loop` preset predicates over
//! the records this module writes, which is CLOUD-1148's thesis read forwards:
//! the mechanics move to the engine and the decisions become Rego. So nothing
//! here branches on "should we stop" — it does the work, writes down what it
//! did, and reports. A consumer wanting different rules writes different modules
//! and this code does not change.
//!
//! **That is also why the wait's LOSER is recorded.** The obvious shape writes
//! only the arm that won, and then a lap that raced properly and a lap that read
//! both answers produce identical records — so the module has nothing to decide
//! over. Writing the loser as an explicit could-not-look is what keeps the
//! property visible to something outside this file.
//!
//! The one thing it will not do is **resolve** a conflict.
//! [`crate::gitwrite::rebase`] refuses with `Rebase::Conflicted` rather than
//! taking a strategy, and this module carries that refusal outward unchanged.
//! `mem:workflow/landing-loop` gives the loop exactly one human stop and this is
//! it.
//!
//! # No `git` binary, which is the property the whole campaign exists to keep
//!
//! Every write below goes through [`crate::gitwrite`] and [`crate::lease`], which
//! speak to the odb and to the remote in process. `git.rs`'s
//! `no_second_git_invoker_exists` scans this file like every other, and it stays
//! green over a module that performs every write CLOUD-1148 §D recorded as
//! unreachable.

use std::path::Path;

use anyhow::{Context as _, Result};

use crate::config_model::BRANCH_KEYED_RECEIPTS;
use crate::config_model::LAP_RECORD;
use crate::gitwrite::{self, Rebase};
use crate::mutate::schema::RunSuite;
use crate::pipeline::Step;
use crate::preset_catalog::RED_HEAD;

pub mod receipts;

/// What one replay did.
///
/// Three outcomes rather than a `Result`, because none of them is an error: a
/// conflict is the mechanism working, and an already-current branch is the
/// ordinary state of a lap that has nothing to catch up on. An error here means
/// the replay could not be attempted at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replay {
    /// Two sides changed the same lines. **The one human stop.** Nothing moved:
    /// the branch and the worktree are exactly as they were.
    Conflicted {
        /// The original commit that would not replay.
        commit: String,
        /// The paths that would not merge, in the order the merge reported them.
        paths: Vec<String>,
    },
    /// The branch already descended from the base, so nothing was replayed and
    /// no sha was minted — which is what keeps a still-good `verify` receipt
    /// alive for another lap.
    Current,
    /// The branch was replayed onto the moved base.
    Replayed {
        /// The sha the branch now points at.
        head: String,
        /// How many commits were replayed.
        commits: usize,
        /// The sha the branch pointed at BEFORE the replay (CLOUD-2056): the
        /// commit set this replay rewrote, and so the remote value a push of
        /// `head` may replace without losing anything. Recorded in the line's
        /// fourth column, which a `replayed` line never used.
        from: String,
    },
}

impl Replay {
    /// The record line this outcome writes.
    ///
    /// Four columns, `rebase <verdict> <commit> <path>`, which is the layout
    /// `replay halt conflict` reads and the reason it is stated in both
    /// places rather than derived: the module is vendored into every consumer's
    /// binary and this writer is one consumer of it, so neither can be the
    /// other's authority. `crates/batten/tests/it/land.rs` holds them together.
    ///
    /// `-` IS THE COULD-NOT-LOOK SPELLING and is what an absent column carries,
    /// never an empty string — a column that collapsed to nothing would shift
    /// every column after it and be read through the wrong lens.
    ///
    /// POINTER-ONLY (non-negotiable rule 4): a sha and a path, never a hunk and
    /// never a conflict marker, which is the whole of what a conflict consists
    /// of and exactly what a reader must not be handed here.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Conflicted { commit, paths } => {
                // THE FIRST PATH, because the record has one column for it and a
                // list would need a separator this format does not have. The
                // count is not lost: the caller reports it, and the module's job
                // is to say WHERE to look first rather than to enumerate.
                // **WHITESPACE IS COLLAPSED, because the format is columnar and
                // a path may carry a space** (review of #848). The module reading
                // this requires `count(columns) == 4`, so `docs/my notes.md` made
                // FIVE and the line was dropped from `replays` entirely —
                // `last_replay` fell back to the previous lap's clean line and
                // `replay halt conflict` reported clean over the lap's
                // one human stop. A dropped line and a clean tree are
                // byte-identical on the decision surface, which is the shape this
                // repository refuses everywhere.
                //
                // Collapsed rather than quoted: the reader splits on spaces and
                // has no unquoting, so a quote would move the defect rather than
                // remove it. The path is a POINTER — what a reader opens — and
                // `_` keeps it one column and still legible.
                let path = paths
                    .first()
                    .map_or_else(|| String::from("-"), |path| columnar(path));
                format!("rebase conflicted {commit} {path}")
            }
            Self::Current => String::from("rebase current - -"),
            Self::Replayed { head, from, .. } => format!("rebase replayed {head} {from}"),
        }
    }
}

/// One column's worth of `value`: whitespace collapsed so it cannot become two.
///
/// The record is space-separated with a fixed column count, and its readers
/// enforce that count precisely so a re-columned line is not read through a
/// shifted lens. A value carrying a space breaks that silently — the line is
/// skipped, and a skipped line reads as no finding.
fn columnar(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("_")
}

/// Bring `reference` forward from `remote` into this clone, and answer where it
/// now points.
///
/// Three steps that have to stay in this order and are easy to get wrong as two:
/// the objects are fetched, then WRITTEN to the odb, and only then does the ref
/// move. A ref moved before its objects landed names a commit this clone cannot
/// read, which is a corrupt clone rather than a failed fetch.
///
/// **`pub(crate)` for that ordering rather than for reuse.** The bet's liveness
/// reading needs the holder's current tip in this clone's odb, which is the same
/// three steps in the same order; a second spelling of them would be a second
/// place to get the ordering wrong, over the one ref whose corruption nobody
/// would notice until an ancestry answer came back false.
///
/// # Errors
///
/// A transport failure, a reference the remote does not advertise, or an odb that
/// will not take the objects.
pub(crate) fn advance(
    cache: &crate::config::ParseCache,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    reference: &str,
    tracking: &str,
) -> Result<String> {
    let fetched = crate::lease::fetch(fixture, remote, root, reference)
        .with_context(|| format!("land: fetch {reference} from the remote"))?;
    // EMPTY IS NOT A FAILURE — `Fetched::objects` is empty when the odb already
    // had the commit, which is the common case on a quiet base. Writing an empty
    // slice is a no-op and the ref still has to move, so there is no early
    // return here.
    gitwrite::write_objects(&cache.env(), root, &fetched.objects)
        .with_context(|| format!("land: write the objects {reference} brought"))?;
    gitwrite::set_ref(&cache.env(), root, tracking, &fetched.head)
        .with_context(|| format!("land: move {tracking} to the fetched head"))?;
    prune(cache, root, &fetched.advertised);
    Ok(fetched.head)
}

/// What `land linear` reads off a branch once the trunk's tip is in hand
/// (CLOUD-2273).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linearity {
    /// HEAD does not descend from the tip: a rebase is owed.
    Behind,
    /// The range will not walk, so its merge commits cannot be counted.
    Unwalkable,
    /// The range carries merge commits, newest first, that a trunk requiring a
    /// line refuses at the fast-forward.
    Woven(Vec<String>),
    /// Built on the tip, and carrying nothing the trunk refuses.
    Linear,
}

/// Judge `tip..head` against the trunk's own contract.
///
/// **The merge count is held to zero exactly when the trunk requires a line**
/// (`ci.required_linear_history`, projected from the host ruleset and kept
/// honest by `ci-drift`). A constant here would be one of two wrong answers: a
/// trunk that admits merges would be refused work it accepts, and a projection
/// that gained the rule would be ignored. Reading the projection keeps the local
/// gate exactly as strict as the server — never weaker, which is the direction
/// #1132 paid three refused fast-forwards for.
///
/// Separate from the fetch so the judgement is reachable over a local history:
/// the fetch is HTTPS-only (`fetch::get`), and this is the half that decides.
// A merge commit is a history the integration tier builds, so that tier judges
// this function's mutants.
#[must_use]
pub fn linearity(
    cache: &crate::config::ParseCache,
    root: &Path,
    tip: &str,
    head: &str,
    requires_line: bool,
) -> Linearity {
    if !gitwrite::carries(&cache.env(), root, tip, head) {
        return Linearity::Behind;
    }
    if !requires_line {
        return Linearity::Linear;
    }
    match gitwrite::merges_in(&cache.env(), root, tip, head) {
        None => Linearity::Unwalkable,
        Some(merges) if !merges.is_empty() => Linearity::Woven(merges),
        Some(_) => Linearity::Linear,
    }
}

/// Whether the committed authority at `root` records a trunk that refuses merge
/// commits — `[ci] required_linear_history`.
///
/// Through [`crate::config::authority_site`], as `worktree::declared_trunk`
/// reads `must_land_on`: `[ci]` is the projection of one host's ruleset, so no
/// override layer could change the answer.
///
/// **ONLY A CLAIMED `false` RELAXES IT.** An absent `batten.toml`, `[ci]` or key
/// is unclaimed, and unclaimed keeps the merge count at zero — the answer this
/// verb gave before the projection existed, and the stricter one. Reading
/// silence as "no rule" would weaken every tree that never wrote the key.
///
/// # Errors
///
/// A present `batten.toml` that will not load.
pub fn requires_line(cache: &crate::config::ParseCache, root: &Path) -> Result<bool> {
    let site = crate::config::authority_site(root, None);
    if !cache.files().is_file(&site.path) {
        return Ok(true);
    }
    Ok(crate::config::load_site(cache, &site)?
        .0
        .ci()
        .as_ref()
        .and_then(|ci| ci.required_linear_history)
        .unwrap_or(true))
}

/// Point the trunk's tracking ref at `branch`'s tip, which an accepted
/// fast-forward has just made the trunk (CLOUD-2085).
///
/// **No fetch, because none is needed.** A fast-forward moves the trunk to
/// exactly the head that was pushed, and that head is this branch's tip, so the
/// tracking ref can be written from local state. Before this the forge moved
/// `main` and the local ref stayed where the last fetch left it, so
/// `completion.unlanded` read the commits that had just landed as unlanded.
///
/// `Ok(false)` where the branch does not resolve: nothing landed from here to
/// record, which is not an error for a step that runs after the landing.
///
/// # Errors
///
/// When the repository cannot be read or the ref cannot be written.
pub fn record_landed_trunk(
    cache: &crate::config::ParseCache,
    root: &Path,
    reference: &str,
    branch: &str,
) -> Result<bool> {
    let Some(head) = crate::git::resolve_ref(&cache.env(), root, &format!("refs/heads/{branch}"))?
    else {
        return Ok(false);
    };
    gitwrite::set_ref(
        &cache.env(),
        root,
        &crate::lease::tracking_ref(&cache.env(), reference),
        &head,
    )?;
    Ok(true)
}

/// Delete the tracking refs the remote no longer advertises.
///
/// **THE PRODUCTION CALLER `stale_tracking` DID NOT HAVE** (review of #848). The
/// predicate was ported, tested and left unreached, so the predecessor's
/// `fetch --prune` had no successor at all — and the failure it prevents is
/// permanent rather than transient: a stale `origin/<branch>` makes
/// `--force-with-lease` reject forever, because the lease compares against a ref
/// naming a commit the remote deleted.
///
/// Here rather than in the driver because this is where the advertisement is,
/// and reading a second one to prune against would let the prune act on a staler
/// answer than the fetch it belongs to.
///
/// **NOTHING HERE IS FATAL, and that is the same posture `unwind_lap` takes.**
/// The caller is mid-replay with a moved base; a tracking ref that would not
/// list or would not delete must not replace that with an error. The next lap
/// takes another advertisement and tries again.
fn prune(cache: &crate::config::ParseCache, root: &Path, advertised: &[String]) {
    let Ok(local) = crate::git::refs(&cache.env(), root) else {
        return;
    };
    for reference in stale_tracking(
        &local,
        advertised,
        &crate::lease::tracking_prefix(&cache.env()),
    ) {
        let _ = gitwrite::delete_ref(&cache.env(), root, &reference);
    }
}

/// The remote-tracking refs this clone holds that the remote no longer
/// advertises.
///
/// **THE PRUNE, and it is load-bearing for a reason the predecessor measured
/// rather than assumed** (CLOUD-1338, conserving `fetch_main`'s `--prune`). A
/// stale `origin/<branch>` left behind after a merge makes `--force-with-lease`
/// reject **permanently**: the lease compares against this clone's tracking ref,
/// and a ref naming a commit the remote deleted can never match what the remote
/// now has.
///
/// Measured 2026-08-11, and it misled three readers at once: the push ("someone
/// else moved the branch" — nobody had), the harness stop hook ("20 unpushed
/// commits" on a branch whose true unlanded set was 1), and the lander's own
/// post-merge delete ("already gone, or the remote refused" — both halves were
/// live).
///
/// It belongs on the landing path rather than in each reader, and the
/// predecessor says why: the readers are not all ours, and only the loop knows
/// when the ref went stale.
///
/// **Pure, over two listings the caller already took.** The decision is a set
/// difference; taking it here means it tests without a remote, which is the same
/// split [`worthless`] and [`closes_the_tap`] make. [`prune`] is the caller —
/// purity is what makes this testable, never a reason to leave it unreached.
#[must_use]
pub fn stale_tracking(local: &[String], advertised: &[String], prefix: &str) -> Vec<String> {
    local
        .iter()
        .filter(|reference| reference.starts_with(prefix))
        .filter(|reference| {
            // THE BRANCH NAME, not the tracking name: the remote advertises
            // `refs/heads/x` where this clone holds `refs/remotes/origin/x`, and
            // comparing the two spellings directly prunes everything.
            let branch = reference.trim_start_matches(prefix);
            !advertised
                .iter()
                .any(|head| head.trim_start_matches("refs/heads/") == branch)
        })
        .cloned()
        .collect()
}

/// One lap's replay: advance the base, replay the branch onto it, record it.
///
/// # Errors
///
/// A fetch that will not complete, an odb that will not take what it brought, or
/// a replay that could not be attempted. **A conflict is not an error** — it is
/// [`Replay::Conflicted`], and reporting it as a failure is what would let a
/// caller's `?` turn the loop's one human stop into a stack trace.
/// `resolutions` names the paths a PERSON merged in the worktree, and is empty
/// for every lap: the driver passes `&[]` so an unattended loop can never apply
/// one, which is [`crate::gitwrite::rebase_resolving`]'s whole precondition.
pub fn replay(
    cache: &crate::config::ParseCache,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    reference: &str,
    branch: &str,
    resolutions: &[String],
) -> Result<Replay> {
    let tracking = crate::lease::tracking_ref(&cache.env(), reference);
    advance(cache, fixture, root, remote, reference, &tracking)?;
    replay_onto(cache, root, &tracking, branch, resolutions)
}

/// The half of [`replay`] that runs once the tracking ref is in place: rebase,
/// map, record.
///
/// **Split out so the property can be tested at all** (CLOUD-1708). The store
/// this writes is what `replay halt conflict` reads, and nothing drove a
/// REAL conflict through the writer and then read the record — every case
/// constructed a [`Replay`] and handed it to [`record`], which pins the writer
/// but not the path that reaches it. The one thing keeping that test from
/// existing was [`advance`]: it fetches over the forge's HTTP protocol, so an
/// end-to-end case would need a server rather than a repository.
///
/// The fetch is not what the row doubted, and it is the only inch this leaves
/// unexercised. Everything after it — the rebase, the mapping of each arm, and
/// the record — is one function a test can drive against a real conflicting
/// tree.
///
/// # Errors
///
/// A [`UsageError`] when the fetch cannot reach the tracking ref, when the
/// rebase cannot start, or when a `--resolve` entry names a path this replay
/// never conflicted on — the last is a usage error rather than a no-op, because
/// a resolution spent on the wrong path is a resolution the right one did not
/// get. An internal error when the record cannot be written.
pub fn replay_onto(
    cache: &crate::config::ParseCache,
    root: &Path,
    tracking: &str,
    branch: &str,
    resolutions: &[String],
) -> Result<Replay> {
    let from = pre_replay_head(cache, root, branch);
    let generated = generated_commands(cache, root)?;
    // IN A LAP WORKTREE THE REPLAY MOVES ONLY ITS DETACHED `HEAD` (CLOUD-2971):
    // the worktree shares every ref with the checkout, so rebasing the branch
    // there would move the agent's branch under it.
    let detached = resolutions.is_empty() && crate::lap_tree::is_lap_tree(&cache.env(), root);
    let reference = if detached {
        String::from("HEAD")
    } else {
        format!("refs/heads/{branch}")
    };
    let outcome = if detached {
        gitwrite::replay_detached(&cache.env(), root, "HEAD", tracking, tracking)
    } else {
        gitwrite::rebase_resolving(&cache.env(), root, &reference, tracking, resolutions)
    }
    .with_context(|| format!("land: replay {branch} onto {tracking}"))?;
    let replayed = match outcome {
        Rebase::Conflicted { commit, paths } => Replay::Conflicted { commit, paths },
        Rebase::Current => Replay::Current,
        Rebase::Replayed { head, commits } => Replay::Replayed {
            head: regenerate(cache, root, &reference, &generated)?.unwrap_or(head),
            commits,
            from,
        },
    };

    // RECORDED WHATEVER HAPPENED, INCLUDING THE CLEAN CASE. A store written only
    // on conflict cannot tell "this lap replayed cleanly" from "no lap has run",
    // and the module reads the LAST line precisely so a resolved conflict stops
    // refusing — which only works if the resolution writes a line of its own.
    record(
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        branch,
        &replayed,
    )?;
    Ok(replayed)
}

/// Each generated path and the argv that regenerates it (CLOUD-2904): every
/// path `.gitattributes` marks `merge=generated`, with its `[land.generated]`
/// row. Empty when no path is marked.
///
/// # Errors
///
/// A [`UsageError`] naming each marked path with no declared command: a replay
/// would take its replayed side and nothing would ever regenerate it. A present
/// `batten.toml` that will not load.
pub fn generated_commands(
    cache: &crate::config::ParseCache,
    root: &Path,
) -> Result<Vec<(String, Vec<String>)>> {
    let marked = gitwrite::generated_paths(root);
    if marked.is_empty() {
        return Ok(Vec::new());
    }
    let site = crate::config::authority_site(root, None);
    let declared = if cache.files().is_file(&site.path) {
        crate::config::load_site(cache, &site)?
            .0
            .land()
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |land| {
                land.generated.clone()
            })
    } else {
        std::collections::BTreeMap::new()
    };
    let missing: Vec<&str> = marked
        .iter()
        .filter(|path| declared.get(*path).is_none_or(Vec::is_empty))
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(crate::error::UsageError::raise(format!(
            "land: generated paths with no regenerate command: {} — `.gitattributes` marks \
             each `merge=generated`, and `[land.generated]` declares none for it",
            missing.join(", ")
        )));
    }
    Ok(marked
        .into_iter()
        .filter_map(|path| declared.get(&path).cloned().map(|argv| (path, argv)))
        .collect())
}

/// Regenerate each generated path in the replayed tree and commit the ones whose
/// bytes changed onto `reference` (CLOUD-2904), before anything verifies the
/// head. The new head, or `None` when nothing changed.
///
/// # Errors
///
/// A command that will not spawn or exits non-zero, named by its path, or a
/// commit that will not write.
pub fn regenerate(
    cache: &crate::config::ParseCache,
    root: &Path,
    reference: &str,
    generated: &[(String, Vec<String>)],
) -> Result<Option<String>> {
    if generated.is_empty() {
        return Ok(None);
    }
    // THE REPLAYED TREE IS THE CHILD'S DIRECTORY, published as a lap's tree is:
    // `exec` runs a child there and in no other, so the replayed generator
    // renders the replayed inputs, never the checkout's.
    let tree = [(
        String::from(crate::lap_tree::TREE_VAR),
        root.display().to_string(),
    )];
    for (path, argv) in generated {
        let code = crate::exec::run_in_env(cache, root, argv, &tree)
            .with_context(|| format!("land: regenerate {path}"))?;
        if code != crate::exit::ExitCode::Success {
            return Err(crate::error::UsageError::raise(format!(
                "land: regenerate {path}: its command exited {code:?}"
            )));
        }
    }
    let paths: Vec<String> = generated.iter().map(|(path, _)| path.clone()).collect();
    gitwrite::commit_regenerated(
        &cache.env(),
        root,
        reference,
        &paths,
        &format!("chore: regenerate {}", paths.join(", ")),
    )
    .context("land: commit the regenerated paths")
}

/// [`replay`], and on a conflict a candidate per conflicted path (CLOUD-1956).
///
/// Its own entry point, never a flag on [`replay`]: the LAP calls [`replay`], and
/// an unattended loop must not even be handed a merge to trust. Candidates land
/// under the git dir's `batten-propose/<commit>/`, so a second conflict at a later
/// commit cannot overwrite the one a person is reading.
///
/// # Errors
///
/// As [`replay`], plus a git dir that will not resolve or a candidate that will
/// not write.
pub fn replay_proposing(
    (cache, stores, files): (
        &crate::config::ParseCache,
        &dyn batten_facts::unit_store::Stores,
        &dyn crate::fsio::files::Files,
    ),
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    reference: &str,
    branch: &str,
    resolutions: &[String],
) -> Result<(Replay, Vec<gitwrite::Candidate>)> {
    let tracking = crate::lease::tracking_ref(&cache.env(), reference);
    advance(cache, fixture, root, remote, reference, &tracking)?;
    replay_onto_proposing(cache, stores, files, root, &tracking, branch, resolutions)
}

/// The half of [`replay_proposing`] after the fetch, for [`replay_onto`]'s reason:
/// it is what a test can drive against a real conflicting tree.
///
/// # Errors
///
/// As [`replay_onto`], plus a git dir that will not resolve or a candidate that
/// will not write.
pub fn replay_onto_proposing(
    cache: &crate::config::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    tracking: &str,
    branch: &str,
    resolutions: &[String],
) -> Result<(Replay, Vec<gitwrite::Candidate>)> {
    let into = crate::git::store_git_dir(&cache.env(), root)
        .context("land: the git dir holding proposals will not resolve")?
        .join("batten-propose");
    let from = pre_replay_head(cache, root, branch);
    let (outcome, candidates) = gitwrite::rebase_proposing(
        &cache.env(),
        root,
        &format!("refs/heads/{branch}"),
        tracking,
        resolutions,
        &into,
    )
    .with_context(|| format!("land: replay {branch} onto {tracking}"))?;
    let replayed = match outcome {
        Rebase::Conflicted { commit, paths } => Replay::Conflicted { commit, paths },
        Rebase::Current => Replay::Current,
        Rebase::Replayed { head, commits } => Replay::Replayed {
            head,
            commits,
            from,
        },
    };
    record(&cache.env(), stores, files, root, branch, &replayed)?;
    Ok((replayed, candidates))
}

/// What a `--propose` stop adds to [`conflict_stop`]: one line per conflicted
/// path, naming its candidate and shapes or saying none exists (CLOUD-1956).
///
/// Pointers only (rule 4): the path, the file and the shape tokens, never a byte
/// of either side. A path with no candidate is SAID, not skipped, so a reader
/// never mistakes a short list for a complete one.
#[must_use]
pub fn proposal_lines(reference: &str, candidates: &[gitwrite::Candidate]) -> Vec<String> {
    let mut lines = Vec::with_capacity(candidates.len() + 1);
    for candidate in candidates {
        match &candidate.proposal {
            Some((file, shapes)) => {
                let shapes: Vec<&str> = shapes.iter().map(|shape| shape.as_str()).collect();
                lines.push(format!(
                    "land: proposed {} ({}) at {}",
                    candidate.path,
                    shapes.join(","),
                    file.display()
                ));
            }
            None => lines.push(format!(
                "land: no candidate for {} — a region matched no known shape; merge it by hand",
                candidate.path
            )),
        }
    }
    if candidates
        .iter()
        .any(|candidate| candidate.proposal.is_some())
    {
        lines.push(format!(
            "land: read each candidate, then: batten land replay {reference} --resolve <path>=<file> — a candidate is never applied for you"
        ));
    }
    lines
}

/// Append this lap's outcome to the branch's record.
///
/// PUBLIC BECAUSE THE SECOND TIER HAS TO DRIVE IT. `replay` needs a real remote,
/// so a compiled-binary case cannot reach this writer through it — and a case
/// that fabricated the store instead would assert the very shape the engine may
/// be unable to produce, which is the failure `rules/policy-modules.md`
/// records for exactly this pair. `crates/batten/tests/it/land.rs` writes through
/// here and reads back through `batten check`, so the writer and the vendored
/// module meet over the engine rather than over a fixture somebody typed.
///
/// APPEND, NEVER REPLACE, because the store is a HISTORY and the predicate over
/// it reads the last line: a lap that conflicted and a later lap that resolved
/// the conflict are two facts, and a store keeping only the newer one cannot say
/// that the older was ever true. `record::store` replaces, which is right for the
/// stores that answer "what is the current state" and wrong for this one.
///
/// # Errors
///
/// A store directory or file that will not open or append.
pub fn record(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    outcome: &Replay,
) -> Result<()> {
    append_lap_record(
        env,
        stores,
        files,
        root,
        branch,
        std::slice::from_ref(&outcome.line()),
    )
}

/// Append the disk watcher's lines (`disk-collected …`, `disk-unlink-ms …`) to
/// this branch's lap record as each collection ends (CLOUD-2197, CLOUD-2782):
/// the watcher's record sink calls it from the collection's own thread, one
/// batched append per collection, so its lines never interleave with a lap's.
///
/// # Errors
///
/// A record that cannot be written.
pub fn record_disk(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    lines: &[String],
) -> Result<()> {
    append_lap_record(env, stores, files, root, branch, lines)
}

/// Whether `step`'s answer ends a held lap, and with which code (CLOUD-2783).
///
/// Only a FINAL verify does: `0` green or `2` refused. A verify's `3` is not a
/// verdict — a reclaimed or voided gate laps exactly as it does unheld — and no
/// other step holds, so the replay before it still runs and nothing after it
/// (the lease, the push, the ready) is ever entered.
#[must_use]
pub fn held_after(step: Step, code: crate::exit::ExitCode) -> Option<crate::exit::ExitCode> {
    use crate::exit::ExitCode;
    (step == Step::Verify && matches!(code, ExitCode::Success | ExitCode::Violation))
        .then_some(code)
}

/// A held lap's record line: its head, then the wall time of its entry and of
/// each step it ran, in order (CLOUD-2783). The phase that dominates an
/// unchanged-head lap is read off this line, never guessed.
#[must_use]
pub fn held_line(head: &str, entry_ms: u128, phases: &[(Step, u128)]) -> String {
    phases.iter().fold(
        format!("held {head} entry-ms={entry_ms}"),
        |mut line, (step, ms)| {
            use std::fmt::Write as _;
            let _ = write!(line, " {}-ms={ms}", step.as_str());
            line
        },
    )
}

/// `land lap --hold` and its clock (CLOUD-2783): whether a final verify ends
/// the landing, and what the entry and each step of the last lap cost.
#[derive(Debug)]
pub struct Hold {
    on: bool,
    started: std::time::Instant,
    entry_ms: Option<u128>,
    phases: Vec<(Step, u128)>,
}

impl Hold {
    /// A landing that began now, held or not.
    #[must_use]
    pub fn new(on: bool) -> Self {
        Self {
            on,
            started: std::time::Instant::now(),
            entry_ms: None,
            phases: Vec::new(),
        }
    }

    /// A lap opens: the entry is the time to the first one, and each lap's
    /// phases start afresh.
    pub fn lap(&mut self) {
        let started = self.started;
        self.entry_ms
            .get_or_insert_with(|| started.elapsed().as_millis());
        self.phases.clear();
    }

    /// Run one step, keeping its wall time.
    pub fn time<T>(&mut self, step: Step, run: impl FnOnce() -> T) -> T {
        let began = std::time::Instant::now();
        let answer = run();
        self.phases.push((step, began.elapsed().as_millis()));
        answer
    }

    /// The code a held lap ends with after `step` answered `code`, or `None`.
    #[must_use]
    pub fn after(&self, step: Step, code: crate::exit::ExitCode) -> Option<crate::exit::ExitCode> {
        held_after(step, code).filter(|_| self.on)
    }

    /// The held lap's record line for `head`.
    #[must_use]
    pub fn line(&self, head: &str) -> String {
        held_line(head, self.entry_ms.unwrap_or_default(), &self.phases)
    }
}

/// The lap-record name of a phase a kill can land inside (CLOUD-2970 part 1):
/// `phase <name> <sha>` is written as it is entered. `None` for a step that
/// is not one of those phases.
#[must_use]
pub const fn phase_name(step: crate::pipeline::Step) -> Option<&'static str> {
    use crate::pipeline::Step;
    match step {
        Step::Lease => Some("lease"),
        Step::Push => Some("push"),
        Step::Ready => Some("ready"),
        Step::Wait => Some("wait"),
        Step::FastForward => Some("fast-forward"),
        _ => None,
    }
}

/// Append one line (a held lap, an engine use) to this branch's lap record, through the record's
/// one door.
///
/// # Errors
///
/// A record that cannot be written.
pub fn record_line(
    env: &batten_ambient::host::HostEnv,
    (stores, files): (
        &dyn batten_facts::unit_store::Stores,
        &dyn crate::fsio::files::Files,
    ),
    root: &Path,
    branch: &str,
    line: &str,
) -> Result<()> {
    append_lap_record(env, stores, files, root, branch, &[line.to_owned()])
}

/// Append `lines` (a lap's ledger rows) to this branch's lap record in one write.
///
/// # Errors
///
/// A record that cannot be written.
pub fn record_lines(
    env: &batten_ambient::host::HostEnv,
    (stores, files): (
        &dyn batten_facts::unit_store::Stores,
        &dyn crate::fsio::files::Files,
    ),
    root: &Path,
    branch: &str,
    lines: &[String],
) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    append_lap_record(env, stores, files, root, branch, lines)
}

/// Append `lines` to this branch's lap record, through [`crate::recorder::append_lap`].
fn append_lap_record(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    lines: &[String],
) -> Result<()> {
    crate::recorder::append_lap(env, stores, files, root, branch, lines)
}

/// The branch's sha before a replay rewrites it, or `-` — the record's
/// could-not-look spelling — when the ref will not resolve.
fn pre_replay_head(cache: &crate::config::ParseCache, root: &Path, branch: &str) -> String {
    if crate::lap_tree::is_lap_tree(&cache.env(), root) {
        return crate::git::head_commit(&cache.env(), root).unwrap_or_else(|_| String::from("-"));
    }
    crate::git::resolve_ref(&cache.env(), root, &format!("refs/heads/{branch}"))
        .ok()
        .flatten()
        .unwrap_or_else(|| String::from("-"))
}

/// Every partition of this branch's lap record, oldest file first, as one list.
///
/// **NOT ONLY THE CURRENT CLAIM'S FILE**, which is what this read before. A claim
/// re-minted mid-branch (a second row pulled onto it) moves [`append`] to a fresh
/// partition (CLOUD-1300), and the replays and pushes this clone recorded under
/// the old claim vanished with it. The lease asks whether THIS CLONE produced
/// what the remote holds, and a re-claim does not change the answer. Measured on
/// #1073: claiming CLOUD-2082 hid three replays and `land push` refused the
/// clone's own head. Whatever it reads, admission still requires containment or
/// an exact sha this clone pushed, so an older partition can only admit this
/// clone's own work.
pub(crate) fn branch_lap_lines(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
) -> Vec<String> {
    let Ok(git_dir) = crate::git::store_git_dir(env, root) else {
        return Vec::new();
    };
    let unpartitioned = crate::recorder::record_path(&git_dir, LAP_RECORD, branch, None);
    let (Some(dir), Some(name)) = (
        unpartitioned.parent(),
        unpartitioned.file_name().and_then(|name| name.to_str()),
    ) else {
        return Vec::new();
    };
    let prefix = format!("{name}.");
    let Ok(entries) = files.list(dir) else {
        return Vec::new();
    };
    // Oldest partition first, by the seam's change identity (its modification
    // time): a later claim's lines land after an earlier one's.
    let mut partitions: Vec<(std::time::Duration, std::path::PathBuf)> = entries
        .into_iter()
        .filter(|file| file == name || file.starts_with(&prefix))
        .filter_map(|file| {
            let path = dir.join(file);
            let (_, modified) = files.identity(&path)?;
            Some((modified, path))
        })
        .collect();
    partitions.sort();
    partitions
        .iter()
        .filter_map(|(_, path)| {
            files
                .open(path)
                .map(crate::fsio::stream::lines_of)
                .ok()?
                .collect::<std::io::Result<Vec<_>>>()
                .ok()
        })
        .flatten()
        .collect()
}

/// Whether `ancestor` is reachable from `tip` — every commit it carries is
/// already in `tip`'s history.
fn tip_contains(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    tip: &str,
    ancestor: &str,
) -> bool {
    ancestor == tip
        || crate::git::commits_in_range(env, root, tip, ancestor)
            .is_ok_and(|outside| outside.is_empty())
}

/// Whether a push of `head` may replace `remote` on this branch (CLOUD-2056).
///
/// **THE ASSERTION A LEASE MAKES, which the advertised-value CAS dropped.** The
/// swap is atomic, but an `old` read a moment before the push asserts nothing
/// about what this clone has seen: a sibling commit pushed an hour earlier is
/// overwritten silently. So the remote's value is admitted only when nothing on
/// it is work this clone never saw — when it is:
///
/// - the sha this clone itself last pushed to the branch (the latest
///   `push landed` line), which is also what the speculation unwind corrects;
/// - contained in the head a replay rewrote (the latest `rebase replayed`
///   line's `from`, for a replay whose result `head` still carries); or
/// - contained in `head` itself, a plain fast-forward.
///
/// An absent remote ref is admitted: there is nothing to lose, and the
/// receive-pack CAS still refuses if it appears before the swap.
#[must_use]
pub fn head_admitted(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    remote: &str,
    head: &str,
) -> bool {
    if remote == crate::lease::ZERO || tip_contains(env, root, head, remote) {
        return true;
    }
    // A REWIND IS NEVER ADMITTED (CLOUD-2971). A head the remote already
    // carries, behind it, adds nothing and removes every commit past it — the
    // frozen lap that moved the shared branch back to 3f59075ae and dropped four
    // siblings' commits. No record below can admit it: a `push landed` line or a
    // replay chain only says this clone saw the remote, never that losing what
    // is past the head is wanted. The remote moved; the lap laps again.
    if tip_contains(env, root, remote, head) {
        return false;
    }
    let lines = branch_lap_lines(env, files, root, branch);
    let last_pushed = lines.iter().rev().find_map(|line| {
        let columns: Vec<&str> = line.split(' ').collect();
        (columns.len() == 4 && columns[0] == "push" && columns[1] == "landed")
            .then(|| columns[2].to_owned())
    });
    if last_pushed.as_deref() == Some(remote) {
        return true;
    }
    // PUSHED BY HAND, THEN REPLAYED (CLOUD-2089). A head this clone pushed with
    // plain `git` leaves no `push landed` line, and a replay that lap recorded
    // from a different head leaves no `from` naming it — so the remote read as a
    // sibling's work and every lap's push was refused while the gate passed.
    // Every commit on it being a change `head` already carries is the same
    // admission by patch identity rather than by record.
    if crate::git::patches_contained(env, root, head, remote) {
        return true;
    }
    // THE REPLAYS CHAIN, newest first. A branch replayed twice before it pushes
    // carries a `from` its head no longer contains: the second replay rewrote the
    // first one's result. So each replay whose result a reached head carries adds
    // its own `from` to the reached set, and the remote is admitted when any
    // reached head contains it. Measured on #1073: three replays, and the remote
    // still read the head the first one rewrote.
    let mut reached = vec![head.to_owned()];
    for line in lines.iter().rev() {
        let columns: Vec<&str> = line.split(' ').collect();
        if columns.len() == 4
            && columns[0] == "rebase"
            && columns[1] == "replayed"
            && columns[3] != "-"
            && reached
                .iter()
                .any(|tip| tip_contains(env, root, tip, columns[2]))
        {
            reached.push(columns[3].to_owned());
        }
    }
    reached[1..]
        .iter()
        .any(|tip| tip_contains(env, root, tip, remote))
}

/// Which arm of the lap's raced wait an answer came from (CLOUD-1338).
///
/// # The race, and why it is two arms rather than one wait
///
/// A lap asks two questions at once — *is this commit green?* and *is this
/// commit still landable?* — and whichever answers first decides. The loser's
/// answer is **voided**: the moment the base advances, the run in flight is
/// spend for a verdict nobody will read, and the next lap's push supersedes it
/// through the forge's own cancel-in-progress, which is why nothing here cancels
/// a run by hand.
///
/// The arms are named rather than numbered because the record is what
/// `wait read both` reads, and a reviewer chasing a refusal needs to
/// know WHICH question answered, not that some arm did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    /// Is the commit green? — the check-run roster's verdict.
    Green,
    /// Has the base moved out from under it? — the staleness question.
    Stale,
}

impl Arm {
    /// The token this arm writes into the record's second column.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Stale => "stale",
        }
    }
}

/// One arm's answer, or its silence.
///
/// **A LOSER IS RECORDED, AND RECORDING IT IS THE POINT.** The obvious shape is
/// to write down only the arm that won — and then a lap that read both is
/// indistinguishable from a lap that raced properly, because the record looks
/// the same either way. Writing the loser as an explicit could-not-look is what
/// makes the difference legible to a module: two answers is a defect, one answer
/// beside one silence is the design working.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// Which question this is.
    pub arm: Arm,
    /// What it answered, or `None` where it was abandoned unread — the loser of
    /// the race, or a poller that could not reach the forge.
    pub verdict: Option<String>,
    /// The commit the question was about.
    pub sha: String,
}

impl Answered {
    /// The record line this answer writes.
    ///
    /// Four columns, `wait <arm> <verdict> <sha>`, which is the layout
    /// `wait read both` reads. Stated in both places rather than derived
    /// for the reason its sibling gives: the module is vendored into every
    /// consumer's binary and this writer is one consumer of it, so neither can be
    /// the other's authority.
    ///
    /// POINTER-ONLY (rule 4): an arm token, a verdict token and a sha. Never a
    /// check's log body, and never the forge's payload.
    #[must_use]
    pub fn line(&self) -> String {
        let verdict = self.verdict.as_deref().unwrap_or("-");
        format!("wait {} {verdict} {}", self.arm.token(), self.sha)
    }
}

/// How a lap's wait ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waited {
    /// The green question answered first: every required check is terminal.
    Green {
        /// The forge's verdict, as a token.
        verdict: String,
    },
    /// The green question answered, and the answer was no.
    ///
    /// **THE ARM THAT WAS MISSING, and its absence was not a gap in the type but
    /// an hour of runner time per lap.** The green arm broke only on
    /// `Verdict::Green`, so a red required check was indistinguishable from a
    /// pending one: the loop asked its whole count — 3600 by default, a bound
    /// since removed (CLOUD-2253 A2) — and then reported no answer, which lapped.
    /// A branch with one failing
    /// test therefore bought a fresh matrix per lap and waited out an hour on
    /// each. The predecessor stopped on red, and `tests/land.bats` says so in as
    /// many words: *"red CI stops the lap without asking for the merge"*.
    Red {
        /// Which required checks failed, as pointers. Never a log line —
        /// [`crate::checks_green::Finding`] has nowhere to put one.
        findings: Vec<crate::checks_green::Finding>,
    },
    /// The staleness question answered first: the base moved, so the run in
    /// flight is already spend for a verdict nobody will read.
    Stale {
        /// Where the base points now.
        base: String,
    },
    /// The green question answered, and the answer was that no answer is coming.
    ///
    /// **THE STATE THAT HELD THE FLEET'S LEASE (CLOUD-497).** Every required check
    /// is terminal and at least one required name's newest run is masked, so the
    /// reading cannot change without a new event. Lapping this re-asks a
    /// question already closed while
    /// `refs/heads/batten-land-lock` renews off a live process rather than off
    /// progress — so one branch in an unrecognised dead end stopped every other
    /// session from landing for as long as its process stayed alive.
    ///
    /// **Separate from `Unread` although both exit `3`,** because the exit
    /// code is not the discriminator here and never was: `seen` is. That is
    /// already how a red reading is told from a stale one in the same cell, and
    /// [`progress_of`] is the one table over the pair.
    /// The forge answered none of the first
    /// [`crate::pr_watch::UNANSWERED_BEFORE_REFUSING`] asks (CLOUD-1215), so no
    /// reading was taken at all. A FAULT, never a wait outcome (CLOUD-2253 A2):
    /// it names the fault and stops, and never re-drafts or cancels.
    Unread,
    DeadEnd {
        /// Which required names are masked, as pointers.
        findings: Vec<crate::checks_green::Finding>,
    },
    /// The forge refused the checks read outright — `401`, `403` or `404` — on
    /// the ask it answered so (CLOUD-2253 A2). An answer, not a could-not-look:
    /// the credential or the repository is wrong, so the wait fails on the first
    /// one and names its status rather than asking again.
    Refused {
        /// The status the forge answered.
        status: u16,
    },
    /// The pull request's head moved off the sha being waited on: somebody
    /// pushed the branch, so this sha's runs answer about a head nobody will
    /// land (CLOUD-2253 A2).
    Moved {
        /// Where the pull request's head points now.
        head: String,
    },
    /// The branch has no open pull request any more: it was closed or merged
    /// under the wait (CLOUD-2253 A2). Nothing further will be asked of it.
    Closed,
}

/// Whether the undo cancels the runs still spending on this head.
///
/// **NOT ON A RED HEAD.** A red check means the head needs a fix and a fresh
/// matrix, so cancelling its siblings saves only their remaining tail, and it
/// throws away the verdicts already paid for. Measured on #928: `windows` went red
/// and the undo cancelled the run carrying `musl` and `macos` mid-flight, so the
/// next lap bought a whole matrix to learn what those two would have said
/// minutes later. Every other stop still cancels: a stale base makes the whole
/// run waste, and an unanswered or dead-end wait has nothing to wait for.
///
/// An UNREAD wait keeps its runs too (CLOUD-1215): nobody read them, so nothing
/// says they are waste.
#[must_use]
pub const fn abandons_the_runs(seen: Option<TapVerdict>) -> bool {
    !matches!(seen, Some(TapVerdict::Red | TapVerdict::Unread))
}

/// Whether a dead end read after a fresh ready is about the ready's own runs.
///
/// **A READY'S RUNS REGISTER SECONDS AFTER IT FIRES** (CLOUD-497's dead end,
/// read too early). Measured on #928: the lap readied, and its first read found
/// only the draft-era runs, every one `skipped` and terminal. That is a closed set
/// with a masked name, so the wait stopped with "no verdict is coming" and
/// re-drafted the pull request while the eleven runs the ready had bought were
/// already starting.
///
/// So after a fresh ready, a dead end is believed only once EVERY name it masks
/// has registered a run the first reading did not hold. Until then it is the
/// state the wait exists to sit in. A required name whose run never registers is
/// decided on the head's check suites instead (`never_emitted`, CLOUD-2253 A2):
/// every suite registered and concluded with the name absent is a dead end, and
/// no count of asks stands in for that event.
///
/// **EACH MASKED NAME, NOT ANY REQUIRED ONE** (CLOUD-2189). Believing the dead
/// end once any required name re-registered stopped a consumer's lap three
/// times: its fast jobs register within seconds of the ready, but its fan-in `final`
/// registers only after every job it needs has finished, so for most of the run
/// the newest `final` was still the draft-era skip. The dead end named `final`;
/// only a `final` the ready bought can confirm it.
#[must_use]
pub fn registered_since(
    before_ready: Option<&std::collections::BTreeSet<u64>>,
    runs: &[crate::checks_green::Run],
    masked: &[crate::checks_green::Finding],
) -> bool {
    before_ready.is_none_or(|seen| {
        masked.iter().all(|finding| {
            runs.iter()
                .any(|run| run.name == finding.check && !seen.contains(&run.id))
        })
    })
}

/// Ask both questions concurrently and take whichever answers first.
///
/// # The race is a race
///
/// Two arms, each its own conditional poll, run in a [`std::thread::scope`] and
/// report through one channel; the first message decides the lap. `ci-wait ∥
/// main-watch` is what the predecessor did and the reason is economic: the
/// moment `main` advances, the run in flight is already waste — its verdict
/// cannot be used, the fast-forward bot will refuse, and every remaining second
/// of that run is billed. Learning that only after the green arm's round trip
/// costs a lap.
///
/// **AN EARLIER REVISION OF THIS FUNCTION ALTERNATED THE ARMS IN ONE LOOP AND
/// ARGUED THAT WAS STRICTLY BETTER. IT WAS NOT.** The argument ran: a scoped join
/// would hang on the loser and a detached one would keep spending rate limit, so
/// alternating is the only shape available without a second authority. Both
/// halves are answered by the shape below rather than by taste. The loser is not
/// joined-while-blocked: it checks [`std::sync::atomic::AtomicBool`] at its own
/// interval boundary, which is a bounded wait it was already taking, so the scope
/// closes without hanging. And it spends nothing after the winner speaks,
/// because it stops asking — the flag is read before the request, never after.
///
/// The alternating loop also serialised the two round trips, so the staleness
/// answer was always at least one green-arm round trip late. That is the latency
/// the race exists to remove.
///
/// # NO BOUND BUT THE EVENTS (CLOUD-2253 A2)
///
/// Neither arm counts its asks. The wait ends on a terminal reading — Green,
/// Red, a dead end, the trunk moving, the pull request's head moving, or it
/// closing — or on a forge fault, named. A budget of asks was a deadline in
/// other units over a wait CI already bounds itself. The delay between asks is
/// the server's own interval, conditional requests answered `304`.
///
/// `primed` is a check-runs reading of this head the lap already took — Ready's
/// (CLOUD-2253 A7) — answering the first ask in place of a second read.
/// `branch` names the pull request whose head and state the wait also reads;
/// `None` reads neither.
///
/// Beside its verdict, the [`RedReading`] a red one was taken over
/// (CLOUD-2270): which failed runs a push over this head owes a read, and which
/// checks the stop abandoned still running.
///
/// # Errors
///
/// Only for a stream that will not accept output. **Every failure to reach the
/// forge is a could-not-look**: the arm reports nothing that cycle and asks
/// again, until the forge has answered none of
/// [`crate::pr_watch::UNANSWERED_BEFORE_REFUSING`] asks.
pub fn wait_reading(
    fixture: &crate::rest::Fixture,
    (config, roster, trunk): (
        &crate::pr_watch::Config,
        &crate::checks_green::Roster,
        &crate::main_watch::Config,
    ),
    (fresh_ready, branch): (bool, Option<&str>),
    primed: Option<crate::rest::Answer>,
    heartbeat: &(dyn Fn(u64) + Sync),
    out: &mut dyn std::io::Write,
) -> Result<(Waited, RedReading)> {
    let pulls = branch.map(|branch| {
        let owner = config.repo.split('/').next().unwrap_or(&config.repo);
        format!(
            "repos/{}/pulls?head={owner}:{branch}&state=open&per_page=1",
            config.repo
        )
    });
    let pull = |etag: Option<&str>| {
        pulls
            .as_deref()
            .and_then(|path| crate::rest::get(fixture, path, etag))
    };
    let suites_path = format!(
        "repos/{}/commits/{}/check-suites?per_page=100",
        config.repo, config.sha
    );
    let suites = |etag: Option<&str>| crate::rest::get(fixture, &suites_path, etag);
    // THE HOST'S CLOCK: no run value reaches the wait yet (AU30).
    let clock = batten_ambient::clock::Clock::host();
    raced(
        (config, roster, trunk),
        fresh_ready,
        heartbeat,
        out,
        &Waiting {
            checks: &|etag| crate::pr_watch::read(fixture, config, etag),
            trunk: &|etag| crate::main_watch::read(fixture, trunk, etag),
            pause: &|seconds, stop| crate::pr_watch::pause_until(&clock, seconds, stop),
            primed,
            pull: pulls.is_some().then_some(&pull as Reader<'_>),
            suites: Some(&suites),
        },
    )
}

/// One conditional read: the validator in, the answer or could-not-look out.
type Reader<'a> = &'a (dyn Fn(Option<&str>) -> Option<crate::rest::Answer> + Sync);

/// Where [`wait_reading`] reads and how it pauses: the forge and the crate's
/// one clock in production, canned answers and a recorder in a case.
///
/// **THE SEAM IS THE RACE'S OWN INPUTS** (CLOUD-2509). Both arms run on
/// threads the race spawns, so a thread-scoped fixture never reached them, and
/// the pause was observable only as elapsed time, which the clock census
/// refuses to assert. Handed in, each read is an answer a case chose and each
/// pause an interval it can count.
struct Waiting<'a> {
    /// The checks arm's read.
    checks: Reader<'a>,
    /// The staleness arm's read.
    trunk: Reader<'a>,
    /// The wait between asks, abandoned when the flag is raised.
    pause: &'a (dyn Fn(f64, &std::sync::atomic::AtomicBool) + Sync),
    /// A reading of the checks the lap already took, answering the first ask
    /// (CLOUD-2253 A7). Never after a ready fired: its runs are not in it.
    primed: Option<crate::rest::Answer>,
    /// The branch's open pull request, read beside the trunk on its interval:
    /// its head moving or its closing ends the wait (CLOUD-2253 A2). `None`
    /// where no branch was named, which reads nothing.
    pull: Option<Reader<'a>>,
    /// The head's check suites, read when a required name has no run: every
    /// suite registered and concluded with the name still absent means no
    /// workflow emits it for this head (CLOUD-2253 A2). `None` reads nothing.
    suites: Option<Reader<'a>>,
}

/// The ids of the check suites a reading names, and whether every one of them
/// has completed, or `None` where no reading was taken (CLOUD-2253 A2).
fn suites_reading(
    answer: Option<&crate::rest::Answer>,
) -> Option<(std::collections::BTreeSet<u64>, bool)> {
    let answer = answer.filter(|answer| answer.is_reading())?;
    let document: batten_facts::json::Value = batten_facts::json::from_str(&answer.body).ok()?;
    let suites = document.get("check_suites")?.as_array()?;
    let ids = suites
        .iter()
        .filter_map(|suite| suite.get("id").and_then(batten_facts::json::Value::as_u64))
        .collect();
    let closed = suites.iter().all(|suite| {
        suite
            .get("status")
            .and_then(batten_facts::json::Value::as_str)
            == Some("completed")
    });
    Some((ids, closed))
}

/// Whether a suites reading proves the unregistered names are emitted by no
/// workflow for this head (CLOUD-2253 A2): at least one suite, every one
/// concluded, and — after a fresh ready — one the first reading did not hold,
/// so the ready's own workflows are among them. `before` is filled from the
/// first reading after a fresh ready.
fn never_emitted(
    reading: Option<(std::collections::BTreeSet<u64>, bool)>,
    fresh_ready: bool,
    before: &mut Option<std::collections::BTreeSet<u64>>,
) -> bool {
    let Some((ids, closed)) = reading else {
        return false;
    };
    let registered = if fresh_ready {
        match before {
            None => {
                *before = Some(ids.clone());
                false
            }
            Some(seen) => ids.iter().any(|id| !seen.contains(id)),
        }
    } else {
        true
    };
    closed && !ids.is_empty() && registered
}

/// The required names `runs` holds no run of, less the ones the roster lets be
/// absent (CLOUD-2253 A2): what a head no workflow emits for is missing.
fn run_less(
    runs: &[crate::checks_green::Run],
    roster: &crate::checks_green::Roster,
) -> Vec<String> {
    roster
        .required
        .iter()
        .filter(|name| !roster.absent_ok.contains(name))
        .filter(|name| !runs.iter().any(|run| &run.name == *name))
        .cloned()
        .collect()
}

/// What one reading of the branch's open pull request says about a wait on
/// `sha` (CLOUD-2253 A2): `Closed` when the forge answered and holds none,
/// `Moved` when its head is another sha, and `None` — keep waiting — on an
/// open pull request still at `sha` or a reading that could not be taken.
fn pull_ended(answer: Option<&crate::rest::Answer>, sha: &str) -> Option<Waited> {
    let answer = answer.filter(|answer| answer.is_reading())?;
    let document: batten_facts::json::Value = batten_facts::json::from_str(&answer.body).ok()?;
    let entries = document.as_array()?;
    let Some(entry) = entries.first() else {
        return Some(Waited::Closed);
    };
    let head = entry
        .pointer("/head/sha")
        .and_then(batten_facts::json::Value::as_str)?;
    (head != sha).then(|| Waited::Moved {
        head: head.to_owned(),
    })
}

/// Where [`checks_arm`] reports: the race's channel and flag, and the slot a red
/// verdict's reading rides in.
struct Report<'a> {
    /// The race's one channel; the first message is the verdict.
    send: std::sync::mpsc::Sender<Waited>,
    /// Raised by whichever arm answers, read by both after every reading.
    stop: &'a std::sync::atomic::AtomicBool,
    /// The reading a red verdict was taken over (CLOUD-2270).
    red: &'a std::sync::Mutex<RedReading>,
}

impl Report<'_> {
    /// Answer the race, unless the other arm already did.
    fn answer(&self, waited: Waited) {
        if !self.stop.swap(true, std::sync::atomic::Ordering::Relaxed) {
            drop(self.send.send(waited));
        }
    }

    /// Whether the other arm answered.
    fn answered(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The statuses that are the forge refusing the read rather than failing to
/// answer it (CLOUD-2253 A2): the credential or the repository is wrong, and
/// asking again changes neither.
fn refused_read(answer: Option<&crate::rest::Answer>) -> Option<u16> {
    answer
        .map(|answer| answer.status)
        .filter(|status| matches!(status, 401 | 403 | 404))
}

/// The green arm of [`raced`]: the checks, on the forge's interval, until a
/// terminal answer or the other arm's.
///
/// **NO ASK COUNT ENDS IT** (CLOUD-2253 A2). A budget of asks at a fixed
/// interval is a deadline in other units, on a wait whose real end is an event:
/// CI bounds itself (each job's timeout, the forge's own run limits), and a
/// matrix longer than the budget was abandoned every lap. The arm ends on Green,
/// Red or a dead end, on a refused read, or on a forge that answered nothing at
/// all — the last two faults, named, never a wait outcome.
///
/// Lifted out of [`raced`] for `clippy::too_many_lines`, the remedy
/// [`watch_arm`] took for the same lint: one nameable arm of the race.
fn checks_arm(
    (config, roster): (&crate::pr_watch::Config, &crate::checks_green::Roster),
    fresh_ready: bool,
    heartbeat: &(dyn Fn(u64) + Sync),
    waiting: &Waiting<'_>,
    report: &Report<'_>,
) {
    let mut poll = crate::pr_watch::Poll::default();
    // The runs already on the head when a fresh ready's wait first read
    // it; see `registered_since`. `None` until that first reading.
    let mut before_ready: Option<std::collections::BTreeSet<u64>> = None;
    // And the check suites on it then, for `never_emitted`'s reason.
    let mut suites_before: Option<std::collections::BTreeSet<u64>> = None;
    // THE FIRST ASK IS ANSWERED BY READY'S READING WHERE THERE IS ONE
    // (CLOUD-2253 A7): the same head, read moments ago, and its validator makes
    // the second ask a conditional one.
    let mut primed = waiting.primed.clone();
    // EVERY ARM READS ONCE BEFORE IT ASKS WHETHER THE OTHER ANSWERED
    // (CLOUD-2936): the race decides which verdict is sent, never whether an
    // arm looked. A check before the first read made that a draw between two
    // thread starts, and the losing arm's read ran on one recording of
    // unchanged code and not the next. A late answer is dropped ([`Report::answer`]).
    loop {
        // The conditional read is `pr_watch`'s, so the argv, the client
        // and the empty-string-on-failure posture stay its business and
        // this arm only decides when to ask.
        let raw = primed.take().or_else(|| (waiting.checks)(poll.etag()));
        if let Some(status) = refused_read(raw.as_ref()) {
            report.answer(Waited::Refused { status });
            return;
        }
        let interval = poll.absorb(raw.as_ref(), config.interval);
        // THE HOLDER'S HEARTBEAT, AND THIS LOOP IS THE ONLY PLACE THAT
        // SPENDS REAL TIME (review of #848). A lap acquires its lease
        // once and then waits out a whole matrix here, so without a beat
        // the TTL lapses mid-wait and a rival takes a lease this process
        // still believes it holds. The predecessor backgrounded a
        // heartbeat process; this is that obligation, in the one loop
        // whose iterations are seconds rather than microseconds.
        //
        // A CALLBACK RATHER THAN A `lease` CALL, because `land` must not
        // depend on `lease` — `module-layering` refuses the edge, and
        // the caller is where the terms and this clone's identity
        // already live. It decides its own cadence; this only says WHEN
        // there is time to spend.
        //
        // IT CARRIES THE READING'S SIGNATURE, WHICH IS WHAT KEEPS A
        // HEALTHY WAIT FROM READING AS A STALL (CLOUD-1703). The lease's
        // progress token is a `phase_since`/`sig_at` pair, and neither
        // moves inside this loop — the phase was pushed once on entry, so
        // a wait longer than the stall bound published an unchanging
        // token and a rival could take the lease from a lap that was
        // healthily watching CI. The signature moves when the CHECK RUNS
        // move, which is the thing whose gaps that bound was measured
        // against. Still a number and not a lease call: what the caller
        // does with it stays the caller's.
        heartbeat(poll.signature());
        if fresh_ready && before_ready.is_none() && !poll.runs().is_empty() {
            before_ready = Some(poll.runs().iter().map(|run| run.id).collect());
        }
        // A FORGE THAT ANSWERS NOTHING IS A FAULT, NAMED, NEVER A WAIT OUTCOME
        // (CLOUD-1215, CLOUD-2253 A2). `pr_watch::watch`'s never-answered bound,
        // kept only as the fault's exit: it never re-drafts or cancels.
        if poll.unanswered_from_the_start() >= crate::pr_watch::UNANSWERED_BEFORE_REFUSING {
            report.answer(Waited::Unread);
            return;
        }
        // EVERY TERMINAL ANSWER ENDS THE WAIT, not only the one the lap
        // hopes for. Breaking on `Green` alone made a red head
        // byte-identical to a pending one.
        match crate::checks_green::decide(poll.runs(), roster) {
            Ok(crate::checks_green::Verdict::Green) => {
                report.answer(Waited::Green {
                    verdict: String::from("green"),
                });
                return;
            }
            Ok(crate::checks_green::Verdict::Red(findings)) => {
                let reading = red_runs(poll.runs(), roster, &findings);
                if let Ok(mut slot) = report.red.lock() {
                    *slot = reading;
                }
                report.answer(Waited::Red { findings });
                return;
            }
            // AND THE THIRD TERMINAL ANSWER (CLOUD-497): a closed required
            // set with a masked name. Nothing further is coming.
            Ok(crate::checks_green::Verdict::DeadEnd(findings))
                if registered_since(before_ready.as_ref(), poll.runs(), &findings) =>
            {
                report.answer(Waited::DeadEnd { findings });
                return;
            }
            // A REQUIRED NAME NO WORKFLOW EMITS FOR THIS HEAD (CLOUD-2253 A2):
            // decided on the event — every suite registered and concluded — and
            // never by asking until a count runs out. A dead end, with the
            // names as its pointers.
            //
            // ANY PENDING, NOT ONLY `Unregistered`: `decide` reads a head whose
            // required names have no graded run at all as `Running { 0, 0 }`,
            // which is exactly the head no workflow emits for — so the names
            // are read off the runs here rather than off the verdict's arm.
            Ok(crate::checks_green::Verdict::Pending(_))
                if !run_less(poll.runs(), roster).is_empty()
                    && waiting.suites.is_some_and(|suites| {
                        never_emitted(
                            suites_reading(suites(None).as_ref()),
                            fresh_ready,
                            &mut suites_before,
                        )
                    }) =>
            {
                let findings = run_less(poll.runs(), roster)
                    .into_iter()
                    .map(|check| crate::checks_green::Finding {
                        check,
                        conclusion: String::from("never-emitted"),
                    })
                    .collect();
                report.answer(Waited::DeadEnd { findings });
                return;
            }
            // Pending is the state this loop exists to sit in, and a
            // roster that cannot decide was refused before the loop.
            Ok(
                crate::checks_green::Verdict::Pending(_) | crate::checks_green::Verdict::DeadEnd(_),
            )
            | Err(_) => {}
        }
        // INTERRUPTIBLE, because the OTHER arm may answer during this
        // wait and `thread::scope` joins this one before the verdict can
        // be acted on (review of #848).
        if report.answered() {
            return;
        }
        (waiting.pause)(interval, report.stop);
    }
}

/// The staleness arm of [`raced`]: the trunk, and beside it the branch's own
/// pull request, on the trunk's interval until one of them ends the wait or the
/// other arm answers (CLOUD-2253 A2: no ask count ends it either).
fn trunk_arm(
    (config, trunk): (&crate::pr_watch::Config, &crate::main_watch::Config),
    waiting: &Waiting<'_>,
    report: &Report<'_>,
) {
    let mut poll = crate::main_watch::Poll::default();
    // Read once before asking whether the other arm answered, for
    // [`checks_arm`]'s reason (CLOUD-2936).
    loop {
        let raw = (waiting.trunk)(poll.etag());
        let interval = poll.absorb(raw.as_ref(), trunk.interval);
        if let Some(moved) = poll.moved(&trunk.base) {
            report.answer(Waited::Stale {
                base: moved.to_owned(),
            });
            return;
        }
        // THE PULL REQUEST'S OWN END: its head moved, or it closed or merged.
        // A merge by fast-forward also moves the trunk, which the read above
        // answers first; a close never does.
        if let Some(ended) = waiting
            .pull
            .and_then(|pull| pull_ended(pull(None).as_ref(), &config.sha))
        {
            report.answer(ended);
            return;
        }
        // `pr_watch`'s pause deliberately, not a second one: there is one
        // sleep in this crate and it carries the one `disallowed_methods`
        // exemption, so a second arm cannot grow a timer of its own.
        // Interruptible, for the sibling arm's reason.
        if report.answered() {
            return;
        }
        (waiting.pause)(interval, report.stop);
    }
}

/// [`wait_reading`] over the reads and pause `waiting` names.
fn raced(
    (config, roster, trunk): (
        &crate::pr_watch::Config,
        &crate::checks_green::Roster,
        &crate::main_watch::Config,
    ),
    fresh_ready: bool,
    heartbeat: &(dyn Fn(u64) + Sync),
    out: &mut dyn std::io::Write,
    waiting: &Waiting<'_>,
) -> Result<(Waited, RedReading)> {
    writeln!(
        out,
        "land: waiting on {} — green or stale, whichever answers first",
        config.sha
    )?;

    // ONE CHANNEL, NOT TWO RETURN VALUES. The first message IS the verdict, so
    // the loser's answer is voided by construction rather than by the caller
    // remembering to drop it — the property the alternating loop was defending,
    // kept.
    let (tx, rx) = std::sync::mpsc::channel::<Waited>();
    let decided = std::sync::atomic::AtomicBool::new(false);
    // THE RED READING RIDES BESIDE THE VERDICT, not inside it (CLOUD-2270):
    // filled by the green arm before it sends `Red`, so whoever reads the
    // verdict reads the reading the verdict was taken over.
    let red = std::sync::Mutex::new(RedReading::default());

    let report = Report {
        send: tx.clone(),
        stop: &decided,
        red: &red,
    };
    let stale = Report {
        send: tx.clone(),
        stop: &decided,
        red: &red,
    };
    // THE LAST LIVE SENDER MUST BE DROPPED OR THE RECV BELOW NEVER RETURNS
    // once both arms have ended; this one is the outer handle.
    drop(tx);
    // BOTH ARMS AT ONCE through the one thread door (CLOUD-3135): the first
    // to answer raises `decided`, the other ends on it, and both are joined
    // before the first answer is read.
    let ((), ()) = batten_ambient::thread::both(
        move || checks_arm((config, roster), fresh_ready, heartbeat, waiting, &report),
        move || trunk_arm((config, trunk), waiting, &stale),
    );
    let waited = rx.recv().ok();

    // EVERY ARM ENDS BY ANSWERING, so the channel closes unanswered only if
    // both arms died; that is could-not-look, the fault, never a pending wait.
    let waited = waited.unwrap_or(Waited::Unread);
    let reading = match &waited {
        Waited::Red { .. } => red.into_inner().unwrap_or_default(),
        _ => RedReading::default(),
    };
    Ok((waited, reading))
}

/// What a red wait saw beside its findings (CLOUD-2270): each failed required
/// check's newest run as `(run id, name)`, the pointer whose log a push over
/// this head owes a read, and the required checks whose newest run had not
/// concluded, which a red stop abandons unread. Empty on every other verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedReading {
    /// Each failed required check's newest run, as `(run id, name)`.
    pub failed: Vec<(u64, String)>,
    /// Required checks still running when the red answered, sorted.
    pub running: Vec<String>,
}

/// Both arms of one wait, from whichever of them answered.
///
/// **THE SIGNATURE IS THE MECHANISM.** A caller cannot build one arm and forget
/// the other: it hands in what each question said — `None` where a question was
/// abandoned unread — and gets the pair back. The alternative, letting the caller
/// assemble a `Vec`, is what makes recording only the winner writable, and a
/// record with a winner and no loser is byte-identical to what a lap that read
/// BOTH sides produces. `wait read both` would then have nothing to
/// tell the two apart, which is the whole property.
///
/// Both arms always appear, so the count of ANSWERING arms is what varies and
/// the module's reading of it is meaningful.
#[must_use]
pub fn answers(sha: &str, green: Option<&str>, stale: Option<&str>) -> Vec<Answered> {
    vec![
        Answered {
            arm: Arm::Green,
            verdict: green.map(ToOwned::to_owned),
            sha: sha.to_owned(),
        },
        Answered {
            arm: Arm::Stale,
            // THE STALE ARM'S VERDICT IS A TOKEN, NEVER THE NEW BASE. The sha it
            // moved to is a pointer a reader may want, but this column is what
            // the module compares against `-`, so it stays a closed vocabulary.
            verdict: stale.map(|_| String::from("moved")),
            sha: sha.to_owned(),
        },
    ]
}

/// Append this wait's outcomes to the branch's record.
///
/// BOTH ARMS IN ONE CALL, so a caller cannot write the winner and forget the
/// loser — which would produce exactly the record a lap reading both sides
/// produces, and make the module unable to tell them apart. The signature is the
/// mechanism: there is no way to record half a race.
///
/// # Errors
///
/// A store directory or file that will not open or append.
pub fn record_wait(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    answers: &[Answered],
) -> Result<()> {
    append_lap_record(
        env,
        stores,
        files,
        root,
        branch,
        &answers.iter().map(Answered::line).collect::<Vec<_>>(),
    )
}

/// A red reading's two pointer lists: each failed required check's newest run
/// as `(id, name)`, and each required check whose newest run is still going.
///
/// Taken over [`crate::checks_green::latest_per_name`], the rows the verdict
/// itself was taken over, so the record cannot name a run the red never judged.
#[must_use]
pub fn red_runs(
    runs: &[crate::checks_green::Run],
    roster: &crate::checks_green::Roster,
    findings: &[crate::checks_green::Finding],
) -> RedReading {
    let latest = crate::checks_green::latest_per_name(runs, roster);
    RedReading {
        failed: latest
            .iter()
            .filter(|(name, _)| findings.iter().any(|finding| finding.check == **name))
            .map(|(name, run)| (run.id, (*name).to_owned()))
            .collect(),
        running: latest
            .iter()
            .filter(|(_, run)| !run.completed())
            .map(|(name, _)| (*name).to_owned())
            .collect(),
    }
}

/// A branch's red-head key, INJECTIVE where the shared branch-receipt slug is
/// not (review of #1180): `/` → `-` maps `feature/a` and `feature-a` to one
/// name, and a green stop on one would then clear the other's unread debt, a
/// MISSED refusal. Percent-encoding `%` and `/` keeps every branch its own
/// record and every name a single path component.
// The record's writer, reader and clear are judged over the compiled binary and
// the real post-tool mint, which only the integration tier runs (CLOUD-2270).
#[must_use]
pub fn red_head_slug(branch: &str) -> String {
    branch.replace('%', "%25").replace('/', "%2F")
}

/// Where a branch's red-head record lives under a receipt `store`: the ONE
/// spelling the writer, the reader and the clear share, so they cannot drift.
fn red_head_file(store: &Path, branch: &str) -> std::path::PathBuf {
    store.join(format!("{RED_HEAD}.{}", red_head_slug(branch)))
}

/// Where a branch's red-head record lives, or `None` with no git dir.
fn red_head_path(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    branch: &str,
) -> Option<std::path::PathBuf> {
    let git_dir = crate::git::store_git_dir(env, root).ok()?;
    Some(red_head_file(&crate::minted::store_path(&git_dir), branch))
}

/// Record that this branch's head stopped red: `head <sha>`, one
/// `failed <id> <name>` per failed check and one `running <name>` per check the
/// stop abandoned. Pointer-only (rule 4): ids and names, never a log line.
///
/// # Errors
///
/// A store directory or file that will not open or write.
pub fn record_red_head(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    sha: &str,
    reading: &RedReading,
) -> Result<()> {
    let (failed, running) = (&reading.failed, &reading.running);
    let Some(path) = red_head_path(env, root, branch) else {
        return Ok(());
    };
    let directory = path.parent().unwrap_or(root);
    files
        .create_dir_all(directory)
        .with_context(|| format!("land: create the record store {}", directory.display()))?;
    let lines = std::iter::once(format!("head {sha}"))
        .chain(
            failed
                .iter()
                .map(|(id, name)| format!("failed {id} {name}")),
        )
        .chain(running.iter().map(|name| format!("running {name}")));
    let text: String = lines.map(|line| line + "\n").collect();
    files
        .replace(&path, text.as_bytes())
        .with_context(|| format!("land: write the red-head record {}", path.display()))
}

/// The receipt family whose `named` receipt, keyed by a run id, says that
/// run's log was read (CLOUD-2270): `check-log-read.<id>` under the store.
pub const CHECK_LOG_READ: &str = "check-log-read";

/// The receipt family a read of a failed CHECK RUN mints, for a check no
/// Actions job runs and so with no log (review of #1180): `check-run-read.<id>`.
/// Its own name because two `[[mint]]` rows may not write one receipt.
pub const CHECK_RUN_READ: &str = "check-run-read";

/// Whether the failed run `id` was read: either receipt pays it.
fn run_was_read(files: &dyn crate::fsio::files::Files, store: &Path, id: &str) -> bool {
    [CHECK_LOG_READ, CHECK_RUN_READ].iter().any(|family| {
        files
            .meta(&store.join(format!("{family}.{id}")))
            .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
    })
}

/// A branch's red-head record as read, each failed run's `read` already asked
/// of [`run_was_read`]. The ONE parse the hook's fact and the landing's entry
/// both read, so neither re-derives the other's shape.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
struct RedHead {
    head: String,
    failed: Vec<FailedRun>,
    running: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
struct FailedRun {
    id: String,
    name: String,
    read: bool,
}

impl RedHead {
    /// Parse a record's text, asking `read` of each failed run's id.
    ///
    /// An id that is not all digits was not written by [`record_red_head`] and
    /// is never joined onto a path: it is parsed unread.
    fn parse<L: AsRef<str>>(
        lines: impl IntoIterator<Item = L>,
        read: impl Fn(&str) -> bool,
    ) -> Self {
        let mut record = Self {
            head: String::new(),
            failed: Vec::new(),
            running: Vec::new(),
        };
        for line in lines {
            let Some((kind, rest)) = line.as_ref().split_once(' ') else {
                continue;
            };
            match kind {
                "head" => rest.clone_into(&mut record.head),
                "failed" => {
                    let Some((id, name)) = rest.split_once(' ') else {
                        continue;
                    };
                    let digits = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
                    record.failed.push(FailedRun {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        read: digits && read(id),
                    });
                }
                "running" => record.running.push(rest.to_owned()),
                _ => {}
            }
        }
        record
    }

    /// The refusal subjects, `<name> job <id>` per unread failure and then
    /// `<name> still running`, or `None` when every failure was read: a running
    /// check alone owes nothing, as the preset says.
    fn owed(&self) -> Option<Vec<String>> {
        let unread: Vec<String> = self
            .failed
            .iter()
            .filter(|run| !run.read)
            .map(|run| format!("{} job {}", run.name, run.id))
            .collect();
        if unread.is_empty() {
            return None;
        }
        let running = self
            .running
            .iter()
            .map(|name| format!("{name} still running"));
        Some(unread.into_iter().chain(running).collect())
    }
}

/// `branch`'s red-head record. `IsNot` with none; `CouldNotLook` outside a
/// repository or on a record that will not read.
fn read_red_head(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
) -> crate::facts::Look<RedHead> {
    let Some(path) = red_head_path(env, root, branch) else {
        return crate::facts::Look::CouldNotLook;
    };
    let lines = match files.open(&path).map(crate::fsio::stream::lines_of) {
        Ok(lines) => lines,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return crate::facts::Look::IsNot;
        }
        Err(_) => return crate::facts::Look::CouldNotLook,
    };
    let store = path.parent().unwrap_or(root);
    // STREAMED (S1): a read that fails part way is could-not-look, as the
    // whole read's failure was, never a record cut short.
    let mut torn = false;
    let record = RedHead::parse(
        lines.map_while(|line| line.map_err(|_| torn = true).ok()),
        |id| run_was_read(files, store, id),
    );
    if torn {
        return crate::facts::Look::CouldNotLook;
    }
    crate::facts::Look::Is(record)
}

/// The current branch's red-head record as the `red-head` fact projects it:
/// `{"head", "failed": [{"id", "name", "read"}], "running"}`.
///
/// `IsNot` with no record (or a detached `HEAD`, which has nothing to key one
/// on); `CouldNotLook` outside a repository or on a record that will not read.
/// `read` is [`run_was_read`]'s stat of a receipt, never the log itself.
#[must_use]
pub fn red_head_fact(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
) -> crate::facts::Look<batten_facts::json::Value> {
    let Ok(branch) = crate::git::current_branch(env, root) else {
        return crate::facts::Look::CouldNotLook;
    };
    let Some(branch) = branch else {
        return crate::facts::Look::IsNot;
    };
    match read_red_head(env, files, root, &branch) {
        crate::facts::Look::Is(record) => match batten_facts::json::to_value(record) {
            Ok(document) => crate::facts::Look::Is(document),
            Err(_) => crate::facts::Look::CouldNotLook,
        },
        crate::facts::Look::IsNot => crate::facts::Look::IsNot,
        crate::facts::Look::CouldNotLook => crate::facts::Look::CouldNotLook,
    }
}

/// What `branch`'s red head still owes before `land` may push over it, as
/// refusal subjects (`<name> job <id>`, `<name> still running`), or `None` when
/// nothing is owed (CLOUD-2270, review of #1180).
///
/// **`land` IS THE PRESCRIBED PUSH, so the mediated gate alone misses it**: the
/// hook sees one `mise run land` call and no `git push`, and the lap's own push
/// would bury the very failure the `red-head` preset refuses a hand push over.
/// So the landing asks the same record before its first lap.
///
/// **ONLY WHERE A ROW ENABLES THE PRESET.** Without one, nothing declares the
/// `[[mint]]` rows whose receipts [`run_was_read`] stats, and refusing here
/// would leave a consumer that never opted in no route past its own red stop.
/// The record is read first: most landings start green and have none, so the
/// config is loaded only when a record could owe something.
#[must_use]
pub fn red_head_owed(
    cache: &crate::config::ParseCache,
    root: &Path,
    branch: &str,
) -> Option<Vec<String>> {
    let crate::facts::Look::Is(record) = read_red_head(&cache.env(), cache.files(), root, branch)
    else {
        return None;
    };
    let owed = record.owed()?;
    let site = crate::config::authority_site(root, None);
    let enabled = cache.files().is_file(&site.path)
        && crate::config::load_site(cache, &site).is_ok_and(|(config, _)| {
            config
                .rules()
                .iter()
                .any(|rule| rule.preset.as_deref() == Some(RED_HEAD))
        });
    enabled.then_some(owed)
}

/// Remove this branch's red-head record: a green head owes no push a read.
/// `true` when a record was there to remove, which is what retirement counts.
///
/// # Errors
///
/// A record that exists and will not be removed.
pub fn clear_red_head(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
) -> Result<bool> {
    let Some(path) = red_head_path(env, root, branch) else {
        return Ok(false);
    };
    match files.remove_file(&path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error)
            .with_context(|| format!("land: remove the red-head record {}", path.display())),
    }
}

/// What the lap's push did to the branch's own ref on the remote.
///
/// # A lost race is an OUTCOME, never an error
///
/// [`crate::lease::push`] speaks receive-pack's own compare-and-swap, so the
/// server applies the update only while the ref still reads what the
/// advertisement said — decided under the server's lock rather than against
/// whatever this clone last saw. Losing that is the fleet working: somebody else
/// pushed the same branch between the advertisement and the update, and the
/// answer is another lap rather than a failure.
///
/// That is why `Raced` is a variant here and not an `Err`. A lap that reported a
/// lost CAS as an error would stop for something the loop already knows how to
/// resolve, and the ONE human stop is a rebase conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pushed {
    /// The remote took the update; its ref now reads this sha.
    Landed(String),
    /// The ref moved under the push and the server refused. Lap again.
    Raced,
}

impl Pushed {
    /// The record line this outcome writes.
    ///
    /// Four columns, `push <verdict> <sha> <path>`, the same layout every other
    /// family in this store uses, so a module reading the store narrows on
    /// column zero and never on a line's arity. The fourth column is always `-`:
    /// a push has no path to point at, and a family with three columns would
    /// shift every reader that split on four.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Landed(sha) => format!("push landed {sha} -"),
            Self::Raced => String::from("push raced - -"),
        }
    }
}

/// Push this branch to its own ref on `remote`, and record what happened.
///
/// The object set is `lease::push`'s: the remote's ADVERTISED value is the
/// subtraction base, so a branch this clone just replayed sends the commits the
/// remote lacks rather than either re-sending settled history or, worse, sending
/// too little because the base was guessed locally.
///
/// # Errors
///
/// A transport failure, an unreadable report, or a HEAD this clone cannot
/// resolve. A rejected update is [`Pushed::Raced`] rather than an error.
pub fn push_head(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    branch: &str,
) -> Result<Pushed> {
    let head =
        crate::git::head_commit(&fixture.env(), root).context("land: read this clone's HEAD")?;
    push_commit(stores, files, fixture, root, remote, branch, head)
}

/// How many pushes a landing's entry publish attempts before it stops
/// (CLOUD-1353): one push, then up to three replay-and-retry rounds. Replaying
/// once per sibling push is cheap; an unbounded loop against a fleet is not.
pub const ENTRY_PUSH_ATTEMPTS: u32 = 4;

/// What a landing's entry publish did with this clone's commits (CLOUD-1353).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryPublish {
    /// The remote's branch now reads this sha.
    Pushed(String),
    /// This many attempts raced, or a replay over an unmoved tip made no
    /// progress: the commits are still only local.
    Raced(u32),
    /// Replaying onto the branch's own remote conflicted: the lap's one stop.
    Conflicted {
        /// The original commit that would not replay.
        commit: String,
        /// The paths that would not merge.
        paths: Vec<String>,
    },
    /// A transport error: the push, the fetch or the replay got no answer.
    Unreached(String),
}

/// What a raced entry push does next, by [`after_race`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterRace {
    /// Push again.
    Retry,
    /// Stop: another attempt cannot make progress.
    Stop,
}

/// After a raced push and a replay onto the branch's own remote, whether to
/// push again. A `Replayed` branch has something new to offer; a `Current` one
/// only when the remote tip moved since the previous attempt, because otherwise
/// the head already contains the remote the push lost to and no retry can do
/// better. `Conflicted` is the caller's stop before this is asked.
#[must_use]
pub const fn after_race(replay: &Replay, tip_moved: bool) -> AfterRace {
    match replay {
        Replay::Current if !tip_moved => AfterRace::Stop,
        Replay::Current | Replay::Replayed { .. } | Replay::Conflicted { .. } => AfterRace::Retry,
    }
}

/// Put this clone's committed `branch` on `remote` before any lap verifies
/// (CLOUD-1353): **EVERY COMMIT ON THE REMOTE BEFORE THE LAP FREEZES ONE.**
///
/// A push that races — a sibling pushed the shared branch, so `admit` refuses or
/// the CAS is lost — fetches the branch's own remote tip, replays this clone's
/// commits onto it, and pushes again, at most [`ENTRY_PUSH_ATTEMPTS`] times. The
/// caller guarantees a clean tree on `refs/heads/<branch>`: `run_land_lap`
/// refuses a dirty one and reattaches a detached HEAD before it gets here.
///
/// # Errors
///
/// None today: every failure is an [`EntryPublish`] arm, because the entry
/// publish is durability and never stops a landing on a transport error.
pub fn publish_at_entry(
    files: &dyn crate::fsio::files::Files,
    cache: &crate::config::ParseCache,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    branch: &str,
) -> Result<EntryPublish> {
    let tracking = crate::lease::tracking_ref(&cache.env(), branch);
    let reference = format!("refs/heads/{branch}");
    let mut attempts: u32 = 0;
    let mut last_tip: Option<String> = None;
    loop {
        attempts += 1;
        match push_head(cache.stores(), files, fixture, root, remote, branch) {
            Ok(Pushed::Landed(head)) => return Ok(EntryPublish::Pushed(head)),
            Ok(Pushed::Raced) => {}
            Err(error) => return Ok(EntryPublish::Unreached(format!("{error:#}"))),
        }
        if attempts >= ENTRY_PUSH_ATTEMPTS {
            return Ok(EntryPublish::Raced(attempts));
        }
        let tip = match advance(cache, fixture, root, remote, &reference, &tracking) {
            Ok(tip) => tip,
            Err(error) => return Ok(EntryPublish::Unreached(format!("{error:#}"))),
        };
        let tip_moved = last_tip.as_deref() != Some(tip.as_str());
        last_tip = Some(tip);
        let replay = match catch_up(cache, root, &tracking, branch) {
            Ok(replay) => replay,
            Err(error) => return Ok(EntryPublish::Unreached(format!("{error:#}"))),
        };
        if let Replay::Conflicted { commit, paths } = replay {
            return Ok(EntryPublish::Conflicted { commit, paths });
        }
        if after_race(&replay, tip_moved) == AfterRace::Stop {
            return Ok(EntryPublish::Raced(attempts));
        }
    }
}

/// Bring `branch` level with its own remote at `tracking` after a raced push.
///
/// **A TRUNK REPLAY CATCHES UP BY GRAFT, NEVER BY REPLAY** (CLOUD-2904). A
/// branch replayed onto the trunk records `rebase replayed H F`, F being the
/// remote tip it rewrote. When a sibling then pushes the remote past F, the
/// replay this used to run, of H onto the remote, carried the trunk's whole
/// history onto the stale branch, conflicting at the trunk's first commit
/// that touched a path the branch did too. What the remote gained is only
/// `F..T`, so that range is grafted onto H, and the graft is recorded as a
/// replay from T, so [`admitted`]'s replay chain lets the push replace T
/// under the lease. Any other head replays onto the remote as before.
///
/// # Errors
///
/// As [`replay_onto`], and a graft that cannot be attempted.
pub fn catch_up(
    cache: &crate::config::ParseCache,
    root: &Path,
    tracking: &str,
    branch: &str,
) -> Result<Replay> {
    let Some((head, from, tip)) = trunk_replay(cache, cache.files(), root, tracking, branch) else {
        return replay_onto(cache, root, tracking, branch, &[]);
    };
    let outcome = gitwrite::graft(
        &cache.env(),
        root,
        tracking,
        &format!("refs/heads/{branch}"),
        &from,
        &head,
    )
    .with_context(|| format!("land: graft {from}..{tracking} onto {branch}"))?;
    let grafted = match outcome {
        Rebase::Conflicted { commit, paths } => Replay::Conflicted { commit, paths },
        Rebase::Current => Replay::Current,
        Rebase::Replayed { head, commits } => Replay::Replayed {
            head,
            commits,
            from: tip,
        },
    };
    record(
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        branch,
        &grafted,
    )?;
    Ok(grafted)
}

/// `(head, from, tip)` when `branch`'s head is the newest recorded replay and
/// that replay's pre-image is behind the remote tip it never carried: a trunk
/// replay a sibling pushed past. `None` for every other head.
fn trunk_replay(
    cache: &crate::config::ParseCache,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    tracking: &str,
    branch: &str,
) -> Option<(String, String, String)> {
    let head = pre_replay_head(cache, root, branch);
    let tip = crate::git::resolve_ref(&cache.env(), root, tracking)
        .ok()
        .flatten()?;
    if head == "-" || tip_contains(&cache.env(), root, &head, &tip) {
        return None;
    }
    let from = branch_lap_lines(&cache.env(), files, root, branch)
        .iter()
        .rev()
        .find_map(|line| {
            let columns: Vec<&str> = line.split(' ').collect();
            (columns.len() == 4
                && columns[0] == "rebase"
                && columns[1] == "replayed"
                && columns[2] == head
                && columns[3] != "-")
                .then(|| columns[3].to_owned())
        })?;
    (from != tip
        && tip_contains(&cache.env(), root, &tip, &from)
        && !tip_contains(&cache.env(), root, &head, &from))
    .then_some((head, from, tip))
}

/// The head this branch's most recent gate run passed, or `None` when its
/// most recent run did not pass or it has none (#1276).
///
/// **THE LATEST VERDICT, NOT THE LATEST PASS:** a head that passed and was
/// then refused is not one to publish, so a refused or stalled run after a
/// clean one answers `None`.
#[must_use]
pub fn last_verified(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
) -> Option<String> {
    let lines = branch_lap_lines(env, files, root, branch);
    let latest = lines
        .iter()
        .rev()
        .find(|line| line.starts_with("verify "))?;
    let mut columns = latest.split_whitespace().skip(1);
    match (columns.next(), columns.next()) {
        (Some("clean"), Some(sha)) => Some(sha.to_owned()),
        _ => None,
    }
}

/// Push the head this lap's gate passed — never whatever `HEAD` is by the time
/// the push runs (#1276).
///
/// The lap used to push `HEAD`, so a commit made mid-gate was published,
/// readied and spent a matrix on with no local verdict at all. A remote someone
/// pushed past the verified head refuses the swap ([`Pushed::Raced`]), and the
/// lap goes round again.
///
/// **A COMMIT MADE WHILE THE GATE RUNS IS NOT A WORKFLOW** (CLOUD-2781). This
/// doc used to call pushing a draft mid-lap the workflow, which held for the
/// push and not for the gate: every stage reads the working tree, so the edit
/// reached the stages still to run and the verdict judged a tree no stage saw
/// whole. Since CLOUD-2971 the gate runs in the lap's own worktree, frozen at
/// the commit it judges, so an edit in the owner's checkout cannot reach it;
/// a commit made meanwhile is pushed past the verified head and refused as
/// [`Pushed::Raced`].
///
/// # Errors
///
/// No passing verdict on record for this branch, or [`push`]'s.
pub fn push_verified(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    branch: &str,
) -> Result<Pushed> {
    let verified = last_verified(&fixture.env(), files, root, branch).with_context(|| {
        format!("land: {branch}'s latest gate run did not pass, so there is no head to push")
    })?;
    push_commit(stores, files, fixture, root, remote, branch, verified)
}

/// Push `head` to `branch`'s own ref under receive-pack's compare-and-swap.
fn push_commit(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    branch: &str,
    head: String,
) -> Result<Pushed> {
    let reference = format!("refs/heads/{branch}");
    let admit = |old: &str| head_admitted(&fixture.env(), files, root, branch, old, &head);
    let outcome = crate::lease::push(fixture, remote, root, &reference, &head, &admit)
        .with_context(|| format!("land: push {reference}"))?;
    let pushed = match outcome {
        crate::lease::Outcome::Applied => Pushed::Landed(head),
        // THE SERVER'S REASON IS DROPPED HERE DELIBERATELY. It is a pointer for
        // a reader on the lease's own path, and this store is read by a
        // predicate: a free-form string in a fixed-column record is a channel
        // for prose to travel down, which rule 4 refuses.
        crate::lease::Outcome::Rejected { .. } => Pushed::Raced,
    };
    append_lap_record(
        &fixture.env(),
        stores,
        files,
        root,
        branch,
        std::slice::from_ref(&pushed.line()),
    )?;
    Ok(pushed)
}

/// The variable the lap's own gate runs under (CLOUD-2707): set by
/// `run_land_verify_seen` on the gate it spawns, and read by `land placed`, so
/// the lap's own gate is never advised to run the lap.
pub const LAP_GATE: &str = "BATTEN_LAND_GATE";

/// The pid of the lap whose gate a process runs under (CLOUD-2783): set by
/// `run_land_verify_seen` beside [`LAP_GATE`], and read by the write hold so a
/// call is exempt only from ITS OWN lap. Not a marker but an identity: a suite
/// case that takes the singleton with its own pid is still held by it, and the
/// suite's scrub of [`LAP_GATE`] (CLOUD-2707) does not reach it.
pub const LAP_PID: &str = batten_facts::unit_store::LAP_PID_ENV;

/// The store a `land` runs over, published with [`LAP_PID`] to every step it
/// dispatches: the git dir its receipts live in.
pub const LAP_STORE: &str = batten_facts::unit_store::LAP_STORE_ENV;

/// Whether this process runs under a lap over its own store:
/// [`in_lap_for`] over the environment and the store at `.`, answered once
/// per directory and environment it read. Never once per process (#1276): an
/// in-process caller enters several fixtures and scopes several
/// environments, and the first one's answer stood for every later call.
type Asked = (Option<std::path::PathBuf>, Option<String>, Option<String>);

/// The run's two disk seams, which a landing's record writers always take
/// together: where its unit stores open and its filesystem (AU31).
type Seams<'a> = (
    &'a dyn batten_facts::unit_store::Stores,
    &'a dyn crate::fsio::files::Files,
);
/// [`in_this_lap`]'s answers, per directory and environment asked.
static ANSWERS: std::sync::Mutex<Vec<(Asked, bool)>> = std::sync::Mutex::new(Vec::new());

pub fn in_this_lap() -> bool {
    let pid = batten_ambient::host::var(LAP_PID);
    let store = batten_ambient::host::var(LAP_STORE);
    let asked: Asked = (std::path::absolute(".").ok(), pid.clone(), store.clone());
    if let Some(answer) = ANSWERS.lock().ok().and_then(|held| {
        held.iter()
            .find(|(seen, _)| *seen == asked)
            .map(|(_, answer)| *answer)
    }) {
        return answer;
    }
    let here = crate::git::store_git_dir(
        &batten_ambient::host::current().unwrap_or_default(),
        Path::new("."),
    )
    .ok();
    let answer = in_lap_for(
        pid.is_some(),
        store
            .map(std::ffi::OsString::from)
            .as_deref()
            .map(Path::new),
        here.as_deref(),
    );
    if let Ok(mut held) = ANSWERS.lock() {
        held.push((asked, answer));
    }
    answer
}

/// Whether a process is in a lap: one published a pid, and the store it runs
/// over (`lap_store`) is this process's own (`here`).
///
/// NEVER [`LAP_PID`] ALONE (9 Dec): every process under a lap inherits it, a
/// suite case's own fixture `step run` included, and one in lap mode armed no
/// drainer, so it never published its passes: a fresh container beside it
/// re-ran 20 of 20 cases, and conformance F3 read 68 KB. Nor the land
/// singleton's holder: `land verify` holds none and is a lap over its store.
pub(crate) fn in_lap_for(lap: bool, lap_store: Option<&Path>, here: Option<&Path>) -> bool {
    let same = |a: &Path, b: &Path| crate::git::canonical(a) == crate::git::canonical(b);
    lap && matches!((lap_store, here), (Some(store), Some(here)) if same(store, here))
}

/// Where a gate run stands relative to `land` (CLOUD-2707).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// The lap itself is running the gate.
    Lap,
    /// The head is still being iterated: uncommitted work, or commits on no
    /// remote, or a clone whose remotes could not be read.
    Iterating,
    /// A committed, pushed head outside the lap: the run is legitimate, and
    /// `land` is the step after it, answering this head from the run's receipt.
    BeforeLand,
}

/// Decide where a gate run stands (CLOUD-2707). It only chooses whether to
/// advise; nothing here refuses, and could-not-look is iterating, so an
/// unreadable remote says nothing rather than something false.
#[must_use]
pub const fn placement(
    under_lap: bool,
    uncommitted: usize,
    on_a_remote: Option<bool>,
) -> Placement {
    if under_lap {
        Placement::Lap
    } else if uncommitted > 0 || !matches!(on_a_remote, Some(true)) {
        Placement::Iterating
    } else {
        Placement::BeforeLand
    }
}

/// What the lap's verification said about this head.
///
/// # The engine does not know what "verify" means here
///
/// A lap verifies by running the consumer's own gate, and the NAME of that gate
/// is the consumer's — `mise run verify` in this repository, something else
/// everywhere else. Non-negotiable rule 1 puts that name outside `crates/batten`
/// entirely, so the command arrives as argv the caller resolved and this module
/// never composes one.
///
/// # And it spawns nothing itself
///
/// [`crate::exec::run_in`] is the sanctioned child-process boundary and is
/// already placed in `policy/spawn-adapters.rego`; routing through it is what
/// keeps `land` off that table. A `Command::new` here would be a second spawning
/// site for a job the boundary already does, which is what the placement rule
/// exists to refuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verified {
    /// The gate answered clean for this sha.
    Clean(String),
    /// The gate refused. The lap stops here — this is a failed `verify`, which
    /// the design names as one of the three things that end a lap.
    Refused {
        /// The head the gate was run over.
        sha: String,
        /// What KIND of refusal it was, which decides the advice.
        cause: Refusal,
    },
    /// The gate made no registry progress for `beats` beats and was cancelled
    /// (CLOUD-2369). Not a verdict about the tree: the landing stops and asks
    /// to be run again.
    Stalled {
        /// The head the gate was run over.
        sha: String,
        /// How many beats passed with nothing advancing.
        beats: u32,
    },
}

/// What kind of refusal a gate returned.
///
/// # A refusal is not always about the tree, and reporting it as one misattributes
///
/// The lap's stop used to be one unconditional line. Two of the sentences it
/// carried are wrong for a refusal the branch did not cause, and both were
/// measured rather than imagined (CLOUD-861): a `verify` killed by a full disk
/// was reported as a defect to reproduce, over a tree with nothing wrong in it.
/// *"Reproduce and fix locally"* is correct advice for [`Self::Tree`] and a wasted
/// cycle for [`Self::Environment`].
///
/// # It does NOT reach the record
///
/// [`Verified::line`] is byte-identical across both arms. The record is a
/// predicate's input and stays pointer-only; the cause is advice to an operator,
/// which is a different channel with a different reader. Widening the record to
/// carry it would put a test runner's diagnosis where a module looks for a
/// verdict — and `crates/batten/tests/it/land_verify_advice.rs` pins the two
/// lines equal so the next reader cannot helpfully merge them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The gate refused about this tree. The ordinary case, and the one whose
    /// advice was always right.
    Tree,
    /// **`main` MOVED UNDER THE RUN, WHICH LAPS RATHER THAN STOPPING**
    /// (CLOUD-318, and the port did not carry it).
    ///
    /// `verify` reserves exit `2` for exactly this and says so on its own error
    /// line — *"main moved under this branch — rebase and verify again, there is
    /// nothing here to fix"* — and the consumer's task manifest states the other
    /// half in as many words: *"`land` reads a 2 from `verify` as 'main moved
    /// under the run, lap'"*. The engine read it as [`Self::Tree`], because every
    /// non-zero fell through to the pattern scan and an empty scan is `Tree`.
    ///
    /// So the one refusal class the predecessor measured as SELF-HEALING became
    /// the loop's hardest stop, and it stopped with the advice for a defect the
    /// branch does not have. Measured on #240 before the port: run 1 died here,
    /// run 2 landed in three laps with zero edits between them.
    ///
    /// It carries no remedy because there is nothing for an operator to do — the
    /// next lap's replay IS the remedy, which is what makes this a lap rather
    /// than a stop.
    ///
    /// **A GATE'S `2` IS A CLAIM, AND THE LAP NOW CHECKS IT** (CLOUD-843). The
    /// consumer's `verify` stopped being a shell mapper that re-numbered every
    /// other refusal to `1`; it is a sequence of steps whose failing step's code
    /// leaves unchanged, so a policy verdict can arrive as `2` too — the CLOUD-407
    /// shape, where a refused tree lapped to the backstop. Whether trunk moved is
    /// a fact this module can READ, so [`confirmed`] asks the base once before a
    /// `2` becomes this variant, and a `2` the base did not move under is a
    /// refusal of the tree.
    Moved,
    /// The gate died of something that is not this branch's doing, matching a
    /// declared `[[verify_environment_pattern]]`.
    Environment {
        /// The consumer's own remedy, from the matching row's `reason`. Never
        /// composed here: which reclaim to run is that repository's vocabulary.
        remedy: String,
    },
    /// The gate answered clean, but the lap ran more than its scenario's
    /// `[lap_ceiling]` allows, or its counts could not be read (CLOUD-2982).
    Ceiling(Breach),
}

/// How a lap broke its scenario's ceiling (CLOUD-2982).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Breach {
    /// One unit's count exceeded its ceiling.
    Over {
        /// The scenario the lap was classified as.
        scenario: Scenario,
        /// `step`, `case` or `mutant`.
        unit: &'static str,
        /// What the lap ran.
        ran: u64,
        /// What the ceiling allows.
        ceiling: u64,
    },
    /// The counts under the lap's task pid could not be read: never clean.
    Unread {
        /// The scenario the lap was classified as.
        scenario: Scenario,
    },
}

impl Breach {
    /// The record line that follows `verify refused <sha> -`.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Over {
                scenario,
                unit,
                ran,
                ceiling,
            } => {
                format!(
                    "{LAP_RECORD} ceiling {} {unit} {ran} {ceiling}",
                    scenario.as_str()
                )
            }
            Self::Unread { scenario } => {
                format!("{LAP_RECORD} ceiling {} unread", scenario.as_str())
            }
        }
    }

    /// The operator's error, without the `::error:: ` prefix.
    #[must_use]
    pub fn message(&self, pid: Option<u32>) -> String {
        match self {
            Self::Over {
                scenario,
                unit,
                ran,
                ceiling,
            } => format!(
                "land: lap ceiling {} exceeded: ran {ran} {unit}(s) against a ceiling of {ceiling}",
                scenario.as_str()
            ),
            Self::Unread { scenario } => format!(
                "land: lap ceiling {} unread: the step counts under task {} could not be read",
                scenario.as_str(),
                pid.map_or_else(|| "-".to_owned(), |pid| pid.to_string())
            ),
        }
    }
}

/// Which change a lap is judging, read before it records its own verdict
/// (CLOUD-2982). Only b, c and p carry a ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    /// No local baseline and no valid pulled receipt.
    Cold,
    /// The local baseline is HEAD.
    B,
    /// No local baseline, and a valid verify receipt for HEAD was pulled.
    B2,
    /// The diff is confined to `//` and `//!` comments and whitespace in `.rs` files.
    C,
    /// The diff is confined to the `engine` line of `batten.toml`.
    P,
    /// Any other diff.
    Other,
}

impl Scenario {
    /// The name `[lap_ceiling.<name>]` uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cold => "cold",
            Self::B => "b",
            Self::B2 => "b2",
            Self::C => "c",
            Self::P => "p",
            Self::Other => "other",
        }
    }

    /// Whether `[lap_ceiling.<name>]` may hold this scenario.
    #[must_use]
    pub const fn ceilinged(self) -> bool {
        matches!(self, Self::B | Self::C | Self::P)
    }
}

/// One changed path: its text at the baseline and at HEAD, `None` where absent.
pub type ChangedText = (String, Option<String>, Option<String>);

/// Classify a lap from its two facts and its diff (CLOUD-2982). Pure.
#[must_use]
pub fn classify(
    last_verified: Option<&str>,
    pulled_valid: bool,
    changed: &[ChangedText],
) -> Scenario {
    if last_verified.is_none() {
        return if pulled_valid {
            Scenario::B2
        } else {
            Scenario::Cold
        };
    }
    if changed.is_empty() {
        return Scenario::B;
    }
    if let [(path, Some(before), Some(after))] = changed
        && path == crate::config_model::CONFIG_FILE
        && engine_only(before, after)
    {
        return Scenario::P;
    }
    let comments = changed.iter().all(|(path, before, after)| {
        std::path::Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
            && matches!((before, after), (Some(b), Some(a)) if comments_only(b, a))
    });
    if comments {
        Scenario::C
    } else {
        Scenario::Other
    }
}

/// Whether two texts differ only on lines that start with `engine`.
fn engine_only(before: &str, after: &str) -> bool {
    let rest = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|line| !line.trim_start().starts_with("engine"))
            .map(str::to_owned)
            .collect()
    };
    before != after && rest(before) == rest(after)
}

/// Whether two Rust sources differ only in `//`, `//!` and whitespace tokens.
/// A `///` outer doc comment is its own kind and stays compared.
fn comments_only(before: &str, after: &str) -> bool {
    let keyed = |text: &str| -> Vec<(ra_ap_syntax::SyntaxKind, String)> {
        batten_facts::source::rust_parse(text, ra_ap_syntax::Edition::Edition2024)
            .syntax_node()
            .descendants_with_tokens()
            .filter_map(ra_ap_syntax::NodeOrToken::into_token)
            .filter(|token| !crate::mutate::schema::unkeyed(token.kind()))
            .map(|token| (token.kind(), token.text().to_owned()))
            .collect()
    };
    before != after && keyed(before) == keyed(after)
}

/// [`classify`] over this clone: the diff from `last_verified` to `head`.
///
/// # Errors
///
/// When the repository cannot be read at either revision.
pub fn scenario_of(
    cache: &crate::config::ParseCache,
    root: &Path,
    last_verified: Option<&str>,
    pulled_valid: bool,
    head: &str,
) -> Result<Scenario> {
    let Some(base) = last_verified else {
        return Ok(classify(None, pulled_valid, &[]));
    };
    let text = |rev: &str, path: &str| crate::git::show(&cache.env(), root, rev, path).ok();
    // A LAST VERIFIED HEAD THAT NO LONGER RESOLVES IS NO LAST HEAD (CLOUD-3044
    // D4): a rebase gives the branch new ids, and a gc then prunes the one
    // last verified. The scenario widens to the unbased one; refusing the lap
    // over a commit nobody can read decided nothing about the work.
    if crate::git::tree_of(&cache.env(), root, base).is_err() {
        return Ok(classify(None, pulled_valid, &[]));
    }
    let changed: Vec<ChangedText> =
        crate::git::paths_changed_between(&cache.env(), root, base, head)?
            .into_iter()
            .map(|path| {
                let (before, after) = (text(base, &path), text(head, &path));
                (path, before, after)
            })
            .collect();
    Ok(classify(Some(base), pulled_valid, &changed))
}

/// Hold a gate's verdict to its scenario's ceiling (CLOUD-2982). Pure.
///
/// A clean verdict whose counts exceed `limits` (`>`, never `>=`), or whose
/// counts could not be read (`None`), becomes a [`Refusal::Ceiling`]. Any other
/// verdict passes unchanged: a gate's refusal outranks a breach.
#[must_use]
pub fn held_to_ceiling(
    verified: Verified,
    scenario: Scenario,
    limits: &crate::config_model::LapCeiling,
    counts: Option<crate::lap_counts::Counts>,
) -> Verified {
    let Verified::Clean(sha) = verified else {
        return verified;
    };
    let breach = match counts {
        None => Some(Breach::Unread { scenario }),
        Some(counts) => [
            ("step", counts.steps, limits.steps),
            ("case", counts.cases, limits.cases),
            ("mutant", counts.mutants, limits.mutants),
        ]
        .into_iter()
        .find_map(|(unit, ran, ceiling)| {
            ceiling
                .filter(|ceiling| ran > *ceiling)
                .map(|ceiling| Breach::Over {
                    scenario,
                    unit,
                    ran,
                    ceiling,
                })
        }),
    };
    match breach {
        Some(breach) => Verified::Refused {
            sha,
            cause: Refusal::Ceiling(breach),
        },
        None => Verified::Clean(sha),
    }
}

/// What [`verify`] holds a clean verdict to: the lap's scenario, its limits,
/// and where its counts live (CLOUD-2982).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ceiling {
    /// The scenario the lap was classified as.
    pub scenario: Scenario,
    /// The store the counts were written under.
    pub git_dir: std::path::PathBuf,
    /// The lap's task pid; `None` reads as unread, never as skipped.
    pub pid: Option<u32>,
    /// The `[lap_ceiling.<scenario>]` values.
    pub limits: crate::config_model::LapCeiling,
}

impl Ceiling {
    /// Hold `verified` to this ceiling, reading the counts under its pid.
    #[must_use]
    pub fn hold(&self, verified: Verified) -> Verified {
        let counts = self
            .pid
            .and_then(|pid| crate::lap_counts::read(&self.git_dir, pid));
        held_to_ceiling(verified, self.scenario, &self.limits, counts)
    }
}

impl Verified {
    /// The head this outcome is about.
    #[must_use]
    pub fn sha(&self) -> &str {
        match self {
            Self::Clean(sha) | Self::Refused { sha, .. } | Self::Stalled { sha, .. } => sha,
        }
    }

    /// The record line this outcome writes.
    ///
    /// Four columns, `verify <verdict> <sha> <path>`, the store's shape. The
    /// fourth is always `-`: a verdict about a whole tree has no one path to
    /// point at, and inventing one would be worse than the dash.
    ///
    /// POINTER-ONLY. The gate's own output is not carried at any width — it went
    /// to the caller's terminal where it belongs, and a record read by a
    /// predicate is no place for a test runner's stdout.
    ///
    /// **AND THE CAUSE DOES NOT REACH IT EITHER.** Both [`Refusal`] arms render
    /// the same four columns, deliberately: a module deciding over this store
    /// asks whether the head verified, and a second verdict column would be a
    /// diagnosis it has no way to act on. The advice goes to the operator, on
    /// stderr, where a person reads it.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Clean(sha) => format!("verify clean {sha} -"),
            Self::Refused { sha, .. } => format!("verify refused {sha} -"),
            Self::Stalled { sha, .. } => format!("verify stalled {sha} -"),
        }
    }
}

/// Answer the lap's gate from the receipt that gate already wrote for this
/// exact head, or `None` to run it (CLOUD-1891).
///
/// # A head the gate proved is not proved twice
///
/// The consumer's gate records a HEAD-keyed receipt when, and only when, it
/// passes. `land` never read it, so `verify` followed by `land` on an unmoved
/// trunk — a rebase that replays nothing leaves HEAD where it was — paid the
/// whole gate a second time, and every refunded lap over the same head paid it
/// again. Measured at 6-26 minutes a run on this repository.
///
/// # Why this is the receipt's soundness and not a new one
///
/// [`crate::receipt::head_receipt_valid`] is `receipt status`'s own predicate:
/// the receipt must name THIS head, have been taken in THIS checkout, and
/// against the `origin/main` that resolves now. A replay that moved anything
/// changes the head; a trunk that moved invalidates the receipt. Either way
/// this answers `None` and the gate runs.
///
/// `receipt` is the name the consumer's gate records under, from `$LAND_VERIFY_RECEIPT`
/// — the consumer's vocabulary, so it arrives as an argument for
/// `$LAND_VERIFY`'s reason. Empty means undeclared, and runs the gate.
///
/// # Errors
///
/// A HEAD this clone cannot resolve, or a lap record that will not append.
pub fn verified_by_receipt(
    cache: &crate::config::ParseCache,
    root: &Path,
    branch: &str,
    receipt: &str,
) -> Result<Option<Verified>> {
    if receipt.is_empty() || !crate::receipt::head_receipt_valid(cache, receipt) {
        return Ok(None);
    }
    let head = clone_head(cache, root)?;
    let verified = Verified::Clean(head);
    append_lap_record(
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        branch,
        std::slice::from_ref(&verified.line()),
    )?;
    Ok(Some(verified))
}

/// Run the consumer's gate over this head and record what it said.
///
/// `command` is argv the CALLER resolved, for the reason [`Verified`] states.
/// An empty one is a usage error rather than a default, because guessing a
/// consumer's gate would put that consumer's vocabulary in this crate.
///
/// `published` reaches the gate's environment and is the caller's too. The
/// landed use is `speculation::PUBLISHED_AS`: a gate cannot otherwise tell a
/// commit this branch authored from one the lap speculatively adopted, and
/// CLOUD-748 measured the consequence twice in one session — the consumer's own
/// race check reported the waiter as racing the very PR the bet was placed on.
/// The NAME is the consumer's and nothing in this crate reads it back.
///
/// # Errors
///
/// An empty command, a HEAD this clone cannot resolve, or a boundary that cannot
/// start the program. A gate that RAN and refused is [`Verified::Refused`], not
/// an error: that is an answer about the tree.
pub fn verify(
    (cache, branch): (&crate::config::ParseCache, &str),
    (run_suite, root): (&crate::mutate::schema::RunSuite, &Path),
    command: &[String],
    published: &[(String, String)],
    environment: &[crate::config_model::OutputPattern],
    boundary: &crate::exec::Boundary,
    ceiling: Option<&Ceiling>,
) -> Result<Verified> {
    if command.is_empty() {
        return Err(crate::error::UsageError::raise(String::from(
            "land: no verify command is configured, and this engine does not know what verifying means here",
        )));
    }
    let head = clone_head(cache, root)?;
    // THE RESOLVED ROOT, NEVER THE ANCHOR — and this is the only call
    // `exec::run_in` has, so getting it wrong made the verb unreachable rather
    // than merely awkward. `exec`'s capture store is keyed by the repository's
    // own directory NAME, which `state::derive_repo_name` cannot read off `.`;
    // every caller above anchors at `.`, so handing that straight through raised
    // "cannot derive a repository name from ." on EVERY invocation in every
    // clone. `exec::run_with` resolves at its own site for exactly this reason,
    // as do `admission::store_dir` and `lib::run_board`. This was the fourth
    // site and the only one that did not.
    //
    // IT WAS INVISIBLE TWICE OVER, which is why the fix is a resolution here
    // rather than a message: the refusal is a `UsageError`, so `main`'s reporter
    // prints one clean line and drops the chain, and the `None` arm below then
    // wrapped it in a context naming the gate — so a boundary that never started
    // the program read as the program having run and failed. `LAND_VERIFY=true`
    // and `LAND_VERIFY=false` were byte-identical.
    // THE OWNER'S ROOT, ON PURPOSE: it keys the capture store and the group
    // note (`exec::run_one`). The lap's tree reaches the spawn as
    // `BATTEN_LAP_TREE`, which is where its tools resolve (task #31).
    let started = crate::git::repo_root(root).context("land: resolve this clone's root")?;
    // THE BOUNDARY IS GIVEN, NEVER ARMED HERE (CLOUD-2991): the process armed
    // it once at its start, and the driver's stderr line names which.
    let _ = boundary;
    // A REFUSAL TRAVELS AS AN ERROR THROUGH THIS BOUNDARY, because `exec` exists
    // to pass a child's status through to the caller. Here it is an ANSWER, so
    // the two are told apart rather than collapsed: a code that came back at all
    // is the gate speaking, and only a failure to START is this lap's problem.
    // TEE, AND THIS LINE IS A FIX RATHER THAN A SETTING. `Verified`'s own header
    // says the gate's output "went to the caller's terminal where it belongs" —
    // which was FALSE for this call's whole life. `run_in_env` takes
    // `ExecConfig::DEFAULT`, whose `tee` is `false` by CLOUD-429's design, so the
    // child's bytes went to the capture store and nowhere a person could see
    // them. An operator whose lap stopped on a refused gate was told the gate
    // refused and shown nothing about why.
    //
    // CLOUD-429's default is right for `batten exec`, where the bytes are
    // addressable and the caller can go and read them. It is wrong here: the lap
    // is interactive, it has just stopped, and the reason is the next thing its
    // caller needs.
    // AND THE GROUP IS MANAGED, WITHOUT WHICH THE RACE CANNOT CANCEL ANYTHING
    // (CLOUD-1586). `ExecConfig::DEFAULT` leaves `manage_process_group` false, so
    // `GroupDecision::observe` answered false, `GroupRecord::write` wrote no
    // `group.<pid>` note, and `exec::cancel_owned_group` therefore returned
    // `false` on every call — `verify_raced`'s watcher won its race and reclaimed
    // NOTHING, which is the pre-CLOUD-423 behaviour wearing the new mechanism's
    // name. The second lap-record line was there to make that visible and would
    // have read `false` forever.
    //
    // A gate is `mise` running `hk` running `cargo`, so the group is exactly the
    // right unit to cancel: the whole tree or none of it. This is the one caller
    // that asks for it, which is why the flag is set here rather than moved into
    // `DEFAULT` — every other `exec` caller's topology is unchanged.
    //
    // STORED, NOT TEED, SINCE CLOUD-2223. The tee above put the whole gate log in
    // the caller's window: measured on #1132, 57,764 tokens of which two lines
    // were the verdict. The bytes are still sealed in the capture store, and the
    // driver prints the one line that points at them (`verify_log`), so the
    // reason a gate refused is one `batten capture show` away, not lost. Both
    // halves are `VERIFY_SETTINGS`.
    //
    // CLASSIFIED, NEVER PROMOTED. `run_in_with_env` scans patterns only on a
    // `0`, because its question is whether a green run is lying; the question
    // here is what kind of failure a red one was, and `classify_in_env` is the
    // sibling that answers it. Both readings from one function would produce
    // opposite verdicts over identical bytes.
    let mut log = Vec::new();
    // THE GATE'S OWN WINDOW: the low-water mark it is judged by is read from here.
    crate::low_water::reset();
    // A LAP WORKTREE'S STAGES BUILD INTO `lap_tree::lap_target` AND KNOW THEIR
    // BRANCH (CLOUD-2971): the worktree is removed on any red, and is detached.
    let mut published = published.to_vec();
    published.extend(crate::lap_tree::stage_env(cache, root, branch));
    // UNDER THE LAP'S BOUNDARY (plan G3): inside a lap cgroup the gate's group
    // is owned whatever mise's marker says, so the race's cancel has a group.
    // A LAP RUN IN PROCESS RUNS ITS OWN ENGINE'S GRAPH IN PROCESS (CLOUD-2904):
    // the gate's argv names this engine's `step graph run`, so no second engine
    // starts. A spawned lap, and any other gate, spawns as before.
    let in_process = crate::lap_env::current()
        .is_some()
        .then(|| graph_groups(command))
        .flatten();
    // THE SHARED TARGET'S LEASE, TAKEN BEFORE CARGO PLANS (CLOUD-2907): a
    // checkout build holding it is waited out, and a handover from the checkout
    // drops the workspace units the two alias, so this gate's cargo rebuilds
    // them from the lap's sources and never fails for it. Released when the
    // gate returns, whatever it answered.
    let lease = crate::lap_tree::is_lap_tree(&cache.env(), root)
        .then(|| crate::lap_tree::lap_target(&crate::lap_tree::owner_of(&cache.env(), root)))
        .filter(|target| target.join("CACHEDIR.TAG").is_file());
    if let Some(target) = &lease {
        crate::build_lease::take(target, crate::build_lease::Side::Lap, std::process::id())?;
    }
    let classified = match in_process {
        Some(groups) => {
            graph_in_process(cache, run_suite, &started, &groups, &published).map(
                |(code, bytes)| {
                    let found =
                        crate::outputs::hits(environment, crate::capture::Stream::Stderr, &bytes);
                    // STORED AND POINTED AT, as the spawned gate's output is
                    // (CLOUD-2223): an in-process graph named no log (#1276).
                    if let Ok(capture) = crate::capture::store(
                        cache,
                        cache.files(),
                        &started,
                        crate::capture::Stream::Stderr,
                        &bytes,
                    ) {
                        log = vec![capture.handle()];
                    }
                    (code, found)
                },
            )
        }
        None => crate::exec::classify_bounded(
            cache,
            &started,
            command,
            environment,
            &VERIFY_SETTINGS,
            &published,
            boundary,
        )
        .map(|(code, found, handles)| {
            log = handles;
            (code, found)
        }),
    };
    if let Some(target) = &lease {
        let _ = crate::build_lease::release(target, crate::build_lease::Side::Lap);
    }
    let verified = match classified {
        Ok(ran) => gate_said(head, ran, environment, crate::low_water::read()),
        Err(problem) => return Err(problem.context("land: run the configured verify command")),
    };
    // HELD TO ITS CEILING BEFORE THE APPEND (CLOUD-2982), so a breach is never
    // recorded clean: the clean line is written here and nowhere later.
    let verified = match ceiling {
        Some(ceiling) => ceiling.hold(verified),
        None => verified,
    };
    let mut lines = vec![verified.line()];
    if let Verified::Refused {
        cause: Refusal::Ceiling(breach),
        ..
    } = &verified
    {
        lines.push(breach.line());
    }
    if !log.is_empty() {
        lines.push(format!("{VERIFY_LOG} {} {}", verified.sha(), log.join(" ")));
    }
    append_lap_record(
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        branch,
        &lines,
    )?;
    Ok(verified)
}

/// How [`verify`] runs the gate: its process group managed, so the race can
/// cancel it, and its output stored, never teed.
///
/// The `tee` is `ExecConfig::DEFAULT`'s, inherited rather than restated, since
/// a restated default is a field whose deletion changes nothing (CLOUD-2509);
/// the assertion below pins it at compile time, so a default flipped for
/// another caller cannot stream a gate log into the lap.
/// [`verify`] under `lap`, the scope the race's caller held, where it held one
/// (CLOUD-2904): the gate thread sees no scope it was not handed, so the race
/// reads its caller's scope before it starts the thread, as it does the forge's.
fn verify_in_scope(
    cache: &crate::config::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    lap: Option<crate::lap_env::LapEnv>,
    (root, branch): (&Path, &str),
    gate: Gate<'_>,
    boundary: &crate::exec::Boundary,
    ceiling: Option<&Ceiling>,
) -> Result<Verified> {
    let run = || {
        verify(
            (cache, branch),
            (run_suite, root),
            gate.command,
            gate.published,
            gate.environment,
            boundary,
            ceiling,
        )
    };
    match lap {
        Some(env) => crate::lap_env::with_env(env, run),
        None => run(),
    }
}

/// The groups of a gate argv that is this engine's `step graph run <groups>`,
/// or `None` for any other argv, or one carrying a flag.
fn graph_groups(command: &[String]) -> Option<Vec<String>> {
    let [engine, step, graph, run, groups @ ..] = command else {
        return None;
    };
    let named = Path::new(engine)
        .file_name()
        .and_then(std::ffi::OsStr::to_str);
    (named == Some("batten")
        && (step, graph, run) == (&"step".to_owned(), &"graph".to_owned(), &"run".to_owned())
        && !groups.is_empty()
        && groups.iter().all(|group| !group.starts_with('-')))
    .then(|| groups.to_vec())
}

/// `step graph run <groups>` in this process, in `root`, with `published` as
/// its published variables (CLOUD-2904): the gate a spawned lap starts. Its
/// lines go to this process's stderr, as a spawned gate's echo did, and are
/// returned for the output patterns. The working directory is put back.
fn graph_in_process(
    cache: &crate::config::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    root: &Path,
    groups: &[String],
    published: &[(String, String)],
) -> Result<(i32, Vec<u8>)> {
    /// Puts the working directory and the published variables back when
    /// dropped, unwinding included: an armed stop unwinds through the graph,
    /// and a process left in the lap's checkout read every later relative
    /// path there, a deleted one included (X2, 17 Dec).
    struct Restore(std::path::PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.0);
            crate::exec::publish(Vec::new());
        }
    }
    let here = std::env::current_dir().context("land: no working directory")?;
    crate::exec::publish(published.to_vec());
    let restore = Restore(here);
    std::env::set_current_dir(root)
        .with_context(|| format!("land: {} will not enter", root.display()))?;
    let mut lines = Vec::new();
    // THE GATE'S OWN WORDS IN ITS LOG (#1276): the nodes' children write into
    // the collection, as a spawned graph's wrote into the stderr its caller
    // stored, and the graph's own lines follow them.
    let (ran, children) = crate::exec::collect_child_output(|| {
        crate::step::run_graph(cache, run_suite, groups, None, &mut lines)
    });
    let lines = [children.merged, lines].concat();
    drop(restore);
    // ITS PROGRESS LINES ONLY, as a spawned gate's capture echoed them
    // (`ChildSink`'s discard with echo): the gate's own words are in the log,
    // never streamed.
    let progress: Vec<u8> = lines
        .split_inclusive(|byte| *byte == b'\n')
        .filter(|line| crate::exec::is_progress_line(&String::from_utf8_lossy(line)))
        .flatten()
        .copied()
        .collect();
    std::io::Write::write_all(&mut crate::exec::stderr(), &progress)
        .context("land: echo the gate")?;
    Ok((ran?.code(), lines))
}

const VERIFY_SETTINGS: crate::config_model::ExecConfig = crate::config_model::ExecConfig {
    manage_process_group: true,
    // EACH STAGE'S RESULT AS IT LANDS (#1276): the log stays stored and named
    // by a pointer at the end, but a lap that ran an hour said nothing until
    // then. One line per stage and per mutant row, never the payload.
    progress: crate::config_model::ExecProgress::Echo,
    ..crate::config_model::ExecConfig::DEFAULT
};
const _: () = assert!(
    VERIFY_SETTINGS.manage_process_group
        && !VERIFY_SETTINGS.tee
        && matches!(
            VERIFY_SETTINGS.progress,
            crate::config_model::ExecProgress::Echo
        )
);

/// What a gate that RAN said about `head`: its exit code first, then the
/// declared patterns its output matched.
///
/// Apart from [`verify`] so each code is a case rather than a gate a case
/// must stage under a process group (CLOUD-2509).
fn gate_said(
    head: String,
    ran: (i32, Vec<crate::outputs::Hit>),
    environment: &[crate::config_model::OutputPattern],
    low_water: Option<u64>,
) -> Verified {
    match ran {
        (0, _) => Verified::Clean(head),
        // **THE EXIT CODE IS READ BEFORE THE PATTERNS, and it was not read at
        // all** (review of #848). Every non-zero became `Refusal::Tree`
        // unless a declared `[[verify_environment_pattern]]` happened to
        // match, so a renamed task, a missing runner or a gate that answered
        // could-not-look were all recorded as `verify refused <sha>` and the
        // driver printed the speculative-base advice as though the gate had
        // judged this tree. A consumer cannot be asked to write a pattern for
        // "the program was not there": there is no output to match on.
        //
        // Three codes say the gate did not judge, and none of them is a
        // verdict. `3` is this engine's own could-not-look (house-style §7),
        // and `126`/`127` are the shell's — not executable, and not found.
        // Everything else reaches the pattern scan exactly as before, so a
        // declared row still classifies a `1` or a `2` that names a
        // disk-full or a rate limit.
        // EXIT 2 IS "MAIN MOVED", AND IT IS READ BEFORE THE PATTERNS FOR THE SAME
        // REASON THE THREE BELOW ARE (CLOUD-318). `verify` reserves this code for
        // that one verdict and the consumer's task manifest declares both halves;
        // reaching the pattern scan meant an empty scan classified it `Tree`, so
        // the self-healing class became the loop's hardest stop. A consumer
        // cannot be asked to write a pattern for it either — the remedy is a lap,
        // not a message.
        (2, _) => Verified::Refused {
            sha: head,
            cause: Refusal::Moved,
        },
        (code, _) if matches!(code, 3 | 126 | 127) => Verified::Refused {
            sha: head,
            cause: Refusal::Environment {
                remedy: format!(
                    "the verify command exited {code}, which is not a verdict about this tree — check that it names a task this checkout declares and that its runner is on PATH"
                ),
            },
        },
        // A FULL VOLUME IS MEASURED, NEVER MATCHED IN TEXT (#1276). The disk
        // watcher read the volume throughout the gate ([`disk_watch::low_water`]);
        // a gate that refused while free space reached zero refused for the
        // environment, whatever its log says, and one that refused with space to
        // spare refused the tree, whatever its log says. The `disk-full` text row
        // matched a mutant's diff on #1276 while the watcher read gigabytes free.
        (_, _) if low_water == Some(0) => Verified::Refused {
            sha: head,
            cause: Refusal::Environment {
                remedy: String::from(
                    "the volume's free space reached 0 MiB while the gate ran, as the disk watcher measured it, so this is the environment rather than your branch: free space outside the declared [prune] roots, or lower [prune] max_free_mb so collection starts sooner",
                ),
            },
        },
        (_, found) => Verified::Refused {
            sha: head,
            // THE FIRST DECLARED ROW THAT MATCHED, in declaration order, and one
            // remedy rather than a concatenation: `outputs::reasons` already
            // dedupes per pattern for the reason it states — a tool that emitted
            // the same warning forty times should say what to do about it once.
            // An empty set is `Tree`, which is the common case and the one whose
            // advice was always right.
            cause: crate::outputs::reasons(environment, &found).first().map_or(
                Refusal::Tree,
                |remedy| Refusal::Environment {
                    remedy: remedy.clone(),
                },
            ),
        },
    }
}

/// The lap record's pointer to a gate's stored output (CLOUD-2223): `verify-log
/// <sha> <handle>…`, one `<stream>:<digest>` per stream.
const VERIFY_LOG: &str = "verify-log";

/// The handles of the newest gate log recorded for `sha` on `branch`, or empty
/// where none was (CLOUD-2223).
///
/// The gate's output is stored, not streamed: measured on #1132, one task log
/// read whole was 57,764 tokens, of which two lines were the verdict. This is the
/// pointer the driver prints in its place.
#[must_use]
pub fn verify_log(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
    sha: &str,
) -> Vec<String> {
    branch_lap_lines(env, files, root, branch)
        .iter()
        .rev()
        .find_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some(VERIFY_LOG) && words.next() == Some(sha))
                .then(|| words.map(ToOwned::to_owned).collect())
        })
        .unwrap_or_default()
}

/// The gate one lap runs: its argv, the variables published to it, and the
/// output patterns its environment declares.
#[derive(Debug, Clone, Copy)]
pub struct Gate<'g> {
    /// The gate's argv.
    pub command: &'g [String],
    /// Variables published into the gate's environment.
    pub published: &'g [(String, String)],
    /// The declared output patterns.
    pub environment: &'g [crate::config_model::OutputPattern],
}

/// The lap record's `watch` line: the root, the tip the watcher armed on,
/// and where the tracking ref stands now.
fn record_watch(
    (cache, (stores, files)): (&crate::config::ParseCache, Seams<'_>),
    owner: &Path,
    branch: &str,
    started_tip: Option<&str>,
    tracking: &str,
) {
    drop(record_line(
        &cache.env(),
        (stores, files),
        owner,
        branch,
        &format!(
            "{LAP_RECORD} watch {} {} {}",
            owner.display(),
            started_tip.unwrap_or("none"),
            crate::git::resolve_ref(&cache.env(), owner, tracking)
                .ok()
                .flatten()
                .map_or_else(
                    || format!("{tracking}=none"),
                    |tip| format!("{tracking}={tip}")
                ),
        ),
    ));
}

/// The pushed tip of `branch`, where it has moved past `started_tip` since the
/// lap began; recorded before the caller cancels (8 Dec).
fn branch_moved_since(
    (cache, (stores, files)): (&crate::config::ParseCache, Seams<'_>),
    owner: &Path,
    branch: &str,
    tracking: &str,
    started_tip: Option<&String>,
) -> Option<String> {
    let tip = crate::git::resolve_ref(&cache.env(), owner, tracking)
        .ok()
        .flatten()?;
    // A TIP THE LAP'S COMMIT ALREADY CONTAINS IS NO MOVE (9 Dec): a lap
    // verifying an unpushed head sees the tracking ref behind it, and read as
    // "moved" it restarted 1,068 times without reaching `phase lease`
    // (`land_lap` kill case).
    let moved = started_tip
        .is_some_and(|was| {
            moved_past(
                was,
                &tip,
                crate::git::is_ancestor(&cache.env(), owner, &tip, was)
                    .ok()
                    .flatten()
                    == Some(true),
            )
        })
        .then_some(tip);
    // THE MOVE IS RECORDED BEFORE THE CANCEL (8 Dec): a lap that armed and
    // still ran on past a push said nothing about whether it saw the move or
    // failed to stop the gate.
    if let Some(tip) = &moved {
        drop(record_line(
            &cache.env(),
            (stores, files),
            owner,
            branch,
            &format!("{LAP_RECORD} moved {tip}"),
        ));
    }
    moved
}

/// The trunk a race watches and the base this lap replayed onto: the
/// tracking ref's commit, or the trunk's recorded base where it does not
/// resolve. `None` where no trunk is watched.
fn trunk_watched<'a>(
    cache: &crate::config::ParseCache,
    root: &Path,
    trunk: Option<(&'a crate::main_watch::Config, &str)>,
) -> Option<(&'a crate::main_watch::Config, String)> {
    trunk.map(|(trunk, reference)| {
        let replayed_onto = crate::git::resolve_ref(
            &cache.env(),
            root,
            &crate::lease::tracking_ref(&cache.env(), reference),
        )
        .ok()
        .flatten()
        .unwrap_or_else(|| trunk.base.clone());
        (trunk, replayed_onto)
    })
}

/// This clone's `HEAD`, discovered under the run's environment (CLOUD-2904
/// AU30), so a ceiling the run states fences the walk.
///
/// # Errors
///
/// When the clone's `HEAD` cannot be read.
pub(crate) fn clone_head(cache: &crate::config::ParseCache, root: &Path) -> Result<String> {
    crate::git::head_commit(&cache.env(), root).context("land: read this clone's HEAD")
}

/// The gate, raced against the base it was asked about (CLOUD-423's other half).
///
/// # What this reclaims, and why it is not [`stale`]
///
/// [`stale`] saves the METERED half — the matrix and the fast-forward behind it —
/// by discarding a gate's verdict after the fact. The gate's own minutes were
/// still spent, and this repository measured that at **~45% of laps paying a full
/// gate to discover trunk had moved**. Where a gate ran ~220s that was an
/// annoyance; measured on this container it is ~25 minutes, and ten consecutive
/// laps of it is a session that lands nothing. **The cost model that called local
/// execution free is what made the partial port look complete**, and it is wrong
/// here rather than wrong in principle.
///
/// # THE GATE IS A SPAWN, NOT A POLL, which is the sentence that kept this open
///
/// [`stale`]'s doc named the blocker exactly: *"applying it to the GATE is a
/// different problem — the gate is a spawn, not a poll."* The missing piece was
/// never the race, it was a handle on the child. [`crate::exec`] records the
/// process group it owns under the state dir, keyed by THIS process's pid, so a
/// sibling thread can read the pgid its own gate is running under and signal it.
/// `terminate_group` then `escalate_group` is the pair `land.sh`'s
/// `kill -- -$v_pid -$vm_pid` spelled with the grace period CLOUD-434 added.
///
/// # NO NEW TIMER, WHICH IS A CONSTRAINT RATHER THAN A CONVENIENCE
///
/// This is [`wait_reading`]'s shape reused, deliberately: one `thread::scope`, one
/// channel, `recv` taking whichever arm answers first, and one `stop` flag both
/// arms read. The watcher's pause is [`crate::pr_watch::pause_until`] — *"there
/// is one sleep in this crate and it carries the one `disallowed_methods`
/// exemption, so a second arm cannot grow a timer of its own."* Growing one here
/// would also trip `delay-waivers-not-growing`, whose own `no_fix_reason` states
/// the alternative this takes: a delay with a bound it can exit on needs no
/// waiver.
///
/// **The watcher's loop is bounded by the gate, not by an ask count**, and that
/// is the difference from [`wait_reading`]'s arms. A watcher outliving its gate would be
/// the unbounded loop CLOUD-1338 refuses; here the sibling's completion sets
/// `stop`, which is a real terminal state rather than a guess at one.
///
/// # THE STALL ARM (CLOUD-2369)
///
/// `stall`, where given, races a third arm: the registered task's progress,
/// read once a beat, cancels the gate after [`Stall::beats`] still beats and
/// answers [`Verified::Stalled`] — never a verdict about the tree. The beats
/// count only once the progress has moved while watched ([`stalled`]), so a
/// gate that reports no step is never cancelled. `None` is no such bound, and
/// with neither a trunk nor a stall the gate runs un-raced.
///
/// # Errors
///
/// The gate's own errors, unchanged — a boundary that could not start the program
/// is still this lap's problem and a code that came back is still the gate
/// speaking. A watcher that cannot reach the forge answers could-not-look and
/// simply never wins, which leaves the gate's verdict standing: the fail-open
/// direction, because a forge this lap cannot read is not evidence the base moved.
pub fn verify_raced(
    run @ (cache, seams): (&crate::config::ParseCache, Seams<'_>),
    (run_suite, fixture, root): (&RunSuite, &crate::rest::Fixture, &Path),
    branch: &str,
    gate: Gate<'_>,
    trunk: Option<(&crate::main_watch::Config, &str)>,
    (stall, ceiling): (Option<&Stall>, Option<&Ceiling>),
    boundary: &crate::exec::Boundary,
) -> Result<Verified> {
    let head = clone_head(cache, root)?;
    let watched = trunk_watched(cache, root, trunk);
    let started = std::time::Instant::now();
    // THE ROOT THE GATE'S GROUP NOTE IS WRITTEN UNDER, resolved once for both
    // arms' cancel: `verify` hands `exec` the resolved repository root, and the
    // state directory is keyed by a digest of the path, so a `root` spelled `.`
    // would read a directory the note never reached and reclaim nothing.
    let owner = crate::git::repo_root(root).context("land: resolve this clone's root")?;
    // THE DISK IS NOT THIS RACE'S ARM ANY MORE (CLOUD-2197): one watcher spans
    // the whole landing (`disk_watch::around`), and a volume that cannot hold
    // the gate is refused before it starts by the step's own pre-check.
    // NO EARLY RETURN WITHOUT A TRUNK OR A STALL (8 Dec): the race always runs,
    // because the branch watcher is an arm of it, and a lap that skipped the
    // race never ended on a newer pushed head. With nothing watched the gate's
    // answer is confirmed against `None`, as the early return did.
    //
    // The race below MOVES `watched` into the watcher arm; the gate's own answer
    // is confirmed against the same base afterwards, so it keeps a copy.
    let confirm_against = watched.clone();

    let (tx, rx) = std::sync::mpsc::channel();
    // A SECOND CHANNEL FOR THE CANCEL'S OWN ANSWER, because it is a different
    // fact from who won. The race says "the base moved"; this says whether the
    // gate was actually stopped, and a lap that reclaimed nothing spent the
    // minutes anyway. Reported rather than inferred from the verdict.
    let (cancelled, reclaimed_rx) = std::sync::mpsc::channel();
    // SHARED WITH THE GATE'S POOL JOB, which outlives no borrow (CLOUD-3135).
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let bell = std::sync::Arc::new(Bell::default());

    // THE STALL ARM'S FIRST READING, taken before the gate starts, so a step
    // that announces before the arm's first beat still reads as a move.
    let seed = stall.and_then(|stall| still(None, (stall.progress)(&stall.git_dir, stall.pid)));
    let lap = crate::lap_env::current();
    // THE CALLER'S HOST SCOPE GOES WITH THE GATE (CLOUD-2904): the grouping
    // decision reads the host's `MISE_TASK_PGID_MANAGED`, and a thread sees no
    // scope it was not handed, so an in-process caller stating its environment
    // had the gate decide on its harness's instead.
    let host = batten_ambient::host::current();
    // THE GATE IS THE RUNTIME POOL'S ONE BLOCKING JOB AND EACH ARM A TASK
    // (CLOUD-3135): the arms race it on this thread's runtime, woken by the
    // bell, never a scope of threads polling a flag.
    let runtime = batten_ambient::runtime::shared().context("land: build the race's runtime")?;
    let raced = runtime.block_on(async {
        let gate_job = gate_on_pool(
            (cache, run_suite),
            (root, branch, gate),
            (boundary, ceiling),
            (lap, host),
            (
                std::sync::Arc::clone(&stop),
                std::sync::Arc::clone(&bell),
                tx.clone(),
            ),
        );
        let arms = Arms {
            raced: tx.clone(),
            cancelled,
            stop: &stop,
            bell: &bell,
        };
        let owner = owner.as_path();
        let stalling = async {
            if let Some(stall) = stall {
                stall_arm(owner, stall, seed, &arms).await;
            }
        };
        let elapsed = || started.elapsed();
        let tracking = format!("refs/remotes/origin/{branch}");
        let started_tip = lap_start_tip(cache, root, owner, &tracking);
        // WHAT THE WATCHER ARMED ON IS RECORDED (8 Dec): two laps never
        // restarted on a push, and nothing said whether the arm had a tip to
        // compare or returned at once.
        record_watch(run, owner, branch, started_tip.as_deref(), &tracking);
        let moved = || branch_moved_since(run, owner, branch, &tracking, started_tip.as_ref());
        let read = |trunk: &crate::main_watch::Config, etag: Option<&str>| -> Pending<'_, _> {
            Box::pin(read_until_rung(
                (trunk.clone(), etag.map(str::to_owned)),
                // THE RUN'S FORGE GOES WITH EACH READ AS A VALUE (CLOUD-3126,
                // AU19): reads run on the runtime's pool, which a per-thread
                // scope never reached; an owned value does, wherever they run.
                (&bell, fixture.clone()),
                &crate::main_watch::read,
            ))
        };
        let pause = |seconds: f64| -> Pending<'_, ()> { Box::pin(pause_on(&bell, seconds)) };
        let seam = Watcher {
            read: &read,
            elapsed: &elapsed,
            pause: &pause,
            branch_moved: &moved,
            watch_branch: started_tip.is_some(),
        };
        {
            let watching = watch_arm(owner, watched.as_ref(), &seam, &arms);
            // EVERY ARM ENDS BEFORE THE ANSWER IS READ, as the scope joined them.
            let mut gate_job = std::pin::pin!(gate_job);
            let mut stalling = std::pin::pin!(stalling);
            let mut watching = std::pin::pin!(watching);
            let mut ended = [false; 3];
            std::future::poll_fn(|cx| {
                use std::future::Future as _;
                if !ended[0] {
                    ended[0] = gate_job.as_mut().poll(cx).is_ready();
                }
                if !ended[1] {
                    ended[1] = stalling.as_mut().poll(cx).is_ready();
                }
                if !ended[2] {
                    ended[2] = watching.as_mut().poll(cx).is_ready();
                }
                if ended.iter().all(|done| *done) {
                    std::task::Poll::Ready(())
                } else {
                    std::task::Poll::Pending
                }
            })
            .await;
        }
        drop(arms);
        drop(tx);
        rx.recv().ok()
    });
    // NO RACE'S CANCEL OUTLIVES IT (CLOUD-2904): a tombstone left by a cancel
    // that beat this gate's spawn, and that no gate then honoured, must not
    // reap the next gate this process runs. A crash ends the pid it is keyed
    // by, so only a race that returns can leave one, and this clears it.
    crate::exec::clear_cancel(&owner);
    // A STOP RAISED IN THE GATE ENDS THE LAP HERE, as a kill there ended the
    // process: the gate answered the race only so this wait could end.
    #[cfg(debug_assertions)]
    batten_ambient::stop::reraise();

    settle_race(
        (seams.0, seams.1, fixture),
        &Settle {
            root,
            branch,
            head,
            confirm_against: confirm_against.as_ref(),
            reclaimed: &reclaimed_rx,
        },
        raced,
    )
}

/// The race's gate as the runtime pool's one blocking job (CLOUD-3135): its
/// arguments owned, the caller's host scope re-entered on the pool, and its
/// answer sent only if it claims the race first. It reads no forge: the run's
/// forge value goes to the trunk watcher alone (AU19).
fn gate_on_pool(
    (cache, run_suite): (&crate::config::ParseCache, &crate::mutate::schema::RunSuite),
    (root, branch, gate): (&Path, &str, Gate<'_>),
    (boundary, ceiling): (&crate::exec::Boundary, Option<&Ceiling>),
    (lap, host): (
        Option<crate::lap_env::LapEnv>,
        Option<batten_ambient::host::HostEnv>,
    ),
    (stop, bell, to_race): (
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::sync::Arc<Bell>,
        std::sync::mpsc::Sender<Raced>,
    ),
) -> compio::runtime::JoinHandle<()> {
    let (root, branch) = (root.to_path_buf(), branch.to_owned());
    let (command, published, environment) = (
        gate.command.to_vec(),
        gate.published.to_vec(),
        gate.environment.to_vec(),
    );
    let (boundary, ceiling) = (boundary.clone(), ceiling.cloned());
    // THE RUN'S SUITE IS OWNED ON THE POOL (AU15), as every argument beside it.
    let run_suite = run_suite.clone();
    // AND THE RUN'S CACHE (AU30): a clone shares the run's counts and memos and
    // carries its environment, so the gate on the pool's thread is this run's.
    // The process default stood here, and an in-process lap keyed its steps on
    // the process's environment, not the one the case stated.
    let cache = cache.clone();
    compio::runtime::spawn_blocking(move || {
        {
            let gate = Gate {
                command: &command,
                published: &published,
                environment: &environment,
            };
            let run = || {
                verify_in_scope(
                    &cache,
                    &run_suite,
                    lap,
                    (&root, &branch),
                    gate,
                    &boundary,
                    ceiling.as_ref(),
                )
            };
            // A GATE THAT UNWINDS STILL ANSWERS THE RACE (17 Dec): it sent
            // nothing, and the race waited on its channel for ever, a real lap
            // on any panic and an in-process one on an armed stop (X6b's K5).
            // The stop itself is re-raised by the race's caller.
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match host {
                Some(env) => batten_ambient::host::with_env(env, run),
                None => run(),
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("land: the gate stopped before it answered")));
            // CLAIMED BY THE SAME SWAP AS AN ARM'S `win`, so a gate that
            // finished as an arm fired answers only if it got there first.
            let already = stop.swap(true, std::sync::atomic::Ordering::Relaxed);
            bell.ring();
            if !already {
                drop(to_race.send(Raced::Gate(answer)));
            }
        }
    })
}

/// What [`settle_race`] needs from the lap that raced, bundled so its signature
/// stays readable.
struct Settle<'a> {
    root: &'a Path,
    branch: &'a str,
    head: String,
    confirm_against: Option<&'a (&'a crate::main_watch::Config, String)>,
    /// Whether the cancel actually stopped the gate.
    reclaimed: &'a std::sync::mpsc::Receiver<bool>,
}

/// The race's answer as this lap's verdict, recorded (CLOUD-318).
///
/// Split out of [`verify_raced`] at the seam between running the race and
/// reading its result, so each stays under `clippy::too_many_lines`.
///
/// No escalation arm any more (CLOUD-2197): the collector never drops a cache a
/// running gate reads — a held tree is skipped and the working set is kept — so
/// a red gate is the tree's, whatever the watcher did meanwhile.
fn settle_race(
    (stores, files, fixture): (
        &dyn batten_facts::unit_store::Stores,
        &dyn crate::fsio::files::Files,
        &crate::rest::Fixture,
    ),
    settle: &Settle<'_>,
    raced: Option<Raced>,
) -> Result<Verified> {
    match raced {
        Some(Raced::Gate(answer)) => {
            answer.map(|verified| confirmed(fixture, verified, settle.confirm_against))
        }
        // RECORDED LIKE ANY OTHER REFUSAL, through the one arm that already maps
        // to a LAP rather than a stop (CLOUD-318). The lap does not need to learn
        // a new outcome to act on this — it needs the one it already laps on, and
        // `progress` maps `Refusal::Moved` there.
        Some(Raced::Moved(base)) => {
            let verified = Verified::Refused {
                sha: settle.head.clone(),
                cause: Refusal::Moved,
            };
            // TWO LINES, BOTH ARMS, for the reason `record_wait`'s signature
            // exists: a lap that raced and reclaimed the gate and a lap that
            // raced and reclaimed nothing produce identical records otherwise,
            // so a module over them has nothing to decide. The base it moved to
            // is the pointer; whether the kill landed is the half that says this
            // mechanism is live rather than merely present.
            let reclaimed = settle.reclaimed.try_recv().unwrap_or(false);
            append_lap_record(
                &fixture.env(),
                stores,
                files,
                settle.root,
                settle.branch,
                &[
                    verified.line(),
                    format!("{LAP_RECORD} gate-cancelled {base} {reclaimed}"),
                ],
            )?;
            Ok(verified)
        }
        // THE TASK STOPPED ADVANCING (CLOUD-2369). Recorded like the move, with
        // whether the cancel reclaimed the gate, and never a verdict about the
        // tree: the caller stops the landing and asks to be run again.
        Some(Raced::Stalled(beats)) => {
            let verified = Verified::Stalled {
                sha: settle.head.clone(),
                beats,
            };
            let reclaimed = settle.reclaimed.try_recv().unwrap_or(false);
            append_lap_record(
                &fixture.env(),
                stores,
                files,
                settle.root,
                settle.branch,
                &[
                    verified.line(),
                    format!("{LAP_RECORD} gate-stalled {beats} {reclaimed}"),
                ],
            )?;
            Ok(verified)
        }
        // A GATE STEP ANSWERED RED FROM ITS RECEIPT (CLOUD-2253) is a refusal
        // of this tree, recorded with the step and whether the cancel landed.
        Some(Raced::Red(step)) => {
            let verified = Verified::Refused {
                sha: settle.head.clone(),
                cause: Refusal::Tree,
            };
            let reclaimed = settle.reclaimed.try_recv().unwrap_or(false);
            append_lap_record(
                &fixture.env(),
                stores,
                files,
                settle.root,
                settle.branch,
                &[
                    verified.line(),
                    format!("{LAP_RECORD} gate-red {step} {reclaimed}"),
                ],
            )?;
            Ok(verified)
        }
        // BELOW THE DISK FLOOR (CLOUD-3018): the environment, recorded with
        // both numbers and whether the cancel landed.
        Some(Raced::Disk(free, floor)) => {
            let verified = Verified::Refused {
                sha: settle.head.clone(),
                cause: disk_refusal(free, floor),
            };
            let reclaimed = settle.reclaimed.try_recv().unwrap_or(false);
            append_lap_record(
                &fixture.env(),
                stores,
                files,
                settle.root,
                settle.branch,
                &[
                    verified.line(),
                    format!("{LAP_RECORD} gate-disk {free} {floor} {reclaimed}"),
                ],
            )?;
            Ok(verified)
        }
        // BOTH ARMS CLOSED WITHOUT ANSWERING is could-not-look about the RACE,
        // never a clean tree: the gate is the arm that cannot abstain, so this is
        // reachable only if its thread died without sending.
        None => Err(crate::error::UsageError::raise(String::from(
            "land: the raced gate answered nothing — neither the gate nor the base watcher reported, so this lap has no verdict to act on",
        ))),
    }
}

/// Keep a gate's "main moved" only where this lap's own reading of the base
/// agrees (CLOUD-843).
///
/// # A `2` from the gate is a claim about the base, and the base is readable
///
/// [`verify`] reads a gate's exit `2` as [`Refusal::Moved`] because the
/// consumer's gate reserved that code for "main moved under this branch"
/// (CLOUD-318). That reservation was a shell mapper re-numbering every other
/// refusal to `1`, and it retired: the gate is a sequence of steps now, and a
/// step's code leaves it unchanged — so a POLICY VERDICT can arrive as `2` as
/// well, which is CLOUD-407's measured defect: a refused tree read as the rebase
/// race, lapped until the backstop, with its `path:line` pointers unread.
///
/// The base is not something a code has to carry. It is the fact [`stale`] and
/// the watcher arm already read, through the same conditional endpoint, so this
/// asks it ONCE after a `2` and keeps [`Refusal::Moved`] only when the answer is
/// that the base this lap replayed onto has moved. Otherwise the `2` is what every
/// other refusal is: a verdict about the tree, which stops the lap.
///
/// # Could-not-look confirms nothing, and that is the stopping direction
///
/// With no trunk to read — no forge slug, or a read that did not answer — the
/// claim is unconfirmed and the refusal stays the tree's. A lap that stopped
/// where it could have lapped costs one re-run; a lap that lapped a refused tree
/// costs the whole budget, which is the defect this exists to keep closed.
fn confirmed(
    fixture: &crate::rest::Fixture,
    verified: Verified,
    watched: Option<&(&crate::main_watch::Config, String)>,
) -> Verified {
    match verified {
        Verified::Refused {
            sha,
            cause: Refusal::Moved,
        } => {
            let moved = watched.is_some_and(|(trunk, replayed_onto)| {
                let mut poll = crate::main_watch::Poll::default();
                let answer = crate::main_watch::read(fixture, trunk, poll.etag());
                let _pace = poll.absorb(answer.as_ref(), trunk.interval);
                poll.moved(replayed_onto).is_some()
            });
            Verified::Refused {
                sha,
                cause: if moved { Refusal::Moved } else { Refusal::Tree },
            }
        }
        other => other,
    }
}

/// A task's progress as the self-stall arm has watched it (CLOUD-2369).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Still {
    /// The progress token last read ([`Stall::progress`]).
    token: String,
    /// Beats it has stood still since it last moved.
    beats: u32,
    /// Whether it has moved at all while watched.
    reported: bool,
}

/// One beat's reading of a task's progress folded into its run.
///
/// A missing reading is no evidence either way ([`crate::lease::progress_of`]'s
/// own reading), so it leaves the run as it was: it counts no beat, and it does
/// not erase that the gate has reported.
#[must_use]
pub fn still(run: Option<Still>, seen: Option<String>) -> Option<Still> {
    let Some(seen) = seen else {
        return run;
    };
    Some(match run {
        Some(run) if run.token == seen => Still {
            beats: run.beats.saturating_add(1),
            ..run
        },
        moved => Still {
            token: seen,
            beats: 0,
            reported: moved.is_some(),
        },
    })
}

/// Whether a [`still`] run has stood still for `beats` beats.
///
/// A COUNT, NEVER A DEADLINE. Any advance restarts the run, so a verify that
/// keeps starting steps never trips it however long it runs, and `0` beats is a
/// bound that never fires.
///
/// ONLY ONCE THE STAMP HAS MOVED WHILE WATCHED (review of #1203). A gate that
/// reports no step under the task leaves the stamp as it found it however long
/// it runs, so a still stamp is evidence of a stall only from a gate that has
/// shown it reports at all.
#[must_use]
pub const fn stalled(run: Option<&Still>, beats: u32) -> bool {
    beats > 0 && matches!(run, Some(run) if run.reported && run.beats >= beats)
}

/// What a landing does at entry with the forge state a lap that never returned
/// may have left (CLOUD-2371).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reconcile {
    /// Nothing to undo, or nothing this clone can prove is its own to undo.
    Leave,
    /// This branch's own superseded push is ready with runs spending: cancel
    /// that head's runs and re-draft the pull request.
    AbandonAndRedraft {
        /// The superseded head whose runs are cancelled.
        stale: String,
    },
}

/// Whether the trunk already holds `head` at a landing's entry (CLOUD-2904 R7
/// (b)): a lap killed after the fast-forward and before the landing was
/// recorded left exactly this, and the next start records it rather than
/// lapping a branch that has landed. A trunk nobody could read (`None`) is
/// could-not-look, never a landing.
#[must_use]
pub fn landed_at_entry(trunk: Option<&str>, head: &str) -> bool {
    trunk.is_some_and(|trunk| trunk == head)
}

/// Reconcile a ready pull request left by a killed lap, from observation alone
/// (CLOUD-2371).
///
/// `pr` is this branch's open pull request as `(ready, head)`; `superseded` is
/// whether that head is a strict ancestor of `local_head`. Crash-only puts this
/// at the next run's entry: `unwind_lap` runs only where a lap RETURNS, and a
/// SIGKILL, a background `deadline` stop or a reclaimed container never does.
///
/// - No pull request, or a draft: nothing is spending. `Leave`.
/// - Ready on the head this run holds: the running matrix grades what this run
///   pushes, so it is adopted. `Leave`.
/// - Ready on a head that is not an ancestor and this clone's branch never
///   held: somebody else's push or a diverged branch, and could-not-tell is
///   never a cancel. `Leave`.
/// - Ready on a strict ancestor: this branch's own superseded push, whose runs
///   grade a tree it will never land. `AbandonAndRedraft`.
/// - Ready on a head this clone's branch once held and has since `replaced`
///   (a rebase or replay after the ready, CLOUD-2904 R7 (a)): its runs grade a
///   tree nobody will land, and leaving them to the workflow's
///   `cancel-in-progress` pays for a matrix until the next push. Same answer.
#[must_use]
pub fn entry_reconcile(
    pr: Option<(bool, &str)>,
    local_head: &str,
    superseded: bool,
    replaced: bool,
) -> Reconcile {
    match pr {
        Some((true, head)) if head != local_head && (superseded || replaced) => {
            Reconcile::AbandonAndRedraft {
                stale: head.to_owned(),
            }
        }
        _ => Reconcile::Leave,
    }
}

/// The self-stall arm's terms (CLOUD-2369): whose registry stamps to read, how
/// often, and how many still beats end the gate.
#[derive(Debug, Clone)]
pub struct Stall {
    /// The clone's git directory, where the registry lives.
    pub git_dir: std::path::PathBuf,
    /// The registered task whose progress the gate's steps announce under.
    pub pid: u32,
    /// The pause between readings: the lease's beat.
    pub beat: std::time::Duration,
    /// How often the red slot is read, on its own cadence rather than the
    /// beat's (CLOUD-2253 C12): [`RED_EVERY`] in production. A field, so a case
    /// drives the cadence as data rather than waiting out a real second
    /// (CLOUD-2904).
    pub red_every: std::time::Duration,
    /// How many beats with no advance stall the gate.
    pub beats: u32,
    /// The task's progress as one comparable token, or `None` where there is
    /// no record to read. Supplied by the caller, which owns the registry's
    /// layout; it carries the phase NAME beside the stamp, because a stamp is
    /// whole seconds and a step can start within the second the lap entered
    /// verify.
    pub progress: fn(&std::path::Path, u32) -> Option<String>,
    /// The gate step answered from a failure receipt under the task, if any
    /// (CLOUD-2253): read each beat, it cancels the gate at once.
    pub red: fn(&std::path::Path, u32) -> Option<String>,
    /// The disk floor (CLOUD-3018): the volume's free MiB, read with the red
    /// slot, and the floor below which the gate is stopped. `None` reads no
    /// disk.
    pub disk: Option<DiskFloor>,
}

/// A floor the gate is stopped under, before the volume fills (CLOUD-3018).
///
/// A LAP THAT FILLS ITS DISK DIES WITH NO VERDICT: measured, a lap started with
/// 15 GB free, the collector freed less each pass as the lap's own live build
/// grew, and the lap died at `No space left on device`, exit 3. Below this
/// floor the gate is cancelled and the lap answers a refusal naming the disk.
#[derive(Debug, Clone)]
pub struct DiskFloor {
    /// The floor, in MiB.
    pub floor_mb: u64,
    /// The volume's free MiB at the clone's git directory, read under the
    /// run's environment (a stated reading wins), or `None` unread.
    pub free_mb: fn(&batten_ambient::host::HostEnv, &std::path::Path) -> Option<u64>,
    /// The environment the run that armed this floor states (CLOUD-2904 AU30).
    pub host_env: batten_ambient::host::HostEnv,
}

/// Which arm of a raced gate answered. The gate's `Result` travels whole so a
/// boundary failure stays a boundary failure rather than becoming a refusal.
enum Raced {
    Gate(Result<Verified>),
    Moved(String),
    Stalled(u32),
    /// A gate step answered from its failure receipt (CLOUD-2253).
    Red(String),
    /// The volume fell below the disk floor: its free MiB and the floor
    /// (CLOUD-3018).
    Disk(u64, u64),
}

/// Where the racing arms (watcher and stall) report, bundled so their
/// signatures stay readable.
#[derive(Clone)]
struct Arms<'a> {
    /// Who won the race.
    raced: std::sync::mpsc::Sender<Raced>,
    /// Whether a cancel actually stopped the gate.
    cancelled: std::sync::mpsc::Sender<bool>,
    /// The flag both arms read; the gate's completion sets it.
    stop: &'a std::sync::atomic::AtomicBool,
    /// Rung beside the flag, so an arm's pause ends the moment the race is
    /// decided rather than at its next look at the flag.
    bell: &'a Bell,
}

/// The race's stop, rung once: every arm's pause ends the moment it rings
/// (CLOUD-3126), from whichever thread rings it.
///
/// A WAKER LIST, NEVER A POLL (CLOUD-3135): an arm's pause is a future racing
/// the clock against [`Bell::rung`], and a ring wakes every one parked on it,
/// so the race ends when the gate answers rather than at an arm's next look.
#[derive(Default)]
struct Bell(std::sync::Mutex<(bool, Vec<std::task::Waker>)>);

impl Bell {
    /// Ready once this bell has rung; pending, and woken by the ring, before.
    fn rung(&self) -> impl std::future::Future<Output = ()> + '_ {
        std::future::poll_fn(move |cx| {
            let Ok(mut held) = self.0.lock() else {
                return std::task::Poll::Ready(());
            };
            if held.0 {
                return std::task::Poll::Ready(());
            }
            held.1.push(cx.waker().clone());
            std::task::Poll::Pending
        })
    }

    /// Ring: every pause ends, now and from here on.
    fn ring(&self) {
        if let Ok(mut held) = self.0.lock() {
            held.0 = true;
            for waker in held.1.drain(..) {
                waker.wake();
            }
        }
    }
}

/// Wait `seconds`, ending at once when `bell` rings or has rung. A non-finite
/// or non-positive wait returns at once, as `pause_until`'s does.
async fn pause_on(bell: &Bell, seconds: f64) {
    if !(seconds.is_finite() && seconds > 0.0) {
        return;
    }
    let _ = batten_ambient::clock::within(std::time::Duration::from_secs_f64(seconds), bell.rung())
        .await;
}

/// A future an arm's seam answers with, borrowing what the race lends it.
type Pending<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + 'a>>;

/// The watcher arm's read of the trunk ref, as a future the race polls.
type TrunkRead<'a> = dyn Fn(&crate::main_watch::Config, Option<&str>) -> Pending<'a, Option<crate::rest::Answer>>
    + 'a;

/// The watcher arm's read, its clock and its pause: the forge, the time since
/// the gate started and the crate's one sanctioned delay in production.
///
/// **HANDED IN SO A CASE CAN COUNT WHAT A RUN ONLY SPENDS** (CLOUD-2509). The
/// arm's whole effect was when it asked and how long it paused, which no case
/// could observe without asserting elapsed time — the thing the clock census
/// refuses.
struct Watcher<'a> {
    /// One conditional read of the trunk ref.
    read: &'a TrunkRead<'a>,
    /// The time since the gate started.
    elapsed: &'a dyn Fn() -> std::time::Duration,
    /// The wait before the next read, ended when the race is decided.
    pause: &'a dyn Fn(f64) -> Pending<'a, ()>,
    /// The branch's newer pushed tip, once one replaced the tip this lap
    /// started from (plan G3): the lap stops and the loop laps the new head.
    branch_moved: &'a dyn Fn() -> Option<String>,
    /// Whether the branch tip is polled at all: a lap with no tip to compare
    /// against keeps the arm's old exit when no trunk is watched.
    watch_branch: bool,
}

/// How often the watcher looks for a newer pushed branch tip, in seconds: a
/// local ref read, so it costs nothing to ask.
const BRANCH_POLL_SECS: f64 = 30.0;

/// The tip a lap starts from, which a newer pushed tip replaces.
///
/// A CLONE THAT NEVER FETCHED THE BRANCH HAS NO TRACKING REF until its first
/// push creates one (8 Dec: a restarted container's lap read `None`, so the
/// watcher returned at once and a push mid-lap never ended it). The checkout's
/// own head is then the tip it laps.
///
/// THE COMMIT THE LAP VERIFIES COMES FIRST (8 Dec): read from the tracking ref
/// when the arm starts, a push landing between the lap tree's checkout and the
/// arm became the start tip, so a lap on the older commit never ended. The lap
/// tree's own `HEAD` is that commit; the tracking ref answers only where it
/// cannot be read.
/// Whether the branch's tracking tip `tip` moved past the lap's `start`: a
/// different commit the lap's commit does not contain (`contained` false). A
/// tip behind an unpushed `start` is not a move.
fn moved_past(start: &str, tip: &str, contained: bool) -> bool {
    start != tip && !contained
}

fn lap_start_tip(
    cache: &crate::config::ParseCache,
    lap: &Path,
    owner: &Path,
    tracking: &str,
) -> Option<String> {
    crate::git::resolve_ref(&cache.env(), lap, "HEAD")
        .ok()
        .flatten()
        .or_else(|| {
            crate::git::resolve_ref(&cache.env(), owner, tracking)
                .ok()
                .flatten()
        })
}

/// The watcher arm of [`verify_raced`]: the trunk, on the server's interval.
///
/// Lifted out whole for `clippy::too_many_lines`, the remedy `lib.rs` takes for
/// the same lint — it is one nameable step, the arm that is not the gate.
async fn watch_arm(
    root: &Path,
    watched: Option<&(&crate::main_watch::Config, String)>,
    seam: &Watcher<'_>,
    arms: &Arms<'_>,
) {
    let mut poll = crate::main_watch::Poll::default();
    // ONE LOOP, ONE PAUSE: the trunk keeps its own deadline — the server's
    // interval — served by the crate's one sanctioned delay.
    let mut next_poll = std::time::Duration::ZERO;
    while !arms.stop.load(std::sync::atomic::Ordering::Relaxed) {
        // A NEWER PUSHED HEAD ENDS THIS LAP (plan G3): its finished stages are
        // published, so the next lap on the new head reuses them.
        if let Some(tip) = (seam.branch_moved)() {
            win(root, arms, Raced::Moved(tip));
            return;
        }
        let mut pause = if seam.watch_branch {
            BRANCH_POLL_SECS
        } else {
            f64::INFINITY
        };
        if let Some((trunk, replayed_onto)) = watched {
            if (seam.elapsed)() >= next_poll {
                let answer = (seam.read)(trunk, poll.etag()).await;
                let interval = poll.absorb(answer.as_ref(), trunk.interval);
                if let Some(base) = poll.moved(replayed_onto) {
                    // THE KILL IS THE POINT. Without it this arm wins the race
                    // and the gate keeps running to completion anyway, which is
                    // the state `stale` already reaches more cheaply.
                    //
                    // THE ANSWER IS RECORDED RATHER THAN DISCARDED, and the
                    // distinction it draws is the one worth having: `false` means
                    // there was no group to signal, so this arm won the race and
                    // reclaimed nothing — the gate is still running and will
                    // finish into a channel nobody reads. That is exactly the
                    // pre-CLOUD-423 behaviour, and a lap that silently fell back
                    // to it would report this half as working.
                    win(root, arms, Raced::Moved(base.to_owned()));
                    return;
                }
                let interval = if interval.is_finite() {
                    interval.max(0.0)
                } else {
                    0.0
                };
                next_poll = (seam.elapsed)() + std::time::Duration::from_secs_f64(interval);
            }
            pause = pause.min(next_poll.saturating_sub((seam.elapsed)()).as_secs_f64());
        }
        if !pause.is_finite() {
            return;
        }
        (seam.pause)(pause).await;
    }
}

/// How often a trunk read in flight looks at the race's stop flag: the slice
/// `pr_watch::pause_until` checks its own stop flag at.
#[cfg(test)]
const READ_STOP_SECS: f64 = 1.0 / 128.0;

/// One read of trunk's ref from the run's forge: `main_watch::read`, or a
/// case's stand-in for it.
type ForgeTrunkRead = dyn Fn(
        &crate::rest::Fixture,
        &crate::main_watch::Config,
        Option<&str>,
    ) -> Option<crate::rest::Answer>
    + Sync;

/// `read` over `trunk` on the runtime's blocking pool, abandoned once `bell`
/// rings (9 Dec, crash-only; CLOUD-3135): the arm's own read, a task racing the
/// ring, so a decided race never waits on the forge. The run's forge value
/// goes with the read to the pool (CLOUD-3126, AU19).
async fn read_until_rung(
    (trunk, etag): (crate::main_watch::Config, Option<String>),
    (bell, fixture): (&Bell, crate::rest::Fixture),
    read: &'static ForgeTrunkRead,
) -> Option<crate::rest::Answer> {
    let mut reading = std::pin::pin!(compio::runtime::spawn_blocking(move || {
        read(&fixture, &trunk, etag.as_deref())
    }));
    let mut rung = std::pin::pin!(bell.rung());
    std::future::poll_fn(|cx| {
        use std::future::Future as _;
        if let std::task::Poll::Ready(read) = reading.as_mut().poll(cx) {
            return std::task::Poll::Ready(read.ok().flatten());
        }
        rung.as_mut().poll(cx).map(|()| None)
    })
    .await
}

/// `read` over `trunk`, abandoned once `stop` is set (9 Dec, crash-only).
///
/// A DECIDED RACE NEVER WAITS ON THE FORGE: `verify_raced`'s scope joins every
/// arm, and a trunk read in flight is bounded only by the fetch's one-minute
/// total, so a gate that had answered held its lap for up to a minute per lap,
/// and a fixture with no forge never finished (`a_lap_over_a_dirty_checkout_
/// runs_and_keeps_the_edit`, backtraced at `land.rs:3465`). The read runs on
/// the runtime's blocking pool; an abandoned one ends at its own bound, its
/// answer unread. `None`, a read that could not look, when the race ended
/// first or no runtime could be built.
#[cfg(test)]
fn read_until_stopped(
    (fixture, trunk): (&crate::rest::Fixture, &crate::main_watch::Config),
    etag: Option<&str>,
    stop: &std::sync::atomic::AtomicBool,
    read: &'static ForgeTrunkRead,
) -> Option<crate::rest::Answer> {
    let (trunk, etag) = (trunk.clone(), etag.map(str::to_owned));
    // THE RUN'S FORGE GOES WITH THE READ AS A VALUE (CLOUD-3126, AU19): the
    // read runs on the runtime's pool, which no per-thread scope reached.
    let fixture = fixture.clone();
    let runtime = batten_ambient::runtime::shared().ok()?;
    // THE READ IS THE RUNTIME POOL'S, ITS WAIT A TASK (CLOUD-3135), never a
    // thread of its own: the answer ends the wait the moment it lands, and the
    // stop flag is read at its cadence. An abandoned read ends at its own
    // bound on the pool, its answer unread.
    runtime.block_on(async move {
        let mut reading = std::pin::pin!(compio::runtime::spawn_blocking(move || {
            read(&fixture, &trunk, etag.as_deref())
        }));
        loop {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            let slice = std::time::Duration::from_secs_f64(READ_STOP_SECS);
            if let Some(done) = batten_ambient::clock::within(slice, reading.as_mut()).await {
                return done.ok().flatten();
            }
        }
    })
}

/// An arm winning the race: claim it, name the winner, then cancel the gate's
/// group and report whether the cancel reclaimed it.
///
/// CLAIMED BY SWAP, so of two arms reaching here in one beat, or an arm and a
/// gate that just finished, exactly one wins. NAMED BEFORE THE CANCEL, so the
/// gate the cancel kills cannot answer first with a killed run read as a
/// verdict; the cancel's own answer is read after the scope joins every arm.
///
/// `let _` on the cancel's send rather than `drop`: its result is `Copy`, so
/// dropping it does nothing. A receiver gone before either send lands is the
/// race resolving without this arm, which the verdict already handles.
fn win(root: &Path, arms: &Arms<'_>, raced: Raced) {
    let already = arms.stop.swap(true, std::sync::atomic::Ordering::Relaxed);
    arms.bell.ring();
    if already {
        return;
    }
    drop(arms.raced.send(raced));
    let reclaimed = crate::exec::cancel_owned_group(root);
    let _ = arms.cancelled.send(reclaimed);
}

/// The self-stall arm of [`verify_raced`] (CLOUD-2369): the task's progress,
/// read once a beat from `seed` (the reading before the gate started), and the
/// gate cancelled once [`stalled`] says it stood still for `beats` beats.
///
/// Counted over the beats THIS gate saw, never [`crate::lease::bail`]'s age of
/// the stamp: a stamp already old when the gate starts is the previous step's,
/// not evidence this one is wedged. The pause is the crate's one sanctioned
/// delay, bounded by the gate through `stop`, so this arm never outlives the
/// gate it watches.
async fn stall_arm(root: &Path, stall: &Stall, seed: Option<Still>, arms: &Arms<'_>) {
    let mut run = seed;
    // THE RED SLOT HAS ITS OWN CADENCE (CLOUD-2253 C12). It was read once a
    // beat, so a red step stopped the gate up to a whole beat — 30 s by
    // default — after it was filed. It is a file read, so it is read every
    // `RED_EVERY`, and the stall's progress keeps the beat: one progress
    // reading per `ticks` red readings.
    let tick = stall.beat.min(stall.red_every);
    let ticks = ticks_per_beat(stall.beat, tick);
    let mut tick_of_beat = 0_u32;
    while !arms.stop.load(std::sync::atomic::Ordering::Relaxed) {
        // A KNOWN-RED STEP ENDS THE GATE AT ONCE (CLOUD-2253): its siblings'
        // minutes would only say red again, so the lap does not wait for them.
        if let Some(step) = (stall.red)(&stall.git_dir, stall.pid) {
            win(root, arms, Raced::Red(step));
            return;
        }
        // BELOW THE DISK FLOOR THE GATE STOPS WITH A VERDICT (CLOUD-3018),
        // rather than writing on until the volume is full and the lap dies
        // with none.
        if let Some(floor) = &stall.disk
            && let Some(free) = below_floor(
                (floor.free_mb)(&floor.host_env, &stall.git_dir),
                floor.floor_mb,
            )
        {
            win(root, arms, Raced::Disk(free, floor.floor_mb));
            return;
        }
        if tick_of_beat == 0 {
            run = still(run, (stall.progress)(&stall.git_dir, stall.pid));
            if stalled(run.as_ref(), stall.beats) {
                win(root, arms, Raced::Stalled(stall.beats));
                return;
            }
        }
        tick_of_beat = next_tick(tick_of_beat, ticks);
        pause_on(arms.bell, tick.as_secs_f64()).await;
    }
}

/// The free MiB a reading `free` stands at when it is below `floor`, or `None`
/// at or above it, or unread (CLOUD-3018).
const fn below_floor(free: Option<u64>, floor: u64) -> Option<u64> {
    match free {
        Some(free) if free < floor => Some(free),
        _ => None,
    }
}

/// The refusal a lap stopped under the disk floor answers (CLOUD-3018): the
/// environment, with the two numbers.
fn disk_refusal(free: u64, floor: u64) -> Refusal {
    Refusal::Environment {
        remedy: format!(
            "the volume fell to {free} MiB free, under the {floor} MiB floor, with the collector unable to free more, so the lap was stopped before the disk filled: this is the environment rather than your branch; free space outside the declared [prune] roots and run it again"
        ),
    }
}

/// The red slot's cadence: a file read, so cheap enough to ask each second
/// (CLOUD-2253 C12). What [`Stall::red_every`] is unless a caller says
/// otherwise.
pub const RED_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// The tick after `at` in a beat of `ticks`, wrapping to `0` where the next
/// beat starts: the stall's progress is read on tick `0` alone, so once a beat
/// and never once a red reading (CLOUD-2253 C12).
const fn next_tick(at: u32, ticks: u32) -> u32 {
    (at + 1) % ticks
}

/// How many `tick`s make one `beat`, never fewer than one, so the stall's
/// progress is still read once a beat whatever the red cadence is.
fn ticks_per_beat(beat: std::time::Duration, tick: std::time::Duration) -> u32 {
    if tick.is_zero() {
        return 1;
    }
    u32::try_from(beat.as_millis() / tick.as_millis().max(1))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Has the base moved since this lap replayed onto it?
///
/// # Why this exists between the gate and the push
///
/// A gate runs for minutes, and on a busy trunk that is long enough for the base
/// this lap replayed onto to move. The lap then pushes a head that can no longer
/// fast-forward, CI grades it, and the whole matrix is spent learning what one
/// ref read already knew. The predecessor measured the steady state at ~45% of
/// laps paying a full gate to discover trunk had moved (CLOUD-423), and answered
/// it by RACING the gate against a watcher so the gate could be aborted early.
///
/// **This is the cheaper half of that, and the difference is stated rather than
/// absorbed.** It does not abort the gate — the gate runs to completion and its
/// result is then discarded if the base moved. So the gate's minutes are still
/// spent where the predecessor could reclaim them; what is saved is the CI matrix
/// and the fast-forward round trip behind it, which is the metered half. Aborting
/// early needs a poller that can be stopped mid-wait; [`wait_reading`] now has that shape
/// (a scoped pair over a stop flag), and applying it to the GATE is a different
/// problem — the gate is a spawn, not a poll — so CLOUD-423's other half stays
/// open rather than being claimed here.
///
/// # ONE ASK, THROUGH THE CONDITIONAL ENDPOINT
///
/// This is [`crate::main_watch`]'s poll asked exactly once, not ref discovery. A
/// single unconditional ref advertisement is affordable in isolation — that is
/// what made an earlier revision of this function look fine — but it is the same
/// question [`wait_reading`] asks in a loop, and answering one question two ways is how
/// the two readings drift. The first ask carries no validator and costs a full
/// body; every later lap's does, because the [`crate::main_watch::Poll`] is the
/// lap's.
///
/// # It fails OPEN, unlike every gate in this module
///
/// A read that did not answer is not evidence the base moved, and this is an
/// ECONOMY rather than a gate: refusing to push because the forge hiccuped would
/// stop a landing to save a matrix, which is the wrong trade in the wrong
/// direction. `None` therefore means "carry on" for both *unmoved* and *could not
/// look*, and the two are deliberately one reading here.
/// **THE POLL IS THE CALLER'S, AND IT HAS TO BE.** The paragraph above says
/// *"every later lap's [ask] does [carry a validator], because the
/// `main_watch::Poll` is the lap's"* — and this function used to build a fresh
/// one on every call and pass `None`, so the validator was discarded between
/// laps and every probe was unconditional. The prose described the design and
/// the code did not implement it. A `&mut` parameter is what makes the sentence
/// true rather than aspirational: the driver holds one poll across the whole
/// landing, so lap 2 onward send `If-None-Match` and a quiet trunk answers `304`
/// at no rate-limit cost, which is the entire reason the interval is affordable.
#[must_use]
pub fn stale(
    cache: &crate::config::ParseCache,
    fixture: &crate::rest::Fixture,
    root: &Path,
    poll: &mut crate::main_watch::Poll,
    trunk: &crate::main_watch::Config,
    reference: &str,
) -> Option<String> {
    let tracking = crate::lease::tracking_ref(&cache.env(), reference);
    // The base this lap actually replayed onto, read from the ref `advance` set
    // rather than passed down through five signatures. Local, so it costs nothing
    // and cannot itself fail to reach anybody.
    let replayed_onto = crate::git::resolve_ref(&cache.env(), root, &tracking).ok()??;
    let answer = crate::main_watch::read(fixture, trunk, poll.etag());
    let _pace = poll.absorb(answer.as_ref(), trunk.interval);
    poll.moved(&replayed_onto).map(ToOwned::to_owned)
}

/// What the lap does once a step has answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Progress {
    /// Carry on to the next step of this lap.
    Proceed,
    /// Lap again. The base moved, or the answer is not in yet.
    Lap,
    /// Stop, carrying the step's own code. A human owns this one.
    Stop,
    /// The head is on the landing target.
    Landed,
}

/// What an unconfirmed landing owes the next stop, carried in the branch's lap
/// record (CLOUD-2996).
///
/// **ON DISK, NEVER IN MEMORY**: the lap that could not confirm its landing
/// laps on, and a kill between the two laps would otherwise lose the ready
/// pull request and the live runs it still owes. The line is
/// `carry <sha> <verdict> <steps,...>`; a later `carry-spent <sha>` closes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carry {
    /// The head the carrying lap left, which a carried `CancelRuns` cancels.
    pub sha: String,
    /// The verdict that lap's wait saw — the guard for a carried `CancelRuns`.
    pub verdict: Option<TapVerdict>,
    /// The stop it owes, in order.
    pub steps: Vec<Step>,
}

const CARRY: &str = "carry";
const CARRY_SPENT: &str = "carry-spent";

impl Carry {
    /// The record line for this carry.
    #[must_use]
    pub fn line(&self) -> String {
        let steps: Vec<&str> = self.steps.iter().map(|step| step.as_str()).collect();
        format!(
            "{CARRY} {} {} {}",
            self.sha,
            self.verdict.map_or("-", TapVerdict::token),
            if steps.is_empty() {
                String::from("-")
            } else {
                steps.join(",")
            }
        )
    }

    /// The line that marks this carry spent.
    #[must_use]
    pub fn spent_line(&self) -> String {
        format!("{CARRY_SPENT} {}", self.sha)
    }
}

/// The carries still open in `lines`, oldest first: each `carry` line no later
/// `carry-spent` for its sha follows. A malformed line is skipped.
#[must_use]
pub fn open_carries(lines: &[String]) -> Vec<Carry> {
    let mut open: Vec<Carry> = Vec::new();
    for line in lines {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some(CARRY), Some(sha)) => {
                let (Some(verdict), Some(steps)) = (words.next(), words.next()) else {
                    continue;
                };
                let steps: Option<Vec<Step>> = if steps == "-" {
                    Some(Vec::new())
                } else {
                    steps.split(',').map(Step::stop_only_from).collect()
                };
                let Some(steps) = steps else {
                    continue;
                };
                open.push(Carry {
                    sha: sha.to_owned(),
                    verdict: TapVerdict::from_token(verdict),
                    steps,
                });
            }
            (Some(CARRY_SPENT), Some(sha)) => open.retain(|carry| carry.sha != sha),
            _ => {}
        }
    }
    open
}

/// The carries still open on this branch's lap record.
#[must_use]
pub fn carries(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    branch: &str,
) -> Vec<Carry> {
    open_carries(&branch_lap_lines(env, files, root, branch))
}

/// What a stop does with the carries it finds, given the merge re-read
/// (CLOUD-2996 Q1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarryFate {
    /// The merge happened: mark every carry spent and run none of it.
    Retire,
    /// The forge says not merged: run the carried steps with this stop's own.
    Run,
    /// Nobody could say: run none of it and keep it carried. Lapping is the
    /// cheap direction, and cancelling on an unread answer may cancel trunk's
    /// own post-merge runs.
    Keep,
}

/// The fate of the open carries, from what the forge said about the merge.
#[must_use]
pub const fn carry_fate(merged: &crate::fast_forward::Merged) -> CarryFate {
    match merged {
        crate::fast_forward::Merged::Yes => CarryFate::Retire,
        crate::fast_forward::Merged::No => CarryFate::Run,
        crate::fast_forward::Merged::Unreadable(_) => CarryFate::Keep,
    }
}

/// One act a stop decided on, in the order it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopAct {
    /// Cancel the runs on this head.
    Cancel(String),
    /// The head is red: its other runs report, so none is cancelled.
    CancelSkippedRed,
    /// No CI reading was taken, so this head's runs are left alone.
    CancelSkippedUnread(String),
    /// Re-draft the pull request.
    Redraft,
    /// The tap stays open; prints nothing (`closes_the_tap` answered no).
    RedraftDeclined,
    /// Hand the landing lease back.
    HandBackLease,
}

impl StopAct {
    /// The line printed for an act that is decided rather than performed —
    /// `None` for one whose line depends on the forge's answer.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        match self {
            Self::CancelSkippedRed => Some(String::from(
                "land: cancel skipped — the head is red, so its other runs are not cancelled; a ready push to this branch would supersede them",
            )),
            Self::CancelSkippedUnread(sha) => Some(format!(
                "land: cancel skipped — no CI reading was taken, so {sha} stays ready and its runs are left alone"
            )),
            Self::Cancel(_) | Self::Redraft | Self::RedraftDeclined | Self::HandBackLease => None,
        }
    }
}

/// The facts a stop reads before it acts, gathered once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopFacts {
    /// This lap's verdict.
    pub seen: Option<TapVerdict>,
    /// This clone's head now, if it read.
    pub live_head: Option<String>,
    /// The tap as read live: lease held, draft state, this lap's verdict.
    pub tap: Tap,
}

/// Decide each act of a stop, in order (CLOUD-2996 Q2).
///
/// `own` is the last entered row's `on_stop`; `carried` the open carries this
/// stop runs (fate [`CarryFate::Run`]). A step in both runs once under THIS
/// lap's guard. A `CancelRuns` only a carry owes runs once per carry, against
/// the carried sha under the carried verdict. `Redraft` always reads this lap's
/// verdict and the live tap: a carried `Green` could never re-draft.
#[must_use]
pub fn stop_plan(own: &[Step], carried: &[Carry], facts: &StopFacts) -> Vec<StopAct> {
    let carried_steps: Vec<Step> = carried
        .iter()
        .flat_map(|carry| carry.steps.iter().copied())
        .collect();
    let mut acts = Vec::new();
    for step in crate::pipeline::merge_on_stop(&carried_steps, own) {
        match step {
            Step::CancelRuns if own.contains(&Step::CancelRuns) => {
                acts.push(cancel_act(facts.seen, facts.live_head.clone()));
            }
            Step::CancelRuns => {
                for carry in carried.iter().filter(|carry| carry.steps.contains(&step)) {
                    acts.push(cancel_act(carry.verdict, Some(carry.sha.clone())));
                }
            }
            Step::Redraft => acts.push(if closes_the_tap(&facts.tap) {
                StopAct::Redraft
            } else {
                StopAct::RedraftDeclined
            }),
            Step::HandBackLease => acts.push(StopAct::HandBackLease),
            _ => {}
        }
    }
    acts
}

fn cancel_act(verdict: Option<TapVerdict>, sha: Option<String>) -> StopAct {
    if abandons_the_runs(verdict) {
        return StopAct::Cancel(sha.unwrap_or_default());
    }
    if verdict == Some(TapVerdict::Unread) {
        StopAct::CancelSkippedUnread(sha.unwrap_or_default())
    } else {
        StopAct::CancelSkippedRed
    }
}

/// Whose base this lap's tree is sitting on when a step answers.
///
/// The one fact that decides whether a refused gate is a statement about THIS
/// branch (CLOUD-1306).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// The branch is replayed onto trunk itself. A gate's refusal is about this
    /// tree and nothing else.
    Own,
    /// The branch is replayed onto a lease holder's unlanded commits — "the main
    /// that is about to exist". A gate's refusal is about this tree **and** that
    /// borrowed base, and nothing in the exit code separates them.
    Borrowed,
}

impl Basis {
    /// The basis for a lap whose bet is or is not outstanding.
    ///
    /// One place that turns "is a bet live" into this reading, so a caller cannot
    /// spell the mapping backwards — which on this type would silently invert the
    /// whole cell it qualifies.
    #[must_use]
    pub const fn of(speculating: bool) -> Self {
        if speculating {
            Self::Borrowed
        } else {
            Self::Own
        }
    }
}

/// Did THIS clone just redden the metered matrix on a base of its own?
///
/// The predicate behind the poison cooldown (CLOUD-1797). It is the same cell
/// [`progress_of`] answers `Stop` for, narrowed by the basis, and each part of
/// it is load-bearing:
///
/// - **`Wait` and `Violation`** is the wait's OWN refusal. Keying on a red
///   reading alone would fire on a wait that succeeded while a stale red sat in
///   `seen` — the defect `progress_of`'s own comment records one cell below.
/// - **`Red`, never `Pending` or `None`.** A could-not-look is not a poisoning,
///   and a cooldown placed on a network blip holds a clone back over nothing.
/// - **`Own`, never `Borrowed`.** On a borrowed base the red may be the
///   speculated base's fault, so charging it here would let a neighbour's bad
///   tree evict an innocent agent — the asymmetry `charge_the_lap` already
///   refuses for the same reason.
///
/// Pure, and free-standing rather than a branch inside the lap, so the cell can
/// be decided in a test instead of only through a git resolution and a
/// filesystem write.
#[must_use]
pub const fn poisons_this_clone(
    step: Step,
    code: crate::exit::ExitCode,
    seen: Option<TapVerdict>,
    basis: Basis,
) -> bool {
    matches!(
        (step, code, seen, basis),
        (
            Step::Wait,
            crate::exit::ExitCode::Violation,
            Some(TapVerdict::Red),
            Basis::Own
        )
    )
}

/// [`progress_of`], with a verify whose gate was cancelled for stalling
/// stopping the landing first (CLOUD-2369): what the lap does next with one
/// step's whole answer.
///
/// `gate_stalled` is its own signal rather than a [`TapVerdict`]: `seen` is the
/// CI checks reading, latched across steps and read by the tap and the undo, and
/// a local gate that stalled is not a fact about any check. Only the verify
/// raises it; the same exit 3 without it is a reclaimed gate, which laps.
#[must_use]
pub const fn lap_progress(
    step: Step,
    code: crate::exit::ExitCode,
    gate_stalled: bool,
    seen: Option<TapVerdict>,
    basis: Basis,
) -> Progress {
    if gate_stalled {
        Progress::Stop
    } else {
        progress_of(step, code, seen, basis)
    }
}

/// What a lap does with `code` from `step`.
///
/// # This is the whole design, as one table
///
/// The split is **whether a rebase would clear the refusal**, and nothing else:
///
/// * A **conflict** and a **refused gate** stop. Both are decisions a human
///   owns, and lapping re-runs them against the same commits to reach the same
///   answer — paying a full gate each time. Lapping OFTEN is what keeps the
///   conflict small; lapping over one is what makes it pointless.
/// * A **raced push**, a **stale base**, an **unanswered wait**, and a
///   **refused or unreadable fast-forward** all lap. Every one means the base
///   moved or nobody has answered yet, and the next lap's replay is the remedy.
///
/// # Why a refused fast-forward laps rather than stopping
///
/// It looks like a verdict and is not. The bot refuses when the head stopped
/// being a direct descendant — which is a fact about the BASE having moved, so
/// it is staleness wearing a refusal's clothes. Reading it as a stop would halt
/// a branch whose only problem is that trunk advanced.
///
/// The mirror mistake is the one CLOUD-413 measured: every non-success
/// conclusion was narrated as "main moved" across 24 laps of one landing, and
/// that diagnosis was wrong twice over — 7 of 8 laps in one run reached green CI,
/// and several refusals were the rate limit rather than trunk. So the two
/// READINGS stay apart (only the staleness arm may assert trunk moved) while
/// their REMEDY is the same lap.
///
/// # A step's own usage or internal code is never the lap's
///
/// An unconfigured gate is a usage error about this clone, and a forge that
/// cannot be read is a could-not-look. Neither is a verdict about the branch, so
/// both stop carrying their own code rather than being laundered into a lap that
/// would ask the same unanswerable question again.
/// # Usage always stops, and could-not-look depends on the step
///
/// `Usage` is a misconfiguration of this clone — an unnamed gate, an unnamed
/// workflow — so every step stops on it. Lapping would ask the same
/// unanswerable question again, which is the CLOUD-235 hang with a tidier
/// cause.
///
/// `Internal` is could-not-look, and it means two different things depending on
/// who said it. From `replay`, `verify` or `push` it is a clone or a remote this
/// lap cannot read, and there is nothing to lap toward. From `wait` and
/// `fast-forward` it is the loop's ORDINARY state — nobody has answered yet —
/// so it laps, which is the whole reason exit `3` is a first-class outcome on
/// those two rather than an error.
/// The table, given the reading the exit code cannot carry.
///
/// # WHY THIS TAKES A SECOND ARGUMENT AND [`progress`] DOES NOT
///
/// The wait has two refusals and they are both a policy verdict, so both are
/// exit `2` — non-negotiable rule 5 is one table with no per-verb exception, and
/// inventing a code for one of them is exactly the exception it forbids. But a
/// base that moved LAPS (the next replay is the remedy) and a red required check
/// STOPS (no rebase clears a failing test). The code cannot tell them apart; the
/// reading can, and [`run wait`](wait) already took it.
///
/// So the discrimination lives here, in the one table, beside the row it
/// qualifies — rather than as an `if` in the driver, which is where the last
/// thing needing per-step room ended up and what the declared pipeline exists to
/// stop happening again.
#[must_use]
pub const fn progress_of(
    step: Step,
    code: crate::exit::ExitCode,
    seen: Option<TapVerdict>,
    basis: Basis,
) -> Progress {
    // THE REFUSAL, NOT THE STEP. Keying on `(Wait, Red)` alone reads a wait that
    // SUCCEEDED as a stop whenever a red reading is in hand — which the driver
    // can produce, since `seen` is whatever the last wait saw. The qualifier
    // reaches exactly one cell: the wait's own `2`.
    if let (Step::Wait, crate::exit::ExitCode::Violation, Some(TapVerdict::Red)) =
        (step, code, seen)
    {
        return Progress::Stop;
    }
    // AND THE CELL THE FLEET PAID FOR (CLOUD-497). `Step::Wait` at `Internal` is
    // `Progress::Lap` below, and it is right to be: an unanswered wait has learned
    // nothing, and the next lap is how it learns. A DEAD END IS THE SAME CODE AND
    // THE OPPOSITE FACT — the wait learned something conclusive, and lapping
    // re-asks a question that is closed. The two are told apart by `seen`, exactly
    // as red is told from stale one cell up; the exit code cannot do it, and a
    // fifth code for it would be the per-verb exception rule 5 forbids.
    //
    // ROUTED TO `Stop` RATHER THAN A FOURTH `Progress`, and that is the whole
    // reason to pick `Stop`: the lease release is not new code, it is
    // `Compensation::ReleaseLease` unwinding on the way out. A branch wedged here
    // held `refs/heads/batten-land-lock` against every other session, because the
    // lease's rolling TTL renews from a live process rather than from progress —
    // so the stop IS the release, and inventing a variant that did not unwind
    // would have fixed the poll and kept the fleet-scale half of the defect.
    if let (Step::Wait, crate::exit::ExitCode::Internal, Some(TapVerdict::DeadEnd)) =
        (step, code, seen)
    {
        return Progress::Stop;
    }
    // AND A FORGE FAULT STOPS, NAMED, where it used to lap (CLOUD-2253 A2). A
    // wait that took no reading because the forge answered nothing is not a
    // wait outcome another lap improves: the lap re-asks the same forge. Same
    // code, told apart by `seen`, as the dead end one cell up.
    if let (Step::Wait, crate::exit::ExitCode::Internal, Some(TapVerdict::Unread)) =
        (step, code, seen)
    {
        return Progress::Stop;
    }
    // A REFUSED GATE OVER A BORROWED BASE IS NOT YET THIS BRANCH'S ANSWER.
    //
    // `progress`'s stop cell reasons that "the replay and the gate both answer
    // about THIS tree, so a refusal from either is a decision no rebase clears".
    // That is exactly right when the branch sits on trunk and exactly wrong when
    // it does not: a speculative lap's tree is this branch's commits replayed
    // onto a holder's unlanded ones, so a red gate has two candidate causes and
    // the exit code distinguishes neither. Stopping attributes the failure to the
    // author on no evidence.
    //
    // The cost of getting it wrong is not one branch's. Under fast-forward
    // linearization the waiter's local prep is the free half of the pipeline, and
    // a stop here discards a prepared branch — so when the slot frees there is
    // nothing proven ready to take it, and the skew that speculation exists to
    // drive toward zero opens back up. It also burns the agent's remaining
    // tokens, which is the opposite of what this loop is for.
    //
    // **AND IT MADE THE POISONED-BASE MECHANISM INERT.** That path's own comment
    // says "the NEXT lap settles `Poisoned`", and behind this cell there was no
    // next lap — a mechanism whose every part existed and whose entry cell voided
    // it, which is the dead-gate class this module already shipped once at
    // `(Ready | Verify, Internal)`.
    //
    // LAPPING IS THE DISCRIMINATION, NOT AN EVASION. The next replay drops the
    // borrowed base, so the same gate runs again over this branch on trunk — and
    // a refusal THERE arrives with `Basis::Own` and stops, carrying the evidence
    // the first refusal lacked. That is one extra local gate run, which costs no
    // CI matrix at all, to avoid blaming an author for a neighbour's tree. It
    // cannot repeat: the lap it buys runs on this branch's own base, where a
    // refusal is `Basis::Own` and stops.
    if let (Step::Verify, crate::exit::ExitCode::Violation, Basis::Borrowed) = (step, code, basis) {
        return Progress::Lap;
    }
    progress(step, code)
}

#[must_use]
pub const fn progress(step: Step, code: crate::exit::ExitCode) -> Progress {
    use crate::exit::ExitCode::{Internal, Success, Usage, Violation};
    match (step, code) {
        // Five of the six steps answering cleanly only means the lap may go on;
        // the sixth is the one that ends it.
        (
            Step::Replay | Step::Verify | Step::Lease | Step::Ready | Step::Push | Step::Wait,
            Success,
        ) => Progress::Proceed,
        (Step::FastForward, Success) => Progress::Landed,

        // LAPS. A raced push is the first place the base can move under a lap
        // that had already replayed — receive-pack's CAS is what noticed, and the
        // next replay is what fixes it. A stale base and an unanswered wait are
        // the same lap for different reasons, and a refused fast-forward joins
        // them because the bot refuses on a head that stopped descending, which
        // is a fact about the base.
        // A LEASE ANOTHER BRANCH HOLDS IS A LAP, NEVER A STOP, and it is the
        // arm that makes the whole mechanism a queue rather than a race. The
        // holder is landing; this branch waits, replays onto whatever they land,
        // and asks again. Stopping instead would make every waiter a human
        // decision, and lapping is what lets the speculation path find a holder
        // to bet on at all.
        //
        // **A READY THAT COULD NOT LOOK JOINS THEM** (review of #848). `Ready`'s
        // two exit codes were one arm, so a single transient 403 or 5xx on the
        // pulls list — or on the draft-state read — ended the landing at exit `3`
        // where every sibling arm laps. The split is by exit code and the step's
        // own arms carry it: a refused body gate, a gate declared and unrunnable,
        // and a branch with no pull request are all `Violation` (the tree or the
        // forge state is wrong and no lap changes it), and `Internal` is reserved
        // for a forge read that did not answer.
        // AND THE GATE'S COULD-NOT-LOOK, WHICH IS "MAIN MOVED" AND NOTHING ELSE
        // (CLOUD-1586). `run_land_verify` codes `Refusal::Moved` `Internal` and
        // every other refusal — `Environment`, `Tree` — `Violation`, so this cell
        // is reached by exactly one cause and lapping it cannot swallow a real
        // failure. `verify` reserves exit 2 for that one verdict, whose own text
        // is "there is nothing here to fix".
        //
        // IT STOPPED, AND THREE COMMENTS SAID IT LAPPED. This cell read
        // `Progress::Stop` while `run_land_verify` asserted "`land` reads this as
        // lap, and the next replay is the whole remedy", `verify_raced`'s header
        // claimed the same, and `land.rs`'s own `Refusal::Moved` doc said "WHICH
        // LAPS RATHER THAN STOPPING". So the one self-healing refusal class was
        // the loop's hardest stop: exit 3 on lap 1, after printing that a replay
        // was coming. The whole reclaim path was unreachable behind it — a
        // mechanism whose every part existed and whose
        // entry cell voided it, which is the dead-gate class this repository
        // gates for elsewhere and shipped here.
        (Step::Push | Step::Lease, Violation)
        | (Step::Ready | Step::Verify, Internal)
        | (Step::Wait | Step::FastForward, Violation | Internal) => Progress::Lap,

        // STOPS. The replay and the gate both answer about THIS tree, so a
        // refusal from either is a decision no rebase clears. A push that could
        // not look reached a remote it cannot read, which is a clone problem
        // rather than a race. And `Usage` stops everywhere: a gate or a workflow
        // this clone never named is not a question another lap can answer.
        // The ready gates read the pull request's BODY, so a refusal is a
        // statement about what the author wrote — a deferral with no ticket, a
        // key the merge will not close. No rebase clears prose, which puts it
        // beside the replay and the gate rather than beside the push.
        // A LEASE THAT WILL NOT READ STOPS, where a lease another branch HOLDS
        // laps. The two are not the same answer: a holder is a queue this branch
        // joins, and an unreadable lease is a clone that cannot serialise at all.
        // Lapping on it would spend the whole budget re-asking a question the
        // environment cannot answer and then exit `3` anyway, which is the same
        // outcome later and less legibly — so it joins `Push`'s could-not-look
        // rather than `Wait`'s.
        // A READY REFUSAL IS THE AUTHOR'S, which is why it stays here while
        // `Ready`'s could-not-look moved to the lap above.
        // `Verify`'s VIOLATION stops and its could-not-look laps, which is the
        // split the arm above explains: a refused tree is a decision no rebase
        // clears, and a raced base is one a replay fixes.
        // STOP-ONLY STEPS ARE NEVER WALKED: `Pipeline::validate` refuses one in
        // `steps`, so no lap reaches these cells. Stop, should one ever be.
        (Step::Replay, Violation | Internal)
        | (Step::Verify | Step::Ready, Violation)
        | (Step::Push | Step::Lease, Internal)
        | (Step::CancelRuns | Step::Redraft | Step::HandBackLease, _)
        | (_, Usage) => Progress::Stop,
    }
}

/// The gate invocations a ready phase runs, decoded from one declared string.
///
/// `|`-separated argvs, each space-separated words. **Both the runner and the
/// task names are the CONSUMER's** — a task name inside `crates/batten` is
/// non-negotiable rule 1's plainest violation, and a compiled-in default would
/// be one with extra steps. The separator is `|` rather than `,` because an argv
/// contains spaces and a comma would make one argv per word.
///
/// Empty entries are dropped rather than becoming an empty argv: a trailing
/// separator is a typo, not a gate, and [`ready`] treats an unrunnable gate as a
/// refusal — so an empty argv would stop every lap on a stray character.
#[must_use]
pub fn body_gates(declared: &str) -> Vec<Vec<String>> {
    declared
        .split('|')
        .map(|entry| {
            entry
                .split_whitespace()
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|argv| !argv.is_empty())
        .collect()
}

/// What a ready phase decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readied {
    /// Every declared gate passed, or there was no body to judge.
    Clear,
    /// A gate refused, naming itself.
    Refused {
        /// The gate's own first word, which is the pointer a reader follows.
        gate: String,
        /// What the gate printed. Its own report, forwarded rather than
        /// summarised — the gate is the authority on its own finding.
        detail: String,
    },
    /// A declared gate could not be run at all.
    ///
    /// **A REFUSAL, NOT A PASS**, and that is the whole reason this variant is
    /// distinct from [`Readied::Clear`]. A declared gate that cannot run is the
    /// dead-gate class this engine exists to refuse, and the bash agreed by
    /// construction: `mise run <task>` for a task that does not exist exits
    /// non-zero, which was a stop.
    Unrunnable {
        /// The gate that would not run.
        gate: String,
    },
}

/// Run the declared body gates over `body`.
///
/// # An empty body is a PASS, and that is the predecessor's posture
///
/// The body is fetched from the forge, and a fetch that failed is not evidence
/// about what the author wrote: these gates are about what a body SAYS, and one
/// they never saw says nothing. The bash spelled it `[[ -n "$body" ]] && ! gate`
/// — the gate simply does not run. Reading a failed fetch as a refusal would
/// stop every lap on a network blip.
///
/// # An unrunnable gate is a REFUSAL
///
/// The opposite direction, and both are the predecessor's. `mise run <task>` for
/// a task that does not exist exits non-zero, so the bash stopped — and it is the
/// right way round: a gate that cannot run has not passed, and treating it as
/// clean is exactly how a retired or renamed gate goes silently dead.
#[must_use]
pub fn ready(
    cache: &crate::config::ParseCache,
    root: &Path,
    gates: &[Vec<String>],
    body: &str,
    published: &[(String, Option<String>)],
) -> Readied {
    if body.trim().is_empty() {
        return Readied::Clear;
    }
    for argv in gates {
        if argv.is_empty() {
            continue;
        }
        // THE WHOLE ARGV, NOT ITS FIRST WORD. `argv.first()` is the RUNNER —
        // `mise` for every gate this consumer declares — so every refusal named
        // the same program and none named the gate that refused. A pointer that
        // is identical across every possible finding is not a pointer (review of
        // #848).
        let gate = argv.join(" ");
        // `published` CARRIES THE BET (CLOUD-1770). A body gate that reads the
        // PR's commit range — `closing-key-check` does, through `claimed-keys` —
        // cannot otherwise tell a commit this branch authored from one the
        // speculation adopted, and counts the holder's keys as this branch's
        // stranded ones. CLOUD-748 fixed that for `claim-race-check` by
        // publishing the base into `verify`'s child; this is the same boundary
        // reaching the same reader through its other caller.
        let Some((code, output)) = crate::exec::piped_argv(
            cache,
            root,
            argv,
            body,
            crate::exec::Diagnostics::Keep,
            published,
        ) else {
            return Readied::Unrunnable { gate };
        };
        if code != 0 {
            return Readied::Refused {
                gate,
                detail: output.trim().to_owned(),
            };
        }
    }
    Readied::Clear
}

/// The prefix marking an entry gate whose verdict does not stop the landing.
///
/// One character on the gate's own first word, so the marker travels with the
/// gate it qualifies rather than in a second list somebody has to keep in step.
/// [`admits_the_landing`] carries the measurement it conserves.
pub const ADVISORY: char = '?';

/// What retiring a landed branch actually removed.
///
/// **COUNTS AND BOOLEANS, never a name or a path** (non-negotiable rule 4). The
/// caller already knows which branch it landed, and the receipt store's contents
/// are the findings a branch filed — the one thing this family may not echo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Retired {
    /// The branch is gone from the remote — deleted here, or already absent.
    pub remote: bool,
    /// This clone's remote-tracking ref for it is gone.
    pub tracking: bool,
    /// How many branch-keyed receipts were dropped.
    pub receipts: usize,
}

/// Retire a branch whose pull request has merged.
///
/// # This is only ever reached from the LANDED path, and that is the whole guard
///
/// `mise-tasks/land.sh` states it: *"ONLY here, never on a `die` path — an
/// abandoned branch is evidence and has to survive."* Trunk-based development is
/// explicit that a short-lived branch should not outlive its pull request
/// (CLOUD-349), and a name left behind is how one becomes long-lived; but a
/// branch that did NOT land is the record of why it did not.
///
/// # Every failure is silent, because the landing already succeeded
///
/// Reporting a cleanup failure as the landing's exit code would make a successful
/// landing look broken. So this returns what it managed rather than a `Result`,
/// and the caller prints the counts — which is also what makes the difference
/// between *deleted* and *could not* visible without it changing a verdict.
///
/// # The tracking ref goes too, and that half is not cosmetic
///
/// [`stale_tracking`]'s header carries the measurement: a stale
/// `origin/<branch>` left after a merge makes a later `--force-with-lease`
/// reject **permanently**, because the lease compares against a ref naming a
/// commit the remote deleted. Deleting the remote branch without pruning the
/// tracking ref manufactures exactly that state.
#[must_use]
pub fn retire_branch(
    cache: &crate::config::ParseCache,
    files: &dyn crate::fsio::files::Files,
    fixture: &crate::rest::Fixture,
    root: &Path,
    remote: &str,
    branch: &str,
) -> Retired {
    let reference = format!("refs/heads/{branch}");
    let remote_gone = matches!(
        crate::lease::delete_ref(fixture, remote, &reference),
        Ok(crate::lease::Outcome::Applied)
    );
    // `tracking_ref`, never a second spelling of it (review of #848). This file
    // derives the prefix through `tracking_prefix` so a consumer whose
    // `LAND_LOCK_REMOTE` is not `origin` gets the refs `advance` actually wrote;
    // this site was left on the literal, so the retirement either deleted
    // nothing and reported `Retired.tracking` false, or deleted a ref under
    // another remote entirely.
    let tracking = crate::lease::tracking_ref(&cache.env(), &reference);
    let tracking_gone = crate::gitwrite::delete_ref(&cache.env(), root, &tracking).is_ok();

    // THE SLUG IS THE STORE'S OWN SPELLING, not a second one. Every writer under
    // `.git/batten-receipts` keys a branch as `branch.replace('/', "-")`, so a
    // sweep spelling it differently would delete nothing and report a clean
    // count — the silent-empty-answer shape this repository refuses everywhere.
    // **AND THE CLAIM PARTITION, which the sweep did not carry** (review of
    // #848). `recorder::record_path` names a branch-keyed record
    // `{record}.{branch}.{claim}` whenever a claim receipt answers — and
    // `board-writes` is written through exactly that path — so on any CLAIMED
    // branch this unlinked `board-writes.<slug>`, got ENOENT, and reported
    // `receipts: 0` while the real record survived. The next branch reusing that
    // name is then judged against the previous one's filings, which is verbatim
    // the CLOUD-774 failure the constant's own doc says this sweep exists to
    // prevent.
    //
    // A PREFIX SWEEP rather than a second spelling of the claim: the sweep must
    // not need to know which claim was live when each record was written, and
    // asking would be a second authority over a name `record_path` already owns.
    let slug = branch.replace('/', "-");
    let store =
        crate::git::store_git_dir(&cache.env(), root).map(|dir| dir.join("batten-receipts"));
    let receipts = store.map_or(0, |dir| {
        let Ok(listing) = files.list(&dir) else {
            return 0;
        };
        listing
            .into_iter()
            .filter(|name| {
                BRANCH_KEYED_RECEIPTS.iter().any(|family| {
                    // `{family}.{slug}` exactly, or `{family}.{slug}.{claim}` —
                    // never `{family}.{slug}-2`, which is a DIFFERENT branch.
                    let stem = format!("{family}.{slug}");
                    *name == stem
                        || name
                            .strip_prefix(&stem)
                            .is_some_and(|rest| rest.starts_with('.'))
                })
            })
            .filter(|name| files.remove_file(&dir.join(name)).is_ok())
            .count()
    });
    // THE RED-HEAD RECORD IS KEYED ITS OWN WAY (`red_head_slug`, injective where
    // the shared slug is not), so it is cleared through its own spelling rather
    // than matched by the prefix sweep above.
    let receipts =
        receipts + usize::from(clear_red_head(&cache.env(), files, root, branch).unwrap_or(false));

    Retired {
        remote: remote_gone,
        tracking: tracking_gone,
        receipts,
    }
}

/// What an entry gate decided, before the lap spends anything.
///
/// A separate type from [`Readied`] rather than a reuse of it, because the two
/// answer about different subjects: `Readied` judges the pull request's BODY and
/// takes it on stdin, and this judges a precondition of the SESSION and takes the
/// pull request's number on argv. One type over both would have to carry a body
/// that half its callers do not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// Every declared gate passed, or none was declared.
    Clear,
    /// A gate refused, naming itself.
    Refused {
        /// The gate's own first word, which is the pointer a reader follows.
        gate: String,
        /// What the gate printed — its own report, forwarded rather than
        /// summarised, for [`Readied::Refused`]'s reason.
        detail: String,
    },
    /// A declared gate could not be run at all.
    ///
    /// **A REFUSAL, NOT A PASS**, for exactly [`Readied::Unrunnable`]'s reason: a
    /// declared gate that cannot run is the dead-gate class this engine exists to
    /// refuse, and an undeclared set is the only legitimate way to have none.
    Unrunnable {
        /// The gate that would not run.
        gate: String,
    },
}

/// Run the consumer's entry gates over this landing's pull request.
///
/// # What this is for, and why it is not an ordinary body gate
///
/// `mise-tasks/land.sh` opened with a pair of calls the lap could not proceed
/// past — a drop and then a check — over a precondition that is about the SESSION
/// rather than about the branch: this repository's contract forbids PR-webhook
/// babysitting, the harness arms a subscription on every pull request it opens
/// anyway, and the lander is the one place that runs at the moment it matters
/// (CLOUD-518, CLOUD-790). Nothing in the engine carried it, so the retirement
/// would have dropped a live gate on the floor (CLOUD-1471).
///
/// # The pull request's number is the engine's fact and the command is not
///
/// Each declared argv is run with the pull request number appended as its LAST
/// argument. That split is non-negotiable rule 1 as a mechanism: which task drops
/// a subscription is this consumer's vocabulary and is never compiled in, while
/// *which pull request this landing is about* is a fact the engine already
/// resolved and must not ask a consumer to spell a second time. A gate reading it
/// from its own environment would be a second authority over which pull request a
/// lap is landing, and the two could name different ones.
///
/// # It runs ONCE, before the first lap
///
/// The predecessor ran it before the singleton and the lease, so a refusal cost
/// nothing at all. Per lap it would re-ask a question whose answer cannot change
/// under a rebase, and each ask spends a process on the critical path.
///
/// **An UNDECLARED set is a pass**, on [`ready`]'s asymmetry: naming no entry
/// gates is a legitimate configuration, and naming one that cannot run is a dead
/// gate.
///
/// `published` reaches each gate's environment, as [`ready`]'s does: the lap's
/// engine as `BATTEN_BIN` (CLOUD-2924), so a gate spelling batten through the
/// consumer's runner does not rebuild-check it.
#[must_use]
pub fn admits_the_landing(
    cache: &crate::config::ParseCache,
    root: &Path,
    gates: &[Vec<String>],
    pr: &str,
    published: &[(String, Option<String>)],
) -> Admitted {
    for argv in gates {
        let Some(first) = argv.first() else {
            continue;
        };
        let advisory = first.starts_with(ADVISORY);
        let program = first.trim_start_matches(ADVISORY).to_owned();
        if program.is_empty() {
            continue;
        }
        let mut with_pr: Vec<String> = std::iter::once(program.clone())
            .chain(argv.iter().skip(1).cloned())
            .collect();
        // THE WHOLE ARGV, NOT ITS FIRST WORD, and this is the sibling of the same
        // fix in `ready` one function up. The first word is the RUNNER, so with
        // this consumer's declared pair every possible refusal reported `mise` —
        // a pointer identical across every finding, which is no pointer at all.
        // Built from `with_pr` BEFORE the number is appended, and from the
        // advisory-stripped program, so it reads as the command an operator would
        // run rather than as this engine's own spelling (review of #848).
        let gate = with_pr.join(" ");
        with_pr.push(pr.to_owned());
        let Some((code, output)) = crate::exec::piped_argv(
            cache,
            root,
            &with_pr,
            "",
            crate::exec::Diagnostics::Keep,
            published,
        ) else {
            // AN ADVISORY GATE THAT WILL NOT RUN IS NOT A REFUSAL EITHER, which
            // is the same reading one line down rather than a separate decision:
            // `|| true` swallowed an unrunnable command exactly as it swallowed a
            // refusing one, and a marker that covered only one of the two would
            // be a promotion the predecessor never made.
            if advisory {
                continue;
            }
            return Admitted::Unrunnable { gate };
        };
        if code != 0 && !advisory {
            return Admitted::Refused {
                gate,
                detail: output.trim().to_owned(),
            };
        }
    }
    Admitted::Clear
}

/// A lap's accounting.
///
/// # SPEND IS COUNTED, NEVER INFERRED FROM THE ATTEMPT COUNTER
///
/// [`Ledger::laps`] and [`Ledger::paid`] look interchangeable and are not, and
/// the difference was measured rather than reasoned. The inference — "every lap
/// that bought no CI is refunded, so the lap counter IS the spend" — fails in
/// both directions.
///
/// There are FIVE refund sites, not the three CLOUD-904 named: the two in the
/// lease wait, bot silence, an absorbed transient, and the admitted-successor
/// push. And they still miss the ordinary case: a lap where `main` moves while
/// the gate runs aborts before the ready, buys nothing, and is charged anyway.
///
/// Measured on PR #651 while landing the change that fixed it — two laps, both
/// lost to `main` moving under the gate, the ready never reached, ZERO check-runs
/// on the head — and the refusal announced "having spent 2 CI matrices". So
/// `laps` is an attempt counter and nothing more; `paid` is the spend,
/// incremented at the ONE site that buys one.
///
/// # Counts, never clocks
///
/// Every bound here is a count. `clippy.toml` bans the sleeps that would let one
/// become a deadline, and `tests/sleep_ban.rs` holds each `reason` to a named
/// bound — a wall clock would reintroduce the VM-reap gap
/// `mem:workflow/landing-loop` records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ledger {
    /// CI matrices actually bought.
    pub paid: u32,
    /// Whether the ready this lap fired has not yet been waited on.
    ///
    /// Taken, not read, by [`Ledger::take_fresh_ready`], so it describes one
    /// wait: the one straight after the ready that bought the matrix.
    pub fresh_ready: bool,
}

impl Ledger {
    /// A matrix was bought. **The one site that increments this.**
    pub const fn bought_a_matrix(&mut self) {
        self.paid = self.paid.saturating_add(1);
        self.fresh_ready = true;
    }

    /// Whether the wait about to start follows a ready this lap fired, clearing
    /// it so a later wait on the same lap reads the forge as it stands.
    pub const fn take_fresh_ready(&mut self) -> bool {
        let fresh = self.fresh_ready;
        self.fresh_ready = false;
        fresh
    }

    #[must_use]
    pub const fn spent(&self) -> u32 {
        self.paid
    }
}

// ---------------------------------------------------------------------------
// CLOUD-900 / CLOUD-1338: abandoning the matrix a red check made worthless.
// ---------------------------------------------------------------------------

/// One run still spending on a head, as the pair the decision needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spending {
    /// The run id, for the cancel endpoint.
    pub id: String,
    /// The workflow file it came from — what the fan-in is recognised by.
    pub path: String,
}

/// What one abandon pass did. Counts, never a log line from a cancelled run.
///
/// **NO `Default`, DELIBERATELY** (CLOUD-2509): [`abandon`] reaches the forge and
/// no case can drive it, so a pass that answers "did nothing" in its place must
/// not type-check. [`Abandoned::NONE`] is that answer, spelled where it is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Abandoned {
    /// Runs this pass asked the forge to stop.
    pub cancelled: u32,
    /// Runs deliberately left alone.
    pub spared: u32,
    /// Cancellations the forge refused. Not a stop: those minutes bill out.
    pub refused: u32,
}

impl Abandoned {
    /// A pass that cancelled, spared and was refused nothing.
    pub const NONE: Self = Self {
        cancelled: 0,
        spared: 0,
        refused: 0,
    };
}

/// The fan-in's WORKFLOW PATH, which is not its check name.
///
/// **A NEWTYPE BECAUSE THE TWO SPELLINGS WERE INTERCHANGEABLE AND ONE OF THEM
/// WAS WRONG FOR THE WHOLE OF THIS BRANCH.** `CI_FANIN_CHECK` names a check and
/// belongs to [`crate::checks_green`]'s roster; `CI_FANIN_WORKFLOW` names the
/// path a run carries, which is what [`worthless`] compares against. Both are
/// `String`, so reading the wrong one type-checked, every suite in this crate was
/// green over it, and `spared` was silently always 0 — cancelling the fan-in's own
/// run, whose `cancelled` context is not an answer and wedges the branch.
///
/// The constructor is the whole mechanism: a caller reaching for the check name
/// has to write [`FanIn::from_workflow_path`] over it, which is a lie a reader
/// can see rather than an argument position that accepts anything. `ci-parity`'s
/// `job wire missing` binds on that constructor appearing on the same line as the
/// declaration read, so the module and the compiler hold the same join — the
/// module alone could not, because two independent line matches are satisfied by
/// an unrelated read plus a wrong argument (found in review of #848).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FanIn(String);

impl FanIn {
    /// The declared workflow PATH. Empty where the consumer declared nothing.
    #[must_use]
    pub fn from_workflow_path(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    /// Did the consumer declare one? An undeclared fan-in cancels NOTHING.
    #[must_use]
    pub fn declared(&self) -> bool {
        !self.0.is_empty()
    }

    /// Does this run carry the fan-in's own workflow?
    #[must_use]
    fn spares(&self, run: &Spending) -> bool {
        run.path == self.0
    }
}

/// Which runs on a head a red verdict makes worthless, sparing the fan-in's.
///
/// **THE FAN-IN'S RUN IS NEVER CANCELLED, and that is the whole safety
/// property.** `final` is the one context branch protection requires; it is
/// `always()` over a `needs:` assertion, so cancelling its run leaves that
/// context `cancelled` — which is not an answer, and buys a branch that can
/// never grade and never land. The predecessor states it at length and this
/// conserves it exactly.
///
/// Split from the forge calls so the decision is testable without a network,
/// which is the same split [`crate::lease::decide`] makes for the staleness
/// read.
#[must_use]
pub fn worthless(spending: &[Spending], fanin: &FanIn) -> (Vec<Spending>, u32) {
    let mut spared = 0;
    let doomed = spending
        .iter()
        .filter(|run| {
            if fanin.spares(run) {
                spared += 1;
                return false;
            }
            true
        })
        .cloned()
        .collect();
    (doomed, spared)
}

/// The runs still in flight on `sha`, read from the forge.
///
/// **`status != "completed"` is the whole filter**, and it is the
/// predecessor's: a run that has already finished bills nothing further, so
/// asking to cancel it is a call that buys nothing.
///
/// `None` is could-not-look. Every failure here is best-effort by contract —
/// the caller is on its way to reporting the real failure, and a cleanup step
/// that could not reach the forge must not replace that message with its own.
#[must_use]
pub fn spending(fixture: &crate::rest::Fixture, repo: &str, sha: &str) -> Option<Vec<Spending>> {
    let answer = crate::rest::get(
        fixture,
        &format!("repos/{repo}/actions/runs?head_sha={sha}&per_page=100"),
        None,
    )?;
    let document = batten_facts::json::from_str::<batten_facts::json::Value>(&answer.body).ok()?;
    let runs = document.get("workflow_runs")?.as_array()?;
    Some(
        runs.iter()
            .filter(|run| crate::forge::RunState::of_row(run).conclusion().is_none())
            .filter_map(|run| {
                let id = run.get("id")?;
                let id = id
                    .as_u64()
                    .map(|found| found.to_string())
                    .or_else(|| id.as_str().map(str::to_owned))?;
                let path = run.get("path")?.as_str()?.to_owned();
                Some(Spending { id, path })
            })
            .collect(),
    )
}

/// The forge as [`abandon_with`] reaches it: the runs still spending on a head,
/// and one run's cancellation — both `(repo, sha-or-run)`.
pub type Forge<'a> = (
    &'a dyn Fn(&str, &str) -> Option<Vec<Spending>>,
    &'a dyn Fn(&str, &str) -> crate::rest::Posted,
);

/// Cancel every run a red verdict made worthless, sparing the fan-in's.
///
/// **BEST-EFFORT THROUGHOUT AND NEVER A VERDICT.** A refused cancellation costs
/// the minutes it would have saved and changes no conclusion, so nothing here
/// stops and the count is reported rather than raised.
///
/// **NOT "cancelling somebody else's runs".** A head sha is one no other branch
/// has, so the blast radius is one push's worth of runs by construction rather
/// than by filtering — the same argument the lease guard's own cancel carries.
#[must_use]
pub fn abandon(fixture: &crate::rest::Fixture, repo: &str, sha: &str, fanin: &FanIn) -> Abandoned {
    abandon_with(
        repo,
        sha,
        fanin,
        (&|repo, sha| spending(fixture, repo, sha), &|repo, run| {
            crate::lease::cancel_run(fixture, repo, run)
        }),
    )
}

/// [`abandon`] over a forge handed in, so the suite tests which runs are
/// cancelled, spared and refused without reaching the forge.
#[must_use]
pub fn abandon_with(repo: &str, sha: &str, fanin: &FanIn, (spent, cancel): Forge) -> Abandoned {
    // AN UNSET FAN-IN CANCELS NOTHING RATHER THAN GUESSING, and this is the
    // guard whose absence would have been worst: with no name to spare, EVERY
    // run is doomed — including the one carrying the fan-in, whose cancelled
    // context is not an answer and wedges the branch. `abandon-matrix.bats`
    // refuses to run at all without the declaration for exactly this reason, and
    // the first port of this dropped the arm.
    if !fanin.declared() {
        return Abandoned::NONE;
    }
    let Some(in_flight) = spent(repo, sha) else {
        return Abandoned::NONE;
    };
    let (doomed, spared) = worthless(&in_flight, fanin);
    let mut report = Abandoned {
        spared,
        ..Abandoned::NONE
    };
    for run in doomed {
        if matches!(cancel(repo, &run.id), crate::rest::Posted::Accepted) {
            report.cancelled += 1;
        } else {
            report.refused += 1;
        }
    }
    report
}

// ---------------------------------------------------------------------------
// CLOUD-1338: the tap. `mise-tasks/land.sh`'s `redraft` / `close_the_tap`.
// ---------------------------------------------------------------------------

/// Whether a lap that stopped without merging should re-draft its pull request.
///
/// **THE TAP, AND IT IS THE PROPERTY THAT MAKES THE DELETION SAFE.** AGENTS.md
/// states it: *"a red run re-drafts the PR — CI skips drafts, so that is the
/// only thing that stops the next push buying another run while you fix it
/// locally."* The predecessor's own header is blunter — *"stopping on a red run
/// without closing the tap is a leak this exists to plug."* Retiring `land.sh`
/// without this removes the tap and leaves every later push spending a runner
/// on a failure nobody has fixed.
///
/// Split from the forge calls so the decision is testable without a network,
/// the same split [`worthless`] and [`crate::lease::decide`] make.
///
/// **The verdict mapping is the predecessor's, arm for arm**, and the two arms
/// that do NOT re-draft are the load-bearing ones:
///
/// * `Green` — leave it ready. A resume costs nothing from here.
/// * a reading that could not be taken — **never strand a head on a failure to
///   look**. This is the arm a collapsed three-valued read would lose.
/// * `Red` and `Pending` — both mean the resume needs a fresh run whatever
///   happens, so the draft costs nothing and stops every push until one starts.
#[must_use]
pub fn closes_the_tap(state: &Tap) -> bool {
    // A LAND THAT MERGED OWNS NOTHING TO CLOSE, and one that never took the
    // singleton owns neither the lease nor the pull request — which is why a
    // REFUSED second land must not touch the live one's work.
    if state.landed || !state.singleton_held {
        return false;
    }
    // Already a draft is already closed. Asked rather than assumed, because
    // re-drafting one would fail and the failure is swallowed — a silent no-op
    // reads exactly like a tap that closed.
    if state.is_draft != Some(false) {
        return false;
    }
    match state.verdict {
        // COULD NOT LOOK IS NOT RED. `None` is a reading nobody took, and
        // draft-ing on it would punish a network blip with a stopped branch.
        // AN UNREAD WAIT IS COULD-NOT-LOOK TOO (CLOUD-1215): the forge answered
        // none of its asks, so nothing was read to re-draft on.
        None | Some(TapVerdict::Green | TapVerdict::Unread) => false,
        // A DEAD END JOINS THE TWO THAT RE-DRAFT, and it is the arm with the
        // strongest claim to (CLOUD-497). `Red` and `Pending` re-draft because the
        // resume needs a fresh run whatever happens; for a dead end that is not a
        // prediction but the definition — the set is closed, so a fresh run is the
        // ONLY thing that can change it, and re-drafting is half of how one is
        // bought. Leaving it ready would let every later push spend a runner on a
        // head whose verdict is already masked.
        Some(TapVerdict::Red | TapVerdict::Pending | TapVerdict::DeadEnd) => true,
    }
}

/// What one wait leaves the tap to read, or `None` where nobody looked.
///
/// **`Stale` is `None`, and that is the load-bearing arm.** The staleness arm
/// won the race, so the green arm was voided UNREAD — no checks reading was
/// taken, and [`closes_the_tap`] must not be handed a verdict nobody looked up.
/// The pull request's own end — its head moved, or it closed — is `None` for
/// the same reason: the checks were not read to an answer.
///
/// Pure, and separate from [`wait_reading`] for the reason [`worthless`] is separate
/// from [`abandon`]: the mapping is the decision, and a decision reachable only
/// through a network call is a decision nothing tests.
#[must_use]
pub const fn tap_verdict(waited: &Waited) -> Option<TapVerdict> {
    match waited {
        Waited::Green { .. } => Some(TapVerdict::Green),
        Waited::Red { .. } => Some(TapVerdict::Red),
        // A FAULT IS UNREAD (CLOUD-2253 A2): a refused read and a forge that
        // answered nothing both took no reading of the checks, so neither
        // re-drafts the head nor cancels its runs.
        Waited::Unread | Waited::Refused { .. } => Some(TapVerdict::Unread),
        // THE PULL REQUEST ENDED THE WAIT, not the checks: no reading was taken
        // to re-draft on. A moved head's runs on this sha are waste, which the
        // undo's `None` already reads as abandon. A stale base likewise took no
        // reading of this head's checks.
        Waited::Moved { .. } | Waited::Closed | Waited::Stale { .. } => None,
        Waited::DeadEnd { .. } => Some(TapVerdict::DeadEnd),
    }
}

/// What the tap decision reads. Every field is a reading the caller already
/// took, so the decision itself opens nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tap {
    /// Whether this lap merged. A merge closes nothing.
    pub landed: bool,
    /// Whether this lap holds the singleton, and so owns the pull request.
    pub singleton_held: bool,
    /// The pull request's draft state, or `None` where it could not be read.
    pub is_draft: Option<bool>,
    /// What the checks said, or `None` where the reading could not be taken.
    pub verdict: Option<TapVerdict>,
}

/// The checks reading, narrowed to what the tap turns on.
///
/// **Four values rather than [`crate::checks_green::Verdict`] itself**, because
/// the tap does not care WHICH check failed or why a pending one is pending —
/// and a decision that carried the findings would invite a predicate over them.
///
/// The fourth is CLOUD-497's, and it is here rather than folded into `Pending`
/// because [`progress_of`] reads this same type: the tap wants the two treated
/// alike, and the lap must not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapVerdict {
    /// Every required check terminal and green.
    Green,
    /// A required check failed.
    Red,
    /// Not an answer yet.
    Pending,
    /// Not an answer, and not going to be one (CLOUD-497).
    DeadEnd,
    /// No request was answered, so nothing was read (CLOUD-1215). Neither
    /// re-drafts nor cancels: a forge nobody could read is no reason to stop a
    /// head or its runs.
    Unread,
}

impl TapVerdict {
    /// The lap record's token for this verdict (a carry line's column).
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Red => "red",
            Self::Pending => "pending",
            Self::DeadEnd => "dead-end",
            Self::Unread => "unread",
        }
    }

    /// The verdict a record token names.
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        [
            Self::Green,
            Self::Red,
            Self::Pending,
            Self::DeadEnd,
            Self::Unread,
        ]
        .into_iter()
        .find(|verdict| verdict.token() == token)
    }
}

impl TapVerdict {
    /// Narrow a full verdict to the three the tap reads.
    #[must_use]
    pub fn of(verdict: &crate::checks_green::Verdict) -> Self {
        match verdict {
            crate::checks_green::Verdict::Green => Self::Green,
            crate::checks_green::Verdict::Red(_) => Self::Red,
            crate::checks_green::Verdict::Pending(_) => Self::Pending,
            crate::checks_green::Verdict::DeadEnd(_) => Self::DeadEnd,
        }
    }
}

/// A pull request's draft state and its node id, in one read.
///
/// Both come from the same response deliberately: two calls could disagree about
/// which state they described, and the node id is only ever wanted in order to
/// change the state this same read reported.
#[must_use]
pub fn draft_state(fixture: &crate::rest::Fixture, repo: &str, pr: &str) -> Option<Readiness> {
    let answer = crate::rest::get(fixture, &format!("repos/{repo}/pulls/{pr}"), None)?;
    let document = batten_facts::json::from_str::<batten_facts::json::Value>(&answer.body).ok()?;
    let draft = document.get("draft")?.as_bool()?;
    let node = document.get("node_id")?.as_str()?.to_owned();
    // FROM THE SAME DOCUMENT, so it costs no round trip and cannot describe a
    // different pull request than the draft flag beside it.
    let head = document.get("head")?.get("sha")?.as_str()?.to_owned();
    Some(Readiness { draft, node, head })
}

/// What one read of a pull request says about whether readying it buys a run.
///
/// **`head` is here because the READY FIRES AGAINST IT, not against this
/// clone's HEAD** (review of #848). When `Step::Ready` preceded `Step::Push`, on
/// every lap that replayed the local head was a sha the forge had never seen —
/// and reading the check verdict for it minted a run on the pull request's
/// SUPERSEDED head, charged it to the ledger, and left it uncancellable:
/// `Compensation::Abandon` reads `git::head_commit`, which is the other sha. The
/// pipeline now pushes first (`pipeline.rs`); the forge's head is still the one
/// the ready decision reads.
///
/// Carried in the same struct as `draft` rather than fetched separately for
/// [`crate::lease::adjudicate`]'s reason one module over: two reads of one
/// subject can disagree, and here the disagreement would be between the flag
/// that decides whether to ready and the sha the ready lands on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readiness {
    /// Whether the pull request is currently a draft.
    pub draft: bool,
    /// Its GraphQL node id, which is what the ready and re-draft mutations take.
    pub node: String,
    /// The sha the pull request's head ref points at RIGHT NOW.
    pub head: String,
}

/// Convert a pull request back to a draft.
///
/// **GraphQL rather than REST, and that is the endpoint's shape rather than a
/// preference.** The REST pulls endpoint will not move a ready pull request back
/// to draft — `convertPullRequestToDraft` is the only mutation that does, which
/// is why the predecessor shelled to a client that speaks it. It is still one
/// POST through [`crate::rest`], to the same host, with the same credential.
///
/// `false` where it did not happen, swallowed rather than raised: the caller is
/// on an exit path, and a tap that could not close must not replace the real
/// diagnosis with its own.
#[must_use]
pub fn redraft(fixture: &crate::rest::Fixture, repo: &str, pr: &str, node: &str) -> bool {
    mutate(
        fixture,
        repo,
        pr,
        node,
        "mutation($id:ID!){convertPullRequestToDraft(input:{pullRequestId:$id}){clientMutationId}}",
        "convert_to_draft",
    )
}

#[must_use]
pub fn mark_ready(fixture: &crate::rest::Fixture, repo: &str, pr: &str, node: &str) -> bool {
    mutate(
        fixture,
        repo,
        pr,
        node,
        "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){clientMutationId}}",
        "ready_for_review",
    )
}

/// One draft-state mutation: the GraphQL mutation, then the agent proxy's REST
/// route when GraphQL did not take (CLOUD-2114).
///
/// **THE FALLBACK IS CHOSEN BY THE ANSWER, NEVER BY SNIFFING THE ENVIRONMENT.**
/// A Claude Code session's proxy refuses every `POST /graphql` and names
/// `pulls/{n}/ccr/{route}` instead, so a lap there could never ready or
/// re-draft. Off that proxy the route does not exist and answers non-2xx, so
/// the fallback costs one refused call and changes no verdict.
fn mutate(
    fixture: &crate::rest::Fixture,
    repo: &str,
    pr: &str,
    node: &str,
    query: &str,
    route: &str,
) -> bool {
    let body = batten_facts::json::json!({ "query": query, "variables": { "id": node } });
    if graphql_took(crate::rest::post_json(fixture, "graphql", &body).as_ref()) {
        return true;
    }
    crate::rest::post_json(
        fixture,
        &format!("repos/{repo}/pulls/{pr}/ccr/{route}"),
        &batten_facts::json::json!({}),
    )
    .is_some_and(|answer| (200..300).contains(&answer.status))
}

/// Did a GraphQL mutation take? A 2xx whose document carries no `errors`.
///
/// A GRAPHQL ERROR IS A 200, which is the whole reason the status alone is not
/// the answer: the endpoint reports a refused mutation in an `errors` array with
/// an OK status, so a caller reading the code would report a change it never made.
fn graphql_took(answer: Option<&crate::rest::Answer>) -> bool {
    let Some(answer) = answer else {
        return false;
    };
    if !(200..300).contains(&answer.status) {
        return false;
    }
    batten_facts::json::from_str::<batten_facts::json::Value>(&answer.body)
        .is_ok_and(|document| document.get("errors").is_none())
}

/// What one lap's rows hand the rows after them, held by the run (CLOUD-2904
/// AU30): never a process slot, so two runs in one process never read each
/// other's fetch or reading.
#[derive(Debug, Default)]
pub struct LapMemo {
    /// The tracking ref this lap's `BetSettled` precheck already advanced
    /// (CLOUD-2253 A8): forgotten at the start of every such precheck and taken
    /// by the Replay after it, so it never outlives the row that fetched it.
    advanced: std::sync::Mutex<Option<String>>,
    /// The check-runs reading Ready took, kept for the Wait over the same head
    /// (CLOUD-2253 A7): `(repo, sha, reading)`. Cleared by every Ready and taken
    /// by the Wait.
    reading: std::sync::Mutex<Option<(String, String, crate::rest::Answer)>>,
    /// The engine this lap runs, and the engine-source digest it was built
    /// from: set when the lap starts, and replaced when a lap rebuilds the
    /// engine after a replay moved it (CLOUD-2783).
    engine: std::sync::Mutex<Option<(std::path::PathBuf, String)>>,
    /// How this run answers whether a binary was built from a tree, where it
    /// does not run the binary's `--version`: unset, the binary is asked.
    attested: std::sync::OnceLock<fn(&std::path::Path, &str) -> bool>,
}

impl LapMemo {
    /// A memo holding nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            advanced: std::sync::Mutex::new(None),
            reading: std::sync::Mutex::new(None),
            engine: std::sync::Mutex::new(None),
            attested: std::sync::OnceLock::new(),
        }
    }

    /// The engine this lap runs and the digest it was built from.
    #[must_use]
    pub const fn engine(&self) -> &std::sync::Mutex<Option<(std::path::PathBuf, String)>> {
        &self.engine
    }

    /// This run's answer to whether a binary attests a tree, if it was given
    /// one instead of asking the binary.
    #[must_use]
    pub fn attested(&self) -> Option<fn(&std::path::Path, &str) -> bool> {
        self.attested.get().copied()
    }

    /// Answer attestation with `answer` for this run, never by running the
    /// binary: a case's stand-in, as a forge stand-in answers a fetch.
    #[cfg(test)]
    pub fn answer_attestation(&self, answer: fn(&std::path::Path, &str) -> bool) {
        let _ = self.attested.set(answer);
    }

    /// Run `fetch`, which answers the tip or could-not-look, only when this
    /// precheck has not already advanced `tracking`; record a fetch that answered.
    pub fn advance_with(&self, tracking: &str, fetch: impl FnOnce() -> Option<String>) {
        let Ok(mut advanced) = self.advanced.lock() else {
            return;
        };
        if advanced.as_deref() == Some(tracking) {
            return;
        }
        if fetch().is_some() {
            *advanced = Some(tracking.to_owned());
        }
    }

    /// Forget any advance an earlier precheck made: a new row reads a new trunk.
    pub fn forget_advance(&self) {
        if let Ok(mut advanced) = self.advanced.lock() {
            *advanced = None;
        }
    }

    /// Whether this precheck already advanced `tracking`, consuming the answer.
    pub fn take_advanced(&self, tracking: &str) -> bool {
        self.advanced
            .lock()
            .ok()
            .and_then(|mut advanced| advanced.take())
            .is_some_and(|advanced| advanced == tracking)
    }

    /// Keep `kept` for the next Wait, or clear the slot with `None`.
    pub fn keep_reading(&self, kept: Option<(String, String, crate::rest::Answer)>) {
        if let Ok(mut slot) = self.reading.lock() {
            *slot = kept;
        }
    }

    /// Take Ready's reading if it is of `sha` in `repo`. A reading of another
    /// head — a push moved it since — is dropped, never handed over.
    pub fn take_reading(&self, repo: &str, sha: &str) -> Option<crate::rest::Answer> {
        let taken = self.reading.lock().ok()?.take()?;
        (taken.0 == repo && taken.1 == sha).then_some(taken.2)
    }
}

/// What readying this head would buy.
///
/// **`Refire` is a state, not a retry**, which is the distinction the shell's
/// eight ready cases exist to hold: a pull request already ready cannot be
/// readied again, so the only way to mint a fresh run on it is to draft it and
/// ready it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spend {
    /// Ready it. It is a draft, and readying is what starts CI.
    Ready,
    /// Draft it and ready it back. It is already ready and the runs on this head
    /// will never become an answer, so without this the branch waits forever on
    /// a matrix that cannot grade.
    Refire,
    /// Neither. An answer exists, or one is on its way, or nobody could look.
    Nothing,
}

/// Whether a ready on this head buys a run, spelled over readings already taken.
///
/// # THE IDEMPOTENCE IS WHY THIS READS THE VERDICT RATHER THAN THE RUN COUNT
///
/// *"A DRAFT whose push moves nothing readies once, not once and then again"* is
/// the predecessor's own case, and a predicate over *"are there runs"* fails it:
/// the lap that readied leaves a run that is **in flight**, and a second lap
/// reading only presence would draft and ready it again, cancelling the very
/// matrix it just bought. [`crate::checks_green::Pending`] is what tells the
/// three apart, so no conclusion name is spelled here — the consumer's
/// `answered` set already decided which of them is an answer, and a forge's
/// vocabulary under `crates/batten` is non-negotiable rule 1's violation.
///
/// * `Running` — in flight. Leave it; this is the arm idempotence rests on.
/// * `NoVerdict` — a draft-era `skipped` or a cancelled set: terminal, and never
///   going to answer. Re-fire.
/// * `Unregistered` — a fresh sha carrying no run at all. Re-fire.
///
/// # A READING NOBODY TOOK SPENDS NOTHING
///
/// `None` on either argument is could-not-look, and the answer is [`Spend::
/// Nothing`] — the same posture [`closes_the_tap`] takes, one direction over.
/// There it refuses to strand a head on a failure to look; here it refuses to
/// buy a matrix on one.
#[must_use]
pub fn buys_a_matrix(
    is_draft: Option<bool>,
    reading: Option<&crate::checks_green::Verdict>,
) -> Spend {
    let Some(is_draft) = is_draft else {
        return Spend::Nothing;
    };
    // A DRAFT IS READIED WHATEVER ITS RUNS SAY, and the case that forces it is
    // the tap's own leftover: a pull request the tap drafted carries a cancelled
    // set, and reading the runs first would leave it stuck as a draft forever.
    if is_draft {
        return Spend::Ready;
    }
    match reading {
        None | Some(crate::checks_green::Verdict::Green | crate::checks_green::Verdict::Red(_)) => {
            Spend::Nothing
        }
        Some(crate::checks_green::Verdict::Pending(pending)) => match pending {
            crate::checks_green::Pending::Running { .. } => Spend::Nothing,
            crate::checks_green::Pending::NoVerdict(_)
            | crate::checks_green::Pending::Unregistered(_) => Spend::Refire,
        },
        // The same answer `NoVerdict` gets, for the same reason and with more
        // certainty (CLOUD-497): this IS the masked terminal set that arm was
        // guessing at, so a re-fire is the one thing that can move it.
        Some(crate::checks_green::Verdict::DeadEnd(_)) => Spend::Refire,
    }
}

#[cfg(test)]
mod mutate_tests {
    use super::graphql_took;
    use crate::rest::Answer;

    pub(super) fn answer(status: u16, body: &str) -> Answer {
        Answer {
            status,
            etag: None,
            poll_floor: None,
            backoff: None,
            body: body.to_owned(),
            headers: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn a_clean_mutation_took() {
        assert!(graphql_took(Some(&answer(200, r#"{"data":{}}"#))));
    }

    #[test]
    fn an_errors_array_under_200_did_not_take() {
        assert!(!graphql_took(Some(&answer(200, r#"{"errors":[{}]}"#))));
    }

    #[test]
    fn the_proxy_refusal_did_not_take_so_the_route_is_tried() {
        let refusal = r#"{"message":"GitHub GraphQL is not available from Claude Code sessions"}"#;
        assert!(!graphql_took(Some(&answer(403, refusal))));
        assert!(!graphql_took(None));
    }
}

/// The lap's forge reads and writes through the fixture seam (CLOUD-2509).
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod forge_tests {
    use super::*;

    /// A LAP ON AN UNPUSHED HEAD IS NOT MOVED BY ITS OWN TRACKING REF (9 Dec).
    ///
    /// Fails by: a tip the lap's commit contains read as a newer pushed head,
    /// which restarted the lap forever; or a real newer tip missed.
    #[test]
    fn only_a_tip_the_lap_does_not_contain_moves_it() {
        assert!(!moved_past("a", "a", true), "the same commit");
        assert!(!moved_past("a", "b", true), "a tip behind an unpushed head");
        assert!(moved_past("a", "b", false), "a newer pushed head");
    }
    #[cfg(test)]
    #[test]
    fn a_draft_state_mutation_takes_by_graphql_or_else_by_the_proxy_route() {
        let took =
            crate::rest::routed("land-mutate-graphql", &[("graphql", 200, r#"{"data":{}}"#)]);
        {
            let fixture = crate::rest::Fixture::at(&took);
            assert!(redraft(&fixture, "o/r", "7", "N"));
            assert!(mark_ready(&fixture, "o/r", "7", "N"));
        };
        assert!(crate::rest::asked(&took).contains("graphql"));
        let routed = crate::rest::routed(
            "land-mutate-route",
            &[
                ("graphql", 403, "{}"),
                ("pulls/7/ccr/convert_to_draft", 200, "{}"),
                ("pulls/7/ccr/ready_for_review", 500, "{}"),
            ],
        );
        {
            let fixture = crate::rest::Fixture::at(&routed);
            assert!(redraft(&fixture, "o/r", "7", "N"));
            assert!(!mark_ready(&fixture, "o/r", "7", "N"));
        };
        let refused = crate::rest::routed("land-mutate-refused", &[("graphql", 403, "{}")]);
        {
            let fixture = crate::rest::Fixture::at(&refused);
            assert!(!redraft(&fixture, "o/r", "7", "N"));
        };
    }

    #[test]
    fn a_draft_state_is_read_with_its_node_and_head_from_one_answer() {
        let dir = crate::rest::routed(
            "land-draft-state",
            &[
                (
                    "pulls/7",
                    200,
                    r#"{"draft":true,"node_id":"N","head":{"sha":"h"}}"#,
                ),
                ("pulls/8", 200, r#"{"draft":true}"#),
            ],
        );
        {
            let fixture = crate::rest::Fixture::at(&dir);
            assert_eq!(
                draft_state(&fixture, "o/r", "7"),
                Some(Readiness {
                    draft: true,
                    node: String::from("N"),
                    head: String::from("h"),
                })
            );
            assert_eq!(draft_state(&fixture, "o/r", "8"), None);
        };
    }

    #[test]
    fn a_red_verdict_cancels_every_run_in_flight_but_the_fan_in_s() {
        let dir = crate::rest::routed(
            "land-abandon",
            &[
                (
                    "actions/runs?head_sha=s",
                    200,
                    r#"{"workflow_runs":[
                        {"id":11,"path":"ci.yml","status":"in_progress"},
                        {"id":"12","path":"lint.yml","status":"queued"},
                        {"id":13,"path":"final.yml","status":"in_progress"},
                        {"id":14,"path":"done.yml","status":"completed","conclusion":"success"}
                    ]}"#,
                ),
                ("runs/11/cancel", 202, ""),
                ("runs/12/cancel", 409, ""),
            ],
        );
        {
            let fixture = crate::rest::Fixture::at(&dir);
            let running = spending(&fixture, "o/r", "s").expect("a listing");
            assert_eq!(
                running
                    .iter()
                    .map(|run| (run.id.as_str(), run.path.as_str()))
                    .collect::<Vec<_>>(),
                vec![("11", "ci.yml"), ("12", "lint.yml"), ("13", "final.yml")]
            );
            assert_eq!(
                abandon(
                    &fixture,
                    "o/r",
                    "s",
                    &FanIn::from_workflow_path("final.yml")
                ),
                Abandoned {
                    cancelled: 1,
                    spared: 1,
                    refused: 1,
                }
            );
            assert_eq!(
                abandon(&fixture, "o/r", "s", &FanIn::from_workflow_path("")),
                Abandoned::NONE
            );
        };
        assert!(!crate::rest::asked(&dir).contains("runs/13/cancel"));
    }

    const BASE: &str = "1111111111111111111111111111111111111111";

    fn reading(body: &str) -> crate::rest::Answer {
        super::mutate_tests::answer(200, body)
    }

    /// A forge read that never answers: parks its thread for good.
    fn never_answers(
        _: &crate::rest::Fixture,
        _: &crate::main_watch::Config,
        _: Option<&str>,
    ) -> Option<crate::rest::Answer> {
        loop {
            std::thread::park();
        }
    }

    /// Fails by: `read_until_stopped` waiting on its read whatever the race
    /// did, so a decided race joins on a forge that never answers and this
    /// case never returns (the dirty-checkout lap's hang, 9 Dec).
    #[test]
    fn a_decided_race_abandons_a_trunk_read_in_flight() {
        let stop = std::sync::atomic::AtomicBool::new(true);
        let fixture = crate::rest::Fixture::live();
        assert!(
            super::read_until_stopped((&fixture, &trunk_at(1)), None, &stop, &never_answers)
                .is_none()
        );
    }

    /// The trunk `main` of `o/r`, replayed onto [`BASE`], polled every
    /// `interval` seconds.
    fn trunk_at(interval: u64) -> crate::main_watch::Config {
        crate::main_watch::Config {
            repo: String::from("o/r"),
            branch: String::from("main"),
            base: String::from(BASE),
            interval,
        }
    }

    fn check(conclusion: &str, id: u64) -> String {
        let status = if conclusion.is_empty() {
            "in_progress"
        } else {
            "completed"
        };
        format!(
            r#"{{"check_runs":[{{"status":"{status}","conclusion":"{conclusion}","name":"ci","id":{id}}}]}}"#
        )
    }

    /// What a race reads besides the checks: Ready's reading, the pull
    /// request's, and the head's check suites (CLOUD-2253 A2, A7).
    #[derive(Default)]
    struct Beside {
        primed: Option<crate::rest::Answer>,
        pull: Option<String>,
        suites: Vec<String>,
    }

    /// One race over `answers` (the checks arm's reads, the last repeating), a
    /// trunk that never moves, and a pause that only records: the verdict, the
    /// red reading, and every pause the checks arm asked for (7s; the trunk
    /// arm's 9s pauses race it and are not counted).
    fn race(answers: &[String], fresh_ready: bool) -> (Waited, RedReading, Vec<f64>) {
        let (waited, red, paused, _) = race_beside(answers, fresh_ready, Beside::default());
        (waited, red, paused)
    }

    /// [`race`] with `beside` read too, and how many times the checks arm
    /// actually read the forge. A single answer may carry a status of its own
    /// as `"<status> <body>"`.
    fn race_beside(
        answers: &[String],
        fresh_ready: bool,
        beside: Beside,
    ) -> (Waited, RedReading, Vec<f64>, usize) {
        let config = crate::pr_watch::Config {
            sha: String::from("s"),
            repo: String::from("o/r"),
            interval: 7,
            progress: None,
        };
        let trunk = trunk_at(9);
        let roster = crate::checks_green::Roster {
            required: vec![String::from("ci")],
            absent_ok: Vec::new(),
            answered: vec![String::from("success"), String::from("failure")],
            fanin: None,
        };
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let paused = std::sync::Mutex::new(Vec::new());
        let checks = |_: Option<&str>| {
            let n = asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let answer = &answers[n.min(answers.len() - 1)];
            Some(match answer.split_once(' ') {
                Some((status, body)) if status.parse::<u16>().is_ok() => {
                    super::mutate_tests::answer(status.parse().unwrap(), body)
                }
                _ => reading(answer),
            })
        };
        // A RACE NO ARM ENDS FAILS RATHER THAN HANGS: with no ask count left in
        // the wait, a regression would spin forever, so the trunk "moves" after
        // far more asks than any case makes and the verdict assertion names it.
        // Its asks are paced on the checks arm's (the pause below), so the count
        // is the checks arm's too.
        let trunk_asked = std::sync::atomic::AtomicUsize::new(0);
        let trunk_read = |_: Option<&str>| {
            let n = trunk_asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let sha = if n > 100_000 { "runaway" } else { BASE };
            Some(reading(&format!(r#"{{"object":{{"sha":"{sha}"}}}}"#)))
        };
        // THE TRUNK ARM PACES ON THE CHECKS ARM, NOT ON A CLOCK (CLOUD-2253 A2):
        // a no-op pause let it spin past the runaway guard while the checks arm
        // was still on an honest ask (`Stale { base: "runaway" }` at 82e566618).
        // It asks again only once the checks arm has, or once the race is
        // decided, so it reaches the guard only behind a checks arm that ran away.
        let pause = |seconds: f64, decided: &std::sync::atomic::AtomicBool| {
            if (seconds - 7.0).abs() < f64::EPSILON {
                paused.lock().unwrap().push(seconds);
                return;
            }
            let seen = asked.load(std::sync::atomic::Ordering::Relaxed);
            while asked.load(std::sync::atomic::Ordering::Relaxed) == seen
                && !decided.load(std::sync::atomic::Ordering::Relaxed)
            {
                std::thread::yield_now();
            }
        };
        let Beside {
            primed,
            pull: pull_body,
            suites: suite_bodies,
        } = beside;
        let pull = |_: Option<&str>| pull_body.as_deref().map(reading);
        let suites_asked = std::sync::atomic::AtomicUsize::new(0);
        let suites = |_: Option<&str>| {
            let n = suites_asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            suite_bodies
                .get(n.min(suite_bodies.len().saturating_sub(1)))
                .map(|body| reading(body))
        };
        let (waited, red) = raced(
            (&config, &roster, &trunk),
            fresh_ready,
            &|_| {},
            &mut Vec::new(),
            &Waiting {
                checks: &checks,
                trunk: &trunk_read,
                pause: &pause,
                primed,
                pull: pull_body.is_some().then_some(&pull as Reader<'_>),
                suites: (!suite_bodies.is_empty()).then_some(&suites as Reader<'_>),
            },
        )
        .unwrap();
        let paused = paused.into_inner().unwrap();
        (
            waited,
            red,
            paused,
            asked.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    /// READY'S READING ANSWERS THE WAIT'S FIRST ASK (CLOUD-2253 A7): a green
    /// head Ready already read is green without reading the forge again, and a
    /// pending one reads only from the second ask on.
    ///
    /// Fails by: the reading Ready took thrown away and the forge read twice
    /// for one fact.
    #[test]
    fn ready_s_reading_answers_the_first_ask() {
        let primed = |answer: &str| Beside {
            primed: Some(reading(answer)),
            ..Beside::default()
        };
        let (waited, _, _, asked) =
            race_beside(&[check("", 1)], false, primed(&check("success", 1)));
        assert!(matches!(waited, Waited::Green { .. }), "{waited:?}");
        assert_eq!(asked, 0, "the forge was not read again");
        let (_, _, _, asked) = race_beside(&[check("success", 1)], false, primed(&check("", 1)));
        assert_eq!(asked, 1, "every ask after the first reads the forge");
        let (_, _, _, asked) = race_beside(
            &[check("", 1), check("success", 1)],
            false,
            Beside::default(),
        );
        assert_eq!(asked, 2, "unprimed, every ask reads");
    }

    /// The checks arm pauses between asks and never after the answer that
    /// ends the wait.
    #[test]
    fn each_arm_pauses_between_its_asks_and_never_after_the_last() {
        let (waited, _, paused) = race(&[check("", 1), check("", 1), check("success", 1)], false);
        assert!(matches!(waited, Waited::Green { .. }), "{waited:?}");
        assert_eq!(paused, vec![7.0, 7.0]);
    }

    /// NO ASK COUNT ENDS THE WAIT (CLOUD-2253 A2): a matrix running for more
    /// asks than the 3600 the wait once allowed is still waited on, and its
    /// green answers. The end is the event, never a budget.
    ///
    /// Fails by: any count of asks ending a wait whose runs are still coming,
    /// which abandoned every CI path longer than the budget.
    #[test]
    fn a_wait_outlasts_any_former_ask_budget() {
        let mut answers = vec![check("", 1); 3_601];
        answers.push(check("success", 1));
        let (waited, _, _, asked) = race_beside(&answers, false, Beside::default());
        assert!(matches!(waited, Waited::Green { .. }), "{waited:?}");
        assert_eq!(asked, 3_602);
    }

    /// A REFUSED READ IS A FAULT, NAMED ON THE FIRST ASK (CLOUD-2253 A2): a
    /// `401` is the credential, never a reading to wait out, and the fault
    /// neither re-drafts the head nor cancels its runs.
    ///
    /// Fails by: a refused credential polled until something else ends the
    /// wait, or read as a pending verdict.
    #[test]
    fn a_refused_read_is_a_named_fault_on_the_first_ask() {
        let (waited, _, _, asked) =
            race_beside(&[String::from("401 {}")], false, Beside::default());
        assert_eq!(waited, Waited::Refused { status: 401 });
        assert_eq!(asked, 1);
        let seen = tap_verdict(&waited);
        assert!(!abandons_the_runs(seen), "no run is cancelled");
        let tap = Tap {
            landed: false,
            singleton_held: true,
            is_draft: Some(false),
            verdict: seen,
        };
        assert!(!closes_the_tap(&tap), "the head is not re-drafted");
        let (waited, _, _, _) = race_beside(
            &[String::from("500 {}"), check("success", 1)],
            false,
            Beside::default(),
        );
        assert!(
            matches!(waited, Waited::Green { .. }),
            "a server error is could-not-look, asked again: {waited:?}"
        );
    }

    /// THE PULL REQUEST'S OWN END ENDS THE WAIT (CLOUD-2253 A2): its head moving
    /// off the waited sha, or no open pull request for the branch.
    ///
    /// Fails by: a wait outliving the pull request it was about.
    #[test]
    fn the_pull_request_moving_or_closing_ends_the_wait() {
        let pull = |body: &str| Beside {
            pull: Some(body.to_owned()),
            ..Beside::default()
        };
        let (waited, _, _, _) = race_beside(&[check("", 1)], false, pull("[]"));
        assert_eq!(waited, Waited::Closed);
        let (waited, _, _, _) = race_beside(
            &[check("", 1)],
            false,
            pull(r#"[{"number":7,"head":{"sha":"t"}}]"#),
        );
        assert_eq!(
            waited,
            Waited::Moved {
                head: String::from("t")
            }
        );
        let (waited, _, _, _) = race_beside(
            &[check("", 1), check("success", 1)],
            false,
            pull(r#"[{"number":7,"head":{"sha":"s"}}]"#),
        );
        assert!(
            matches!(waited, Waited::Green { .. }),
            "an open pull request still at the sha keeps the wait: {waited:?}"
        );
    }

    /// A REQUIRED NAME NO WORKFLOW EMITS IS DECIDED ON REGISTRATION (CLOUD-2253
    /// A2): every check suite on the head registered and concluded, the name
    /// still without a run, is a dead end naming it — and a suite still running
    /// keeps the wait.
    ///
    /// Fails by: a name no workflow emits waited on forever, or one refused
    /// while a suite that may emit it is still running.
    #[test]
    fn a_required_name_no_workflow_emits_is_a_dead_end_once_the_suites_conclude() {
        let other = r#"{"check_runs":[{"status":"completed","conclusion":"success","name":"other","id":1}]}"#;
        let suite = |id: u64, status: &str| {
            format!(r#"{{"check_suites":[{{"id":{id},"status":"{status}"}}]}}"#)
        };
        let (waited, _, _, asked) = race_beside(
            &[other.to_owned()],
            false,
            Beside {
                suites: vec![suite(1, "in_progress"), suite(1, "completed")],
                ..Beside::default()
            },
        );
        assert_eq!(asked, 2, "the running suite kept the wait one ask");
        assert_eq!(
            waited,
            Waited::DeadEnd {
                findings: vec![crate::checks_green::Finding {
                    check: String::from("ci"),
                    conclusion: String::from("never-emitted"),
                }]
            }
        );
        let mut before = None;
        let closed = Some((std::collections::BTreeSet::from([1]), true));
        assert!(
            !never_emitted(closed.clone(), true, &mut before),
            "after a fresh ready, the first reading is the draft-era suites"
        );
        assert!(
            !never_emitted(closed, true, &mut before),
            "no new suite yet"
        );
        let fresh = Some((std::collections::BTreeSet::from([1, 2]), true));
        assert!(never_emitted(fresh, true, &mut before));
        let mut unused = None;
        assert!(
            !never_emitted(
                Some((std::collections::BTreeSet::new(), true)),
                false,
                &mut unused
            ),
            "no suite at all is no registration"
        );
    }

    #[test]
    fn a_red_verdict_carries_the_failed_run_it_was_read_over() {
        let (waited, red, _) = race(&[check("failure", 5)], false);
        assert!(matches!(waited, Waited::Red { .. }), "{waited:?}");
        assert_eq!(red.failed, vec![(5, String::from("ci"))]);
    }

    #[test]
    fn a_dead_end_after_a_fresh_ready_waits_for_the_ready_s_own_run() {
        let (waited, _, _) = race(&[check("skipped", 1)], false);
        assert!(matches!(waited, Waited::DeadEnd { .. }), "{waited:?}");
        let (waited, _, _, asked) = race_beside(
            &[
                check("skipped", 1),
                check("skipped", 1),
                check("skipped", 2),
            ],
            true,
            Beside::default(),
        );
        assert!(matches!(waited, Waited::DeadEnd { .. }), "{waited:?}");
        assert_eq!(
            asked, 3,
            "believed only once the ready's own run registered"
        );
    }

    /// A GATE UNDER THE DISK FLOOR IS STOPPED WITH A VERDICT (CLOUD-3018): the
    /// stall arm reads the volume with the red slot and cancels the gate below
    /// the floor, naming both numbers; at or above it, it reads nothing.
    ///
    /// Fails by: no disk reading in the arm, so a lap writes on until the volume
    /// is full and dies with no verdict.
    #[test]
    fn a_gate_under_the_disk_floor_is_stopped_naming_the_disk() {
        let stall = Stall {
            git_dir: crate::scratch::scratch("land-disk-floor"),
            pid: 0,
            beat: std::time::Duration::from_secs(30),
            red_every: RED_EVERY,
            beats: 0,
            progress: |_, _| None,
            red: |_, _| None,
            disk: Some(DiskFloor {
                floor_mb: 1000,
                free_mb: |_, _| Some(500),
                host_env: batten_ambient::host::HostEnv::default().sealed(),
            }),
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (raced, won) = std::sync::mpsc::channel();
        let (cancelled, _reclaimed) = std::sync::mpsc::channel();
        let arms = Arms {
            raced,
            cancelled,
            stop: &stop,
            bell: &Bell::default(),
        };
        batten_ambient::runtime::shared()
            .expect("a runtime")
            .block_on(stall_arm(&stall.git_dir, &stall, None, &arms));
        drop(arms);
        let disk = won.try_iter().find_map(|answer| match answer {
            Raced::Disk(free, floor) => Some((free, floor)),
            _ => None,
        });
        assert_eq!(
            disk,
            Some((500, 1000)),
            "the arm stops the gate under the floor"
        );
        assert_eq!(below_floor(Some(1000), 1000), None);
        assert_eq!(below_floor(None, 1000), None);
        let Refusal::Environment { remedy } = disk_refusal(500, 1000) else {
            panic!("a full disk is the environment, never the tree");
        };
        assert!(
            remedy.contains("500 MiB") && remedy.contains("1000 MiB"),
            "{remedy}"
        );
    }

    /// The watcher arm over `trunks` (the trunk ref's reads, the last
    /// repeating) on a clock only its pauses advance: the base it reported
    /// moving to, and every pause it asked for. The fifth pause raises the
    /// flag, so an arm that never answers still ends.
    fn watching(case: &str, trunks: &[&str], watched: bool) -> (Option<String>, Vec<f64>) {
        let trunk = trunk_at(9);
        let asked = std::cell::Cell::new(0_usize);
        let read = |_: &crate::main_watch::Config, _: Option<&str>| -> Pending<'_, _> {
            let sha = trunks[asked.get().min(trunks.len() - 1)];
            asked.set(asked.get() + 1);
            Box::pin(std::future::ready(Some(reading(&format!(
                r#"{{"object":{{"sha":"{sha}"}}}}"#
            )))))
        };
        let clock = std::cell::Cell::new(0.0_f64);
        let elapsed = || std::time::Duration::from_secs_f64(clock.get());
        let paused = std::cell::RefCell::new(Vec::new());
        let stop = std::sync::atomic::AtomicBool::new(false);
        let pause = |seconds: f64| -> Pending<'_, ()> {
            paused.borrow_mut().push(seconds);
            clock.set(clock.get() + seconds);
            if paused.borrow().len() >= 5 {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Box::pin(std::future::ready(()))
        };
        let (raced, won) = std::sync::mpsc::channel();
        let (cancelled, _reclaimed) = std::sync::mpsc::channel();
        let arms = Arms {
            raced,
            cancelled,
            stop: &stop,
            bell: &Bell::default(),
        };
        let pair = (&trunk, String::from(BASE));
        batten_ambient::runtime::shared()
            .expect("a runtime")
            .block_on(watch_arm(
                &crate::scratch::scratch(case),
                watched.then_some(&pair),
                &Watcher {
                    read: &read,
                    elapsed: &elapsed,
                    pause: &pause,
                    branch_moved: &|| None,
                    watch_branch: false,
                },
                &arms,
            ));
        drop(arms);
        let moved = won.try_iter().find_map(|answer| match answer {
            Raced::Moved(base) => Some(base),
            Raced::Gate(_) | Raced::Stalled(_) | Raced::Red(_) | Raced::Disk(..) => None,
        });
        (moved, paused.into_inner())
    }

    /// A NEWER PUSHED HEAD ENDS THE LAP (plan G3): with no trunk watched, the
    /// arm polls the branch tip on its own interval, and the first tip that
    /// replaced the lap's start wins the race as `Moved`.
    ///
    /// Fails by: the tip never polled, or a lap left running on the old head.
    #[test]
    fn a_newer_pushed_head_ends_the_lap() {
        let polls = std::cell::Cell::new(0_u32);
        let branch_moved = || {
            polls.set(polls.get() + 1);
            (polls.get() >= 3).then(|| String::from("feedface"))
        };
        let read = |_: &crate::main_watch::Config, _: Option<&str>| -> Pending<'_, _> {
            Box::pin(std::future::ready(None))
        };
        let elapsed = || std::time::Duration::ZERO;
        let paused = std::cell::RefCell::new(Vec::new());
        let pause = |seconds: f64| -> Pending<'_, ()> {
            paused.borrow_mut().push(seconds);
            Box::pin(std::future::ready(()))
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (raced, won) = std::sync::mpsc::channel();
        let (cancelled, _reclaimed) = std::sync::mpsc::channel();
        let arms = Arms {
            raced,
            cancelled,
            stop: &stop,
            bell: &Bell::default(),
        };
        batten_ambient::runtime::shared()
            .expect("a runtime")
            .block_on(watch_arm(
                &crate::scratch::scratch("land-watch-branch"),
                None,
                &Watcher {
                    read: &read,
                    elapsed: &elapsed,
                    pause: &pause,
                    branch_moved: &branch_moved,
                    watch_branch: true,
                },
                &arms,
            ));
        drop(arms);
        let moved = won.try_iter().find_map(|answer| match answer {
            Raced::Moved(tip) => Some(tip),
            Raced::Gate(_) | Raced::Stalled(_) | Raced::Red(_) | Raced::Disk(..) => None,
        });
        assert_eq!(moved.as_deref(), Some("feedface"));
        assert_eq!(
            paused.into_inner(),
            vec![BRANCH_POLL_SECS, BRANCH_POLL_SECS]
        );
    }

    /// A lap starts from the commit it verifies: with no tracking ref, and
    /// with one a push already moved past it before the arm started.
    ///
    /// Fails by: `None` with no tracking ref, which disarms the watcher, or the
    /// newer tracking tip, which leaves a lap on the older commit running.
    #[test]
    fn a_lap_starts_from_the_commit_it_verifies() {
        // SCRIPTED FIXTURES (CLOUD-3135): real git builds each once, cached by
        // gix-testtools, and the case spawns nothing.
        let tracking = "refs/remotes/origin/b";
        for (script, case) in [
            ("lap_untracked.sh", "no tracking ref"),
            (
                "lap_pushed_past.sh",
                "a push already past the lapped commit",
            ),
        ] {
            let dir =
                gix_testtools::scripted_fixture_read_only(script).expect("the fixture builds");
            let lapped = batten_core::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "refs/tags/lapped",
            )
            .unwrap()
            .expect("the fixture tags it");
            assert_eq!(
                lap_start_tip(&crate::config::ParseCache::off(), &dir, &dir, tracking).as_deref(),
                Some(lapped.as_str()),
                "{case}"
            );
        }
    }

    #[test]
    fn the_watcher_reads_the_trunk_on_its_interval_until_it_moves() {
        let moved = "2222222222222222222222222222222222222222";
        assert_eq!(
            watching("land-watch-moved", &[BASE, moved], true),
            (Some(String::from(moved)), vec![9.0])
        );
        assert_eq!(
            watching("land-watch-none", &[BASE], false),
            (None, Vec::new())
        );
    }

    /// A FULL VOLUME IS WHAT THE WATCHER MEASURED, NOT WHAT THE LOG SAYS (#1276).
    ///
    /// Fails by: the measured arm removed (a full volume reads as the tree's), or
    /// the comparison loosened (a volume with space read as full). The text that
    /// misread lap 2 has no row to match any more (CLOUD-2781), so a gate whose
    /// log says `No space left on device` over a volume with room is the tree's.
    #[test]
    fn a_full_volume_is_measured_and_never_read_from_the_log() {
        let tree = |verified: Verified| {
            matches!(
                verified,
                Verified::Refused {
                    cause: Refusal::Tree,
                    ..
                }
            )
        };
        let measured_full = |verified: Verified| {
            matches!(
                verified,
                Verified::Refused { cause: Refusal::Environment { ref remedy }, .. }
                    if remedy.contains("disk watcher measured")
            )
        };
        // The volume filled, and the log never said so.
        assert!(measured_full(gate_said(
            String::from("h"),
            (1, Vec::new()),
            &[],
            Some(0)
        )));
        // A megabyte left is not full.
        assert!(tree(gate_said(
            String::from("h"),
            (1, Vec::new()),
            &[],
            Some(1)
        )));
        // The log says full, no row reads it, and the volume had room: the tree's.
        assert!(tree(gate_said(
            String::from("h"),
            (1, Vec::new()),
            &[],
            Some(5_000)
        )));
        // Unwatched decides nothing about the volume.
        assert!(tree(gate_said(
            String::from("h"),
            (1, Vec::new()),
            &[],
            None
        )));
        // A clean gate is clean on a full volume.
        assert!(matches!(
            gate_said(String::from("h"), (0, Vec::new()), &[], Some(0)),
            Verified::Clean(_)
        ));
    }

    #[test]
    fn a_gate_that_could_not_judge_is_an_environment_refusal_and_not_the_tree_s() {
        let said = |code: i32| gate_said(String::from("h"), (code, Vec::new()), &[], None);
        assert!(matches!(said(0), Verified::Clean(_)));
        assert!(matches!(
            said(2),
            Verified::Refused {
                cause: Refusal::Moved,
                ..
            }
        ));
        for code in [3, 126, 127] {
            assert!(
                matches!(
                    said(code),
                    Verified::Refused {
                        cause: Refusal::Environment { .. },
                        ..
                    }
                ),
                "{code}"
            );
        }
        assert!(matches!(
            said(1),
            Verified::Refused {
                cause: Refusal::Tree,
                ..
            }
        ));
    }

    /// A clone of one commit, its tracking refs `tracking` all naming it.
    fn tracked(case: &str, tracking: &[&str]) -> (std::path::PathBuf, String) {
        let dir = crate::scratch::scratch(case);
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::write(dir.join("a"), "1").unwrap();
        crate::gitwrite::commit_paths(&dir, &[String::from("a")], "one").unwrap();
        let head = crate::git::resolve_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "HEAD",
        )
        .unwrap()
        .unwrap();
        crate::git::set_config_local(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "user.name",
            "t",
        )
        .unwrap();
        crate::git::set_config_local(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "user.email",
            "t@example.com",
        )
        .unwrap();
        for name in tracking {
            crate::gitwrite::set_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                &format!("refs/remotes/origin/{name}"),
                &head,
            )
            .unwrap();
        }
        (dir, head)
    }

    #[test]
    fn a_prune_deletes_only_the_tracking_refs_the_remote_stopped_advertising() {
        let (dir, _) = tracked("land-prune", &["main", "gone"]);
        prune(
            &crate::config::ParseCache::off(),
            &dir,
            &[String::from("refs/heads/main")],
        );
        let refs =
            crate::git::refs(&batten_ambient::host::current().unwrap_or_default(), &dir).unwrap();
        assert!(
            refs.iter().any(|name| name == "refs/remotes/origin/main"),
            "{refs:?}"
        );
        assert!(
            !refs.iter().any(|name| name == "refs/remotes/origin/gone"),
            "{refs:?}"
        );
    }

    #[test]
    fn a_trunk_past_the_replayed_base_is_stale() {
        let (dir, head) = tracked("land-stale", &["main"]);
        let moved = "2222222222222222222222222222222222222222";
        let fixture = crate::rest::routed(
            "land-stale-forge",
            &[(
                "git/ref/heads/main",
                200,
                &format!(r#"{{"object":{{"sha":"{moved}"}}}}"#),
            )],
        );
        let trunk = crate::main_watch::Config {
            repo: String::from("o/r"),
            branch: String::from("main"),
            base: head.clone(),
            interval: 1,
        };
        let mut poll = crate::main_watch::Poll::default();
        let found = {
            let fixture = crate::rest::Fixture::at(&fixture);
            stale(
                &crate::config::ParseCache::off(),
                &fixture,
                &dir,
                &mut poll,
                &trunk,
                "main",
            )
        };
        assert_eq!(found.as_deref(), Some(moved));
        let unmoved = crate::rest::routed(
            "land-stale-unmoved",
            &[(
                "git/ref/heads/main",
                200,
                &format!(r#"{{"object":{{"sha":"{head}"}}}}"#),
            )],
        );
        let mut poll = crate::main_watch::Poll::default();
        assert_eq!(
            stale(
                &crate::config::ParseCache::off(),
                &crate::rest::Fixture::at(&unmoved),
                &dir,
                &mut poll,
                &trunk,
                "main"
            ),
            None
        );
    }
}

#[cfg(test)]
mod lap_tests {
    use super::{Basis, Progress, lap_progress, progress, progress_of, stalled, still};
    use crate::exit::ExitCode::{Internal, Success, Usage, Violation};
    use crate::pipeline::Step;

    /// CLOUD-2707: only a committed, pushed head outside the lap is advised
    /// toward `land`; the lap, a dirty tree, an unpushed head and an unreadable remote
    /// each run the gate.
    #[test]
    fn only_a_clean_pushed_head_outside_the_lap_is_before_land() {
        use super::{Placement, placement};
        assert_eq!(placement(false, 0, Some(true)), Placement::BeforeLand);
        assert_eq!(placement(true, 0, Some(true)), Placement::Lap, "the lap");
        assert_eq!(
            placement(false, 1, Some(true)),
            Placement::Iterating,
            "dirty"
        );
        assert_eq!(
            placement(false, 0, Some(false)),
            Placement::Iterating,
            "unpushed"
        );
        assert_eq!(
            placement(false, 0, None),
            Placement::Iterating,
            "unreadable"
        );
    }

    /// CLOUD-2371: only this branch's own superseded ready head is cancelled
    /// and re-drafted; every other state is left as it was.
    #[test]
    fn entry_reconcile_cancels_only_a_superseded_ready_head() {
        use super::{Reconcile, entry_reconcile};
        assert_eq!(
            entry_reconcile(None, "b", false, false),
            Reconcile::Leave,
            "no pull request"
        );
        assert_eq!(
            entry_reconcile(Some((false, "a")), "b", true, false),
            Reconcile::Leave,
            "a draft"
        );
        assert_eq!(
            entry_reconcile(Some((true, "b")), "b", false, false),
            Reconcile::Leave,
            "the head this run holds"
        );
        assert_eq!(
            entry_reconcile(Some((true, "a")), "b", false, false),
            Reconcile::Leave,
            "a head that is not an ancestor"
        );
        assert_eq!(
            entry_reconcile(Some((true, "a")), "b", true, false),
            Reconcile::AbandonAndRedraft {
                stale: String::from("a")
            },
            "a strict ancestor"
        );
    }

    /// CLOUD-2904 R7 (b): a start that finds the trunk at its own head records
    /// the landing (and so hands the dead run's lease back); a trunk elsewhere,
    /// or one nobody could read, laps as before.
    ///
    /// Fails by: answering a could-not-look as landed, which would retire a
    /// branch whose landing nobody saw, or never answering, which holds the
    /// lease to its TTL.
    #[test]
    fn a_start_with_the_trunk_at_its_head_records_the_landing() {
        use super::landed_at_entry;
        assert!(landed_at_entry(Some("b"), "b"), "the trunk holds the head");
        assert!(!landed_at_entry(Some("a"), "b"), "the trunk elsewhere");
        assert!(!landed_at_entry(None, "b"), "the trunk unreadable");
    }

    /// CLOUD-2904 R7 (a): a ready pull request on a head this clone's branch
    /// held before a rebase replaced it is re-drafted at the next start, so
    /// the only head left to ready is the one this run holds; a draft, or the
    /// head this run holds, is still left as it is.
    ///
    /// Fails by: `replaced` dropped from the guard, which answers `Leave` and
    /// leaves the replaced head's paid matrix running beside the new one.
    #[test]
    fn entry_reconcile_redrafts_a_ready_head_a_rebase_replaced() {
        use super::{Reconcile, entry_reconcile};
        assert_eq!(
            entry_reconcile(Some((true, "a")), "b", false, true),
            Reconcile::AbandonAndRedraft {
                stale: String::from("a")
            },
            "a replaced head"
        );
        assert_eq!(
            entry_reconcile(Some((false, "a")), "b", false, true),
            Reconcile::Leave,
            "a replaced head already a draft"
        );
        assert_eq!(
            entry_reconcile(Some((true, "b")), "b", false, true),
            Reconcile::Leave,
            "the head this run holds"
        );
    }

    /// CLOUD-2369: `beats` intervals of equal stamps after a move stall; one
    /// advance among them, too few observations, a missing record, or a stamp
    /// that never moved while watched does not.
    #[test]
    fn a_frozen_advance_stalls_and_a_moving_one_does_not() {
        // Same second, new phase name: still a move.
        let (t, s, u) = ("100 verify", "100 lint", "101 test");
        let run = |seen: &[&str]| {
            seen.iter()
                .fold(None, |run, at| still(run, Some((*at).to_owned())))
        };
        assert!(stalled(run(&[t, s, s, s]).as_ref(), 2));
        assert!(
            !stalled(run(&[t, s, s, u]).as_ref(), 2),
            "an advance resets the run"
        );
        assert!(
            !stalled(run(&[t, s, s]).as_ref(), 2),
            "too few observations"
        );
        assert!(
            !stalled(run(&[t, s, s, s]).as_ref(), 0),
            "a zero bound never fires"
        );
        assert!(
            !stalled(still(run(&[t, s, s]), None).as_ref(), 2),
            "a missing reading counts no beat"
        );
        assert!(
            stalled(
                still(still(run(&[t, s, s]), None), Some(s.to_owned())).as_ref(),
                2
            ),
            "and does not erase that the gate reported"
        );
        assert!(
            !stalled(run(&[t, t, t, t, t]).as_ref(), 2),
            "a token that never moved is a gate that does not report"
        );
    }

    /// CLOUD-2369: a verify whose gate was cancelled for stalling ends the
    /// landing; the same exit 3 without the stall is a reclaimed gate, which
    /// laps.
    #[test]
    fn a_stalled_verify_stops_the_landing() {
        assert_eq!(
            lap_progress(Step::Verify, Internal, true, None, Basis::Own),
            Progress::Stop
        );
        assert_eq!(
            lap_progress(Step::Verify, Internal, false, None, Basis::Own),
            Progress::Lap
        );
    }

    /// **The discriminating claim: a refusal a rebase would clear laps, and one
    /// it would not stops.**
    ///
    /// Asserted as the whole table rather than as two cases, because the design
    /// is the SPLIT rather than either side of it. A version that lapped on
    /// everything and a version that stopped on everything both satisfy any
    /// single case here; only the pairing rules both out.
    #[test]
    fn a_refusal_a_rebase_would_clear_laps_and_one_it_would_not_stops() {
        // Stops: the tree's own answer. Lapping re-runs a gate against the same
        // commits to reach the same verdict, paying it again each time.
        assert_eq!(progress(Step::Replay, Violation), Progress::Stop);
        assert_eq!(progress(Step::Verify, Violation), Progress::Stop);

        // Laps: the base moved, or nobody has answered. The next replay is the
        // remedy for all three.
        assert_eq!(progress(Step::Push, Violation), Progress::Lap);
        assert_eq!(progress(Step::Wait, Violation), Progress::Lap);
        assert_eq!(progress(Step::FastForward, Violation), Progress::Lap);
    }

    /// A refused fast-forward is staleness wearing a refusal's clothes.
    ///
    /// The bot refuses when the head stopped being a direct descendant, which is
    /// a fact about the BASE. Stopping on it would halt a branch whose only
    /// problem is that trunk advanced — and the mirror error, reading every
    /// non-success as "main moved", is what CLOUD-413 measured going wrong twice
    /// over across 24 laps. The readings stay apart; the remedy is one lap.
    #[test]
    fn a_refused_fast_forward_laps_because_it_is_a_fact_about_the_base() {
        assert_eq!(progress(Step::FastForward, Violation), Progress::Lap);
        assert_ne!(progress(Step::FastForward, Violation), Progress::Stop);
    }

    /// Could-not-look means two different things, and which step said it decides.
    ///
    /// From `wait` and `fast-forward` it is the loop's ordinary state — exit `3`
    /// is first-class on those two. From `replay` and `push` it is a clone or a
    /// remote this lap cannot read, and there is nothing to lap toward.
    ///
    /// **`Verify` MOVED SIDES, AND THIS CASE IS WHY THE BUG SURVIVED**
    /// (CLOUD-1586). It asserted `Stop`, so the table and the suite agreed with
    /// each other and disagreed with three doc comments and the whole
    /// `GateReclaims` budget. A case can pin a defect as firmly as it pins a
    /// property; what tells them apart is whether anything else in the tree
    /// claims otherwise, and here `run_land_verify`, `verify_raced` and
    /// `Refusal::Moved`'s own doc all did.
    #[test]
    fn could_not_look_laps_only_where_it_means_nobody_has_answered_yet() {
        assert_eq!(progress(Step::Wait, Internal), Progress::Lap);
        assert_eq!(progress(Step::FastForward, Internal), Progress::Lap);
        // `run_land_verify` codes ONLY `Refusal::Moved` `Internal`, so this cell
        // is "the base moved under the gate" and a replay is the whole remedy.
        assert_eq!(progress(Step::Verify, Internal), Progress::Lap);

        assert_eq!(progress(Step::Replay, Internal), Progress::Stop);
        assert_eq!(progress(Step::Push, Internal), Progress::Stop);
    }

    /// **A GATE'S `2` WITH NO BASE TO READ IS A REFUSAL OF THE TREE** (CLOUD-843),
    /// and a mutant that laps on an unconfirmed move reddens here.
    ///
    /// The consumer's `verify` no longer re-numbers a policy verdict to `1`, so a
    /// `2` is not by itself evidence that trunk moved; reading it as that is
    /// CLOUD-407's lap-to-the-backstop over a refused tree.
    #[test]
    fn an_unconfirmed_move_is_a_refusal_of_the_tree() {
        let claimed = super::Verified::Refused {
            sha: String::from("abc"),
            cause: super::Refusal::Moved,
        };
        assert_eq!(
            super::confirmed(&crate::rest::Fixture::live(), claimed, None),
            super::Verified::Refused {
                sha: String::from("abc"),
                cause: super::Refusal::Tree,
            },
            "a claim about the base that nothing confirmed stops the lap"
        );
    }

    /// The mirror: confirmation reaches the ONE cause it exists for. A clean gate,
    /// a refusal of the tree and an environment refusal pass through untouched.
    #[test]
    fn confirmation_leaves_every_other_answer_alone() {
        let untouched = [
            super::Verified::Clean(String::from("abc")),
            super::Verified::Refused {
                sha: String::from("abc"),
                cause: super::Refusal::Tree,
            },
            super::Verified::Refused {
                sha: String::from("abc"),
                cause: super::Refusal::Environment {
                    remedy: String::from("reclaim"),
                },
            },
        ];
        for verified in untouched {
            assert_eq!(
                super::confirmed(&crate::rest::Fixture::live(), verified.clone(), None),
                verified
            );
        }
    }

    /// AND THE GATE'S OWN VERDICT STILL STOPS, which is the anti-vacuity half.
    ///
    /// Without it, "`Verify` laps on `Internal`" could be satisfied by a table
    /// that lapped on everything from `Verify` — and a refused tree lapping is
    /// the loop spending its budget re-proving a defect.
    #[test]
    fn a_refused_tree_still_stops_the_lap() {
        assert_eq!(progress(Step::Verify, Violation), Progress::Stop);
        assert_ne!(progress(Step::Verify, Violation), Progress::Lap);
    }

    /// **THE UNQUALIFIED TABLE IS NOT THE WHOLE ANSWER ANY MORE** (CLOUD-1306).
    ///
    /// [`progress`] above is the base table and still stops, which is correct for
    /// a branch on trunk. [`progress_of`] is the qualified reading the driver
    /// actually takes, and over a borrowed base it laps — because the tree that
    /// refused is this branch's commits replayed onto a LEASE HOLDER's unlanded
    /// ones, so the refusal has two candidate causes and the exit code separates
    /// neither.
    ///
    /// This is deliberately the same shape as the `Wait`/`Red` qualifier beside
    /// it: the base table carries the general answer and the qualifier reaches
    /// exactly one cell. Keeping the general answer as `Stop` is what makes the
    /// premise case above still meaningful.
    #[test]
    fn a_refused_tree_over_a_borrowed_base_laps_instead_of_blaming_this_branch() {
        assert_eq!(
            progress_of(Step::Verify, Violation, None, Basis::Borrowed),
            Progress::Lap,
            "a refusal over somebody else's base is not yet this branch's verdict"
        );
    }

    /// The premise for the case above: the qualifier must not swallow the cell.
    ///
    /// Without this, "stop attributing failures to the author" is implementable as
    /// "never stop", which is the dead-gate class — a branch with a genuinely
    /// broken tree would lap until its budget ran out and then report exhaustion
    /// rather than the defect it actually has.
    #[test]
    fn a_refused_tree_on_its_own_base_still_stops_under_the_qualifier() {
        assert_eq!(
            progress_of(Step::Verify, Violation, None, Basis::Own),
            Progress::Stop,
            "on trunk the gate answers about THIS tree, and no rebase clears it"
        );
    }

    /// The qualifier reaches ONE cell, and the neighbours prove it.
    ///
    /// `Basis` is read on every step, so a qualifier written one match arm too
    /// wide would turn a refused replay or a refused ready into a lap — and both
    /// of those are statements no rebase clears, exactly as before.
    #[test]
    fn the_borrowed_base_qualifier_does_not_reach_the_other_stops() {
        for step in [Step::Replay, Step::Ready] {
            assert_eq!(
                progress_of(step, Violation, None, Basis::Borrowed),
                progress(step, Violation),
                "{step:?} must answer the same whoever's base this is"
            );
        }
    }

    /// **The freshness probe fails OPEN, which is the opposite of every gate in
    /// this module and is the whole of its correctness.**
    ///
    /// It is an economy, not a gate: it exists to avoid spending a CI matrix on
    /// a head whose base moved. A ref read that did not answer is not evidence
    /// the base moved, so reading could-not-look as "stale" would stop a landing
    /// to save a matrix — the wrong trade in the wrong direction, and the one a
    /// fail-closed reading makes by default.
    ///
    /// Driven over a path that is not a repository, which is the strongest form
    /// of could-not-look this suite can produce without a network: `resolve_ref`
    /// cannot answer and the conditional read reaches no forge.
    #[test]
    fn the_freshness_probe_reads_could_not_look_as_carry_on_rather_than_as_stale() {
        let dir = std::env::temp_dir().join("batten-land-stale-no-remote");
        let trunk = crate::main_watch::Config {
            repo: String::from("nobody/nothing"),
            branch: String::from("main"),
            base: String::new(),
            interval: 1,
        };

        assert_eq!(
            super::stale(
                &crate::config::ParseCache::off(),
                &crate::rest::Fixture::live(),
                &dir,
                &mut crate::main_watch::Poll::default(),
                &trunk,
                "refs/heads/main"
            ),
            None,
            "a probe that could not look must not report the base as moved"
        );
    }

    /// **The raced wait TERMINATES when neither arm answers, and this case is
    /// here because the failure it pins is a HANG rather than a wrong verdict.**
    ///
    /// Both arms send on clones of one channel and the outer handle stays live
    /// in this function's frame. Forget to drop it and `recv()` waits on a
    /// sender that will never send — for ever, inside a `thread::scope` that has
    /// already joined both arms. No assertion catches that; only the suite not
    /// coming back does. So the case is written to reach exactly that state:
    /// `asks: 1`, a forge nothing can reach, so both arms exhaust their count
    /// and close their clones without answering.
    ///
    /// It also pins the direction of an unanswered race. `Unanswered` is a
    /// could-not-look and never a verdict — a lap that read an unreachable forge
    /// as "green" would fast-forward on nothing, and one that read it as "stale"
    /// would burn a lap per network hiccup.
    #[test]
    fn a_race_neither_arm_answers_returns_rather_than_waiting_on_a_sender() {
        // THE FORGE IS THE CASE'S, NOT THE NETWORK'S (CLOUD-2936). Dialled for
        // real, whichever arm's first read came back first decided whether the
        // trunk arm reached its pause: on two recordings of unchanged code it
        // ran `pause_until`'s sleep on one and not the other. Through the
        // race's own seam each read is an answer the case chose and the pause
        // returns at once, so an arm that loses runs nothing the winner's
        // order could add.
        let config = crate::pr_watch::Config {
            sha: String::from("0000000000000000000000000000000000000000"),
            repo: String::from("nobody/nothing"),
            interval: 1,
            progress: None,
        };
        let roster = crate::checks_green::Roster {
            required: vec![String::from("ci")],
            absent_ok: Vec::new(),
            answered: vec![String::from("success")],
            fanin: None,
        };
        let trunk = crate::main_watch::Config {
            repo: String::from("nobody/nothing"),
            branch: String::from("main"),
            base: String::from("1111111111111111111111111111111111111111"),
            interval: 1,
        };
        // NO ASK COUNT ENDS IT ANY MORE (CLOUD-2253 A2): a repository the forge
        // will not serve is a refusal, named on the first ask, and a forge that
        // answers nothing at all is the could-not-look fault. Neither is a
        // verdict about the work.
        let race = |checks: &(dyn Fn(Option<&str>) -> Option<crate::rest::Answer> + Sync)| {
            let unread = |_: Option<&str>| -> Option<crate::rest::Answer> { None };
            super::raced(
                (&config, &roster, &trunk),
                false,
                &|_| (),
                &mut Vec::new(),
                &super::Waiting {
                    checks,
                    trunk: &unread,
                    pause: &|_: f64, _: &std::sync::atomic::AtomicBool| (),
                    primed: None,
                    pull: None,
                    suites: None,
                },
            )
            .ok()
            .map(|(waited, _)| waited)
        };
        let refused = race(&|_: Option<&str>| Some(super::mutate_tests::answer(404, "{}")));
        assert!(
            matches!(refused, Some(super::Waited::Refused { status: 404 })),
            "a repository the forge will not serve is a refusal: {refused:?}"
        );
        let silent = race(&|_: Option<&str>| -> Option<crate::rest::Answer> { None });
        assert!(
            matches!(silent, Some(super::Waited::Unread)),
            "a forge that answers nothing is could-not-look: {silent:?}"
        );
    }

    /// Anti-vacuity: a misconfiguration stops everywhere, and success never does.
    ///
    /// Without the first half, `Usage` would lap and the loop would spend its
    /// whole count asking a question no lap can answer. Without the second, a
    /// table that stopped on everything would pass every case above.
    #[test]
    fn a_misconfiguration_stops_every_step_and_success_stops_none() {
        for step in [
            Step::Replay,
            Step::Verify,
            Step::Push,
            Step::Wait,
            Step::FastForward,
        ] {
            assert_eq!(
                progress(step, Usage),
                Progress::Stop,
                "{step:?} must not lap over a clone it cannot be configured to answer"
            );
            assert_ne!(
                progress(step, Success),
                Progress::Stop,
                "{step:?} answering cleanly is never a stop"
            );
        }
        assert_eq!(progress(Step::FastForward, Success), Progress::Landed);
    }
}

#[cfg(test)]
// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {

    /// Fails by: lap mode read off the pid alone, so a suite case's fixture,
    /// whose store is its own, never publishes its passes; or a lap's own
    /// step, whose store is the lap's, leaving lap mode.
    #[test]
    fn only_a_process_over_the_laps_own_store_is_in_the_lap() {
        let dir = crate::scratch::scratch("in-lap-for");
        let lap = dir.join("lap.git");
        let fixture = dir.join("fixture.git");
        std::fs::create_dir_all(&lap).unwrap();
        std::fs::create_dir_all(&fixture).unwrap();
        assert!(
            super::in_lap_for(true, Some(&lap), Some(&lap)),
            "the lap's own step"
        );
        assert!(
            !super::in_lap_for(true, Some(&lap), Some(&fixture)),
            "a fixture under a lap"
        );
        assert!(
            !super::in_lap_for(true, None, Some(&lap)),
            "a pid with no store"
        );
        assert!(
            !super::in_lap_for(false, Some(&lap), Some(&lap)),
            "no lap at all"
        );
    }

    /// A `Current` replay over an unmoved tip STOPS AT ONCE (CLOUD-1353): the
    /// head already contains the remote the push lost to, so retrying spins.
    ///
    /// Fails by: `current-unmoved-retries`, which retries regardless.
    #[test]
    fn a_current_replay_over_an_unmoved_tip_stops_at_once() {
        use super::{AfterRace, Replay, after_race};
        assert_eq!(after_race(&Replay::Current, false), AfterRace::Stop);
        assert_eq!(after_race(&Replay::Current, true), AfterRace::Retry);
        let replayed = Replay::Replayed {
            head: String::from("h"),
            commits: 1,
            from: String::from("f"),
        };
        assert_eq!(after_race(&replayed, false), AfterRace::Retry);
    }

    /// THE STALL'S PROGRESS IS READ ONCE A BEAT, NOT ONCE A RED READING: under a
    /// four-second beat and the one-second red cadence, tick `0` comes round
    /// every fourth tick and on no other, and a one-tick beat reads it every
    /// tick (CLOUD-2253 C12).
    ///
    /// Fails by: the tick never advancing, so progress is read every red tick
    /// and a gate stalls after `beats` seconds rather than `beats` beats
    /// (CLOUD-2789).
    #[test]
    fn the_stalls_progress_is_read_once_a_beat() {
        use super::{RED_EVERY, next_tick, ticks_per_beat};
        let ticks = ticks_per_beat(std::time::Duration::from_secs(4), RED_EVERY);
        assert_eq!(ticks, 4);
        let read: Vec<u32> = std::iter::successors(Some(0), |&at| Some(next_tick(at, ticks)))
            .take(9)
            .collect();
        assert_eq!(read, [0, 1, 2, 3, 0, 1, 2, 3, 0]);
        assert_eq!(next_tick(0, 1), 0, "a one-tick beat reads every tick");
    }

    #[cfg(test)]
    /// A HELD LAP ENDS ONLY ON A FINAL VERIFY (CLOUD-2783): green holds with
    /// `0`, refused with `2`; a verify's `3` laps as it does unheld, and no
    /// other step holds, so the replay still runs and nothing after the verify
    /// is entered.
    ///
    /// Fails by: a hold on a could-not-look verify (it would report a lap that
    /// decided nothing), or on any step but verify.
    #[test]
    fn held_after_ends_a_held_lap_only_on_a_final_verify() {
        use super::held_after;
        use crate::exit::ExitCode;
        use crate::pipeline::Step;
        assert_eq!(
            held_after(Step::Verify, ExitCode::Success),
            Some(ExitCode::Success)
        );
        assert_eq!(
            held_after(Step::Verify, ExitCode::Violation),
            Some(ExitCode::Violation)
        );
        assert_eq!(held_after(Step::Verify, ExitCode::Internal), None);
        assert_eq!(held_after(Step::Verify, ExitCode::Usage), None);
        for step in [
            Step::Replay,
            Step::Lease,
            Step::Push,
            Step::Ready,
            Step::Wait,
        ] {
            assert_eq!(held_after(step, ExitCode::Success), None, "{step:?}");
        }
    }

    /// Fails by: `Hold::after` answering `None` for a held landing, so a
    /// final verify never ends a held lap; or answering for an unheld one
    /// (CLOUD-2789).
    #[test]
    fn only_a_held_landing_ends_on_its_final_verify() {
        use super::Hold;
        use crate::exit::ExitCode;
        use crate::pipeline::Step;
        assert_eq!(
            Hold::new(true).after(Step::Verify, ExitCode::Violation),
            Some(ExitCode::Violation)
        );
        assert_eq!(
            Hold::new(false).after(Step::Verify, ExitCode::Success),
            None
        );
    }

    /// The held line names the head, the entry, and each step in the order run.
    #[test]
    fn a_held_line_carries_every_phase_in_order() {
        use super::held_line;
        use crate::pipeline::Step;
        assert_eq!(
            held_line("abc", 12, &[(Step::Replay, 34), (Step::Verify, 56)]),
            format!(
                "held abc entry-ms=12 {}-ms=34 {}-ms=56",
                Step::Replay.as_str(),
                Step::Verify.as_str()
            )
        );
    }

    /// EVERY STEP HAS A DISTINCT, STABLE PHASE TOKEN.
    ///
    /// Distinct because `task::stamp_for` only moves a stamp when the VALUE
    /// changes, so two steps sharing a token would leave `phase_since` frozen
    /// across the pair — and `lease::progress_of` reads that as no progress,
    /// which is the wrong direction: a live holder reported stalled is one a
    /// sibling may reclaim the lease from.
    ///
    /// Stable because the registry is a store another process reads, possibly
    /// written by an older build. Deriving these from `Debug` would let a rename
    /// move a stored phase silently, which is what the written-out match refuses.
    #[test]
    fn every_step_registers_under_its_own_token() {
        let steps = [
            Step::Replay,
            Step::Verify,
            Step::Lease,
            Step::Ready,
            Step::Push,
            Step::Wait,
            Step::FastForward,
        ];
        let tokens: std::collections::BTreeSet<&str> =
            steps.iter().map(|step| step.as_str()).collect();
        assert_eq!(
            tokens.len(),
            steps.len(),
            "two steps sharing a token freeze `phase_since` across the pair: {tokens:?}"
        );
        for token in &tokens {
            assert!(
                !token.is_empty() && token.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "a phase is a token another process matches, not a label: {token:?}"
            );
        }
    }

    use super::*;
    use crate::exec::Boundary;

    /// The verify family writes the same four columns every other family does.
    ///
    /// **AND BOTH REFUSAL CAUSES WRITE THE SAME LINE**, which is the assertion
    /// that stops the operator's diagnosis leaking into a predicate's input. The
    /// two arms are here for that rather than for coverage.
    #[test]
    fn every_verify_outcome_writes_four_columns_led_by_the_kind() {
        for outcome in [
            Verified::Clean(String::from("abc1234")),
            Verified::Refused {
                sha: String::from("abc1234"),
                cause: Refusal::Tree,
            },
            Verified::Refused {
                sha: String::from("abc1234"),
                cause: Refusal::Environment {
                    remedy: String::from("disk-full: reclaim something"),
                },
            },
        ] {
            let line = outcome.line();
            let columns: Vec<&str> = line.split(' ').collect();
            assert_eq!(columns.len(), 4, "four columns exactly, got {line:?}");
            assert_eq!(columns[0], "verify", "the kind column leads: {line:?}");
        }
        // THE CAUSE IS NOT IN THE RECORD, stated as an equality rather than left
        // to the shape check above — which four arbitrary columns would satisfy.
        assert_eq!(
            Verified::Refused {
                sha: String::from("abc1234"),
                cause: Refusal::Tree,
            }
            .line(),
            Verified::Refused {
                sha: String::from("abc1234"),
                cause: Refusal::Environment {
                    remedy: String::from("disk-full: reclaim something"),
                },
            }
            .line(),
            "the operator's diagnosis must not reach a predicate's input"
        );
    }

    /// NO DEFAULT COMMAND, asserted rather than described. A default would be a
    /// consumer's task name compiled into this crate, which non-negotiable rule
    /// 1 forbids — and the failure mode of guessing one is worse than refusing,
    /// because a lap would report a gate as clean having run something else.
    #[test]
    fn an_unconfigured_verify_command_refuses_rather_than_guessing() {
        let Err(problem) = verify(
            (&crate::config::ParseCache::off(), "work"),
            (
                &crate::mutate::schema::RunSuite::default(),
                &crate::fixture_root::fixture_root(
                    "an_unconfigured_verify_command_refuses_rather_than_guessing",
                ),
            ),
            &[],
            &[],
            &[],
            &Boundary::Group,
            None,
        ) else {
            panic!("an empty command must refuse rather than run something");
        };
        assert!(
            format!("{problem}").contains("does not know what verifying means"),
            "the refusal names the missing configuration: {problem}"
        );
    }

    /// The push family writes the same four columns every other family does.
    ///
    /// Asserted here rather than trusted, for `Replay`'s reason one family over:
    /// a module narrows on column zero and splits on four, so a family that
    /// shipped three columns would be read through the wrong lens by every
    /// predicate over this store rather than by its own.
    #[test]
    fn every_push_outcome_writes_four_columns_led_by_the_kind() {
        for outcome in [Pushed::Landed(String::from("abc1234")), Pushed::Raced] {
            let line = outcome.line();
            let columns: Vec<&str> = line.split(' ').collect();
            assert_eq!(columns.len(), 4, "four columns exactly, got {line:?}");
            assert_eq!(columns[0], "push", "the kind column leads: {line:?}");
        }
    }

    /// The four columns the vendored module reads, pinned on this side too.
    ///
    /// The writer and the reader are deliberately not each other's authority —
    /// the module ships into every consumer's binary and this is one consumer —
    /// so the layout is asserted at both ends rather than derived at one.
    #[test]
    fn every_outcome_writes_four_columns_led_by_the_kind() {
        for outcome in [
            Replay::Conflicted {
                commit: String::from("abc1234"),
                paths: vec![String::from("shared.txt")],
            },
            Replay::Current,
            Replay::Replayed {
                head: String::from("def5678"),
                commits: 1,
                from: String::from("abc1234"),
            },
        ] {
            let line = outcome.line();
            let columns: Vec<&str> = line.split(' ').collect();
            assert_eq!(columns.len(), 4, "four columns exactly, got {line:?}");
            assert_eq!(columns[0], "rebase", "the kind column leads: {line:?}");
        }
    }

    /// A conflict names the commit and the first path, and nothing else.
    #[test]
    fn a_conflict_records_a_pointer_and_never_a_hunk() {
        let line = Replay::Conflicted {
            commit: String::from("abc1234"),
            paths: vec![String::from("shared.txt"), String::from("other.txt")],
        }
        .line();
        assert_eq!(line, "rebase conflicted abc1234 shared.txt");
    }

    /// A CONFLICT WITH NO PATH still writes four columns, with `-` where the
    /// pointer would be. An empty column would shift every column after it, and
    /// the reader's own length check would then skip the line entirely — turning
    /// the loop's one human stop into silence.
    #[test]
    fn a_conflict_with_no_path_keeps_the_column_count() {
        let line = Replay::Conflicted {
            commit: String::from("abc1234"),
            paths: Vec::new(),
        }
        .line();
        assert_eq!(line, "rebase conflicted abc1234 -");
    }

    /// The two clean outcomes are distinguishable from each other and from a
    /// conflict — a replay that minted a sha, and one that had nothing to mint.
    #[test]
    fn the_clean_outcomes_are_told_apart() {
        assert_eq!(Replay::Current.line(), "rebase current - -");
        assert_eq!(
            Replay::Replayed {
                head: String::from("def5678"),
                commits: 3,
                from: String::from("abc1234"),
            }
            .line(),
            "rebase replayed def5678 abc1234"
        );
    }

    #[test]
    fn a_remote_reference_resolves_to_its_tracking_ref() {
        assert_eq!(
            crate::lease::tracking_ref(
                &batten_ambient::host::HostEnv::default().sealed(),
                "refs/heads/main"
            ),
            "refs/remotes/origin/main"
        );
        assert_eq!(
            crate::lease::tracking_ref(&batten_ambient::host::HostEnv::default().sealed(), "main"),
            "refs/remotes/origin/main"
        );
    }

    /// A wait line carries four columns led by its kind, like a replay line.
    #[test]
    fn every_wait_answer_writes_four_columns_led_by_the_kind() {
        for answer in [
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
        ] {
            let line = answer.line();
            let columns: Vec<&str> = line.split(' ').collect();
            assert_eq!(columns.len(), 4, "four columns exactly, got {line:?}");
            assert_eq!(columns[0], "wait", "the kind column leads: {line:?}");
        }
    }

    /// **THE LOSER IS WRITTEN AS COULD-NOT-LOOK, and that is what makes the race
    /// legible.** An arm abandoned unread records `-` rather than being omitted:
    /// omitting it would make a lap that raced properly and a lap that read both
    /// sides produce records nothing can tell apart.
    #[test]
    fn a_voided_loser_records_could_not_look_rather_than_vanishing() {
        assert_eq!(
            Answered {
                arm: Arm::Stale,
                verdict: None,
                sha: String::from("abc1234"),
            }
            .line(),
            "wait stale - abc1234"
        );
        assert_eq!(
            Answered {
                arm: Arm::Green,
                verdict: Some(String::from("success")),
                sha: String::from("abc1234"),
            }
            .line(),
            "wait green success abc1234"
        );
    }

    /// The two arms are distinguishable, which is what lets a module count
    /// ANSWERING ARMS rather than recorded lines.
    #[test]
    fn the_two_arms_carry_different_tokens() {
        assert_ne!(Arm::Green.token(), Arm::Stale.token());
    }

    /// `|`-separated argvs, and the separator is not a comma for a reason.
    #[test]
    fn a_declared_gate_list_decodes_to_one_argv_per_entry() {
        assert_eq!(
            super::body_gates("mise run deferral-check|mise run closing-key-check"),
            vec![
                vec![
                    String::from("mise"),
                    String::from("run"),
                    String::from("deferral-check")
                ],
                vec![
                    String::from("mise"),
                    String::from("run"),
                    String::from("closing-key-check")
                ],
            ],
            "a comma would give one argv per WORD"
        );
    }

    /// An empty entry is dropped rather than becoming an empty argv.
    ///
    /// Load-bearing rather than tidy: `ready` treats an unrunnable gate as a
    /// refusal, so an empty argv would stop every lap on a trailing separator.
    #[test]
    fn a_stray_separator_does_not_become_a_gate_that_cannot_run() {
        assert!(super::body_gates("").is_empty());
        assert!(super::body_gates("  |  ").is_empty());
        assert_eq!(super::body_gates("one|").len(), 1);
    }

    /// **THE TWO DIRECTIONS, and they are opposite on purpose.**
    ///
    /// An empty body is a PASS — the body is fetched from a forge, and one this
    /// never saw is not evidence about what the author wrote, which is the
    /// predecessor's `[[ -n "$body" ]] &&`. A declared gate that cannot run is a
    /// REFUSAL — `mise run <task>` for a task that does not exist exited
    /// non-zero, and treating it as clean is how a renamed gate goes dead.
    ///
    /// Asserted as the pair, because a version that passed on both and a version
    /// that refused on both each satisfy one half.
    #[test]
    fn an_unseen_body_passes_and_an_unrunnable_gate_refuses() {
        let root = std::env::temp_dir();
        let gate = vec![vec![String::from(
            "batten-no-such-program-for-the-ready-phase",
        )]];

        assert_eq!(
            super::ready(
                &crate::config::ParseCache::off(),
                &root,
                &gate,
                "   \n ",
                &[]
            ),
            super::Readied::Clear,
            "a body the fetch never produced says nothing, so there is nothing to judge"
        );

        assert_eq!(
            super::ready(
                &crate::config::ParseCache::off(),
                &root,
                &gate,
                "Closes CLOUD-1",
                &[]
            ),
            super::Readied::Unrunnable {
                gate: String::from("batten-no-such-program-for-the-ready-phase"),
            },
            "a declared gate that cannot run has not passed"
        );
    }

    /// **THE POINTER NAMES THE GATE, NOT THE RUNNER.**
    ///
    /// This read `argv.first()`, which is `mise` for every gate this consumer
    /// declares — so a refusal from `deferral-check` and one from
    /// `closing-key-check` produced the identical pointer and neither said which
    /// had refused. A value that is constant across every possible finding
    /// carries no information about which one occurred, which is the same
    /// objection this crate makes to a fallback that cannot fail.
    ///
    /// Driven through `Unrunnable` because that arm needs no live gate: the
    /// label is built before the spawn is attempted, so it is the same string
    /// either arm would carry.
    #[test]
    fn a_refusal_names_the_whole_gate_rather_than_the_task_runner() {
        let root = std::env::temp_dir();
        let gate = vec![vec![
            String::from("batten-no-such-runner-for-the-ready-phase"),
            String::from("run"),
            String::from("closing-key-check"),
        ]];

        assert_eq!(
            super::ready(
                &crate::config::ParseCache::off(),
                &root,
                &gate,
                "Closes CLOUD-1",
                &[]
            ),
            super::Readied::Unrunnable {
                gate: String::from(
                    "batten-no-such-runner-for-the-ready-phase run closing-key-check"
                ),
            },
            "the pointer must distinguish two gates the same runner invokes"
        );
    }

    /// **THE BET REACHES A BODY GATE, AND FOR ITS WHOLE LIFE IT DID NOT**
    /// (CLOUD-1770).
    ///
    /// `BATTEN_SPEC_BASE` is the boundary `claimed-keys` narrows the commit range
    /// on. It was published into `verify`'s child environment alone, so
    /// `closing-key-check` — a LATER step delegating to that same reader — saw no
    /// bet and counted the lease holder's borrowed commits as keys this branch
    /// had served and stranded. Measured over one session: two lease acquisitions
    /// taken, spent on a 21–28 minute gate, and handed straight back.
    ///
    /// The gate here is `sh -c` over the variable, so its verdict is a fact about
    /// the CHILD's environment rather than about this process's — a case reading
    /// `std::env::var` would pass against the defect it exists to catch.
    #[test]
    fn a_body_gate_is_told_which_base_the_lap_borrowed() {
        let root = std::env::temp_dir();
        let gate = vec![vec![
            String::from("sh"),
            String::from("-c"),
            String::from("test -n \"$BATTEN_SPEC_BASE\""),
        ]];
        let published = vec![(
            String::from(crate::speculation::PUBLISHED_AS),
            Some(String::from("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")),
        )];
        // A lap with NO bet, spelled as the removal it has to be. `&[]` would
        // leave whatever the parent exported in place — and this suite runs
        // inside a `land` gate that exports exactly this variable, which is how
        // the first version of this case failed against its own subject.
        let unpublished = vec![(String::from(crate::speculation::PUBLISHED_AS), None)];

        assert_eq!(
            super::ready(
                &crate::config::ParseCache::off(),
                &root,
                &gate,
                "Closes CLOUD-1",
                &published
            ),
            super::Readied::Clear,
            "a speculative lap must tell its body gates which base it borrowed"
        );

        // **THE MIRROR, and without it the case above passes on any environment
        // that happens to carry the variable** — a developer's shell, an outer
        // `land`, or a sibling test leaking one. That is not hypothetical: this
        // suite runs as a child of the gate `mise run land` drives, which
        // publishes this very variable, and the first version of this case read
        // that outer bet and failed.
        //
        // So "no bet" is an explicit REMOVAL rather than an omission, and the
        // mechanism now matches the claim: publication is a function of the bet.
        assert!(
            matches!(
                super::ready(
                    &crate::config::ParseCache::off(),
                    &root,
                    &gate,
                    "Closes CLOUD-1",
                    &unpublished
                ),
                super::Readied::Refused { .. }
            ),
            "a lap carrying no bet must publish no base"
        );
    }

    /// A conflicted path is named with its candidate or said to have none, and
    /// the resolve line follows only where some candidate exists.
    #[test]
    fn a_proposal_names_every_path_and_the_resolve_line_only_with_a_candidate() {
        let proposed = crate::gitwrite::Candidate {
            path: String::from("a.toml"),
            proposal: Some((
                std::path::PathBuf::from("/tmp/p/a.toml"),
                vec![
                    crate::propose::Shape::CommentOnly,
                    crate::propose::Shape::ListUnion,
                ],
            )),
        };
        let bare = crate::gitwrite::Candidate {
            path: String::from("b.rs"),
            proposal: None,
        };
        let lines = super::proposal_lines("main", &[proposed, bare.clone()]);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(
            lines[0],
            "land: proposed a.toml (comment-only,list-union) at /tmp/p/a.toml"
        );
        assert!(
            lines[1].starts_with("land: no candidate for b.rs"),
            "{lines:?}"
        );
        assert!(
            lines[2].contains("batten land replay main --resolve"),
            "{lines:?}"
        );
        assert_eq!(super::proposal_lines("main", &[bare]).len(), 1);
    }

    /// A merge-free range on the tip is linear under either rule, and a head the
    /// tip does not reach is behind.
    #[test]
    fn a_range_with_no_merge_is_linear_and_an_older_head_is_behind() {
        let root = crate::scratch::scratch("land-linear");
        crate::gitwrite::init_on_main(&root).unwrap();
        let head = || {
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &root,
                "HEAD",
            )
            .unwrap()
            .unwrap()
        };
        crate::gitwrite::commit_paths(&root, &[], "one").unwrap();
        let tip = head();
        crate::gitwrite::commit_paths(&root, &[], "two").unwrap();
        let work = head();
        for requires in [true, false] {
            assert_eq!(
                super::linearity(
                    &crate::config::ParseCache::off(),
                    &root,
                    &tip,
                    &work,
                    requires
                ),
                super::Linearity::Linear
            );
            assert_eq!(
                super::linearity(
                    &crate::config::ParseCache::off(),
                    &root,
                    &work,
                    &tip,
                    requires
                ),
                super::Linearity::Behind
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Fails by: a line handed to the record's public door never written, so
    /// the branch's lap record reads back without it.
    #[test]
    fn a_recorded_line_reads_back_from_the_branchs_lap_record() {
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-record-line");
        crate::gitwrite::init_on_main(&root).unwrap();
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        assert!(
            super::branch_lap_lines(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &root,
                "work"
            )
            .is_empty()
        );
        super::record_line(
            &batten_ambient::host::current().unwrap_or_default(),
            (&batten_facts::unit_store::OnDisk, &files),
            &root,
            "work",
            "engine used x",
        )
        .unwrap();
        assert_eq!(
            super::branch_lap_lines(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &root,
                "work"
            ),
            [String::from("engine used x")]
        );
    }

    /// Fails by: the lap record written past the run's filesystem, so the line
    /// lands on the disk and the run's own store reads back without it.
    #[test]
    fn a_recorded_line_lands_only_in_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let root = crate::scratch::scratch("land-record-line-held");
        crate::gitwrite::init_on_main(&root).unwrap();
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        let files = crate::fsio::files::Memory::default();
        super::record_line(
            &batten_ambient::host::current().unwrap_or_default(),
            (&batten_facts::unit_store::OnDisk, &files),
            &root,
            "work",
            "engine used x",
        )
        .unwrap();
        let git_dir =
            crate::git::store_git_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
                .unwrap();
        let record =
            crate::recorder::record_path(&git_dir, crate::config_model::LAP_RECORD, "work", None);
        assert_eq!(
            files.source_text(&record).ok().as_deref(),
            Some("engine used x\n"),
            "the line is in the run's filesystem"
        );
        assert!(
            super::branch_lap_lines(
                &batten_ambient::host::current().unwrap_or_default(),
                &crate::fsio::files::Disk,
                &root,
                "work"
            )
            .is_empty(),
            "and nothing reached the disk"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CLOUD-2970 parts 1 and 9: a wait's entry line reaches the lap record
    /// of the branch `HEAD` names, and the five phases a kill can land in each
    /// have a name while the rest have none.
    ///
    /// Fails by: an entry line written under another branch or not at all, or
    /// a phase that records nothing as it is entered.
    #[test]
    fn a_waits_entry_line_reaches_the_branch_head_names() {
        use crate::pipeline::Step;
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-wait-entry");
        crate::gitwrite::init_on_main(&root).unwrap();
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        crate::recorder::record_wait_entry(
            &batten_ambient::host::current().unwrap_or_default(),
            &batten_facts::unit_store::OnDisk,
            &files,
            &root,
            "ci abc",
        );
        // EVERY WAIT IS TIMED (`5ba3d6bdc`): an `at <ms>` line goes first, so
        // the wait stays the record's last line.
        let lines = super::branch_lap_lines(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            "main",
        );
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0]
                .strip_prefix("at ")
                .is_some_and(|ms| ms.parse::<u128>().is_ok()),
            "{lines:?}"
        );
        assert_eq!(lines[1], "wait ci abc");
        let named: Vec<_> = [
            Step::Lease,
            Step::Push,
            Step::Ready,
            Step::Wait,
            Step::FastForward,
        ]
        .into_iter()
        .map(super::phase_name)
        .collect();
        assert_eq!(
            named,
            [
                Some("lease"),
                Some("push"),
                Some("ready"),
                Some("wait"),
                Some("fast-forward")
            ]
        );
        assert_eq!(super::phase_name(Step::Verify), None);
        assert_eq!(super::phase_name(Step::Replay), None);
    }

    /// CLOUD-2970 part 3: a lap killed mid-append leaves a torn tail with no
    /// newline; the next record is written whole on its own line.
    ///
    /// Fails by: a plain append, which glues the next record to the fragment
    /// so the record reads back as one line that is neither.
    #[test]
    fn a_torn_lap_record_tail_never_swallows_the_next_record() {
        let root = crate::scratch::scratch("land-record-torn");
        crate::gitwrite::init_on_main(&root).unwrap();
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        super::record_line(
            &batten_ambient::host::current().unwrap_or_default(),
            (&batten_facts::unit_store::OnDisk, &crate::fsio::files::Disk),
            &root,
            "work",
            "engine used x",
        )
        .unwrap();
        let git_dir =
            crate::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
                .unwrap();
        let claim = crate::claim::claimed_token(
            &batten_facts::unit_store::OnDisk,
            &crate::fsio::files::Disk,
            &git_dir.join("batten-receipts"),
            "work",
        );
        let path = crate::recorder::record_path(
            &git_dir,
            crate::config_model::LAP_RECORD,
            "work",
            claim.as_deref(),
        );
        let mut torn = crate::fsio::stream::source_text(&path).unwrap();
        torn.push_str("engine us");
        std::fs::write(&path, torn).unwrap();
        super::record_line(
            &batten_ambient::host::current().unwrap_or_default(),
            (&batten_facts::unit_store::OnDisk, &crate::fsio::files::Disk),
            &root,
            "work",
            "engine used y",
        )
        .unwrap();
        assert_eq!(
            super::branch_lap_lines(
                &batten_ambient::host::current().unwrap_or_default(),
                &crate::fsio::files::Disk,
                &root,
                "work"
            ),
            [String::from("engine used x"), String::from("engine used y")]
        );
    }

    /// A remote this clone never saw is refused; one it pushed, or one a
    /// recorded replay of this head rewrote, is admitted. Only a well-formed
    /// line of the right kind admits.
    #[test]
    fn the_verified_head_is_the_latest_verdict_and_only_a_clean_one() {
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-verified");
        crate::gitwrite::init_on_main(&root).unwrap();
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        let verified = |lines: &[String]| {
            super::record_disk(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &root,
                "work",
                lines,
            )
            .unwrap();
            super::last_verified(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &root,
                "work",
            )
        };
        assert_eq!(
            super::last_verified(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &root,
                "work"
            ),
            None,
            "no run, no head"
        );
        assert_eq!(
            verified(&[Verified::Clean(String::from("aaa")).line()]).as_deref(),
            Some("aaa")
        );
        // A push line between does not hide the verdict before it.
        assert_eq!(
            verified(&[String::from("push landed bbb -")]).as_deref(),
            Some("aaa")
        );
        assert_eq!(
            verified(&[Verified::Clean(String::from("ccc")).line()]).as_deref(),
            Some("ccc"),
            "a later pass supersedes an earlier one"
        );
        assert_eq!(
            verified(&[String::from("verify refused ddd -")]),
            None,
            "a refusal after a pass leaves nothing to publish"
        );
        assert!(
            super::branch_lap_lines(
                &batten_ambient::host::current().unwrap_or_default(),
                &crate::fsio::files::Disk,
                &root,
                "work"
            )
            .is_empty(),
            "the verdicts live only in the run's filesystem"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A draft pushed while the gate ran is never rewound by the lap's push of
    /// the verified head (#1276): the swap is not admitted, so it races and the
    /// lap verifies the newer head instead. The same head, pushed once verified,
    /// is admitted.
    #[test]
    fn a_head_pushed_mid_gate_is_raced_never_rewound_by_the_verified_push() {
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-mid-gate");
        crate::gitwrite::init_on_main(&root).unwrap();
        let tip = || {
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &root,
                "HEAD",
            )
            .unwrap()
            .unwrap()
        };
        std::fs::write(root.join("a.txt"), "verified\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("a.txt")], "verified").unwrap();
        let verified = tip();
        super::record_disk(
            &batten_ambient::host::current().unwrap_or_default(),
            &batten_facts::unit_store::OnDisk,
            &files,
            &root,
            "work",
            &[Verified::Clean(verified.clone()).line()],
        )
        .unwrap();
        std::fs::write(root.join("b.txt"), "pushed mid-gate\n").unwrap();
        crate::gitwrite::commit_paths(
            &root,
            &[String::from("a.txt"), String::from("b.txt")],
            "mid-gate",
        )
        .unwrap();
        let newer = tip();
        assert_eq!(
            super::last_verified(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &root,
                "work"
            ),
            Some(verified.clone())
        );
        assert!(
            !super::head_admitted(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &root,
                "work",
                &newer,
                &verified
            ),
            "the verified push would rewind a head pushed while the gate ran"
        );
        super::record_disk(
            &batten_ambient::host::current().unwrap_or_default(),
            &batten_facts::unit_store::OnDisk,
            &files,
            &root,
            "work",
            &[Verified::Clean(newer.clone()).line()],
        )
        .unwrap();
        assert!(super::head_admitted(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            "work",
            &verified,
            &newer
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Fails by: a frozen head behind the remote admitted by a record, so the
    /// lap push moves the shared branch back and drops every commit past it
    /// (CLOUD-2971: `force_push f78c9f264 -> 3f59075ae`).
    #[test]
    fn a_head_behind_the_remote_is_never_admitted() {
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-rewind");
        crate::gitwrite::init_on_main(&root).unwrap();
        let tip = || {
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &root,
                "HEAD",
            )
            .unwrap()
            .unwrap()
        };
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        let frozen = tip();
        std::fs::write(root.join("sibling.txt"), "theirs\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("sibling.txt")], "sibling").unwrap();
        let remote = tip();
        for (n, lines) in [
            vec![],
            vec![format!("push landed {remote} -")],
            vec![format!("rebase replayed {frozen} {remote}")],
        ]
        .into_iter()
        .enumerate()
        {
            let branch = format!("rewind-{n}");
            super::record_disk(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &root,
                &branch,
                &lines,
            )
            .unwrap();
            assert!(
                !super::head_admitted(
                    &batten_ambient::host::current().unwrap_or_default(),
                    &files,
                    &root,
                    &branch,
                    &remote,
                    &frozen
                ),
                "{lines:?}"
            );
        }
        assert!(super::head_admitted(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            "rewind-forward",
            &frozen,
            &remote
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A REPLAY'S PRE-IMAGE IS READ UNDER THE RUN'S CEILING (26 Dec, ring LA1,
    /// CLOUD-2904): the branch head a replay records is resolved in the
    /// repository the run's own environment finds, whatever the process's
    /// environment holds.
    ///
    /// Fails by: `pre_replay_head` handing git the process slot instead of
    /// `cache.env()` — the fenced run then walks past its ceiling and records
    /// a head its run cannot see.
    #[test]
    fn a_replays_pre_image_is_read_under_the_runs_ceiling() {
        let repo = crate::scratch::scratch("pre-replay-ceiling");
        crate::gitwrite::init_on_main(&repo).unwrap();
        std::fs::write(repo.join("a.txt"), "one").unwrap();
        crate::gitwrite::commit_paths(&repo, &[String::from("a.txt")], "seed").unwrap();
        let nested = repo.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        let env = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("HOME", repo.join("home").display().to_string());
        // Each run's cache is named `cache`, the parameter's own name, so the
        // recipe that threaded it reads the call as already passing it.
        let head_of =
            |cache: &crate::config::ParseCache| super::pre_replay_head(cache, &nested, "main");
        let open = crate::config::ParseCache::off().with_host_env(env.clone());
        let fenced = crate::config::ParseCache::off().with_host_env(env.set(
            "GIT_CEILING_DIRECTORIES",
            repo.join("a").display().to_string(),
        ));
        assert_ne!(
            head_of(&open),
            "-",
            "the premise: an unfenced run resolves the branch"
        );
        assert_eq!(
            head_of(&fenced),
            "-",
            "the run's own ceiling fences the branch's repository"
        );
    }

    #[test]
    fn a_remote_is_admitted_only_by_this_clone_s_own_record_of_it() {
        let env = batten_ambient::host::HostEnv::default();
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-admit");
        crate::gitwrite::init_on_main(&root).unwrap();
        let tip = || {
            crate::git::resolve_ref(&env, &root, "HEAD")
                .unwrap()
                .unwrap()
        };
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        let base = tip();
        std::fs::write(root.join("sibling.txt"), "theirs\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("sibling.txt")], "sibling").unwrap();
        let remote = tip();
        // DIVERGED, NOT BEHIND (CLOUD-2971): a record admits a remote this
        // clone saw only when the head is not an ancestor of it; a rewind is
        // refused by every record, which the case below pins.
        crate::gitwrite::reset_hard(&env, &root, "refs/heads/main", &base).unwrap();
        std::fs::write(root.join("ours.txt"), "ours\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("ours.txt")], "ours").unwrap();
        let head = tip();
        crate::gitwrite::reset_hard(&env, &root, "refs/heads/main", &remote).unwrap();
        let made = std::cell::Cell::new(0);
        let admitted = |lines: &[String]| {
            made.set(made.get() + 1);
            let branch = format!("work-{}", made.get());
            super::record_disk(
                &env,
                &batten_facts::unit_store::OnDisk,
                &files,
                &root,
                &branch,
                lines,
            )
            .unwrap();
            super::head_admitted(&env, &files, &root, &branch, &remote, &head)
        };
        assert!(!admitted(&[]), "a sibling's commit is refused");
        assert!(admitted(&[format!("push landed {remote} -")]));
        assert!(admitted(&[format!("rebase replayed {head} {remote}")]));
        for refused in [
            vec![format!("push landed {remote}")],
            vec![String::from("x"), format!("push started {remote} -")],
            vec![
                String::from("x"),
                String::from("y"),
                format!("rebase replayed {head} -"),
            ],
            vec![
                String::from("x"),
                String::from("y"),
                String::from("z"),
                format!("rebase conflicted {head} {remote}"),
            ],
        ] {
            assert!(!admitted(&refused), "{refused:?}");
        }
        assert!(super::head_admitted(
            &env,
            &files,
            &root,
            "work-none",
            crate::lease::ZERO,
            &head
        ));
        let cache = crate::config::ParseCache::off();
        assert_eq!(super::pre_replay_head(&cache, &root, "main"), remote);
        assert_eq!(super::pre_replay_head(&cache, &root, "no-such-branch"), "-");
        super::record_disk(
            &env,
            &batten_facts::unit_store::OnDisk,
            &files,
            &root,
            "logs",
            &[
                String::from("verify-log abc h1 h2"),
                String::from("verify-log def h3"),
                String::from("other abc h4"),
            ],
        )
        .unwrap();
        assert_eq!(
            super::verify_log(&env, &files, &root, "logs", "abc"),
            vec!["h1", "h2"]
        );
        assert!(super::verify_log(&env, &files, &root, "logs", "fed").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Only a NEW run of the masked name itself confirms the dead end: a seen
    /// run of it, or a new run of a sibling, does not.
    #[test]
    fn only_a_new_run_of_the_masked_name_registers_since_the_ready() {
        let run = |name: &str, id: u64| crate::checks_green::Run {
            status: String::from("completed"),
            conclusion: String::from("skipped"),
            name: name.to_owned(),
            started_at: String::new(),
            completed_at: String::new(),
            id,
        };
        let masked = [crate::checks_green::Finding {
            check: String::from("final"),
            conclusion: String::from("skipped"),
        }];
        let seen = std::collections::BTreeSet::from([1]);
        assert!(!super::registered_since(
            Some(&seen),
            &[run("final", 1), run("ci", 2)],
            &masked
        ));
        assert!(super::registered_since(
            Some(&seen),
            &[run("final", 3)],
            &masked
        ));
        assert!(super::registered_since(None, &[], &masked));
    }

    /// Both arms are recorded, and the stale arm's verdict is the token, never
    /// the base it moved to.
    #[test]
    fn a_wait_answers_both_arms_and_the_stale_one_as_a_token() {
        let answered = super::answers("abc", Some("green"), Some("def"));
        assert_eq!(
            answered
                .iter()
                .map(|answer| (
                    answer.arm.token(),
                    answer.verdict.as_deref(),
                    answer.sha.as_str()
                ))
                .collect::<Vec<_>>(),
            vec![
                (super::Arm::Green.token(), Some("green"), "abc"),
                (super::Arm::Stale.token(), Some("moved"), "abc"),
            ]
        );
        let unread = super::answers("abc", None, None);
        assert!(unread.iter().all(|answer| answer.verdict.is_none()));
    }

    #[test]
    fn every_verify_outcome_names_its_head() {
        let sha = String::from("abc");
        for outcome in [
            super::Verified::Clean(sha.clone()),
            super::Verified::Refused {
                sha: sha.clone(),
                cause: super::Refusal::Tree,
            },
            super::Verified::Stalled {
                sha: sha.clone(),
                beats: 2,
            },
        ] {
            assert_eq!(outcome.sha(), "abc");
        }
    }

    #[test]
    fn only_a_named_workflow_is_a_declared_fan_in() {
        assert!(super::FanIn::from_workflow_path("fan-in.yml").declared());
        assert!(!super::FanIn::from_workflow_path("").declared());
    }

    /// A BRANCH'S LAP RECORD IS FOUND UNDER THE RUN'S CEILING (26 Dec,
    /// CLOUD-2904): the record listed is the one in the repository the run's
    /// own environment finds.
    ///
    /// Fails by: `branch_lap_lines` handing git the process slot instead of
    /// the environment it is handed — the fenced run then reads a record its
    /// run cannot see.
    #[test]
    fn a_branchs_lap_record_is_found_under_the_runs_ceiling() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-lap-lines-ceiling");
        crate::gitwrite::init_on_main(&root).unwrap();
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        let open = batten_ambient::host::HostEnv::default().sealed();
        let git_dir = crate::git::store_git_dir(&open, &root).unwrap();
        let path = crate::recorder::record_path(&git_dir, super::LAP_RECORD, "work", None);
        files.create_dir_all(path.parent().unwrap()).unwrap();
        files.append_whole_lines(&path, "first\n").unwrap();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        );
        let lines_under = |env: &batten_ambient::host::HostEnv| {
            super::branch_lap_lines(env, &files, &nested, "work")
        };
        assert_eq!(
            lines_under(&open),
            ["first"],
            "the premise: an unfenced run finds the branch's record"
        );
        assert!(
            lines_under(&fenced).is_empty(),
            "the run's own ceiling fences the record's repository"
        );
    }

    /// A branch's lap record is every partition the branch wrote — the bare
    /// name and each `name.<claim>` — read through the run's filesystem; a
    /// sibling branch whose name merely starts the same is never folded in.
    #[test]
    fn a_branchs_lap_lines_are_listed_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        // THE STORE IS THE CASE'S OWN, in memory (AU31); the repository is real
        // only so the record's path can be named under its git dir.
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-lap-lines");
        crate::gitwrite::init_on_main(&root).unwrap();
        let git_dir =
            crate::git::store_git_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
                .unwrap();
        let path = |branch: &str, claim: Option<&str>| {
            crate::recorder::record_path(&git_dir, super::LAP_RECORD, branch, claim)
        };
        files
            .create_dir_all(path("work", None).parent().unwrap())
            .unwrap();
        files
            .append_whole_lines(&path("work", None), "first\n")
            .unwrap();
        files
            .append_whole_lines(&path("work", Some("claim")), "second\n")
            .unwrap();
        files
            .append_whole_lines(&path("work-2", None), "sibling\n")
            .unwrap();

        let mut lines = super::branch_lap_lines(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            "work",
        );
        lines.sort();
        assert_eq!(lines, vec!["first", "second"]);
        assert!(
            super::branch_lap_lines(
                &batten_ambient::host::current().unwrap_or_default(),
                &crate::fsio::files::Disk,
                &root,
                "work"
            )
            .is_empty(),
            "the record was read from the run's filesystem, not the disk"
        );
    }

    /// The writer, the reader and the clear share one path per branch, and a
    /// read receipt pays its run.
    #[test]
    fn a_red_head_record_is_written_read_and_cleared_at_one_path() {
        use crate::fsio::files::Files as _;
        let env = batten_ambient::host::HostEnv::default();
        // THE RECORD STORE IS THE CASE'S OWN, in memory (AU31); the repository
        // is real only so the record's path can be named under its git dir.
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-red-head");
        crate::gitwrite::init_on_main(&root).unwrap();
        let branch = "work/red";
        assert!(matches!(
            super::read_red_head(&env, &files, &root, branch),
            crate::facts::Look::IsNot
        ));
        let reading = super::RedReading {
            failed: vec![(101, String::from("windows"))],
            running: vec![String::from("musl")],
        };
        super::record_red_head(&env, &files, &root, branch, "abc", &reading).unwrap();
        assert!(
            matches!(
                super::read_red_head(&env, &crate::fsio::files::Disk, &root, branch),
                crate::facts::Look::IsNot
            ),
            "the record was written to the run's filesystem, not the disk"
        );
        let crate::facts::Look::Is(record) = super::read_red_head(&env, &files, &root, branch)
        else {
            panic!("the record reads back");
        };
        assert_eq!(record.head, "abc");
        assert_eq!(
            record.owed(),
            Some(vec![
                String::from("windows job 101"),
                String::from("musl still running")
            ])
        );
        let path = super::red_head_path(&env, &root, branch).unwrap();
        files
            .replace(
                &path
                    .parent()
                    .unwrap()
                    .join(format!("{}.101", super::CHECK_LOG_READ)),
                b"read",
            )
            .unwrap();
        let crate::facts::Look::Is(paid) = super::read_red_head(&env, &files, &root, branch) else {
            panic!("the record reads back");
        };
        assert_eq!(paid.owed(), None, "a read failure owes nothing");
        assert!(super::clear_red_head(&env, &files, &root, branch).unwrap());
        assert!(!super::clear_red_head(&env, &files, &root, branch).unwrap());
        assert_eq!(
            super::red_head_owed(&crate::config::ParseCache::off(), &root, branch),
            None
        );
        // A record that is there and will not read or remove is no absence.
        let blocked = "work/blocked";
        let blocked_path = super::red_head_path(&env, &root, blocked).unwrap();
        files.create_dir_all(&blocked_path).unwrap();
        files.replace(&blocked_path.join("inside"), b"x").unwrap();
        assert!(matches!(
            super::read_red_head(&env, &files, &root, blocked),
            crate::facts::Look::CouldNotLook
        ));
        assert!(super::clear_red_head(&env, &files, &root, blocked).is_err());
    }

    /// A failing entry gate refuses unless it is advisory, and a passing one
    /// never does.
    #[test]
    fn only_a_failing_required_entry_gate_refuses_the_landing() {
        if !cfg!(unix) {
            return;
        }
        let root = std::env::current_dir().unwrap();
        let gate = |word: &str| vec![vec![String::from(word)]];
        assert!(matches!(
            super::admits_the_landing(
                &crate::config::ParseCache::off(),
                &root,
                &gate("false"),
                "7",
                &[]
            ),
            super::Admitted::Refused { .. }
        ));
        assert!(matches!(
            super::admits_the_landing(
                &crate::config::ParseCache::off(),
                &root,
                &gate(&format!("{}false", super::ADVISORY)),
                "7",
                &[]
            ),
            super::Admitted::Clear
        ));
        assert!(matches!(
            super::admits_the_landing(
                &crate::config::ParseCache::off(),
                &root,
                &gate("true"),
                "7",
                &[]
            ),
            super::Admitted::Clear
        ));
    }

    /// An entry gate reads what the lap publishes to it (CLOUD-2253 A5): the
    /// lap's engine as `BATTEN_BIN`, which it never received before.
    ///
    /// Fails by: the publication dropped before the spawn, so the gate falls
    /// back to building the engine itself.
    #[test]
    fn an_entry_gate_reads_what_the_lap_publishes() {
        if !cfg!(unix) {
            return;
        }
        let root = std::env::current_dir().unwrap();
        let gate = vec![vec![
            String::from("sh"),
            String::from("-c"),
            String::from("test \"$BATTEN_BIN\" = /lap/engine"),
            String::from("sh"),
        ]];
        let published = [(
            String::from("BATTEN_BIN"),
            Some(String::from("/lap/engine")),
        )];
        assert!(matches!(
            super::admits_the_landing(
                &crate::config::ParseCache::off(),
                &root,
                &gate,
                "7",
                &published
            ),
            super::Admitted::Clear
        ));
        let other = [(String::from("BATTEN_BIN"), Some(String::from("/elsewhere")))];
        assert!(matches!(
            super::admits_the_landing(&crate::config::ParseCache::off(), &root, &gate, "7", &other),
            super::Admitted::Refused { .. }
        ));
    }

    /// Retirement sweeps the branch's own records, claimed or not, and its
    /// red head, never a branch whose name only extends it.
    #[test]
    fn retiring_a_branch_sweeps_its_records_and_red_head_only() {
        use crate::fsio::files::Files as _;
        // THE RECEIPT STORE IS THE CASE'S OWN, in memory (AU31); the repository
        // is real only for the tracking ref and the store's git dir.
        let files = crate::fsio::files::Memory::new();
        let root = crate::scratch::scratch("land-retire");
        crate::gitwrite::init_on_main(&root).unwrap();
        let store =
            crate::git::store_git_dir(&batten_ambient::host::current().unwrap_or_default(), &root)
                .unwrap()
                .join("batten-receipts");
        files.create_dir_all(&store).unwrap();
        for name in [
            "board-writes.work-gone",
            "board-writes.work-gone.claim",
            "board-writes.work-gone-2",
        ] {
            files.replace(&store.join(name), b"x").unwrap();
        }
        let reading = super::RedReading {
            failed: vec![(1, String::from("ci"))],
            running: Vec::new(),
        };
        super::record_red_head(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            "work/gone",
            "abc",
            &reading,
        )
        .unwrap();
        let retired = super::retire_branch(
            &crate::config::ParseCache::off(),
            &files,
            &crate::rest::Fixture::live(),
            &root,
            "",
            "work/gone",
        );
        assert!(!retired.remote, "an unreachable remote deleted nothing");
        assert_eq!(retired.receipts, 3);
        assert!(files.exists(&store.join("board-writes.work-gone-2")));
        assert!(!files.exists(&store.join("board-writes.work-gone")));
    }

    #[test]
    fn a_red_head_slug_is_injective_over_slash_and_percent() {
        assert_eq!(super::red_head_slug("feature/a%b"), "feature%2Fa%25b");
        assert_ne!(
            super::red_head_slug("feature/a"),
            super::red_head_slug("feature-a")
        );
    }

    /// Only an all-digit id is asked whether it was read.
    #[test]
    fn a_red_head_record_parses_and_only_a_digit_id_can_be_read() {
        let record = super::RedHead::parse(
            "head abc\nfailed 101 windows\nfailed x9 macos\nfailed 7\nrunning musl\nnoise\n"
                .lines(),
            |_| true,
        );
        assert_eq!(record.head, "abc");
        assert_eq!(
            record
                .failed
                .iter()
                .map(|run| (run.id.as_str(), run.name.as_str(), run.read))
                .collect::<Vec<_>>(),
            vec![("101", "windows", true), ("x9", "macos", false)]
        );
        assert_eq!(record.running, vec![String::from("musl")]);
        assert_eq!(
            record.owed(),
            Some(vec![
                String::from("macos job x9"),
                String::from("musl still running")
            ])
        );
        let read = super::RedHead::parse(
            "head abc\nfailed 101 windows\nrunning musl\n".lines(),
            |_| true,
        );
        assert_eq!(read.owed(), None, "a running check alone owes nothing");
    }

    /// Only a claimed `false` relaxes the line; absence keeps it.
    #[test]
    fn only_a_claimed_false_relaxes_the_linear_history_rule() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::files::Memory::new();
        let root = files.scratch("land-line");
        let cache =
            || crate::config::ParseCache::off().with_files(std::sync::Arc::new(files.clone()));
        assert!(
            super::requires_line(&cache(), &root).unwrap(),
            "no batten.toml"
        );
        let config = |body: &str| {
            files
                .replace(
                    &root.join("batten.toml"),
                    format!("version = 1\n{body}").as_bytes(),
                )
                .unwrap();
            super::requires_line(&cache(), &root)
        };
        assert!(config("").unwrap(), "no [ci]");
        assert!(
            !config("\n[ci]\nrequired_checks = [\"final\"]\nrequired_linear_history = false\n")
                .unwrap()
        );
        assert!(
            config("\n[ci]\nrequired_checks = [\"final\"]\nrequired_linear_history = true\n")
                .unwrap()
        );
        assert!(config("not = [toml").is_err());
        assert!(
            !root.exists(),
            "the config lives only in the run's filesystem"
        );
    }

    /// No declared gates is a clear ready, and the distinction from `Unrunnable`
    /// is the optional-versus-dead one the driver's own header states.
    #[test]
    fn a_consumer_declaring_no_body_gates_is_clear_rather_than_unrunnable() {
        assert_eq!(
            super::ready(
                &crate::config::ParseCache::off(),
                &std::env::temp_dir(),
                &[],
                "Closes CLOUD-1",
                &[]
            ),
            super::Readied::Clear
        );
    }

    /// The ready step stops rather than laps, and that is the table's claim.
    ///
    /// A refusal is about the BODY — a deferral with no ticket, a key the merge
    /// will not close — and no rebase clears prose, which puts it beside the
    /// replay and the gate rather than beside the push.
    #[test]
    fn a_body_gate_refusal_stops_the_lap_rather_than_lapping_it() {
        use crate::exit::ExitCode::{Internal, Success, Violation};
        assert_eq!(
            super::progress(crate::pipeline::Step::Ready, Violation),
            super::Progress::Stop
        );
        // **AND `Internal` LAPS, which is the split this case used to assert
        // away** (review of #848). Both codes stopped, so one transient 403 or
        // 5xx on the pulls list ended the landing at exit 3 where every sibling
        // arm laps. `Violation` is the tree or the forge state being wrong — a
        // refused body gate, a gate declared and unrunnable, a branch with no
        // pull request — and no lap changes any of those. `Internal` is a forge
        // read that did not answer, and a lap is exactly how you re-ask.
        assert_eq!(
            super::progress(crate::pipeline::Step::Ready, Internal),
            super::Progress::Lap
        );
        assert_eq!(
            super::progress(crate::pipeline::Step::Ready, Success),
            super::Progress::Proceed
        );
        // And the contrast that makes it a claim rather than a default: the push
        // laps on the same code, because a raced push IS cleared by a rebase.
        assert_eq!(
            super::progress(crate::pipeline::Step::Push, Violation),
            super::Progress::Lap
        );
    }

    /// **SPEND IS COUNTED, NOT INFERRED, and this is the case PR #651 produced.**
    ///
    /// Two laps, both lost to `main` moving under the gate, the ready never
    /// reached, zero check-runs on the head — and the refusal announced "having
    /// spent 2 CI matrices". The attempt counter is not the spend, and the
    /// inference that they agree fails in both directions.
    #[test]
    fn a_lap_that_bought_nothing_is_not_reported_as_a_spend() {
        let mut ledger = Ledger::default();
        assert_eq!(ledger.spent(), 0, "no matrix bought, nothing spent");

        ledger.bought_a_matrix();
        assert_eq!(ledger.spent(), 1, "the one site that buys one, counted");
    }

    /// A ready is fresh for exactly one wait.
    #[test]
    fn a_fired_ready_is_fresh_for_the_next_wait_only() {
        let mut ledger = Ledger::default();
        assert!(!ledger.take_fresh_ready(), "no ready, nothing fresh");
        ledger.bought_a_matrix();
        assert!(
            ledger.take_fresh_ready(),
            "the wait after the ready sees it"
        );
        assert!(
            !ledger.take_fresh_ready(),
            "and a later wait reads the forge as it stands"
        );
    }

    /// **THE FIXTURE NAMES ARE GENERIC, and that is rule 1 rather than taste.**
    ///
    /// The first draft spelled these as this repository's own workflow paths and
    /// `document_facts::no_artifact_name_reaches_the_core` refused it: the core
    /// knows that a run carries a workflow PATH, and WHICH path carries the
    /// fan-in is the consumer's — declared in its config, never here. A fixture
    /// naming one puts a consumer's artifact inside `crates/batten`, which a grep
    /// is supposed to return nothing for.
    ///
    /// **AND THE SECOND DRAFT NAMED IT IN THIS COMMENT**, to explain the first —
    /// which the gate refused again, correctly. The rule is a grep, so prose
    /// spelling the path is the same hit as code spelling it, and a reader copies
    /// what an explanation shows them. `.claude/rules/policy-modules.md` records
    /// the identical shape one domain over.
    ///
    /// The predicate treats the path as an opaque token, so a generic name
    /// exercises it identically — which is the tell that the specific one was
    /// never carrying anything.
    fn run(id: &str, path: &str) -> Spending {
        Spending {
            id: String::from(id),
            path: String::from(path),
        }
    }

    /// **THE ROW THAT MATTERS: the run carrying the fan-in is never cancelled.**
    ///
    /// `final` is the one context branch protection requires, and it is
    /// `always()` over a `needs:` assertion — so cancelling its run leaves that
    /// context `cancelled`, which is not an answer. The saving would buy a
    /// branch that can never grade and never land, which is strictly worse than
    /// paying for the matrix.
    #[test]
    fn the_run_carrying_the_fan_in_is_spared_and_the_rest_are_not() {
        let (doomed, spared) = worthless(
            &[
                run("1", "sibling-a.yml"),
                run("2", "the-fan-in.yml"),
                run("3", "sibling-b.yml"),
            ],
            &FanIn::from_workflow_path("the-fan-in.yml"),
        );
        assert_eq!(spared, 1, "exactly the fan-in's run");
        assert_eq!(
            doomed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["1", "3"],
            "and every sibling is still doomed: {doomed:?}"
        );
    }

    /// A fan-in declared for a file no run carries spares nothing — and still
    /// cancels the rest.
    ///
    /// The anti-vacuity mirror for the pair above: a predicate that spared
    /// everything would satisfy the sparing half and save nothing at all.
    #[test]
    fn a_fan_in_no_run_carries_spares_nothing_and_still_cancels() {
        let (doomed, spared) = worthless(
            &[run("1", "sibling-a.yml"), run("2", "sibling-b.yml")],
            &FanIn::from_workflow_path("no-run-carries-this.yml"),
        );
        assert_eq!(spared, 0);
        assert_eq!(doomed.len(), 2, "nothing is spared by accident");
    }

    /// **AN UNSET FAN-IN CANCELS NOTHING RATHER THAN GUESSING, and the split
    /// between the two halves of that is where the first port went wrong.**
    ///
    /// `worthless` is a set difference and cannot refuse — with no name to
    /// spare, every run is doomed, and that is the honest answer for a pure
    /// function. The first draft stopped there and wrote "so the CALLER must
    /// refuse", which was a note rather than a guard: `abandon` had no such
    /// check, so an unset declaration would have cancelled EVERY run including
    /// the fan-in's, whose cancelled context is not an answer and wedges the
    /// branch.
    ///
    /// `abandon-matrix.bats` refuses to run at all without the declaration.
    /// The refusal lives in `abandon` now; this case pins the pure half's shape
    /// so the guard cannot quietly move back down here and stop refusing.
    #[test]
    fn an_empty_fan_in_name_matches_no_run_so_the_refusal_lives_in_abandon() {
        let (doomed, spared) = worthless(
            &[run("1", "the-fan-in.yml")],
            &FanIn::from_workflow_path(""),
        );
        assert_eq!(spared, 0, "a set difference cannot spare an unnamed file");
        assert_eq!(
            doomed.len(),
            1,
            "which is why `abandon` refuses before ever calling this"
        );
    }

    /// Fails by: a pass that reports nothing while cancelling, or counts a
    /// refused cancellation as done, or acts at all with no fan-in declared.
    #[test]
    fn an_abandon_pass_counts_what_the_forge_answered() {
        let three: fn(&str, &str) -> Option<Vec<Spending>> = |_, _| {
            Some(vec![
                run("1", "the-fan-in.yml"),
                run("2", "a.yml"),
                run("3", "b.yml"),
            ])
        };
        let first_only: fn(&str, &str) -> crate::rest::Posted = |_, run| {
            if run == "2" {
                crate::rest::Posted::Accepted
            } else {
                crate::rest::Posted::Refused
            }
        };
        // The refusal comes BEFORE the read: an undeclared pass that asked the
        // forge and then cancelled nothing would still report three zeroes.
        let unread: fn(&str, &str) -> Option<Vec<Spending>> =
            |_, _| unreachable!("an undeclared fan-in reads no forge");
        let uncancelled: fn(&str, &str) -> crate::rest::Posted =
            |_, _| unreachable!("an undeclared fan-in cancels nothing");
        let declared = FanIn::from_workflow_path("the-fan-in.yml");
        assert_eq!(
            abandon_with("o/r", "abc", &declared, (&three, &first_only)),
            Abandoned {
                cancelled: 1,
                spared: 1,
                refused: 1,
            }
        );
        assert_eq!(
            abandon_with(
                "o/r",
                "abc",
                &FanIn::from_workflow_path(""),
                (&unread, &uncancelled)
            ),
            Abandoned::NONE,
            "an undeclared fan-in cancels nothing"
        );
    }

    /// Nothing in flight is a clean no-op.
    #[test]
    fn nothing_in_flight_cancels_nothing() {
        let (doomed, spared) = worthless(&[], &FanIn::from_workflow_path("the-fan-in.yml"));
        assert!(doomed.is_empty());
        assert_eq!(spared, 0);
    }

    fn tap(landed: bool, held: bool, draft: Option<bool>, v: Option<TapVerdict>) -> Tap {
        Tap {
            landed,
            singleton_held: held,
            is_draft: draft,
            verdict: v,
        }
    }

    /// **THE PAIR THE TAP EXISTS FOR: red closes it, green leaves it open.**
    ///
    /// The predecessor's header states the leak — "stopping on a red run without
    /// closing the tap is a leak this exists to plug: CI skips drafts, so
    /// re-drafting is what stops the next push, from any source, spending
    /// another runner on a failure nobody has fixed yet."
    #[test]
    fn a_red_head_is_redrafted_and_a_green_one_is_left_ready() {
        assert!(
            closes_the_tap(&tap(false, true, Some(false), Some(TapVerdict::Red))),
            "a red run must stop the next push"
        );
        assert!(
            !closes_the_tap(&tap(false, true, Some(false), Some(TapVerdict::Green))),
            "AND A GREEN ONE IS LEFT READY — the resume costs nothing from here"
        );
    }

    /// **COULD NOT LOOK IS NOT RED, and this is the arm a collapsed read loses.**
    ///
    /// Drafting on a reading nobody took punishes a network blip with a stopped
    /// branch. The predecessor spells it as an exit code it declines to act on;
    /// here it is `None`, which is the same three-valued reading typed.
    #[test]
    fn a_reading_that_could_not_be_taken_never_strands_the_head() {
        assert!(
            !closes_the_tap(&tap(false, true, Some(false), None)),
            "no checks verdict is not a red one"
        );
        assert!(
            !closes_the_tap(&tap(false, true, None, Some(TapVerdict::Red))),
            "and neither is a draft state that would not read"
        );
    }

    /// Pending closes the tap too: the resume needs a fresh run whatever
    /// happens, so the draft costs nothing and stops every push until one starts.
    #[test]
    fn a_pending_head_closes_the_tap_because_the_resume_needs_a_fresh_run() {
        assert!(closes_the_tap(&tap(
            false,
            true,
            Some(false),
            Some(TapVerdict::Pending)
        )));
    }

    /// **A LAND THAT MERGED OWNS NOTHING TO CLOSE, and one holding no singleton
    /// owns neither the lease nor the pull request.**
    ///
    /// The second is why a REFUSED second land must not touch the live one's
    /// work: without it, a session that lost the singleton would re-draft the
    /// pull request the winner is actively landing.
    #[test]
    fn a_merged_lap_and_an_unheld_singleton_both_close_nothing() {
        assert!(
            !closes_the_tap(&tap(true, true, Some(false), Some(TapVerdict::Red))),
            "a merge closes nothing"
        );
        assert!(
            !closes_the_tap(&tap(false, false, Some(false), Some(TapVerdict::Red))),
            "and a lap that never took the singleton owns nothing to close"
        );
    }

    /// An already-drafted pull request is already closed, and asking is what
    /// keeps a silent no-op from reading like a tap that closed.
    #[test]
    fn an_already_drafted_pull_request_is_left_alone() {
        assert!(!closes_the_tap(&tap(
            false,
            true,
            Some(true),
            Some(TapVerdict::Red)
        )));
    }

    /// **THE ARM THAT DECIDES WHETHER THE TAP CAN EVER FIRE, and the pair that
    /// shows it discriminates.**
    ///
    /// A lap leaves without landing on one of three readings, and two of them
    /// must not be collapsed. `Unanswered` means the green arm asked its whole
    /// count and saw nothing terminal — a reading, and the one that closes the
    /// tap. `Stale` means the staleness arm won the race and the green arm was
    /// voided UNREAD, so there is no reading, and `closes_the_tap` must leave a
    /// pull request ready rather than draft it on a failure to look.
    ///
    /// Collapsing them either way is a live defect: `Stale → Pending` drafts on
    /// something nobody read, and `Unanswered → None` makes `Compensation::
    /// Redraft` unreachable from every path the driver has — which is the state
    /// PR #848's review found the cluster in.
    /// **RED STOPS AND STALE LAPS, AND BOTH ARE EXIT 2.**
    ///
    /// The wait's two refusals are both a verdict about this repository, so the
    /// one exit table gives them the same code — and inventing a fifth for red
    /// would be the per-verb exception non-negotiable rule 5 forbids. What tells
    /// them apart is the reading: no rebase clears a failing test, and the next
    /// replay is exactly the remedy for a base that moved.
    ///
    /// Without this, a red head is `Unanswered`: the green arm asks its whole
    /// count — 3600 by default — and the lap then LAPS, buying a fresh matrix and
    /// waiting out another hour on a branch with one failing test.
    #[test]
    fn a_red_wait_stops_where_a_stale_one_laps_on_the_same_code() {
        use crate::exit::ExitCode::Violation;

        assert_eq!(
            progress_of(Step::Wait, Violation, Some(TapVerdict::Red), Basis::Own),
            Progress::Stop,
            "no rebase clears a failing test"
        );
        assert_eq!(
            progress_of(Step::Wait, Violation, None, Basis::Own),
            Progress::Lap,
            "the staleness arm won the race, and the next replay is the remedy"
        );
    }

    /// The qualifiers reach TWO cells and leave the table alone otherwise —
    /// without this, a validator that stopped everything would satisfy the cases
    /// above.
    ///
    /// **`Basis::Own` IS THE WHOLE SWEEP, AND THAT IS THE STRONGEST THING THIS
    /// CASE SAYS** (CLOUD-1306). A branch on trunk reads exactly as it did before
    /// the borrowed-base qualifier existed, for every step, every code and every
    /// reading — so the change cannot have moved a cell for the ordinary,
    /// non-speculating landing. The one borrowed-base cell is asserted by its own
    /// case rather than carved out of this sweep, which is what keeps the
    /// exception legible instead of hidden in a predicate here.
    #[test]
    fn the_reading_qualifies_two_cells_and_nothing_else() {
        use crate::exit::ExitCode::{Internal, Success, Usage, Violation};

        for step in [
            Step::Replay,
            Step::Verify,
            Step::Ready,
            Step::Push,
            Step::Wait,
            Step::FastForward,
        ] {
            for code in [Success, Usage, Violation, Internal] {
                for seen in [None, Some(TapVerdict::Green), Some(TapVerdict::Pending)] {
                    assert_eq!(
                        progress_of(step, code, seen, Basis::Own),
                        progress(step, code),
                        "{step:?}/{code:?}/{seen:?} on its own base must read as the table does"
                    );
                }
                // And the red reading moves only the wait's own refusal.
                if !(step == Step::Wait && code == Violation) {
                    assert_eq!(
                        progress_of(step, code, Some(TapVerdict::Red), Basis::Own),
                        progress(step, code),
                        "{step:?}/{code:?} is not the wait's refusal"
                    );
                }
                // The borrowed base moves the gate's refusal and NOTHING else, so
                // every other cell answers identically whoever's base it is.
                if !(step == Step::Verify && code == Violation) {
                    for seen in [None, Some(TapVerdict::Green), Some(TapVerdict::Red)] {
                        assert_eq!(
                            progress_of(step, code, seen, Basis::Borrowed),
                            progress_of(step, code, seen, Basis::Own),
                            "{step:?}/{code:?}/{seen:?} is not the gate's refusal"
                        );
                    }
                }
            }
        }
    }

    /// A FORGE FAULT STOPS THE LAP AT THE WAIT, AND NOWHERE ELSE (CLOUD-2253
    /// A2): `(Wait, Internal, Unread)` is `Stop`, and an unread reading leaves
    /// every other cell as the table reads it.
    ///
    /// Fails by: the fault lapping back into the same unanswering forge, or the
    /// unread reading stopping a step whose own exit the table already reads.
    #[test]
    fn a_forge_fault_stops_at_the_wait_and_moves_no_other_cell() {
        use crate::exit::ExitCode::{Internal, Success, Usage, Violation};

        assert_eq!(
            progress_of(Step::Wait, Internal, Some(TapVerdict::Unread), Basis::Own),
            Progress::Stop,
            "another lap re-asks the forge that answered nothing"
        );
        assert_eq!(
            progress(Step::Wait, Internal),
            Progress::Lap,
            "the cell the reading moves laps on the bare code"
        );
        for step in [
            Step::Replay,
            Step::Verify,
            Step::Ready,
            Step::Push,
            Step::Wait,
            Step::FastForward,
        ] {
            for code in [Success, Usage, Violation, Internal] {
                if step == Step::Wait && code == Internal {
                    continue;
                }
                assert_eq!(
                    progress_of(step, code, Some(TapVerdict::Unread), Basis::Own),
                    progress(step, code),
                    "{step:?}/{code:?} is not the wait's fault"
                );
            }
        }
    }

    #[test]
    fn a_wait_that_read_nothing_is_not_a_pending_reading() {
        // NO WAIT ENDS PENDING ANY MORE (CLOUD-2253 A2): with no ask count, a
        // wait that took no reading ended on a fault, and a fault is unread.
        assert_eq!(
            tap_verdict(&Waited::Unread),
            Some(TapVerdict::Unread),
            "a forge that answered nothing took no reading"
        );
        assert_eq!(
            tap_verdict(&Waited::Refused { status: 403 }),
            Some(TapVerdict::Unread),
            "a refused read took no reading either"
        );
        assert_eq!(
            tap_verdict(&Waited::Closed),
            None,
            "the checks were not read"
        );
        assert_eq!(
            tap_verdict(&Waited::Stale {
                base: String::from("0000000"),
            }),
            None,
            "the green arm was voided unread, so nobody looked"
        );
        assert_eq!(
            tap_verdict(&Waited::Green {
                verdict: String::from("green"),
            }),
            Some(TapVerdict::Green)
        );
        assert_eq!(
            tap_verdict(&Waited::Red {
                findings: Vec::new(),
            }),
            Some(TapVerdict::Red),
            "and a red answer is an answer, which is what stops the lap"
        );
    }

    /// A RED READING NAMES ITS FAILED RUNS AND WHAT IT ABANDONED (CLOUD-2270),
    /// over the latest run per required name: an older failed run of a name
    /// whose newest is still going is RUNNING, never failed, and a name outside
    /// the roster is neither.
    #[test]
    fn a_red_reading_names_its_failed_runs_and_what_still_runs() {
        use crate::checks_green::{Finding, Roster, Run};
        let run = |status: &str, conclusion: &str, name: &str, started_at: &str, id: u64| Run {
            status: status.to_owned(),
            conclusion: conclusion.to_owned(),
            name: name.to_owned(),
            started_at: started_at.to_owned(),
            completed_at: String::new(),
            id,
        };
        let roster = Roster {
            required: vec!["macos".to_owned(), "windows".to_owned(), "linux".to_owned()],
            absent_ok: Vec::new(),
            answered: vec!["success".to_owned(), "failure".to_owned()],
            fanin: None,
        };
        let runs = vec![
            run("completed", "failure", "macos", "2026-01-01T00:00:00Z", 7),
            run("completed", "failure", "linux", "2026-01-01T00:00:00Z", 8),
            run("in_progress", "", "linux", "2026-01-01T00:05:00Z", 9),
            run("in_progress", "", "windows", "2026-01-01T00:00:00Z", 10),
            run("in_progress", "", "unrelated", "2026-01-01T00:00:00Z", 11),
        ];
        let findings = vec![Finding {
            check: "macos".to_owned(),
            conclusion: "failure".to_owned(),
        }];
        let reading = red_runs(&runs, &roster, &findings);
        assert_eq!(reading.failed, vec![(7, "macos".to_owned())]);
        assert_eq!(
            reading.running,
            vec!["linux".to_owned(), "windows".to_owned()]
        );
    }

    /// The record round-trips into the fact, with `read` answered per id and an
    /// id that is not digits never asked about.
    #[test]
    fn a_red_head_record_projects_its_reads() {
        let text = "head abc\nfailed 101 test (ubuntu)\nfailed 102 windows\n\
                    failed ../x macos\nrunning linux\n";
        let asked = std::cell::RefCell::new(Vec::new());
        let record = RedHead::parse(text.lines(), |id| {
            asked.borrow_mut().push(id.to_owned());
            id == "101"
        });
        assert_eq!(
            batten_facts::json::to_value(&record).ok(),
            Some(batten_facts::json::json!({
                "head": "abc",
                "failed": [
                    {"id": "101", "name": "test (ubuntu)", "read": true},
                    {"id": "102", "name": "windows", "read": false},
                    {"id": "../x", "name": "macos", "read": false},
                ],
                "running": ["linux"],
            }))
        );
        assert_eq!(*asked.borrow(), vec!["101".to_owned(), "102".to_owned()]);
        assert_eq!(
            record.owed(),
            Some(vec![
                "windows job 102".to_owned(),
                "macos job ../x".to_owned(),
                "linux still running".to_owned(),
            ])
        );
    }

    /// And the mapping reaches the decision: a dead end over a pull request the
    /// lap owns closes the tap, and a fault or a moved base does not
    /// (CLOUD-2253 A2: no wait runs out of asks any more).
    #[test]
    fn a_dead_end_closes_the_tap_and_a_fault_or_a_stale_one_does_not() {
        let dead = tap_verdict(&Waited::DeadEnd {
            findings: Vec::new(),
        });
        assert!(closes_the_tap(&tap(false, true, Some(false), dead)));
        let fault = tap_verdict(&Waited::Unread);
        assert!(!closes_the_tap(&tap(false, true, Some(false), fault)));

        let stale = tap_verdict(&Waited::Stale {
            base: String::from("0000000"),
        });
        assert!(!closes_the_tap(&tap(false, true, Some(false), stale)));
    }

    /// **A DRAFT IS READIED WHATEVER ITS RUNS SAY**, and the case that forces it
    /// is the tap's own leftover: a pull request the tap drafted carries a
    /// cancelled set, and reading the runs first would leave it a draft forever.
    /// `tests/land.bats` states it as *"the re-drafted PR a cancelled set left
    /// behind is readied, not stuck"*.
    #[test]
    fn a_draft_is_readied_whatever_its_head_carries() {
        use crate::checks_green::{Pending, Verdict};

        for reading in [
            None,
            Some(Verdict::Green),
            Some(Verdict::Red(Vec::new())),
            Some(Verdict::Pending(Pending::NoVerdict(Vec::new()))),
        ] {
            assert_eq!(buys_a_matrix(Some(true), reading.as_ref()), Spend::Ready);
        }
    }

    /// **THE IDEMPOTENCE ARM, and it is the one a run count gets wrong.**
    ///
    /// *"A DRAFT whose push moves nothing readies once, not once and then
    /// again"*: the lap that readied leaves a run IN FLIGHT, so a later lap
    /// reading only *are there runs* would draft and ready it again — cancelling
    /// the matrix it had just bought. `Pending::Running` is what tells that from
    /// a set that will never grade.
    #[test]
    fn a_run_still_in_flight_buys_nothing_and_a_set_that_cannot_grade_refires() {
        use crate::checks_green::{Pending, Verdict};

        let running = Verdict::Pending(Pending::Running {
            pending: 1,
            graded: 0,
        });
        assert_eq!(
            buys_a_matrix(Some(false), Some(&running)),
            Spend::Nothing,
            "re-firing here cancels the run this lap just paid for"
        );

        let cancelled = Verdict::Pending(Pending::NoVerdict(Vec::new()));
        assert_eq!(
            buys_a_matrix(Some(false), Some(&cancelled)),
            Spend::Refire,
            "a skipped or cancelled set is terminal and will never answer"
        );
        let fresh = Verdict::Pending(Pending::Unregistered(Vec::new()));
        assert_eq!(
            buys_a_matrix(Some(false), Some(&fresh)),
            Spend::Refire,
            "and a head carrying no run at all has nothing to wait for"
        );
    }

    /// An answer that exists buys nothing, and a reading nobody took buys
    /// nothing either — the same could-not-look posture [`closes_the_tap`] takes
    /// one direction over.
    #[test]
    fn an_answered_head_and_an_unread_one_both_spend_nothing() {
        use crate::checks_green::Verdict;

        assert_eq!(
            buys_a_matrix(Some(false), Some(&Verdict::Green)),
            Spend::Nothing
        );
        assert_eq!(
            buys_a_matrix(Some(false), Some(&Verdict::Red(Vec::new()))),
            Spend::Nothing
        );
        assert_eq!(buys_a_matrix(Some(false), None), Spend::Nothing);
        assert_eq!(
            buys_a_matrix(None, Some(&Verdict::Green)),
            Spend::Nothing,
            "a draft state nobody could read is not a licence to spend"
        );
    }

    /// The narrowing keeps every verdict's arm and drops only the findings, so a
    /// predicate over them cannot grow here later.
    #[test]
    fn every_checks_verdict_narrows_to_exactly_one_tap_arm() {
        use crate::checks_green::{Pending, Verdict};

        assert_eq!(TapVerdict::of(&Verdict::Green), TapVerdict::Green);
        assert_eq!(TapVerdict::of(&Verdict::Red(Vec::new())), TapVerdict::Red);
        assert_eq!(
            TapVerdict::of(&Verdict::Pending(Pending::Unregistered(Vec::new()))),
            TapVerdict::Pending
        );
        assert_eq!(
            TapVerdict::of(&Verdict::DeadEnd(Vec::new())),
            TapVerdict::DeadEnd
        );
    }

    /// **THE RE-FIRE IS WHERE A DEAD END'S REMEDY LIVES (CLOUD-497), and it is
    /// what lets the poll stop without losing the mechanism.**
    ///
    /// `pr_watch` used to sit on a closed masked set because "the next lap
    /// re-fires the ready and the fresh run supersedes these by name". That is
    /// the right remedy in the wrong place: a poll cannot perform a re-fire, so
    /// waiting for one it would never cause was the hang. Stopping is only safe
    /// if the thing that CAN re-fire still does — so this asserts the spend, and
    /// the mirror asserts that a run in flight is still never cancelled for one.
    #[test]
    fn a_dead_end_buys_the_fresh_run_and_a_running_set_still_buys_nothing() {
        use crate::checks_green::{Pending, Verdict};

        assert_eq!(
            buys_a_matrix(Some(false), Some(&Verdict::DeadEnd(Vec::new()))),
            Spend::Refire,
            "nothing else can move a closed masked set"
        );
        let running = Verdict::Pending(Pending::Running {
            pending: 1,
            graded: 0,
        });
        assert_eq!(
            buys_a_matrix(Some(false), Some(&running)),
            Spend::Nothing,
            "re-firing here cancels the run the lap just paid for"
        );
    }

    /// **THE PRUNE'S DISCRIMINATING PAIR.** A tracking ref the remote no longer
    /// advertises is stale; one it still advertises is not.
    ///
    /// The anti-vacuity half is the one that matters: a predicate pruning
    /// everything would satisfy the first assertion and delete the base this
    /// clone lands onto.
    #[test]
    fn a_tracking_ref_the_remote_dropped_is_stale_and_a_live_one_is_not() {
        let local = vec![
            String::from("refs/remotes/origin/main"),
            String::from("refs/remotes/origin/merged-and-gone"),
        ];
        let advertised = vec![String::from("refs/heads/main")];
        assert_eq!(
            stale_tracking(&local, &advertised, "refs/remotes/origin/"),
            vec![String::from("refs/remotes/origin/merged-and-gone")],
            "exactly the ref the remote dropped"
        );
    }

    /// **THE SPELLINGS DIFFER ON THE TWO SIDES**, and comparing them raw prunes
    /// everything: the remote advertises `refs/heads/x` where this clone holds
    /// `refs/remotes/origin/x`.
    #[test]
    fn the_branch_name_is_compared_rather_than_the_ref_name() {
        let local = vec![String::from("refs/remotes/origin/main")];
        assert!(
            stale_tracking(
                &local,
                &[String::from("refs/heads/main")],
                "refs/remotes/origin/"
            )
            .is_empty(),
            "a live branch must survive the spelling difference"
        );
    }

    /// A local branch is not a tracking ref, so the prefix filter is what keeps
    /// this from deleting the work it is landing.
    #[test]
    fn a_local_branch_is_never_pruned() {
        let local = vec![
            String::from("refs/heads/my-work"),
            String::from("refs/remotes/origin/main"),
        ];
        assert!(
            stale_tracking(
                &local,
                &[String::from("refs/heads/main")],
                "refs/remotes/origin/"
            )
            .is_empty(),
            "refs/heads is out of scope whatever the remote says"
        );
    }

    /// **AN EMPTY ADVERTISEMENT PRUNES EVERYTHING, which is why the caller must
    /// never hand one over from a failed read.**
    ///
    /// Stated as a case rather than guarded here: the function is a set
    /// difference and cannot tell "the remote has no branches" from "the read
    /// failed". The caller owns that distinction, and this is the case that says
    /// so out loud.
    #[test]
    fn an_empty_advertisement_prunes_every_tracking_ref() {
        let local = vec![String::from("refs/remotes/origin/main")];
        assert_eq!(
            stale_tracking(&local, &[], "refs/remotes/origin/").len(),
            1,
            "so a caller that could not read the remote must not call this"
        );
    }
}

/// The held landing's timings (CLOUD-2783).
#[cfg(test)]
mod hold_tests {
    use super::Hold;
    use crate::pipeline::Step;
    #[cfg(test)]
    /// Fails by: a lap that keeps the last lap's phases, or records no entry.
    #[test]
    fn a_lap_opens_with_its_entry_and_no_phases() {
        let mut hold = Hold::new(true);
        hold.time(Step::Verify, || ());
        assert_eq!(hold.phases.len(), 1);
        hold.lap();
        assert!(hold.phases.is_empty(), "each lap's phases start afresh");
        assert!(
            hold.entry_ms.is_some(),
            "the entry is the time to the first lap"
        );
    }

    /// Fails by: the held lap's record line replaced, so the head, the entry
    /// and each step's cost are not what the record carries.
    #[test]
    fn a_held_line_names_the_head_the_entry_and_each_step() {
        let mut hold = Hold::new(true);
        hold.entry_ms = Some(5);
        hold.phases = vec![(Step::Verify, 7)];
        assert_eq!(
            hold.line("abc"),
            format!("held abc entry-ms=5 {}-ms=7", Step::Verify.as_str())
        );
    }

    /// Fails by: a hold's record line emptied, or not the held line of its own
    /// entry and phases.
    #[test]
    fn a_holds_line_is_the_held_line_of_its_entry_and_phases() {
        let mut hold = Hold::new(true);
        hold.entry_ms = Some(7);
        hold.phases = vec![(Step::Verify, 3)];
        assert_eq!(
            hold.line("abc"),
            super::held_line("abc", 7, &[(Step::Verify, 3)])
        );
        assert!(hold.line("abc").starts_with("held abc entry-ms=7 "));
    }

    /// Fails by: `Hold::after` answering `None`, so a held lap never ends on
    /// its final verify and runs on as if unheld.
    #[test]
    fn a_held_lap_ends_on_its_final_verify_and_an_unheld_one_does_not() {
        use crate::exit::ExitCode;
        assert_eq!(
            Hold::new(true).after(Step::Verify, ExitCode::Success),
            Some(ExitCode::Success)
        );
        assert_eq!(
            Hold::new(true).after(Step::Verify, ExitCode::Violation),
            Some(ExitCode::Violation)
        );
        assert_eq!(
            Hold::new(false).after(Step::Verify, ExitCode::Success),
            None
        );
    }

    /// A beat holds as many ticks as divide it, never fewer than one
    /// (CLOUD-2789).
    ///
    /// Fails by: one tick a beat whatever the cadence, or a remainder taken for
    /// the quotient.
    #[test]
    fn a_beat_holds_as_many_ticks_as_divide_it() {
        use super::ticks_per_beat;
        use std::time::Duration;
        let s = Duration::from_secs;
        assert_eq!(ticks_per_beat(s(10), s(1)), 10);
        assert_eq!(ticks_per_beat(s(7), s(2)), 3);
        assert_eq!(ticks_per_beat(s(1), s(2)), 1, "a tick longer than the beat");
        assert_eq!(ticks_per_beat(s(10), Duration::ZERO), 1);
    }
}

/// CLOUD-2982: a lap's scenario, and its verdict held to that scenario's ceiling.
#[cfg(test)]
mod lap_scenario_tests {
    use super::{Breach, Refusal, Scenario, Verified, classify, held_to_ceiling};
    use crate::config_model::LapCeiling;
    use crate::lap_counts::Counts;

    fn rs(before: &str, after: &str) -> super::ChangedText {
        (
            "src/lib.rs".to_owned(),
            Some(before.to_owned()),
            Some(after.to_owned()),
        )
    }

    const SRC: &str = "fn f() -> u8 {\n    1\n}\n";

    #[test]
    fn no_baseline_and_no_pulled_receipt_is_cold_and_carries_no_ceiling() {
        let scenario = classify(None, false, &[]);
        assert_eq!(scenario, Scenario::Cold);
        assert!(!scenario.ceilinged());
    }

    #[test]
    fn no_baseline_with_a_pulled_receipt_is_b2() {
        let scenario = classify(None, true, &[]);
        assert_eq!(scenario, Scenario::B2);
        assert!(!scenario.ceilinged());
    }

    #[test]
    fn an_empty_diff_is_scenario_b() {
        assert_eq!(classify(Some("base"), false, &[]), Scenario::B);
        assert_eq!(classify(Some("base"), true, &[]), Scenario::B);
        assert!(Scenario::B.ceilinged());
    }

    #[test]
    fn a_diff_confined_to_the_engine_line_is_scenario_p() {
        let before = "version = 1\nengine = \"v1\"\n";
        let flipped = (
            "batten.toml".to_owned(),
            Some(before.to_owned()),
            Some("version = 1\nengine = \"v2\"\n".to_owned()),
        );
        assert_eq!(classify(Some("base"), false, &[flipped]), Scenario::P);
        let other = (
            "batten.toml".to_owned(),
            Some(before.to_owned()),
            Some("version = 2\nengine = \"v2\"\n".to_owned()),
        );
        assert_eq!(classify(Some("base"), false, &[other]), Scenario::Other);
        let elsewhere = (
            "x.toml".to_owned(),
            Some(before.to_owned()),
            Some("version = 1\nengine = \"v2\"\n".to_owned()),
        );
        assert_eq!(classify(Some("base"), false, &[elsewhere]), Scenario::Other);
    }

    #[test]
    fn a_line_or_inner_doc_comment_edit_is_scenario_c_and_an_outer_doc_comment_edit_is_not() {
        let line = rs(SRC, &format!("// a note\n{SRC}"));
        assert_eq!(classify(Some("base"), false, &[line]), Scenario::C);
        let inner = rs(SRC, &format!("//! a module note\n{SRC}"));
        assert_eq!(classify(Some("base"), false, &[inner]), Scenario::C);
        let outer = rs(SRC, &format!("/// a doc\n{SRC}"));
        assert_eq!(classify(Some("base"), false, &[outer]), Scenario::Other);
        let body = rs(SRC, "fn f() -> u8 {\n    2\n}\n");
        assert_eq!(classify(Some("base"), false, &[body]), Scenario::Other);
        let deleted = ("src/lib.rs".to_owned(), Some(SRC.to_owned()), None);
        assert_eq!(classify(Some("base"), false, &[deleted]), Scenario::Other);
        let not_rust = (
            "README".to_owned(),
            Some("a".to_owned()),
            Some("// a".to_owned()),
        );
        assert_eq!(classify(Some("base"), false, &[not_rust]), Scenario::Other);
    }

    fn steps(n: u64) -> LapCeiling {
        LapCeiling {
            steps: Some(n),
            cases: None,
            mutants: None,
        }
    }

    fn ran(steps: u64) -> Counts {
        Counts {
            steps,
            ..Counts::default()
        }
    }

    #[test]
    fn a_clean_verdict_over_its_ceiling_is_refused() {
        let held = held_to_ceiling(
            Verified::Clean("h".into()),
            Scenario::C,
            &steps(1),
            Some(ran(2)),
        );
        assert_eq!(
            held,
            Verified::Refused {
                sha: "h".into(),
                cause: Refusal::Ceiling(Breach::Over {
                    scenario: Scenario::C,
                    unit: "step",
                    ran: 2,
                    ceiling: 1
                }),
            }
        );
        let Verified::Refused {
            cause: Refusal::Ceiling(breach),
            ..
        } = held
        else {
            unreachable!()
        };
        assert_eq!(breach.line(), "lap ceiling c step 2 1");
        assert_eq!(
            breach.message(Some(7)),
            "land: lap ceiling c exceeded: ran 2 step(s) against a ceiling of 1"
        );
        let cases = LapCeiling {
            steps: None,
            cases: Some(0),
            mutants: Some(9),
        };
        let over = held_to_ceiling(
            Verified::Clean("h".into()),
            Scenario::B,
            &cases,
            Some(Counts {
                cases: 1,
                ..Counts::default()
            }),
        );
        assert!(matches!(
            over,
            Verified::Refused {
                cause: Refusal::Ceiling(Breach::Over { unit: "case", .. }),
                ..
            }
        ));
        let mutants = held_to_ceiling(
            Verified::Clean("h".into()),
            Scenario::P,
            &cases,
            Some(Counts {
                mutants: 10,
                ..Counts::default()
            }),
        );
        assert!(matches!(
            mutants,
            Verified::Refused {
                cause: Refusal::Ceiling(Breach::Over {
                    unit: "mutant",
                    ran: 10,
                    ceiling: 9,
                    ..
                }),
                ..
            }
        ));
    }

    #[test]
    fn a_clean_verdict_at_its_ceiling_stays_clean() {
        let held = held_to_ceiling(
            Verified::Clean("h".into()),
            Scenario::C,
            &steps(2),
            Some(ran(2)),
        );
        assert_eq!(held, Verified::Clean("h".into()));
        let under = held_to_ceiling(
            Verified::Clean("h".into()),
            Scenario::C,
            &steps(2),
            Some(ran(1)),
        );
        assert_eq!(under, Verified::Clean("h".into()));
    }

    #[test]
    fn a_refused_verdict_over_its_ceiling_keeps_the_gates_refusal() {
        let refused = Verified::Refused {
            sha: "h".into(),
            cause: Refusal::Tree,
        };
        let held = held_to_ceiling(refused.clone(), Scenario::C, &steps(0), Some(ran(9)));
        assert_eq!(held, refused);
        let stalled = Verified::Stalled {
            sha: "h".into(),
            beats: 3,
        };
        assert_eq!(
            held_to_ceiling(stalled.clone(), Scenario::C, &steps(0), None),
            stalled
        );
    }

    #[test]
    fn no_ceiling_is_never_a_breach() {
        let held = held_to_ceiling(
            Verified::Clean("h".into()),
            Scenario::B,
            &LapCeiling::default(),
            Some(ran(1000)),
        );
        assert_eq!(held, Verified::Clean("h".into()));
        for scenario in [Scenario::Cold, Scenario::B2, Scenario::Other] {
            assert!(!scenario.ceilinged(), "{scenario:?} carries no ceiling");
        }
    }

    #[test]
    fn unread_counts_are_refused_never_clean() {
        let held = held_to_ceiling(Verified::Clean("h".into()), Scenario::B, &steps(9), None);
        assert_eq!(
            held,
            Verified::Refused {
                sha: "h".into(),
                cause: Refusal::Ceiling(Breach::Unread {
                    scenario: Scenario::B
                }),
            }
        );
        // AN EMPTY GROUP AND AN UNPARSEABLE ENTRY each read as unread.
        assert_eq!(Counts::sum([]), None);
        assert_eq!(Counts::sum(["fmt - ran"]), None);
        let Verified::Refused {
            cause: Refusal::Ceiling(breach),
            ..
        } = held
        else {
            unreachable!()
        };
        assert_eq!(breach.line(), "lap ceiling b unread");
        assert_eq!(
            breach.message(Some(42)),
            "land: lap ceiling b unread: the step counts under task 42 could not be read"
        );
    }
}
