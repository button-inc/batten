//! Writes to a local git repository: loose objects, refs, and the replay of a
//! branch onto a base that moved.
//!
//! # Why this is not `git.rs`
//!
//! `git.rs` is READ-ONLY over `gix` and says so in its own header and in
//! `mem:engineering/module-map`; the only write to a remote anywhere in the crate is
//! [`crate::lease::swap`]. Adding writes there would have made a documented
//! property false rather than changing it on purpose, so the writes live here and
//! `git.rs` keeps its character. The split is by EFFECT, not by subject: reading
//! which objects a push must carry is `git::objects_to_send`, and putting a
//! fetched object into the odb is this module's.
//!
//! # Why loose objects rather than a pack
//!
//! A received pack could be indexed into `.git/objects/pack`, and `gix-pack` can
//! do it — but `write_to_directory` sits behind the `streaming-input` feature,
//! which is not enabled here and which pulls `parking_lot` and `gix-tempfile` to
//! turn on. A lap's fetch is a handful of commits, so writing them loose costs a
//! few files and no dependency at all. **Loose is not a lesser form**: it is what
//! git itself writes for new objects, and the odb reads both without caring.
//!
//! The trade is stated rather than assumed: a fetch of thousands of objects would
//! want a pack, and this repository never clones — it fetches a lap's worth of
//! trunk. Bring a number over a slow fetch and the pack path is the answer.
//!
//! # Layering
//!
//! `policy/module-layering.rego` forbids `hook -> gitwrite` and
//! `check -> gitwrite` for the reason it forbids the same edges into `lease`: a
//! gate declared `read` must not reach a write, and the read-only allowlist is
//! DERIVED from that declaration rather than reviewed.
//!
//! # The rebase, and the one thing it must never do
//!
//! `mem:workflow/landing-loop` states the loop's only human stop: *"the only stop
//! is a rebase that conflicts."* `gix-merge` offers auto-resolution — a
//! `ResolveWith` strategy that picks a side and reports success — and taking it
//! would delete that stop, which is the whole reason the loop is safe to leave
//! running. So [`rebase`] asks
//! [`TreatAsUnresolved::forced_resolution`](gix::merge::tree::TreatAsUnresolved::forced_resolution),
//! the STRICTEST reading available: an entry a strategy resolved still counts as
//! unresolved. A conflict is then a returned [`Rebase::Conflicted`] rather than
//! an `Err`, because it is an answer about the branch and its caller must report
//! it with a pointer, not swallow it as an internal failure.
//!
//! **Nothing moves on a conflict.** The ref is written and the worktree touched
//! only after every commit in the range has replayed, so a refusal leaves the
//! clone exactly as it was — no detached HEAD, no `rebase --abort` to remember,
//! no half-replayed state for the next lap to discover.

use std::path::Path;

use anyhow::Result;

use gix::objs::Write as _;

use crate::lease::Object;

/// Write objects into the repository's odb, skipping any it already carries.
///
/// **Idempotent, because a fetch can overlap what is already held.** An object
/// the odb has is not rewritten — git addresses by content, so a rewrite would
/// produce the identical bytes at the identical path and only cost IO.
///
/// # Errors
///
/// A repository that will not open, or an object the odb refuses. **A refused
/// write is an error rather than a skip**: an object that did not land is one a
/// later read will not find, and discovering that at the read is discovering it
/// far from the cause.
pub fn write_objects(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    objects: &[Object],
) -> Result<usize> {
    if objects.is_empty() {
        return Ok(0);
    }
    let repo = crate::git::open_for_write(env, dir)?;
    let mut written = 0;
    for object in objects {
        let id = gix::ObjectId::from_hex(object.id.as_bytes())
            .map_err(|err| anyhow::anyhow!("gitwrite: {} is not an object id: {err}", object.id))?;
        if repo.find_object(id).is_ok() {
            continue;
        }
        // THROUGH THE ODB HANDLE, because `Repository::write_object` takes a typed
        // `WriteTo` value and re-serialises it — which would round-trip bytes the
        // pack reader already produced and hashed, through a second encoder. The
        // handle takes the payload and the kind it was hashed as, so what lands
        // is exactly what was read.
        let landed = repo
            .objects
            .write_buf(object.kind, &object.body)
            .map_err(|err| anyhow::anyhow!("gitwrite: {} will not write: {err}", object.id))?;
        // THE ODB'S OWN ID MUST MATCH THE ONE THE READER DERIVED. They are
        // computed the same way, so a disagreement means the bytes changed
        // between the pack reader and here — which is exactly the corruption a
        // delta applied wrongly produces, and it must not become an object under
        // a plausible-looking name.
        if landed != id {
            return Err(anyhow::anyhow!(
                "gitwrite: {} landed as {landed}, so its bytes are not what was read",
                object.id
            ));
        }
        written += 1;
    }
    Ok(written)
}

/// Point `reference` at `id`.
///
/// **Unconditional, and that is the caller's decision to make.** A fetch writes
/// a remote-tracking ref, which is a record of what the remote said rather than a
/// claim anyone races for — the compare-and-swap that matters is the REMOTE one,
/// and that is [`crate::lease::swap`]'s. A local ref two processes contend for
/// would need a different function, and there is no such caller.
///
/// # Errors
///
/// A repository that will not open, an id that will not parse, or a ref the
/// backend refuses to move.
pub fn set_ref(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    reference: &str,
    id: &str,
) -> Result<()> {
    let mut repo = crate::git::open_for_write(env, dir)?;
    with_fallback_committer(&mut repo);
    let target = gix::ObjectId::from_hex(id.as_bytes())
        .map_err(|err| anyhow::anyhow!("gitwrite: {id} is not an object id: {err}"))?;
    let name: gix::refs::FullName = reference
        .try_into()
        .map_err(|err| anyhow::anyhow!("gitwrite: {reference} is not a ref name: {err}"))?;
    repo.edit_reference(gix::refs::transaction::RefEdit {
        change: gix::refs::transaction::Change::Update {
            log: gix::refs::transaction::LogChange {
                mode: gix::refs::transaction::RefLog::AndReference,
                force_create_reflog: false,
                message: "batten: fetch".into(),
            },
            expected: gix::refs::transaction::PreviousValue::Any,
            new: gix::refs::Target::Object(target),
        },
        name,
        deref: false,
    })
    .map_err(|err| {
        let mut chain = err.to_string();
        let mut source = std::error::Error::source(&err);
        while let Some(cause) = source {
            chain.push_str(": ");
            chain.push_str(&cause.to_string());
            source = cause.source();
        }
        anyhow::anyhow!("gitwrite: {reference} will not move: {chain}")
    })?;
    Ok(())
}

/// Say the identity a reflog entry falls back to where none is configured, as
/// `git` itself does (CLOUD-2971): the handle is opened isolated from global
/// config, so a lap worktree moving a tracking ref had no committer and gix
/// refused the reflog. A configured committer still wins.
fn with_fallback_committer(repo: &mut gix::Repository) {
    let mut config = repo.config_snapshot_mut();
    let _ = config.set_value(
        &gix::config::tree::gitoxide::Committer::NAME_FALLBACK,
        "batten",
    );
    let _ = config.set_value(
        &gix::config::tree::gitoxide::Committer::EMAIL_FALLBACK,
        "batten@localhost",
    );
}

/// Move `reference` from `old` to `new` only while it still reads `old`: the
/// receive-pack half of a `file://` remote (CLOUD-2993).
///
/// [`crate::lease::ZERO`] on the `old` side is "must not exist", and on the
/// `new` side a delete, the same command shape the wire carries. `Ok(false)` is
/// a stale `old`, and nothing moved: a lost race is an answer, not an error.
///
/// # Errors
///
/// A repository that will not open, an id or name that will not parse, or a
/// backend that refuses an edit the comparison admitted.
pub fn compare_and_swap_ref(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    reference: &str,
    old: &str,
    new: &str,
) -> Result<bool> {
    use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
    let zero = crate::lease::ZERO;
    let mut repo = crate::git::open_for_write(env, dir)?;
    with_fallback_committer(&mut repo);
    let parse = |id: &str| {
        gix::ObjectId::from_hex(id.as_bytes())
            .map_err(|err| anyhow::anyhow!("gitwrite: {id} is not an object id: {err}"))
    };
    let name: gix::refs::FullName = reference
        .try_into()
        .map_err(|err| anyhow::anyhow!("gitwrite: {reference} is not a ref name: {err}"))?;
    // THE COMPARISON IS READ FIRST so a stale `old` answers `false` rather than
    // a backend error; the edit still carries it, so a write landing between the
    // two is refused by the backend, never overwritten.
    let current = repo
        .try_find_reference(reference)
        .map_err(|err| anyhow::anyhow!("gitwrite: {reference} will not read: {err}"))?
        .and_then(|found| found.target().try_id().map(ToOwned::to_owned));
    let expected_old = if old == zero { None } else { Some(parse(old)?) };
    if current != expected_old {
        return Ok(false);
    }
    let expected = match expected_old {
        None => PreviousValue::MustNotExist,
        Some(id) => PreviousValue::MustExistAndMatch(gix::refs::Target::Object(id)),
    };
    let change = if new == zero {
        Change::Delete {
            expected,
            log: RefLog::AndReference,
        }
    } else {
        Change::Update {
            log: LogChange {
                mode: RefLog::AndReference,
                force_create_reflog: false,
                message: "batten: push".into(),
            },
            expected,
            new: gix::refs::Target::Object(parse(new)?),
        }
    };
    // A WRITE THAT LANDED BETWEEN THE READ AND THE EDIT is a lost swap, not a
    // backend failure: gix refuses the edit under the ref lock and classifies
    // it a conflict, and the answer is the one a stale `old` gets, `false`
    // (P4: 32 writers at once raced here and failed instead of retrying).
    match repo.edit_reference(RefEdit {
        change,
        name,
        deref: false,
    }) {
        Err(err) if err.classify().is_conflict() => return Ok(false),
        edited => edited,
    }
    // THE SOURCE IS KEPT, not flattened to text: a caller tells a lost ref
    // lock (another writer holds it: an `AlreadyExists` `std::io::Error` in
    // the chain) from a broken backend, as receive-pack does.
    .map_err(|err| {
        anyhow::Error::new(err).context(format!("gitwrite: {reference} will not move"))
    })?;
    Ok(true)
}

/// A commit's tree, as a detached id.
///
/// A free function rather than a closure because both halves of the replay ask
/// it and a closure would have to be threaded through or written twice.
fn tree_of(repo: &gix::Repository, id: gix::ObjectId) -> Result<gix::ObjectId> {
    let commit = repo
        .find_commit(id)
        .map_err(|err| anyhow::anyhow!("gitwrite: {id} will not read: {err}"))?;
    Ok(commit
        .tree_id()
        .map_err(|err| anyhow::anyhow!("gitwrite: {id} has no tree: {err}"))?
        .detach())
}

/// What a replay of a branch onto a moved base did.
///
/// Three answers rather than two, because "already there" is not a degenerate
/// success: a lap whose base did not move must not mint new SHAs, since every
/// receipt in the loop is keyed to the commit it validated and a gratuitous
/// rewrite throws all of them away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rebase {
    /// The branch already descends from the base. Nothing was replayed, no ref
    /// moved, and no file was touched.
    Current,
    /// Every commit replayed. The branch now points at `head`.
    Replayed {
        /// The new tip.
        head: String,
        /// How many commits were replayed onto the new base.
        commits: usize,
    },
    /// A commit would not replay. **Nothing was moved** — see this module's
    /// header for why that is the design rather than an implementation detail.
    Conflicted {
        /// The ORIGINAL commit that would not replay, as a full sha.
        commit: String,
        /// The paths it conflicts at — pointers, per non-negotiable rule 4,
        /// never a byte of either side's content.
        paths: Vec<String>,
    },
}

/// Remove `reference`, whatever it points at.
///
/// **`Any` for the expected value, matching [`set_ref`]'s reasoning**: the only
/// caller deletes a remote-TRACKING ref, which is this clone's record of what a
/// remote said rather than a claim anyone races for. The compare-and-swap that
/// matters is the remote one, and that is [`crate::lease::swap`]'s.
///
/// # Errors
///
/// A repository that will not open, a name that will not parse, or a backend
/// that refuses the edit.
pub fn delete_ref(env: &batten_ambient::host::HostEnv, dir: &Path, reference: &str) -> Result<()> {
    let repo = crate::git::open_for_write(env, dir)?;
    let name: gix::refs::FullName = reference
        .try_into()
        .map_err(|err| anyhow::anyhow!("gitwrite: {reference} is not a ref name: {err}"))?;
    repo.edit_reference(gix::refs::transaction::RefEdit {
        change: gix::refs::transaction::Change::Delete {
            expected: gix::refs::transaction::PreviousValue::Any,
            log: gix::refs::transaction::RefLog::AndReference,
        },
        name,
        deref: false,
    })
    .map_err(|err| anyhow::anyhow!("gitwrite: {reference} will not delete: {err}"))?;
    Ok(())
}

/// Put a detached `HEAD` back on the one branch it fast-forwards, or `None`.
///
/// **A CLOUD CHECKOUT DETACHES BY DESIGN (CLOUD-2840).** The harness checks the
/// session's branch out at whatever commit it cloned, then detaches `HEAD` at the
/// revision the session asked for, so the branch is behind and `HEAD` has no
/// name: `land` refused there with "a detached HEAD has no branch to key", and a
/// cold container could not reach `verify` without a hand-run `git switch`.
///
/// **NO COMMIT OF ITS OWN, ONLY ONE BRANCH.** A local branch qualifies when its
/// upstream carries `HEAD` and its tip is either an ancestor of `HEAD` or a
/// value its upstream ref once held (its reflog), so moving it to `HEAD` loses
/// no commit the remote never had and claims nothing the remote does not hold.
/// The second arm is the cloud checkout after a rewrite: the harness's branch is
/// a cached snapshot of history the remote replaced, measured as
/// `588922f04 … fetch … storing head` under a tip it does not descend from. Exactly one must qualify: two is a choice this must not make,
/// and none is a detached `HEAD` somebody chose (a bisect, a rebase, a review),
/// which is left exactly as it was. The branch moves only if it still holds the
/// tip that was judged, and the index and worktree are untouched because `HEAD`
/// keeps its commit.
///
/// `Ok(None)` for an attached `HEAD` too: there is nothing to put back.
///
/// # Errors
///
/// A repository that will not open, or a backend that refuses the edit.
pub fn attach_detached(env: &batten_ambient::host::HostEnv, dir: &Path) -> Result<Option<String>> {
    let repo = crate::git::open_for_write(env, dir)?;
    let Ok(head) = repo.head() else {
        return Ok(None);
    };
    if head.referent_name().is_some() {
        return Ok(None);
    }
    let Some(at) = head.id().map(gix::Id::detach) else {
        return Ok(None);
    };
    let carries = |base: gix::ObjectId, tip: gix::ObjectId| {
        base == tip
            || repo
                .merge_base(base, tip)
                .is_ok_and(|found| found.is_some_and(|found| found.detach() == base))
    };
    // A TIP THE REMOTE ONCE HELD carries nothing of this clone's own: every
    // commit under it was on the remote, so moving the branch off it loses no
    // work. That is the cloud checkout after a rewrite, whose branch is the
    // clone's snapshot of history the remote has since replaced.
    let remote_once_held = |upstream: &gix::refs::FullName, tip: gix::ObjectId| {
        repo.find_reference(upstream.as_ref())
            .is_ok_and(|reference| {
                let mut log = reference.log_iter();
                log.all().ok().flatten().is_some_and(|mut lines| {
                    lines.any(|line| line.is_ok_and(|line| line.new_oid() == tip))
                })
            })
    };
    let mut fits: Vec<(gix::refs::FullName, gix::ObjectId)> = Vec::new();
    let references = repo
        .references()
        .map_err(|err| anyhow::anyhow!("gitwrite: the refs will not list: {err}"))?;
    let branches = references
        .local_branches()
        .map_err(|err| anyhow::anyhow!("gitwrite: the branches will not list: {err}"))?;
    for branch in branches.flatten() {
        let name = branch.name().to_owned();
        let Some(tip) = branch.target().try_id().map(ToOwned::to_owned) else {
            continue;
        };
        let Some(upstream_name) = repo
            .branch_remote_tracking_ref_name(name.as_ref(), gix::remote::Direction::Fetch)
            .and_then(std::result::Result::ok)
            .map(|tracking| tracking.as_ref().to_owned())
        else {
            continue;
        };
        let Some(upstream) = repo
            .find_reference(upstream_name.as_ref())
            .ok()
            .and_then(|mut tracking| tracking.peel_to_id().ok().map(gix::Id::detach))
        else {
            continue;
        };
        if carries(at, upstream) && (carries(tip, at) || remote_once_held(&upstream_name, tip)) {
            fits.push((name, tip));
        }
    }
    let [(name, tip)] = fits.as_slice() else {
        return Ok(None);
    };
    let log = |message: &str| gix::refs::transaction::LogChange {
        mode: gix::refs::transaction::RefLog::AndReference,
        force_create_reflog: false,
        message: message.into(),
    };
    repo.edit_references([
        gix::refs::transaction::RefEdit {
            change: gix::refs::transaction::Change::Update {
                log: log("batten: fast-forward to the detached HEAD"),
                expected: gix::refs::transaction::PreviousValue::MustExistAndMatch(
                    gix::refs::Target::Object(*tip),
                ),
                new: gix::refs::Target::Object(at),
            },
            name: name.clone(),
            deref: false,
        },
        gix::refs::transaction::RefEdit {
            change: gix::refs::transaction::Change::Update {
                log: log("batten: attach HEAD"),
                expected: gix::refs::transaction::PreviousValue::MustExistAndMatch(
                    gix::refs::Target::Object(at),
                ),
                new: gix::refs::Target::Symbolic(name.clone()),
            },
            name: "HEAD"
                .try_into()
                .map_err(|err| anyhow::anyhow!("gitwrite: HEAD is not a ref name: {err}"))?,
            deref: false,
        },
    ])
    .map_err(|err| anyhow::anyhow!("gitwrite: HEAD will not attach: {err}"))?;
    Ok(Some(name.shorten().to_string()))
}

/// Does `tip` already carry `candidate`?
///
/// # Why it lives here rather than in `git.rs`
///
/// [`rebase`] below asks this same question inline and says why: **CLOUD-36
/// refuses ancestry as a MERGED-NESS answer**, because landing rebases and a
/// branch that landed is not an ancestor of anything. That refusal stands. What
/// is asked here is the other question — whether a tree really is built on a
/// commit — and for that, ancestry is exactly the predicate.
///
/// So the primitive lives beside the one caller that had already justified it,
/// where the misuse CLOUD-36 names cannot spread by looking like a general
/// utility in the module a reader browses for reads.
///
/// It is public because `speculation` needs the same question and must not open
/// the backend itself: `gix_is_confined_to_the_git_modules` refuses a fourth
/// module reaching `gix`, and it caught that module's first draft doing so. The
/// alternative — widening the confinement list for a predicate this file already
/// contains — would have bought a second place to get ancestry wrong.
///
/// `false` for anything that will not resolve, which is the fail-closed
/// direction every caller of this wants: a bet whose base cannot be read is not
/// a bet whose base is present.
///
/// A READ, so it opens fresh without spending the hook call's memo (CLOUD-2526).
#[must_use]
pub fn carries(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    candidate: &str,
    tip: &str,
) -> bool {
    let Ok(repo) = crate::git::open_fresh(env, dir) else {
        return false;
    };
    let resolve = |rev: &str| repo.rev_parse_single(rev).ok().map(gix::Id::detach);
    let (Some(base), Some(head)) = (resolve(candidate), resolve(tip)) else {
        return false;
    };
    repo.merge_base(base, head)
        .is_ok_and(|found| found.is_some_and(|found| found.detach() == base))
}

/// The merge commits in `base..tip`, oldest last, or `None` where either rev
/// will not resolve or the range will not walk (could-not-look).
///
/// A LINEAR TRUNK REFUSES THEM, so descending from the base is not linearity:
/// measured on #1132, two merges sat in a branch that `land linear` passed as
/// "built on origin/main", and every fast-forward was declined by the ruleset.
///
/// A READ, so it opens fresh without spending the hook call's memo (CLOUD-2526).
#[must_use]
pub fn merges_in(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    base: &str,
    tip: &str,
) -> Option<Vec<String>> {
    let repo = crate::git::open_fresh(env, dir).ok()?;
    let resolve = |rev: &str| repo.rev_parse_single(rev).ok().map(gix::Id::detach);
    let (base, tip) = (resolve(base)?, resolve(tip)?);
    let walk = repo.rev_walk([tip]).with_hidden([base]).all().ok()?;
    let mut merges = Vec::new();
    for step in walk {
        let info = step.ok()?;
        if info.parent_ids().count() > 1 {
            merges.push(info.id().to_hex().to_string());
        }
    }
    Some(merges)
}

/// Replay `branch` onto `onto`, and update the worktree to match.
///
/// The commits in `onto..branch` are replayed oldest first, each as a three-way
/// merge of the running result against that commit's own tree with its first
/// parent's tree as the base — which is what `git rebase` does, spelled out.
///
/// **A merge commit in the range is refused here rather than flattened.** `git
/// rebase` without `--rebase-merges` silently drops one, and guessing is the
/// wrong direction when the whole point of the range is that its patches reach
/// `main` unchanged. `land`'s own entry points ([`rebase_resolving`],
/// [`rebase_proposing`]) flatten such a range instead, replaying each merge
/// against its first parent so nothing it carried is dropped and the result
/// holds no merge commit, which the trunk's ruleset refuses; this one — the
/// speculation bet's — keeps refusing, because a bet merged into a branch could
/// not be shed by its unwind.
///
/// **A replayed commit loses its signature, exactly as `git rebase` without `-S`
/// does.** A rebase mints new bytes, so a carried-over `gpgsig` would be a
/// signature over a commit that no longer exists — worse than none, because it
/// looks like provenance. The header is dropped; re-signing is the caller's, and
/// there is no caller that wants a signature over a commit it is about to rewrite
/// again on the next lap.
///
/// # Errors
///
/// A repository that will not open, a ref or rev that will not resolve, a merge
/// the engine cannot compute, or a worktree write that fails. A CONFLICT is not
/// an error — it is [`Rebase::Conflicted`].
pub fn rebase(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    onto: &str,
) -> Result<Rebase> {
    // The range and the graft point are the same rev, which is what an ordinary
    // rebase means: replay everything this branch has that `onto` does not.
    replay_onto(env, dir, branch, onto, onto)
}

/// [`rebase`], with the conflict at named paths taken from the WORKTREE.
///
/// # The loop's one human stop had no route to take it (CLOUD-1586)
///
/// `mem:workflow/landing-loop` gives the loop exactly one human stop — a rebase
/// that conflicts — and the module header above states the design that makes the
/// stop safe: **nothing moves on a conflict**, so there is no detached HEAD and
/// no half-replayed state for the next lap to find. That is right, and it left
/// the human nothing to resolve. The predecessor shell lander left an ordinary
/// rebase in progress, where `git add` and `git rebase --continue` are the route;
/// this engine leaves a clean tree and a refusal. For a while the only way back
/// to a resolvable state was re-creating the rebase by hand — which this
/// repository's own hand-stepping row denies, with no hatch of any kind.
/// Measured on #848 twice: the loop stopped, and no route it named was open.
///
/// **This function is that route, and since CLOUD-1537 the stop names it.**
/// The engine's conflict line and the hand-stepping row's own `reason` both spell
/// `batten land replay <ref> --resolve <path>` now. That mattered because the
/// route had existed since v0.0.153 while its only mention anywhere in the crate
/// was its own flag doc, so a conflicted branch still read as a dead end — a
/// remedy nobody can find is the same as no remedy.
///
/// # Why the resolution comes from the worktree, and why that needs no state
///
/// The alternative is `git rebase`'s: materialise the conflict, remember where
/// the replay got to, and continue. That needs the remainder of the range
/// persisted across invocations, and a half-replayed branch on disk — the exact
/// state the header refuses.
///
/// This is stateless instead. The whole replay re-runs from its base on every
/// invocation, so the caller supplies the merged content UP FRONT: edit the file
/// in the worktree, name it here, and the replay uses those bytes for that path
/// instead of refusing. Nothing is remembered, nothing is left half-done, and a
/// run with no `resolutions` is byte-identical to [`rebase`].
///
/// **It resolves a PATH, never a side.** There is no `--ours`/`--theirs`: those
/// would be the auto-resolution the module header refuses, one strategy pick
/// wearing a flag. What the caller supplies is content they wrote, which is a
/// decision a person made rather than one the engine took for them.
///
/// **EACH RESOLUTION IS SPENT ONCE, AND SINCE CLOUD-1670 THAT IS PER ENTRY
/// RATHER THAN PER PATH.** The rule it enforces is unchanged: one file carries
/// one version of its content, so using it for a second merge OF THAT PATH would
/// be replaying a resolution for a merge nobody looked at. What changed is that
/// the caller can now WRITE a second version. An entry is `<path>` — content
/// from the worktree, spent on the first conflict of that path — or
/// `<path>=<file>`, content from a file authored for one merge of it; entries
/// naming the same path are spent in the order given, one per conflict.
///
/// **The per-path spelling was a permanent stop for a path that conflicts
/// twice, and this branch is where it was measured.** One declared document
/// conflicted at FOUR of #848's commits, because four of them edit a single
/// line the base branch had also moved; a second document conflicted at four
/// more. Every run resolved the first and refused at the second, moved nothing,
/// and the next run re-derived the identical range — which is precisely the
/// shape the paragraph below says the patch-identity drop exists to remove,
/// arrived at through the path rather than through the offer. Naming the path
/// four times did not help, by construction: the offer was a SET of paths.
///
/// The documents are not named here, and that is rule 1 rather than reticence:
/// they are a consumer's own config, `document_facts`'s
/// `no_artifact_name_reaches_the_core` refuses one in this crate, and it caught
/// the first draft of this very paragraph.
///
/// Naming a path more than once is therefore an assertion, not a loophole: the
/// caller is saying they read each of those merges and wrote an answer for each.
/// A different path later in the range is still a different question and may be
/// named in the same run.
///
/// Spending the whole offer at the first conflicting commit enforced the same
/// rule and made a CHAIN unresolvable, which is worse than the case it guarded:
/// nothing moves on a conflict, so a range conflicting at two paths could never
/// complete — every run resolved the first, refused at the second, moved
/// nothing, and the next run re-derived the identical range. That is the
/// permanent-stop shape [`rebase`]'s patch-identity drop exists to remove,
/// reintroduced by its own remedy.
///
/// # Errors
///
/// As [`rebase`], plus a named path that cannot be read from the worktree — that
/// is a usage error rather than a conflict, because the caller asserted a
/// resolution exists there.
pub fn rebase_resolving(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    onto: &str,
    resolutions: &[String],
) -> Result<Rebase> {
    replay_range(
        (env, dir),
        branch,
        branch,
        (onto, onto),
        resolutions,
        None,
        true,
    )
    .map(|(rebase, _)| rebase)
}

/// One conflicted path's candidate, if a shape covered every region of it
/// (CLOUD-1956).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The conflicted path, as [`Rebase::Conflicted`] names it.
    pub path: String,
    /// Where the candidate was written and the shapes that made it, or `None`
    /// when any region matched no shape — the path is then the human's alone.
    pub proposal: Option<(std::path::PathBuf, Vec<crate::propose::Shape>)>,
}

/// [`rebase_resolving`], and on a conflict a candidate per conflicted path
/// written under `into` (CLOUD-1956).
///
/// **A candidate is never applied.** The replay stops and moves nothing exactly
/// as without `into`; what differs is that each conflicted path whose every
/// region matches a [`crate::propose::Shape`] gets its merge written to
/// `into/<path>`, for a person to read and pass back as `--resolve
/// <path>=<file>`. The module header's refusal of auto-resolution is untouched:
/// the only act that writes a resolution into a tree is still the caller's.
///
/// A separate entry point rather than a field on [`Rebase::Conflicted`], because
/// that enum is public and a field added to it is a semver break for a feature
/// that adds a capability.
///
/// # Errors
///
/// As [`rebase_resolving`], plus a candidate that cannot be written under `into`.
pub fn rebase_proposing(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    onto: &str,
    resolutions: &[String],
    into: &Path,
) -> Result<(Rebase, Vec<Candidate>)> {
    replay_range(
        (env, dir),
        branch,
        branch,
        (onto, onto),
        resolutions,
        Some(into),
        true,
    )
}

/// Replay `upstream..branch` onto `onto`, and update the worktree to match.
///
/// **`git rebase --onto`, and the third argument is the whole of it.** [`rebase`]
/// bounds the range by the place it grafts to, which is right when they are the
/// same rev and wrong when they are not — and the case that needs them apart is
/// unwinding a bet this process ADOPTED (CLOUD-862). Such a bet has no undo
/// point, because the process that recorded one is gone; what it has is the
/// borrowed base, and `origin/main..HEAD` minus the borrowed range is precisely
/// this branch's own commits. Bounding by `onto` there would replay the borrowed
/// commits too, which is the tree the unwind exists to get rid of.
///
/// Everything else is [`rebase`]'s and is documented there: merge commits
/// refused, signatures dropped, a conflict returned rather than raised.
///
/// # Errors
///
/// As [`rebase`].
pub fn replay_onto(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    upstream: &str,
    onto: &str,
) -> Result<Rebase> {
    replay_range(
        (env, dir),
        branch,
        branch,
        (upstream, onto),
        &[],
        None,
        false,
    )
    .map(|(rebase, _)| rebase)
}

/// Replay `upstream..tip` onto `onto` in the linked worktree `dir`, moving only
/// that worktree's detached `HEAD` (CLOUD-2971).
///
/// A lap freezes its commit here: the worktree shares every ref with the
/// checkout it was linked from, so the replay must name no branch, or the
/// checkout's branch would move under the agent. `dir`'s `HEAD` must already be
/// at `tip`, as [`link_detached`] or [`move_detached`] leave it. A range
/// carrying a merge flattens onto the base as the lap's own rebase does, when
/// the bound is the base.
///
/// # Errors
///
/// As [`rebase`].
pub fn replay_detached(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    tip: &str,
    upstream: &str,
    onto: &str,
) -> Result<Rebase> {
    replay_range(
        (env, dir),
        tip,
        "HEAD",
        (upstream, onto),
        &[],
        None,
        upstream == onto,
    )
    .map(|(rebase, _)| rebase)
}

/// Replay `upstream..tip` onto `onto` and point `target` at the result: the
/// commits one ref gained, grafted onto a different one.
///
/// A trunk-replayed branch catching up with its own remote (CLOUD-2904):
/// `tip` is the remote branch, `upstream` the pre-image the trunk replay
/// rewrote, `onto` the replayed head, and `target` the branch. Only the
/// sibling's commits move; the trunk's history stays where the replay put it.
///
/// # Errors
///
/// As [`rebase`].
pub fn graft(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    tip: &str,
    target: &str,
    upstream: &str,
    onto: &str,
) -> Result<Rebase> {
    replay_range((env, dir), tip, target, (upstream, onto), &[], None, false)
        .map(|(rebase, _)| rebase)
}

/// `bound..tip`, newest first, and the merge commits among it.
fn walk_range(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    bound: gix::ObjectId,
    upstream: &str,
    branch: &str,
) -> Result<(
    Vec<gix::ObjectId>,
    std::collections::BTreeSet<gix::ObjectId>,
)> {
    let walk = repo
        .rev_walk([tip])
        .with_hidden([bound])
        .all()
        .map_err(|err| anyhow::anyhow!("gitwrite: {upstream}..{branch} will not walk: {err}"))?;
    let mut range = Vec::new();
    let mut merge_commits = std::collections::BTreeSet::new();
    for step in walk {
        let info = step.map_err(|err| {
            anyhow::anyhow!("gitwrite: {upstream}..{branch} will not walk: {err}")
        })?;
        if info.parent_ids().count() > 1 {
            merge_commits.insert(info.id().detach());
        }
        range.push(info.id().detach());
    }
    Ok((range, merge_commits))
}

/// The replay every entry point above funnels into.
///
/// `resolutions` is [`rebase_resolving`]'s and is empty for every other caller,
/// which is what makes the added parameter behaviour-preserving rather than a
/// second replay to keep in step. `range` is `(upstream, onto)`: the bound the
/// walk hides and the base the replay grafts onto.
fn replay_range(
    (env, dir): (&batten_ambient::host::HostEnv, &Path),
    branch: &str,
    target: &str,
    (upstream, onto): (&str, &str),
    resolutions: &[String],
    propose_into: Option<&Path>,
    merge_ok: bool,
) -> Result<(Rebase, Vec<Candidate>)> {
    let repo = crate::git::open_for_write(env, dir)?;
    let resolve = |rev: &str| {
        repo.rev_parse_single(rev)
            .map_err(|err| anyhow::anyhow!("gitwrite: {rev} will not resolve: {err}"))
            .map(gix::Id::detach)
    };
    let base = resolve(onto)?;
    let bound = resolve(upstream)?;
    let tip = resolve(branch)?;

    // "Does this branch already sit on the base" is an ancestry question, and it
    // is asked HERE rather than added to `git.rs` as an `is_ancestor`. CLOUD-36's
    // refusal stands and is about a different question: whether a LANDED branch
    // is on `main`, which ancestry answers wrongly because landing rebases. What
    // is asked here is whether there is anything to replay, and for that ancestry
    // is exactly the predicate — the base is an ancestor of the tip iff the tip
    // already carries it.
    // ASKED OF THE GRAFT POINT AND THE BOUND ALIKE, and both are needed once
    // they can differ: there is nothing to replay when the tip already carries
    // `onto` AND the range is empty. An adopted bet's unwind has a tip that
    // carries its bound and NOT its graft point, which is exactly the case that
    // must not short-circuit.
    let descends = bound == base
        && repo
            .merge_base(base, tip)
            .is_ok_and(|found| found.is_some_and(|found| found.detach() == base));

    let (mut range, merge_commits) = walk_range(&repo, tip, bound, upstream, branch)?;
    let merges = !merge_commits.is_empty();
    // A REPLAY CANNOT REPRODUCE A MERGE COMMIT, and only `land`'s own catch-up
    // may answer one with a merge instead (CLOUD-2054). A speculative bet merged
    // into a branch could not be shed by the unwind, and the unwind itself
    // (`bound != base`) must drop borrowed commits, which a merge cannot do — so
    // every other shape keeps the refusal, now naming why.
    if merges && (!merge_ok || bound != base) {
        return Err(anyhow::anyhow!(
            "gitwrite: {upstream}..{branch} carries a merge, which only `land`'s rebase brings onto a moved base"
        ));
    }
    // A BRANCH THAT CARRIES A MERGE IS NEVER CURRENT, even on the base: the
    // trunk's ruleset refuses a merge commit (`GH013 ... must not contain merge
    // commits`), so a branch that merely descends would be readied, pass CI and
    // be refused at the fast-forward. Measured on #1132: two catch-up merges sat
    // in the range, `land` said "nothing replayed" for three laps, and every
    // fast-forward was declined.
    if descends && !merges {
        return Ok((Rebase::Current, Vec::new()));
    }
    // The walk is newest first and a replay is oldest first.
    range.reverse();

    let options = repo
        .tree_merge_options()
        .map_err(|err| anyhow::anyhow!("gitwrite: no merge options: {err}"))?;
    let committer = repo
        .committer()
        .ok_or_else(|| anyhow::anyhow!("gitwrite: this repository has no configured committer"))?
        .map_err(|err| anyhow::anyhow!("gitwrite: the configured committer will not parse: {err}"))?
        .to_owned()
        .map_err(|err| {
            anyhow::anyhow!("gitwrite: the configured committer will not parse: {err}")
        })?;
    let empty = gix::ObjectId::empty_tree(repo.object_hash());
    let context = Replay {
        dir,
        options: &options,
        committer: &committer,
        empty,
        propose_into,
    };

    // A RANGE CARRYING A MERGE IS FLATTENED ONTO THE BASE, NEVER MERGED.
    //
    // CLOUD-2054 answered it with a merge of the moved base, on the premise that
    // "the result still fast-forwards". The trunk refuses it: its ruleset forbids
    // merge commits, so every such head was green and undeliverable. Refusing the
    // range instead (the earlier shape) left a hand squash as the route, which on
    // #1056 dropped a breaking-change marker and 211 commits.
    //
    // So a merge is replayed like any commit, against its FIRST parent, as
    // [`replay`] does for every commit: its delta is the trunk it carried plus
    // anything it changed itself. Onto a base that already holds that trunk, a
    // pure catch-up merge changes nothing and is skipped below; a merge that
    // carried its own content (a resolution, an edit) lands as one ordinary
    // commit, or stops on a conflict. Nothing it held is dropped unread.

    // **A COMMIT WHOSE CHANGE IS ALREADY ON THE BASE IS DROPPED, NOT REPLAYED**
    // (CLOUD-1586). This is `git rebase`'s own behaviour — it builds the list
    // through `git cherry`, which compares patch identities and omits the
    // commits the upstream already carries — and its absence here was a
    // PERMANENT stop rather than a slow path: a change that reached `main` by
    // any route other than this branch's own merge (a cherry-pick, an
    // independent re-implementation, a fix ported ahead of the PR) stays in
    // `upstream..branch` because it is not REACHABLE from the base, gets
    // three-way merged against a base that already contains it, and conflicts.
    // Every later lap re-derives the same range and conflicts identically, so
    // the loop cannot make progress no matter how many times it runs.
    //
    // Measured on this branch: `3f308039` and `main`'s `a7935a7b` share patch
    // identity `f185159e…`, and the replay stopped on it every lap. The
    // resolution needed a hand rebase, which `patch run loose` denies —
    // so the engine's missing drop presented as a policy deadlock and cost a
    // human override to get past.
    //
    // ANCHORED ON `branch..onto`, which is `git cherry`'s comparison side: the
    // commits the base has and this branch does not. `upstream..onto` is the
    // wrong set and is empty in the common case where the graft point IS the
    // bound, which would make this whole guard a no-op.
    //
    // A range that will not read is an EMPTY set, never a refusal: could-not-look
    // here means replay everything, which is the behaviour that existed before
    // and can only conflict, never silently drop work.
    let already = drop_set(env, dir, branch, upstream, onto, bound != base);

    let mut cursor = base;
    let mut replayed = 0usize;
    // THE OFFER, PARSED ONCE AND SPENT PER OCCURRENCE (CLOUD-1670).
    //
    // An entry is `<path>` — content from the worktree, as it always was — or
    // `<path>=<file>`, content from a file the caller wrote for ONE merge of that
    // path. The pair is what makes a path conflicting at several commits
    // resolvable at all, and it is the honest shape rather than reuse: the second
    // occurrence gets bytes somebody authored for it, not the first occurrence's
    // answer applied again to a merge nobody looked at.
    let offer = parse_offer(resolutions);
    let mut used: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for original in &range {
        // `commit_identity` is `None` for a commit that changes nothing, and an
        // absent identity must not match another absent one — so an empty commit
        // is replayed rather than dropped, and stays the caller's to reason about.
        if crate::git::commit_identity(&repo, original)
            .is_some_and(|identity| already.contains(&identity))
        {
            continue;
        }
        // **EACH PATH IS SPENT ONCE, rather than the whole offer at the first
        // conflicting commit.** One worktree file holds one version of its
        // content, so reusing it for a SECOND merge of the same path would be
        // inventing a resolution nobody looked at — that is the rule, and it is
        // about the path rather than about the commit.
        //
        // Spending the whole offer at the first conflict enforced the same rule
        // and made a CHAIN unresolvable, which is worse than the case it
        // guarded. Nothing moves on a conflict, so a range whose commits
        // conflict at two different paths could never complete: every run
        // resolved the first, refused at the second, moved nothing, and the next
        // run re-derived the identical range. Measured on #848 — `fetch.rs` at
        // one commit and `egress-fencing.rego` at another — where it is the
        // permanent-stop shape the patch-identity drop above exists to remove,
        // reintroduced by its own remedy.
        //
        // SPENT PER OCCURRENCE SINCE CLOUD-1670, and the rule above is unchanged
        // by it: what a path may not do is reuse ONE resolution twice. The offer
        // for this commit is, per path, the NEXT unspent entry naming it — so a
        // caller who wrote four files for four merges of one path gets each
        // applied to the merge they wrote it for, and a caller who named the path
        // once still spends it once. Nothing is remembered across invocations;
        // the whole range re-runs and the offer is re-read from argv.
        let offered = next_offer(&offer, &used);
        match replay(&context, &repo, cursor, *original, &offered)? {
            // A CATCH-UP MERGE THE BASE ALREADY HOLDS is no commit at all: its
            // replay's tree is the cursor's, so it is skipped rather than written
            // as an empty commit.
            Step::Landed(id)
                if merge_commits.contains(original)
                    && tree_of(&repo, id)? == tree_of(&repo, cursor)? => {}
            Step::Landed(id) => {
                cursor = id;
                replayed += 1;
            }
            Step::Resolved(id, spent) => {
                cursor = id;
                replayed += 1;
                for path in spent {
                    *used.entry(path).or_insert(0) += 1;
                }
            }
            Step::Conflicted(paths, candidates) => {
                return Ok((
                    Rebase::Conflicted {
                        commit: original.to_hex().to_string(),
                        paths,
                    },
                    candidates,
                ));
            }
        }
    }

    // THE WORKTREE SITS WHERE `target` DOES, which is `tip` for every replay but
    // a [`graft`]: there `target` is the branch at `onto` and `tip` the remote
    // whose commits it takes, so diffing from `tip` would write the wrong bytes.
    let checked_out = if target == branch || target == "HEAD" {
        tip
    } else {
        resolve(target)?
    };
    finish(env, dir, &repo, target, checked_out, cursor, replayed)
        .map(|rebase| (rebase, Vec::new()))
}

/// Move `branch` to the replayed head and make the worktree match.
///
/// The count is what was REPLAYED, not what was walked: a dropped commit
/// contributes no commit to the new head, and reporting the range's length
/// would claim a head carries commits it does not.
fn finish(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    repo: &gix::Repository,
    branch: &str,
    tip: gix::ObjectId,
    cursor: gix::ObjectId,
    replayed: usize,
) -> Result<Rebase> {
    let now = cursor.to_hex().to_string();
    set_ref(env, dir, branch, &now)?;
    update_worktree(repo, tip, cursor)?;
    Ok(Rebase::Replayed {
        head: now,
        commits: replayed,
    })
}

/// Move `branch` to `to` and make the worktree match — `git reset --hard`.
///
/// **The EXACT unwind, and it is a different operation from a replay.** A bet
/// this process placed recorded the branch's own last non-speculative HEAD, so
/// undoing it is not "recompute what this branch should be" but "go back to what
/// it was" — no merge, no new commits, nothing to conflict. Where that undo point
/// is absent, [`replay_onto`] is the other unwind and its header says why.
///
/// The worktree update is [`rebase`]'s, so a reset writes the same bytes a replay
/// would and leaves an index with the stat data git needs to read the tree as
/// clean. Without that this is a reset that leaves every tracked file looking
/// modified, which the next lap's `tree-clean` would refuse.
///
/// # Errors
///
/// A repository that will not open, a rev that will not resolve, or a worktree
/// write that fails.
pub fn reset_hard(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    to: &str,
) -> Result<String> {
    let repo = crate::git::open_for_write(env, dir)?;
    let resolve = |rev: &str| {
        repo.rev_parse_single(rev)
            .map_err(|err| anyhow::anyhow!("gitwrite: {rev} will not resolve: {err}"))
            .map(gix::Id::detach)
    };
    let was = resolve(branch)?;
    let now = resolve(to)?;
    let id = now.to_hex().to_string();
    set_ref(env, dir, branch, &id)?;
    update_worktree(&repo, was, now)?;
    Ok(id)
}

/// Leave the checkout `dir` at `to` on `branch` after a lap moved, or is about
/// to move, the branch to `to` (CLOUD-3013): the ref is set and the files and
/// index move from `was`, the commit the checkout's tree holds, so a lap that
/// moves the branch never leaves the checkout's index at the old commit.
///
/// `Ok(false)`, moving nothing, unless `dir` has `branch` checked out, its ref
/// reads `was` or `to`, `to` carries `was`, and no path the move writes was
/// edited since `was`: a fast-forward that loses nothing only.
///
/// # Errors
///
/// A repository that will not open, a rev that will not resolve, or a write
/// that fails.
pub fn follow_branch(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    was: &str,
    to: &str,
) -> Result<bool> {
    if crate::git::current_branch(env, dir)
        .ok()
        .flatten()
        .as_deref()
        != Some(branch)
    {
        return Ok(false);
    }
    let reference = format!("refs/heads/{branch}");
    let Some(now) = crate::git::resolve_ref(env, dir, &reference)? else {
        return Ok(false);
    };
    if (now != was && now != to) || !carries(env, dir, was, to) {
        return Ok(false);
    }
    let repo = crate::git::open_for_write(env, dir)?;
    let resolve = |rev: &str| {
        repo.rev_parse_single(rev)
            .map_err(|err| anyhow::anyhow!("gitwrite: {rev} will not resolve: {err}"))
            .map(gix::Id::detach)
    };
    let (from, into) = (resolve(was)?, resolve(to)?);
    if from == into {
        return Ok(false);
    }
    // AN EDIT IN THE CHECKOUT IS NEVER WRITTEN OVER: a lap runs while the agent
    // works, so a path the move would write must still hold `was`'s bytes.
    if !unedited_since(&repo, from, into)? {
        return Ok(false);
    }
    set_ref(env, dir, &reference, &into.to_hex().to_string())?;
    update_worktree(&repo, from, into)?;
    Ok(true)
}

/// Whether every path that differs between `was` and `to` still reads, in the
/// worktree, exactly as `was` has it: its blob's bytes, or absent where `was`
/// has none. A path that cannot be read is an edit, the safe direction.
fn unedited_since(repo: &gix::Repository, was: gix::ObjectId, to: gix::ObjectId) -> Result<bool> {
    let Some(workdir) = repo.workdir().map(Path::to_path_buf) else {
        return Ok(true);
    };
    let (before, after) = (tree_of(repo, was)?, tree_of(repo, to)?);
    let read = |id: gix::ObjectId| -> Result<gix::Tree<'_>> {
        repo.find_tree(id)
            .map_err(|err| anyhow::anyhow!("gitwrite: tree {id} will not read: {err}"))
    };
    let (before, after) = (read(before)?, read(after)?);
    let changes = repo
        .diff_tree_to_tree(Some(&before), Some(&after), None)
        .map_err(|err| anyhow::anyhow!("gitwrite: the worktree delta will not compute: {err}"))?;
    for change in &changes {
        let location = change.location().to_string();
        let on_disk = std::fs::symlink_metadata(workdir.join(&location))
            .ok()
            .map(|_| crate::fsio::stream::stored_bytes(workdir.join(&location)).ok());
        let held = before
            .lookup_entry_by_path(&location)
            .ok()
            .flatten()
            .filter(|entry| !entry.mode().is_tree());
        let matches = match (held, on_disk) {
            (None, None) => true,
            (Some(entry), Some(Some(bytes))) => entry
                .object()
                .is_ok_and(|blob| blob.data == bytes || entry.mode().is_link()),
            _ => false,
        };
        if !matches {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What replaying ONE commit produced.
enum Step {
    /// The rewritten commit's id.
    Landed(gix::ObjectId),
    /// The rewritten commit's id, and the paths whose resolution was spent on it.
    ///
    /// A separate arm rather than a flag on [`Step::Landed`] because the caller
    /// must know WHICH paths were spent: each is withdrawn from the offer for
    /// every later commit in the range, and a walk that could not tell would hand
    /// the same worktree bytes to a second merge of that path nobody inspected.
    Resolved(gix::ObjectId, Vec<String>),
    /// The paths it conflicts at, and a candidate per path when asked for one.
    Conflicted(Vec<String>, Vec<Candidate>),
}

/// Replay one commit onto `cursor`, three-way merging its own change in.
///
/// Split out of [`rebase`] because the loop and the merge fail for entirely
/// different reasons, and because a lap's whole decision — take the conflict or
/// resolve it — lives in six lines here rather than buried in a walk.
/// One resolution entry read as `(path, source file)` (CLOUD-1670).
///
/// `<path>` alone reads the content from the path itself, which is every caller
/// before this row and stays byte-identical. `<path>=<file>` names a file the
/// caller authored for ONE merge of that path, which is what makes a path
/// conflicting at several commits resolvable without reusing an answer.
///
/// The split is on the FIRST `=`, so a source file whose own name contains one
/// still resolves; a path containing `=` is not expressible and is not a shape
/// this repository has.
fn parse_offer(resolutions: &[String]) -> Vec<(String, std::path::PathBuf)> {
    resolutions
        .iter()
        .map(|entry| match entry.split_once('=') {
            Some((path, source)) => (path.to_owned(), std::path::PathBuf::from(source)),
            None => (entry.clone(), std::path::PathBuf::from(entry)),
        })
        .collect()
}

/// The resolution on offer for the NEXT conflict, one per path (CLOUD-1670).
///
/// `offer` is the caller's entries in the order given and `used` counts how many
/// of each path's entries earlier commits already spent, so a path's offer here
/// is its `used[path]`-th entry and a path whose entries are exhausted offers
/// nothing — which is what makes the commit after them conflict rather than
/// silently reuse the last answer.
fn next_offer(
    offer: &[(String, std::path::PathBuf)],
    used: &std::collections::BTreeMap<String, usize>,
) -> std::collections::BTreeMap<String, std::path::PathBuf> {
    let mut offered: std::collections::BTreeMap<String, std::path::PathBuf> =
        std::collections::BTreeMap::new();
    for (path, _) in offer {
        if offered.contains_key(path) {
            continue;
        }
        let already = used.get(path).copied().unwrap_or(0);
        let mut queue = offer
            .iter()
            .filter(|(candidate, _)| candidate == path)
            .map(|(_, source)| source);
        if let Some(source) = queue.nth(already) {
            offered.insert(path.clone(), source.clone());
        }
    }
    offered
}

/// A committer signature stamped in UTC (CLOUD-1486).
///
/// **The offset is the whole of the defect and the instant is left alone.**
/// `repo.committer()` resolves its time through gix's `now_local_or_utc()`, so the
/// `+hhmm` a replayed commit carried was the landing host's `TZ` — the one non-UTC
/// value this binary emitted, against `lease.rs`'s deliberately pinned `offset: 0`.
/// Two hosts replaying the same range therefore minted different ids for identical
/// content, which the lap's fast-forward and the lease's CAS both assume cannot
/// happen. Keeping the seconds means an explicitly supplied committer date
/// survives, so this cannot quietly become a second clock.
///
/// **The author is not this function's business**, and a replay leaves it alone:
/// the original author and their time are what the rewritten commit inherits.
///
/// Public because it is the unit under test. A replay resolves its committer from
/// the repository, so no in-process case can hand the end-to-end path a non-UTC
/// signature without setting `TZ` — which needs `std::env::set_var`, `unsafe`, and
/// forbidden workspace-wide. `rules/rust.md` names extracting the decision as the
/// route for exactly that.
#[must_use]
pub fn stamped_in_utc(who: &gix::actor::Signature) -> gix::actor::Signature {
    gix::actor::Signature {
        time: crate::git::utc_at(who.time.seconds),
        ..who.clone()
    }
}

/// What every commit in one replay shares.
///
/// A struct rather than six parameters because the walk computes all of it once
/// and hands the same values to each commit — and because the alternative is a
/// signature clippy refuses at seven.
struct Replay<'a> {
    /// The worktree root, read only to pick up a caller's resolution.
    dir: &'a Path,
    /// The merge options the whole range is judged by.
    options: &'a gix::merge::tree::Options,
    /// The committer every rewritten commit takes.
    committer: &'a gix::actor::Signature,
    /// The empty tree, for a root commit's absent parent.
    empty: gix::ObjectId,
    /// Where to write a candidate per conflicted path (CLOUD-1956); `None`
    /// proposes nothing, which is every caller but `land replay --propose`.
    propose_into: Option<&'a Path>,
}

/// A candidate per conflicted path, written under `into` (CLOUD-1956).
///
/// `trees` is `[ancestor, ours, theirs]`. A path absent from any of the three is
/// an add/delete or rename conflict, which no text shape describes, so it gets no
/// candidate rather than a guess at which side meant to exist.
fn candidates(
    repo: &gix::Repository,
    trees: [gix::ObjectId; 3],
    paths: &[String],
    into: &Path,
) -> Result<Vec<Candidate>> {
    let mut found = Vec::with_capacity(paths.len());
    for path in paths {
        let [ancestor, ours, theirs] = trees.map(|tree| blob_at(repo, tree, path));
        let proposal = match (ancestor, ours, theirs) {
            (Some(ancestor), Some(ours), Some(theirs)) => {
                diff3(&ancestor, &ours, &theirs).and_then(|marked| crate::propose::propose(&marked))
            }
            _ => None,
        };
        let proposal = match proposal {
            Some(proposal) => {
                let file = into.join(path);
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent).map_err(|err| {
                        anyhow::anyhow!("gitwrite: {} will not create: {err}", parent.display())
                    })?;
                }
                crate::durable::replace(&file, &proposal.bytes).map_err(|err| {
                    anyhow::anyhow!("gitwrite: {} will not write: {err}", file.display())
                })?;
                Some((file, proposal.shapes))
            }
            None => None,
        };
        found.push(Candidate {
            path: path.clone(),
            proposal,
        });
    }
    Ok(found)
}

/// The bytes at `path` in `tree`, or `None` when the path is absent there.
/// The mode `path` has in `tree`, so a placed resolution keeps it: an upsert as
/// a plain blob dropped `install.sh`'s executable bit.
fn kind_at(
    repo: &gix::Repository,
    tree: gix::ObjectId,
    path: &str,
) -> Option<gix::objs::tree::EntryKind> {
    let tree = repo.find_tree(tree).ok()?;
    let entry = tree.lookup_entry_by_path(path).ok()??;
    Some(entry.mode().kind())
}

/// [`kind_at`] in the commit being replayed, else in the running result, else a
/// plain blob.
fn resolved_kind(
    repo: &gix::Repository,
    trees: [gix::ObjectId; 3],
    path: &str,
) -> gix::objs::tree::EntryKind {
    kind_at(repo, trees[2], path)
        .or_else(|| kind_at(repo, trees[1], path))
        .unwrap_or(gix::objs::tree::EntryKind::Blob)
}

fn blob_at(repo: &gix::Repository, tree: gix::ObjectId, path: &str) -> Option<Vec<u8>> {
    let tree = repo.find_tree(tree).ok()?;
    let entry = tree.lookup_entry_by_path(path).ok()??;
    let object = entry.object().ok()?;
    Some(object.data.clone())
}

fn replay(
    ctx: &Replay<'_>,
    repo: &gix::Repository,
    cursor: gix::ObjectId,
    original: gix::ObjectId,
    resolutions: &std::collections::BTreeMap<String, std::path::PathBuf>,
) -> Result<Step> {
    let Replay {
        dir,
        options,
        committer,
        empty,
        propose_into,
    } = *ctx;
    let commit = repo
        .find_commit(original)
        .map_err(|err| anyhow::anyhow!("gitwrite: {original} will not read: {err}"))?;
    let theirs = commit
        .tree_id()
        .map_err(|err| anyhow::anyhow!("gitwrite: {original} has no tree: {err}"))?
        .detach();
    // A root commit has no parent, so its base is the empty tree — which is the
    // same statement as "everything it introduces is an addition".
    let ancestor = match commit.parent_ids().next() {
        Some(parent) => tree_of(repo, parent.detach())?,
        None => empty,
    };
    let ours = tree_of(repo, cursor)?;

    let mut outcome = repo
        .merge_trees(
            ancestor,
            ours,
            theirs,
            gix::merge::blob::builtin_driver::text::Labels::default(),
            options.clone(),
        )
        .map_err(|err| anyhow::anyhow!("gitwrite: {original} will not merge: {err}"))?;
    let resolved = match settle(
        dir,
        repo,
        &mut outcome,
        [ancestor, ours, theirs],
        resolutions,
        propose_into,
    )? {
        Settled::Clean(spent) => spent,
        Settled::Conflicted(paths, candidates) => return Ok(Step::Conflicted(paths, candidates)),
    };

    let tree = outcome
        .tree
        .write()
        .map_err(|err| anyhow::anyhow!("gitwrite: {original}'s merged tree: {err}"))?
        .detach();
    let mut replayed = commit
        .decode()
        .map_err(|err| anyhow::anyhow!("gitwrite: {original} will not decode: {err}"))?
        .into_owned()
        .map_err(|err| anyhow::anyhow!("gitwrite: {original} will not decode: {err}"))?;
    replayed.tree = tree;
    replayed.parents = std::iter::once(cursor).collect();
    replayed.committer = stamped_in_utc(committer);
    replayed
        .extra_headers
        .retain(|(name, _)| name.as_slice() != b"gpgsig");
    let minted = repo
        .write_object(&replayed)
        .map_err(|err| anyhow::anyhow!("gitwrite: {original} will not rewrite: {err}"))?
        .detach();
    Ok(if resolved.is_empty() {
        Step::Landed(minted)
    } else {
        Step::Resolved(minted, resolved)
    })
}

/// What settling one merge's conflicts produced.
enum Settled {
    /// Nothing left unresolved: the paths whose offered resolution was spent,
    /// empty when the merge was clean.
    Clean(Vec<String>),
    /// The paths left unresolved, and a candidate per path when asked for one.
    Conflicted(Vec<String>, Vec<Candidate>),
}

/// Judge a merge outcome strictly, and place every offered resolution.
///
/// **ONE JUDGEMENT FOR EVERY REPLAYED COMMIT, a flattened merge included.** Each
/// stops on its conflicts and takes the `--resolve` offer the same way, so the
/// conflict stop `land` prints names one route for all of them.
///
/// `trees` is `[ancestor, ours, theirs]`, read only to write candidates.
fn settle(
    dir: &Path,
    repo: &gix::Repository,
    outcome: &mut gix::merge::tree::Outcome<'_>,
    trees: [gix::ObjectId; 3],
    resolutions: &std::collections::BTreeMap<String, std::path::PathBuf>,
    propose_into: Option<&Path>,
) -> Result<Settled> {
    // THE STRICTEST READING, and the module header says why: a lenient one would
    // let a resolution strategy quietly pick a side, which deletes the loop's
    // only human stop.
    let strict = gix::merge::tree::TreatAsUnresolved::forced_resolution();
    let mut resolved: Vec<String> = Vec::new();
    if outcome.has_unresolved_conflicts(strict) {
        let mut paths: Vec<String> = outcome
            .conflicts
            .iter()
            .filter(|conflict| conflict.is_unresolved(strict))
            .map(|conflict| conflict.ours.location().to_string())
            .collect();
        paths.sort_unstable();
        paths.dedup();

        // AN APPEND-ONLY PATH MERGES AS A UNION, as `.gitattributes` declares it
        // (`merge=union`): the one auto-resolution this module takes, because it
        // picks no side, and only where the repository said so. The engine's own
        // merge reads no attribute, so `.batten/asked.jsonl`, appended on both
        // sides, stopped the flattening of #1132 at its first append.
        let unions = union_paths(dir);
        let mut merged = Vec::new();
        for path in paths
            .iter()
            .filter(|path| unions.contains(*path) && !resolutions.contains_key(*path))
        {
            let ours = blob_at(repo, trees[1], path).unwrap_or_default();
            let theirs = blob_at(repo, trees[2], path).unwrap_or_default();
            let blob = repo
                .write_blob(union_of(&ours, &theirs))
                .map_err(|err| anyhow::anyhow!("gitwrite: {path}'s union will not write: {err}"))?
                .detach();
            outcome
                .tree
                .upsert(path.as_str(), resolved_kind(repo, trees, path), blob)
                .map_err(|err| anyhow::anyhow!("gitwrite: {path}'s union will not place: {err}"))?;
            merged.push(path.clone());
        }
        paths.retain(|path| !merged.contains(path));

        // A GENERATED PATH TAKES THE REPLAYED SIDE (CLOUD-2904), as
        // `.gitattributes` declares it (`merge=generated`): its bytes are a
        // generator's output, so no hand merge of them is right. The pick is
        // provisional by construction — the caller regenerates the path in the
        // replayed tree before anything verifies it, and refuses a declared
        // path it holds no regenerate command for.
        let generated = generated_paths(dir);
        let mut taken = Vec::new();
        for path in paths
            .iter()
            .filter(|path| generated.contains(*path) && !resolutions.contains_key(*path))
        {
            let replayed = blob_at(repo, trees[2], path).unwrap_or_default();
            let blob = repo
                .write_blob(replayed)
                .map_err(|err| {
                    anyhow::anyhow!("gitwrite: {path}'s replayed side will not write: {err}")
                })?
                .detach();
            outcome
                .tree
                .upsert(path.as_str(), resolved_kind(repo, trees, path), blob)
                .map_err(|err| {
                    anyhow::anyhow!("gitwrite: {path}'s replayed side will not place: {err}")
                })?;
            taken.push(path.clone());
        }
        paths.retain(|path| !taken.contains(path));
        if paths.is_empty() {
            return Ok(Settled::Clean(Vec::new()));
        }

        // EVERY conflicting path must be named, never some of them. A partial
        // resolution would write a tree carrying the engine's own pick for the
        // paths the caller did not mention — the auto-resolution this module
        // exists to refuse, arrived at by omission rather than by a flag.
        if paths.is_empty() || !paths.iter().all(|path| resolutions.contains_key(path)) {
            let candidates = match propose_into {
                Some(into) => candidates(repo, trees, &paths, into)?,
                None => Vec::new(),
            };
            return Ok(Settled::Conflicted(paths, candidates));
        }

        for path in &paths {
            // Read the WORKTREE, which is where the caller did the work — at the
            // SOURCE this offer names, which is the path itself unless the caller
            // wrote `<path>=<file>` for this particular merge of it. A path that
            // will not read is an error rather than a conflict: the caller
            // asserted a resolution is there, and replaying their assertion as
            // "still conflicted" would hide the typo in a verdict.
            let source = resolutions
                .get(path)
                .map_or_else(|| std::path::PathBuf::from(path), Clone::clone);
            let blob = blob_from_file(repo, &dir.join(&source)).map_err(|why| match why {
                BlobFrom::Read(err) => anyhow::anyhow!(
                    "gitwrite: {path} carries no resolution to read at {}: {err}",
                    source.display()
                ),
                BlobFrom::Write(err) => {
                    anyhow::anyhow!("gitwrite: {path}'s resolution will not write: {err}")
                }
            })?;
            outcome
                .tree
                .upsert(path.as_str(), resolved_kind(repo, trees, path), blob)
                .map_err(|err| {
                    anyhow::anyhow!("gitwrite: {path}'s resolution will not place: {err}")
                })?;
        }
        resolved = paths;
    }
    Ok(Settled::Clean(resolved))
}

/// The literal paths the worktree's `.gitattributes` gives `merge=union`.
///
/// Literal only: a pattern with a glob character is skipped rather than
/// matched, so a union is never taken for a path the file did not name.
fn union_paths(dir: &Path) -> std::collections::BTreeSet<String> {
    attributed_paths(dir, "merge=union")
}

/// The literal paths the worktree's `.gitattributes` gives `merge=generated`
/// (CLOUD-2904): a generator's output, regenerated after a replay rather than
/// merged. Literal only, for [`union_paths`]'s reason.
#[must_use]
pub fn generated_paths(dir: &Path) -> std::collections::BTreeSet<String> {
    attributed_paths(dir, "merge=generated")
}

/// The literal paths `.gitattributes` gives `attribute`; a glob is skipped.
fn attributed_paths(dir: &Path, attribute: &str) -> std::collections::BTreeSet<String> {
    // stream: the repository's own attributes file, a handful of lines.
    let Ok(text) = crate::fsio::stream::lines(dir.join(".gitattributes")) else {
        return std::collections::BTreeSet::new();
    };
    text.map_while(Result::ok)
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pattern = words.next()?;
            let literal = !pattern.contains(['*', '?', '[', '!']);
            (literal && words.any(|word| word == attribute)).then(|| pattern.to_owned())
        })
        .collect()
}

/// Every line of `ours`, then each line of `theirs` that `ours` lacks, in order:
/// what `merge=union` means for a record both sides only appended to.
fn union_of(ours: &[u8], theirs: &[u8]) -> Vec<u8> {
    let held: std::collections::HashSet<&[u8]> = ours.split(|byte| *byte == b'\n').collect();
    let mut out = ours.to_vec();
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    for line in theirs.split(|byte| *byte == b'\n') {
        if !line.is_empty() && !held.contains(line) {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
    }
    out
}

/// Bring the worktree from the tree of `was` to the tree of `now`.
///
/// **Only the paths that differ are touched**, and that is a requirement rather
/// than an optimisation: the loop runs `verify` after every rebase, so
/// re-materialising every tracked file would reset every mtime and make each lap
/// a cold build.
///
/// # Why this writes the files itself rather than calling gix's checkout
///
/// `gix-worktree-state::checkout` does all of this and more, and it is NOT
/// reachable here: its `Find` bound is `Send + Clone` unconditionally, and this
/// crate's `gix` resolves `OwnShared` to `Rc`, so `repo.objects` is not `Send`.
/// Reaching it means enabling `gix/parallel` — measured, and it did not move the
/// bound; a fuller audit of why belongs with the row that wants a full checkout,
/// which this is not. What a lap needs is a handful of changed paths, and that is
/// small enough to write directly and large enough to be worth not paying a
/// feature for.
///
/// **The filter pipeline is still gix's**, so a repository configuring a
/// clean/smudge driver gets the same bytes git would write. A DELAYED external
/// filter is refused rather than approximated — a long-running driver that
/// promises its answer later has no place in a step the loop blocks on.
///
/// # The index, and the trap in writing one
///
/// An index built from a tree carries ZERO stat data, and git compares size
/// before it compares content — so writing that index straight out would make
/// every tracked file read as modified. Each entry therefore gets a stat: the one
/// the existing index already held, for a path this replay did not touch, and a
/// fresh `stat(2)` for one it wrote.
fn update_worktree(repo: &gix::Repository, was: gix::ObjectId, now: gix::ObjectId) -> Result<()> {
    if repo.workdir().is_none() {
        // A bare repository has nothing to update, and that is a fact about the
        // clone rather than a failure of the replay.
        return Ok(());
    }
    checkout_between(repo, tree_of(repo, was)?, tree_of(repo, now)?)
}

/// [`update_worktree`]'s body over two TREE ids (CLOUD-2581): a fresh checkout
/// is the delta from the empty tree, so [`link_worktree`] reaches the same
/// filter pipeline and stat-correct index a replay does.
fn checkout_between(
    repo: &gix::Repository,
    before: gix::ObjectId,
    after: gix::ObjectId,
) -> Result<()> {
    let Some(workdir) = repo.workdir().map(std::path::Path::to_path_buf) else {
        return Ok(());
    };
    let read = |id: gix::ObjectId| -> Result<gix::Tree<'_>> {
        repo.find_tree(id)
            .map_err(|err| anyhow::anyhow!("gitwrite: tree {id} will not read: {err}"))
    };
    let (before, after) = (read(before)?, read(after)?);

    let changes = repo
        .diff_tree_to_tree(Some(&before), Some(&after), None)
        .map_err(|err| anyhow::anyhow!("gitwrite: the worktree delta will not compute: {err}"))?;
    let mut touched: std::collections::BTreeSet<Vec<u8>> = std::collections::BTreeSet::new();
    let mut gone: std::collections::BTreeSet<Vec<u8>> = std::collections::BTreeSet::new();
    // A DELETED TREE IS A DIRECTORY, NOT A FILE (CLOUD-1948). The delta reports a
    // removed subtree as one Deletion at the directory's own path, and the loop
    // below used to hand that path to `remove_file` — `EISDIR`, and the error
    // returned before every later deletion, so a base that retired a directory
    // left the rest of what it deleted on disk as untracked files a reader could
    // commit straight back. Measured on #962's base: 50 files stranded.
    let mut gone_trees: Vec<Vec<u8>> = Vec::new();
    for change in &changes {
        let path = change.location().to_vec();
        match change {
            gix::object::tree::diff::ChangeDetached::Deletion { entry_mode, .. }
                if entry_mode.is_tree() =>
            {
                gone_trees.push(path);
            }
            gix::object::tree::diff::ChangeDetached::Deletion { .. } => {
                gone.insert(path);
            }
            _ => {
                touched.insert(path);
            }
        }
    }
    if touched.is_empty() && gone.is_empty() && gone_trees.is_empty() {
        return Ok(());
    }

    // The stats the CURRENT index already holds, so an untouched path keeps the
    // reading git took when it was last written.
    let mut held: std::collections::BTreeMap<Vec<u8>, gix::index::entry::Stat> =
        std::collections::BTreeMap::new();
    if let Ok(current) = repo.index() {
        for entry in current.entries() {
            held.insert(entry.path(&current).to_vec(), entry.stat);
        }
    }
    // Every TRACKED file under a deleted tree is unlinked, read off the index this
    // clone already holds rather than off a directory walk: a walk would delete
    // whatever is under the path, and an untracked file there is the user's, not
    // the replay's. The delta may or may not also report each child — the set
    // makes that question moot.
    for tree in &gone_trees {
        let mut prefix = tree.clone();
        prefix.push(b'/');
        for path in held.keys() {
            if path.starts_with(&prefix) {
                gone.insert(path.clone());
            }
        }
    }

    let mut index = repo
        .index_from_tree(&after.id())
        .map_err(|err| anyhow::anyhow!("gitwrite: no index for tree {}: {err}", after.id()))?;
    let (mut pipeline, _) = repo
        .filter_pipeline(None)
        .map_err(|err| anyhow::anyhow!("gitwrite: no filter pipeline: {err}"))?;
    {
        let state = &mut *index;
        let mut plan: Vec<(usize, Vec<u8>, gix::ObjectId, gix::index::entry::Mode)> = Vec::new();
        for (position, entry) in state.entries().iter().enumerate() {
            plan.push((position, entry.path(state).to_vec(), entry.id, entry.mode));
        }
        for (position, path, id, mode) in plan {
            if touched.contains(&path) {
                let stat = materialise(repo, &mut pipeline, &workdir, &path, id, mode)?;
                state.entries_mut()[position].stat = stat;
            } else if let Some(stat) = held.get(&path) {
                state.entries_mut()[position].stat = *stat;
            }
        }
    }
    index
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .map_err(|err| anyhow::anyhow!("gitwrite: the index will not write: {err}"))?;

    // Writing ADDS and OVERWRITES; nothing above removes. So a path the new tree
    // does not carry has to be unlinked, or a rebase that deletes a file leaves
    // it on disk and the next `verify` compiles a file that is not in the commit.
    remove_gone(&workdir, &gone, gone_trees)
}

/// Create the linked worktree `name` for the host, at `<top>/.claude/worktrees/<name>`
/// (CLOUD-2581), and answer its directory.
///
/// Native, because `git.rs::no_second_git_invoker_exists` forbids a `git`
/// spawn: the branch `refs/heads/worktree-<id>` at the main checkout's `HEAD`,
/// the admin directory `<common>/worktrees/<id>` with its `HEAD`, `commondir`
/// and `gitdir`, the worktree's own `.git` file, and a checkout from the empty
/// tree through [`checkout_between`]. `<id>` is `name` with `/` spelled `+`.
/// A failure removes everything written before it.
///
/// # Errors
///
/// A `name` that is empty, absolute or carries a `..` segment; a target that
/// exists; or any step that will not complete, named in the message.
pub fn link_worktree(
    env: &batten_ambient::host::HostEnv,
    common: &Path,
    top: &Path,
    name: &str,
) -> Result<std::path::PathBuf> {
    if name.is_empty() || name.starts_with('/') || name.split('/').any(|segment| segment == "..") {
        return Err(anyhow::anyhow!(
            "worktree name {name:?} is not a relative name"
        ));
    }
    let id = name.replace('/', "+");
    let branch = format!("refs/heads/worktree-{id}");
    let dir = top.join(".claude").join("worktrees").join(name);
    let admin = common.join("worktrees").join(&id);
    if dir.exists() || admin.exists() {
        return Err(anyhow::anyhow!("worktree {name} exists"));
    }
    let mut main = crate::git::open_for_write(env, top)?;
    let head = main
        .head_id()
        .map_err(|err| anyhow::anyhow!("worktree: HEAD will not resolve: {err}"))?
        .detach();
    // `git worktree add` writes its branch's reflog under a fallback identity
    // when none is configured; gix refuses unless the fallback is said.
    {
        let mut config = main.config_snapshot_mut();
        let _ = config.set_value(
            &gix::config::tree::gitoxide::Committer::NAME_FALLBACK,
            "batten",
        );
        let _ = config.set_value(
            &gix::config::tree::gitoxide::Committer::EMAIL_FALLBACK,
            "batten@localhost",
        );
    }
    let written = (|| -> Result<()> {
        let name: gix::refs::FullName = branch
            .as_str()
            .try_into()
            .map_err(|err| anyhow::anyhow!("worktree: {branch} is not a ref name: {err}"))?;
        main.edit_reference(gix::refs::transaction::RefEdit {
            change: gix::refs::transaction::Change::Update {
                log: gix::refs::transaction::LogChange {
                    mode: gix::refs::transaction::RefLog::AndReference,
                    force_create_reflog: false,
                    message: "batten: worktree create".into(),
                },
                expected: gix::refs::transaction::PreviousValue::MustNotExist,
                new: gix::refs::Target::Object(head),
            },
            name,
            deref: false,
        })
        .map_err(|err| anyhow::anyhow!("worktree: {branch} will not write: {err}"))?;
        write_link(
            env,
            &admin,
            &dir,
            &format!("ref: {branch}"),
            head,
            crate::durable::Persist::Synced,
        )
    })();
    if let Err(why) = written {
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&admin);
        let _ = delete_ref(env, top, &branch);
        return Err(why);
    }
    Ok(dir)
}

/// Remove the linked worktree at `worktree`: its directory, then its admin
/// directory (CLOUD-2581). Answers the common dir and the branch the admin
/// `HEAD` named, so the caller decides whether the branch goes too.
///
/// The common dir is read from the worktree's own `.git` file, never from the
/// hook's cwd, which may be the worktree being removed.
///
/// # Errors
///
/// A worktree with no readable `.git` file or admin directory, or a removal the
/// filesystem refuses.
pub fn unlink_worktree(worktree: &Path) -> Result<(std::path::PathBuf, Option<String>)> {
    let pointer = crate::fsio::stream::whole_text(worktree.join(".git")).map_err(|err| {
        anyhow::anyhow!("worktree: {} has no .git file: {err}", worktree.display())
    })?;
    let admin = std::path::PathBuf::from(
        pointer
            .trim()
            .strip_prefix("gitdir:")
            .ok_or_else(|| anyhow::anyhow!("worktree: .git is not a gitdir pointer"))?
            .trim(),
    );
    let commondir = crate::fsio::stream::whole_text(admin.join("commondir"))
        .map_err(|err| anyhow::anyhow!("worktree: no commondir: {err}"))?;
    let common = crate::git::canonical(&admin.join(commondir.trim()));
    let branch = crate::fsio::stream::whole_text(admin.join("HEAD"))
        .ok()
        .and_then(|head| {
            head.trim()
                .strip_prefix("ref:")
                .map(|named| named.trim().to_owned())
        });
    std::fs::remove_dir_all(worktree)
        .map_err(|err| anyhow::anyhow!("worktree: directory will not remove: {err}"))?;
    std::fs::remove_dir_all(&admin)
        .map_err(|err| anyhow::anyhow!("worktree: admin dir will not remove: {err}"))?;
    Ok((common, branch))
}

/// Write the admin directory and `.git` pointer of a linked worktree at `dir`
/// whose admin `HEAD` reads `head`, then check `commit` out from the empty tree.
/// [`link_worktree`] and [`link_detached`] share it; the caller undoes on error.
/// `persist` is the caller's: a branch worktree is synced, and a detached lap
/// tree is crash-only, relinked by its next provision, so it waits for no disk.
fn write_link(
    env: &batten_ambient::host::HostEnv,
    admin: &Path,
    dir: &Path,
    head: &str,
    commit: gix::ObjectId,
    persist: crate::durable::Persist,
) -> Result<()> {
    std::fs::create_dir_all(admin)
        .map_err(|err| anyhow::anyhow!("worktree: admin dir will not write: {err}"))?;
    std::fs::create_dir_all(dir)
        .map_err(|err| anyhow::anyhow!("worktree: directory will not write: {err}"))?;
    let admin_files = [
        ("HEAD", format!("{head}\n")),
        ("commondir", "../..\n".to_owned()),
        ("gitdir", format!("{}\n", dir.join(".git").display())),
    ];
    for (file, body) in admin_files {
        crate::durable::replace_as(admin.join(file), body, persist)
            .map_err(|err| anyhow::anyhow!("worktree: admin {file} will not write: {err}"))?;
    }
    crate::durable::replace_as(
        dir.join(".git"),
        format!("gitdir: {}\n", admin.display()),
        persist,
    )
    .map_err(|err| anyhow::anyhow!("worktree: .git will not write: {err}"))?;
    let linked = crate::git::open_for_write(env, dir)?;
    let empty = gix::ObjectId::empty_tree(linked.object_hash());
    checkout_between(&linked, empty, tree_of(&linked, commit)?)
}

/// Link a worktree at `dir`, detached at `commit`, under the admin id `id`
/// (CLOUD-2971). No branch is made: a lap's worktree judges a frozen commit and
/// must move no ref the checkout shares. A failure removes what it wrote.
///
/// # Errors
///
/// An `id` that is not one path segment, an existing `dir` or admin entry, a
/// commit that will not resolve, or any write that fails.
pub fn link_detached(
    env: &batten_ambient::host::HostEnv,
    common: &Path,
    dir: &Path,
    commit: &str,
    id: &str,
) -> Result<()> {
    if id.is_empty() || id.contains('/') || id == ".." || id == "." {
        return Err(anyhow::anyhow!(
            "worktree id {id:?} is not one path segment"
        ));
    }
    let admin = common.join("worktrees").join(id);
    if dir.exists() || admin.exists() {
        return Err(anyhow::anyhow!("worktree {id} exists"));
    }
    // A FULL OBJECT ID NEEDS NO OPEN (CLOUD-2904): a lap names its commit by
    // id, and `write_link` opens the linked tree anyway, so resolving it here
    // opened the store a second time. A symbolic name still resolves.
    let head = match gix::ObjectId::from_hex(commit.as_bytes()) {
        Ok(id) => id,
        Err(_) => gix::open(common)
            .map_err(|err| anyhow::anyhow!("worktree: {} will not open: {err}", common.display()))?
            .rev_parse_single(commit)
            .map_err(|err| anyhow::anyhow!("worktree: {commit} will not resolve: {err}"))?
            .detach(),
    };
    // CRASH-ONLY, SO UNSYNCED (CLOUD-3126): a lap or staged tree a power loss
    // leaves half-written is removed and relinked by its next provision, so an
    // `fsync` per admin file buys nothing and cost each provision ~6 ms.
    let written = write_link(
        env,
        &admin,
        dir,
        &head.to_hex().to_string(),
        head,
        crate::durable::Persist::Atomic,
    );
    if let Err(why) = written {
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(&admin);
        return Err(why);
    }
    Ok(())
}

/// Move the detached worktree `id` to `commit` in place (CLOUD-2971): the admin
/// `HEAD` is rewritten, then the files that differ between the two trees are
/// written, so an unchanged file keeps its mtime and cargo its fingerprint.
///
/// # Errors
///
/// An admin entry with no readable `HEAD` or `gitdir`, a commit that will not
/// resolve, or a write that fails.
pub fn move_detached(
    env: &batten_ambient::host::HostEnv,
    common: &Path,
    id: &str,
    commit: &str,
) -> Result<()> {
    let admin = common.join("worktrees").join(id);
    let gitdir = crate::fsio::stream::whole_text(admin.join("gitdir"))
        .map_err(|err| anyhow::anyhow!("worktree: {id} has no gitdir: {err}"))?;
    let dir = Path::new(gitdir.trim())
        .parent()
        .ok_or_else(|| anyhow::anyhow!("worktree: {id}'s gitdir has no parent"))?
        .to_path_buf();
    let linked = crate::git::open_for_write(env, &dir)?;
    let was = linked
        .head_id()
        .map_err(|err| anyhow::anyhow!("worktree: {id}'s HEAD will not resolve: {err}"))?
        .detach();
    let now = linked
        .rev_parse_single(commit)
        .map_err(|err| anyhow::anyhow!("worktree: {commit} will not resolve: {err}"))?
        .detach();
    crate::durable::replace_as(
        admin.join("HEAD"),
        format!("{}\n", now.to_hex()),
        crate::durable::Persist::Atomic,
    )
    .map_err(|err| anyhow::anyhow!("worktree: {id}'s HEAD will not write: {err}"))?;
    checkout_between(&linked, tree_of(&linked, was)?, tree_of(&linked, now)?)
}

/// Remove the worktree `id`: `dir` if present, then `<common>/worktrees/<id>`
/// if present (CLOUD-2971). Unlike [`unlink_worktree`] it reads neither the
/// `.git` file nor the admin files, so a link a kill cut short still removes.
///
/// # Errors
///
/// A removal the filesystem refuses.
pub fn remove_worktree(
    env: &batten_ambient::host::HostEnv,
    common: &Path,
    id: &str,
    dir: &Path,
) -> Result<()> {
    for (at, target) in [dir.to_path_buf(), common.join("worktrees").join(id)]
        .into_iter()
        .enumerate()
    {
        // K17, BETWEEN THE CHECKOUT'S REMOVAL AND ITS ADMIN ENTRY'S (X9).
        if at == 1 {
            batten_ambient::stop::at(env, "K17");
        }
        match std::fs::remove_dir_all(&target) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(anyhow::anyhow!(
                    "worktree: {} will not remove: {err}",
                    target.display()
                ));
            }
        }
    }
    Ok(())
}

/// Prune the admin entry `id` when it is dead: its `gitdir` file is missing or
/// names a path that does not exist (CLOUD-2971). A `locked` entry is kept, and
/// no other entry is read, so another checkout's lap is never touched. Answers
/// whether it pruned.
///
/// # Errors
///
/// A removal the filesystem refuses.
pub fn prune_worktrees(common: &Path, id: &str) -> Result<bool> {
    let admin = common.join("worktrees").join(id);
    if !admin.is_dir() || admin.join("locked").exists() {
        return Ok(false);
    }
    let alive = crate::fsio::stream::whole_text(admin.join("gitdir"))
        .is_ok_and(|gitdir| Path::new(gitdir.trim()).exists());
    if alive {
        return Ok(false);
    }
    std::fs::remove_dir_all(&admin)
        .map_err(|err| anyhow::anyhow!("worktree: {id} will not prune: {err}"))?;
    Ok(true)
}

/// Unlink every deleted path, then prune the directories the base deleted.
///
/// ONE UNREMOVABLE PATH DOES NOT STRAND THE REST. Every deletion is attempted and
/// the failures are reported together afterwards: returning on the first is what
/// left 50 files behind (CLOUD-1948), and a partial worktree is worse than a loud
/// one because it reads as the branch's own untracked work.
fn remove_gone(
    workdir: &Path,
    gone: &std::collections::BTreeSet<Vec<u8>>,
    mut gone_trees: Vec<Vec<u8>>,
) -> Result<()> {
    let mut refused: Vec<String> = Vec::new();
    for path in gone {
        let Ok(relative) = std::str::from_utf8(path) else {
            continue;
        };
        let target = workdir.join(relative);
        match std::fs::remove_file(&target) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => refused.push(format!("{relative}: {err}")),
        }
    }
    // Then the emptied directories, DEEPEST FIRST so a parent is only tried once
    // its children are gone. `remove_dir` and never `remove_dir_all`: a directory
    // still holding an untracked file keeps it, which is the user's file and not
    // this replay's to delete — so "not empty" is the honest outcome, not a fault.
    gone_trees.sort_by_key(|tree| std::cmp::Reverse(tree.len()));
    for tree in &gone_trees {
        let Ok(relative) = std::str::from_utf8(tree) else {
            continue;
        };
        match std::fs::remove_dir(workdir.join(relative)) {
            Ok(()) => {}
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
                ) => {}
            Err(err) => refused.push(format!("{relative}: {err}")),
        }
    }
    if let Some(first) = refused.first() {
        return Err(anyhow::anyhow!(
            "gitwrite: {} path(s) will not delete, first {first}",
            refused.len()
        ));
    }
    Ok(())
}

/// Put one path's new content on disk, and report the stat it landed with.
///
/// Modes are handled explicitly rather than by a general routine, because each
/// one fails differently: a regular file is the common case, an executable
/// differs only in a permission bit, a symlink is a different syscall entirely,
/// and a gitlink names a submodule this replay does not enter.
fn materialise(
    repo: &gix::Repository,
    pipeline: &mut gix::filter::Pipeline<'_>,
    workdir: &Path,
    path: &[u8],
    id: gix::ObjectId,
    mode: gix::index::entry::Mode,
) -> Result<gix::index::entry::Stat> {
    let relative = std::str::from_utf8(path)
        .map_err(|_| anyhow::anyhow!("gitwrite: a path in the tree is not UTF-8"))?;
    let target = workdir.join(relative);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative}'s directory: {err}"))?;
    }
    let blob = repo
        .find_object(id)
        .map_err(|err| anyhow::anyhow!("gitwrite: {relative}'s content: {err}"))?;

    if mode.is_submodule() {
        // A gitlink is a directory this replay never descends into; git itself
        // leaves a submodule's checkout alone on a rebase of the superproject.
        std::fs::create_dir_all(&target)
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative}: {err}"))?;
    } else if mode == gix::index::entry::Mode::SYMLINK {
        let destination = std::str::from_utf8(&blob.data).map_err(|_| {
            anyhow::anyhow!("gitwrite: {relative} is a symlink to a non-UTF-8 path")
        })?;
        // REPLACE, never write through: an existing symlink is followed by a
        // write, which would put the new content in whatever it points at.
        match std::fs::remove_file(&target) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(anyhow::anyhow!("gitwrite: {relative}: {err}")),
        }
        link(destination, &target)
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative} will not link: {err}"))?;
    } else {
        let mut converted = pipeline
            .convert_to_worktree(
                &blob.data,
                relative.into(),
                gix::filter::plumbing::pipeline::convert::to_worktree::Options::default(),
            )
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative} will not filter: {err}"))?;
        // Same reason as the symlink arm, one step earlier: writing through an
        // existing link writes the target. Only a LINK is removed first; a
        // regular file is replaced atomically below, so a crash never leaves the
        // path missing or half-written.
        if std::fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink()) {
            std::fs::remove_file(&target)
                .map_err(|err| anyhow::anyhow!("gitwrite: {relative}: {err}"))?;
        }
        // `ToWorktreeOutcome` IS the reader. `as_read` is the NARROWER question —
        // "did an external driver hand back a stream" — and it answers `None` for
        // the unfiltered case, which is every path in a repository that configures
        // no driver. Reading that `None` as "cannot be read" turned the common
        // case into a refusal, which is exactly what the clean-replay case caught.
        //
        // The delayed case has to be asked separately, because the `Read` impl
        // PANICS on it rather than erroring.
        if converted.is_delayed() {
            return Err(anyhow::anyhow!(
                "gitwrite: {relative} is behind a delayed filter, which is not supported"
            ));
        }
        let mut bytes = Vec::new();
        crate::stream::pump(&mut converted, &mut [&mut bytes])
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative} will not filter: {err}"))?;
        crate::durable::replace(&target, bytes)
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative} will not write: {err}"))?;
        // BOTH DIRECTIONS, EXPLICITLY. `durable::replace` keeps the replaced
        // file's permission bits, so a path going 100755 -> 100644 would stay
        // executable and disagree with the index it was just written from; the
        // remove-then-create path this replaced came back 0644 by accident.
        set_mode(&target, mode == gix::index::entry::Mode::FILE_EXECUTABLE)
            .map_err(|err| anyhow::anyhow!("gitwrite: {relative}'s mode: {err}"))?;
    }

    let landed = gix::index::fs::Metadata::from_path_no_follow(&target)
        .map_err(|err| anyhow::anyhow!("gitwrite: {relative} will not stat: {err}"))?;
    // A clock that will not answer is not a reason to refuse the write that
    // already happened: a zero stat costs git a content comparison and nothing
    // else, where an error here would abandon a half-updated worktree.
    Ok(gix::index::entry::Stat::from_fs(&landed).unwrap_or_default())
}

// ---------------------------------------------------------------------------
// The two worktree effects that are not portable, gated rather than assumed.
//
// `cross-check` type-checks this crate against `x86_64-pc-windows-gnu` with
// warnings denied, and it caught both of these unconditional: `std::os::unix`
// does not exist there, so the whole library failed to compile on a target this
// repository claims to support. `rules/rust.md` states the convention
// the fix takes — platform-specific code is deliberate and `#[cfg]`-gated.
//
// **The non-Unix arms are git's own fallbacks rather than silent no-ops**, and
// each says which: a symlink becomes a regular file holding its target's path,
// which is what git does under `core.symlinks=false`, and the executable bit is
// not modelled by the filesystem at all, so there is nothing to set. Neither is
// exercised here — this crate ships a Linux and a macOS binary — so they are
// written to be obviously right rather than to be measured.

/// Create a symbolic link, or the closest thing the platform has.
///
/// Off unix, the `core.symlinks=false` shape: the link's TARGET PATH as file
/// content. Not `std::os::windows::fs::symlink_file`, which needs a privilege an
/// ordinary account does not hold, so it would fail rather than degrade. Only
/// each platform's call is under `cfg` (CLOUD-2509).
///
/// # Errors
///
/// The link, or off unix the file that stands in for it, cannot be written.
pub fn link(destination: &str, target: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(destination, target)
    }
    #[cfg(not(unix))]
    {
        crate::durable::replace(target, destination)
    }
}

/// Set the executable bit.
#[cfg(unix)]
fn set_mode(target: &Path, executable: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(target, std::fs::Permissions::from_mode(mode))
}

/// There is no executable bit to set, and git does not synthesise one.
#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the unix twin can fail; both arms share one signature"
)]
fn set_mode(_target: &Path, _executable: bool) -> std::io::Result<()> {
    Ok(())
}

/// Make `dir` an empty repository whose `HEAD` names `main`, in-process.
///
/// The one place outside `seed` that initialises a repository, so `gix` stays
/// in the git modules (`gix_is_confined_to_the_git_modules`). `HEAD` is written
/// rather than left to `init.defaultBranch`, so a host's git settings cannot
/// change what a caller measures.
///
/// # Errors
///
/// A directory that will not initialise, or a `HEAD` that will not write.
pub fn init_on_main(dir: &Path) -> Result<()> {
    // AN EXISTING REPOSITORY IS LEFT AS IT IS, as `git init` re-initialises one
    // without touching its HEAD: a fixture that is already a repository and is
    // initialised again was refused here, where the spawned `git init` it
    // replaced (CLOUD-3135) succeeded.
    if dir.join(".git").exists() {
        return Ok(());
    }
    gix::init(dir).map_err(|err| {
        anyhow::anyhow!("gitwrite: could not initialise {}: {err}", dir.display())
    })?;
    crate::durable::replace(dir.join(".git/HEAD"), "ref: refs/heads/main\n").map_err(|err| {
        anyhow::anyhow!(
            "gitwrite: could not point {}'s HEAD at main: {err}",
            dir.display()
        )
    })
}

/// Make `dir` an empty BARE repository whose `HEAD` names `main`, in-process:
/// [`init_on_main`] for a repository with no working tree, such as a remote a
/// suite pushes to.
///
/// # Errors
///
/// A directory that will not initialise, or a `HEAD` that will not write.
pub fn init_bare_on_main(dir: &Path) -> Result<()> {
    gix::init_bare(dir).map_err(|err| {
        anyhow::anyhow!("gitwrite: could not initialise {}: {err}", dir.display())
    })?;
    crate::durable::replace(dir.join("HEAD"), "ref: refs/heads/main\n").map_err(|err| {
        anyhow::anyhow!(
            "gitwrite: could not point {}'s HEAD at main: {err}",
            dir.display()
        )
    })
}

/// Commit exactly `paths` under `dir` on `HEAD`, and write the index from that
/// commit's tree — `git init` + `git add` + `git commit --allow-empty`, in-process.
///
/// **A LIST, NOT A WALK.** The caller names what is tracked; a directory walk
/// would hash whatever else lives there — a suite's build directory reached
/// 1.1 GB in `mutate`'s staged tree — and `.gitignore` is not something this
/// function should have to re-implement to avoid it.
///
/// **THE INDEX IS WRITTEN**, which is what `seed` does not do and why this is a
/// second function rather than a flag on it: a suite that asks git what is
/// tracked (`git ls-files`) reads the index, and a commit with no index reads as
/// every file deleted-and-untracked.
///
/// Re-runnable: an existing repository is opened and the new commit takes the
/// current `HEAD` as its parent, whether or not the tree changed.
///
/// # Errors
///
/// A directory that will not initialise or open, a file that will not read, an
/// object the odb refuses, or an index that will not write.
pub fn commit_paths(dir: &Path, paths: &[String], message: &str) -> Result<()> {
    let repo = if dir.join(".git").exists() {
        gix::open(dir)
            .map_err(|err| anyhow::anyhow!("gitwrite: could not open {}: {err}", dir.display()))?
    } else {
        gix::init(dir).map_err(|err| {
            anyhow::anyhow!("gitwrite: could not initialise {}: {err}", dir.display())
        })?
    };
    // A WRITE through its own handle, so it spends the hook call's memo as
    // `open_for_write` would (CLOUD-2526): no later read is served a pre-commit
    // index or ref snapshot.
    crate::git::spend_scope();
    let mut root = Node::default();
    for path in paths {
        let full = dir.join(path);
        let Ok(meta) = std::fs::symlink_metadata(&full) else {
            continue;
        };
        // A symlink commits as git does: its target path as a `Link` blob.
        let (kind, id) = if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&full).map_err(|err| {
                anyhow::anyhow!("gitwrite: cannot read link {}: {err}", full.display())
            })?;
            let id = repo
                .write_blob(target.to_string_lossy().as_bytes())
                .map_err(|err| anyhow::anyhow!("gitwrite: {path} will not write: {err}"))?
                .detach();
            (gix::objs::tree::EntryKind::Link, id)
        } else if meta.is_file() {
            let id = blob_from_file(&repo, &full).map_err(|why| match why {
                BlobFrom::Read(err) => {
                    anyhow::anyhow!("gitwrite: cannot read {}: {err}", full.display())
                }
                BlobFrom::Write(err) => anyhow::anyhow!("gitwrite: {path} will not write: {err}"),
            })?;
            (executable_kind(&meta), id)
        } else {
            continue;
        };
        root.insert(path, (kind, id));
    }
    let tree = root.write(&repo)?;
    let parents: Vec<gix::ObjectId> = repo
        .head_id()
        .ok()
        .map(gix::Id::detach)
        .into_iter()
        .collect();
    let signature = gix::actor::Signature {
        name: "batten".into(),
        email: "batten@localhost".into(),
        time: gix::date::Time::now_utc(),
    };
    repo.commit_as(
        signature.to_ref(&mut gix::date::parse::TimeBuf::default()),
        signature.to_ref(&mut gix::date::parse::TimeBuf::default()),
        "HEAD",
        message,
        tree,
        parents,
    )
    .map_err(|err| anyhow::anyhow!("gitwrite: could not commit {}: {err}", dir.display()))?;
    repo.index_from_tree(&tree)
        .map_err(|err| anyhow::anyhow!("gitwrite: no index for {}: {err}", dir.display()))?
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .map_err(|err| anyhow::anyhow!("gitwrite: the index will not write: {err}"))?;
    Ok(())
}

/// The index of `dir` as a commit object whose parent is `HEAD`, written to
/// the odb and named by no ref (CLOUD-2974): what the next commit would hold,
/// so a check run over it reads staged bytes and never the working tree's. A
/// pre-commit hook links a worktree at it in place of stashing the checkout.
///
/// # Errors
///
/// A repository or index that will not open, an index entry whose mode is not
/// a blob, link or gitlink, or an object that will not write.
pub fn index_commit(env: &batten_ambient::host::HostEnv, dir: &Path) -> Result<String> {
    let repo = crate::git::open_for_write(env, dir)?;
    let index = crate::git::current_index(env, &repo).map_err(|err| {
        anyhow::anyhow!(
            "gitwrite: the index of {} will not read: {err}",
            dir.display()
        )
    })?;
    let mut root = Node::default();
    for entry in index.entries() {
        let Ok(path) = std::str::from_utf8(entry.path(&index)) else {
            return Err(anyhow::anyhow!("gitwrite: an index path is not UTF-8"));
        };
        let kind = entry
            .mode
            .to_tree_entry_mode()
            .map(|mode| mode.kind())
            .ok_or_else(|| anyhow::anyhow!("gitwrite: {path} has no tree mode"))?;
        root.insert(path, (kind, entry.id));
    }
    if let Some(cached) = index.tree() {
        root.adopt(cached, &repo);
    }
    let tree = root.write(&repo)?;
    let parents: Vec<gix::ObjectId> = repo
        .head_id()
        .ok()
        .map(gix::Id::detach)
        .into_iter()
        .collect();
    let signature = gix::actor::Signature {
        name: "batten".into(),
        email: "batten@localhost".into(),
        time: gix::date::Time::now_utc(),
    };
    let commit = gix::objs::Commit {
        tree,
        parents: parents.into(),
        author: signature.clone(),
        committer: signature,
        encoding: None,
        message: "batten: the index, as staged".into(),
        extra_headers: Vec::new(),
    };
    let id = repo
        .write_object(&commit)
        .map_err(|err| anyhow::anyhow!("gitwrite: the index commit will not write: {err}"))?;
    Ok(id.to_string())
}

/// Make `dest`, a materialised copy of `source`'s `HEAD` tree, a repository at
/// that same commit — `git clone --shared --no-checkout` plus an index, in-process.
///
/// **BORROWED, NEVER COPIED:** the objects are reached through
/// `objects/info/alternates`, so the history costs one line, and a write in
/// `dest` (a suite that commits) lands in `dest`'s own store, never `source`'s.
///
/// `HEAD` names the branch `source`'s does (detached where `source`'s is), and
/// `refs/heads/main` and `refs/remotes/origin/main` are carried where `source`
/// resolves them, so a suite that asks what branch it is on, or measures its
/// history against the trunk, reads what it would read in the checkout. The
/// index is `HEAD`'s tree, so files the caller rewrote after materialising read
/// as modified, exactly as they are. An existing `dest/.git` is kept.
///
/// # Errors
///
/// A repository that will not open or initialise, a `HEAD` that will not
/// resolve, or a file that will not write.
pub fn borrow_repository(source: &Path, dest: &Path) -> Result<()> {
    if dest.join(".git").exists() {
        return Ok(());
    }
    let origin = gix::open(source)
        .map_err(|err| anyhow::anyhow!("gitwrite: could not open {}: {err}", source.display()))?;
    let head = origin
        .head_id()
        .map_err(|err| anyhow::anyhow!("gitwrite: HEAD will not resolve: {err}"))?
        .detach();
    let objects = std::path::absolute(origin.common_dir().join("objects"))
        .map_err(|err| anyhow::anyhow!("gitwrite: no absolute objects path: {err}"))?;
    let carried: Vec<(String, gix::ObjectId)> = ["refs/heads/main", "refs/remotes/origin/main"]
        .into_iter()
        .filter_map(|name| {
            let id = origin
                .find_reference(name)
                .ok()?
                .into_fully_peeled_id()
                .ok()?;
            Some((name.to_owned(), id.detach()))
        })
        .collect();
    let branch = origin
        .head_name()
        .ok()
        .flatten()
        .map(|name| name.as_bstr().to_string());
    gix::init(dest).map_err(|err| {
        anyhow::anyhow!("gitwrite: could not initialise {}: {err}", dest.display())
    })?;
    let git = dest.join(".git");
    let write = |relative: &str, text: String| -> Result<()> {
        let at = git.join(relative);
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent).map_err(|err| {
                anyhow::anyhow!("gitwrite: cannot create {}: {err}", parent.display())
            })?;
        }
        crate::durable::replace(&at, text)
            .map_err(|err| anyhow::anyhow!("gitwrite: cannot write {}: {err}", at.display()))
    };
    write(
        "objects/info/alternates",
        format!("{}\n", objects.display()),
    )?;
    for (name, id) in &carried {
        write(name, format!("{id}\n"))?;
    }
    match &branch {
        Some(name) => {
            write(name, format!("{head}\n"))?;
            write("HEAD", format!("ref: {name}\n"))?;
        }
        None => write("HEAD", format!("{head}\n"))?,
    }
    let repo = gix::open(dest)
        .map_err(|err| anyhow::anyhow!("gitwrite: could not open {}: {err}", dest.display()))?;
    let tree = repo
        .find_commit(head)
        .map_err(|err| anyhow::anyhow!("gitwrite: {head} is not a commit here: {err}"))?
        .tree_id()
        .map_err(|err| anyhow::anyhow!("gitwrite: {head} names no tree: {err}"))?
        .detach();
    repo.index_from_tree(&tree)
        .map_err(|err| anyhow::anyhow!("gitwrite: no index for {}: {err}", dest.display()))?
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .map_err(|err| anyhow::anyhow!("gitwrite: the index will not write: {err}"))?;
    Ok(())
}

/// `git clone --shared <source> <dest>`, in-process: [`borrow_repository`]'s
/// repository (alternates, `HEAD`, the trunk refs), then a checkout of `HEAD`'s
/// tree from the empty one, so every tracked file is on disk with its mode and
/// the index carries each file's stat — a status over the clone compares sizes,
/// as it does in a real one, rather than hashing every file.
///
/// # Errors
///
/// As [`borrow_repository`], or a checkout that will not complete.
pub fn clone_shared(env: &batten_ambient::host::HostEnv, source: &Path, dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)
        .map_err(|err| anyhow::anyhow!("gitwrite: cannot create {}: {err}", dest.display()))?;
    borrow_repository(source, dest)?;
    let repo = crate::git::open_for_write(env, dest)?;
    let head = repo
        .head_id()
        .map_err(|err| anyhow::anyhow!("gitwrite: HEAD will not resolve: {err}"))?
        .detach();
    let empty = gix::ObjectId::empty_tree(repo.object_hash());
    checkout_between(&repo, empty, tree_of(&repo, head)?)
}

/// Commit the worktree's bytes of `paths` onto `reference` — only those that
/// differ from its tree — as one commit titled `message` (CLOUD-2904): what a
/// replay records once it has regenerated a generated path. `None`, with no
/// ref moved, when every path already matches.
///
/// Each file is streamed into the odb rather than read whole, and the index
/// is refreshed for the paths committed, so the tree reads clean after.
///
/// # Errors
///
/// A repository that will not open, a reference that will not resolve, a path
/// that will not open, or an object, ref or index that will not write.
pub fn commit_regenerated(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    reference: &str,
    paths: &[String],
    message: &str,
) -> Result<Option<String>> {
    let repo = crate::git::open_for_write(env, dir)?;
    let head = repo
        .rev_parse_single(reference)
        .map_err(|err| anyhow::anyhow!("gitwrite: {reference} will not resolve: {err}"))?
        .detach();
    let tree = tree_of(&repo, head)?;
    let mut editor = repo
        .edit_tree(tree)
        .map_err(|err| anyhow::anyhow!("gitwrite: {reference}'s tree will not edit: {err}"))?;
    let mut changed = Vec::new();
    for path in paths {
        let file = std::fs::File::open(dir.join(path))
            .map_err(|err| anyhow::anyhow!("gitwrite: {path} will not open: {err}"))?;
        let blob = repo
            .write_blob_stream(file)
            .map_err(|err| anyhow::anyhow!("gitwrite: {path} will not write: {err}"))?
            .detach();
        let existing = repo
            .find_tree(tree)
            .ok()
            .and_then(|tree| tree.lookup_entry_by_path(path.as_str()).ok().flatten());
        if existing
            .as_ref()
            .is_some_and(|entry| entry.object_id() == blob)
        {
            continue;
        }
        let kind = existing.map_or(gix::object::tree::EntryKind::Blob, |entry| {
            entry.mode().kind()
        });
        editor
            .upsert(path.as_str(), kind, blob)
            .map_err(|err| anyhow::anyhow!("gitwrite: {path} will not place: {err}"))?;
        changed.push(path.clone());
    }
    if changed.is_empty() {
        return Ok(None);
    }
    let regenerated = editor
        .write()
        .map_err(|err| anyhow::anyhow!("gitwrite: the regenerated tree will not write: {err}"))?
        .detach();
    let committer = repo
        .committer()
        .ok_or_else(|| anyhow::anyhow!("gitwrite: this repository has no configured committer"))?
        .map_err(|err| anyhow::anyhow!("gitwrite: the configured committer will not parse: {err}"))?
        .to_owned()
        .map_err(|err| {
            anyhow::anyhow!("gitwrite: the configured committer will not parse: {err}")
        })?;
    let signature = stamped_in_utc(&committer);
    let mut time = gix::date::parse::TimeBuf::default();
    let mut again = gix::date::parse::TimeBuf::default();
    let minted = repo
        .commit_as(
            signature.to_ref(&mut time),
            signature.to_ref(&mut again),
            reference,
            message,
            regenerated,
            [head],
        )
        .map_err(|err| anyhow::anyhow!("gitwrite: the regenerated commit will not write: {err}"))?
        .detach();
    stage_paths(env, dir, &changed)?;
    Ok(Some(minted.to_hex().to_string()))
}

/// `git add <paths>` for paths the index already tracks: each file's bytes are
/// written as a blob and its entry takes that id and the file's stat.
///
/// # Errors
///
/// A path the index does not track, a file that will not read or stat, or an
/// index that will not write.
pub fn stage_paths(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    paths: &[String],
) -> Result<()> {
    let repo = crate::git::open_for_write(env, dir)?;
    let mut index = repo
        .open_index()
        .map_err(|err| anyhow::anyhow!("gitwrite: no index in {}: {err}", dir.display()))?;
    for path in paths {
        let full = dir.join(path);
        let id = blob_from_file(&repo, &full).map_err(|why| match why {
            BlobFrom::Read(err) => {
                anyhow::anyhow!("gitwrite: cannot read {}: {err}", full.display())
            }
            BlobFrom::Write(err) => anyhow::anyhow!("gitwrite: {path} will not write: {err}"),
        })?;
        let landed = gix::index::fs::Metadata::from_path_no_follow(&full)
            .map_err(|err| anyhow::anyhow!("gitwrite: {path} will not stat: {err}"))?;
        let entry = index
            .entries_mut_with_paths()
            .find(|(_, at)| *at == path.as_str())
            .map(|(entry, _)| entry)
            .ok_or_else(|| anyhow::anyhow!("gitwrite: {path} is not tracked"))?;
        entry.id = id;
        entry.stat = gix::index::entry::Stat::from_fs(&landed).unwrap_or_default();
    }
    index
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .map_err(|err| anyhow::anyhow!("gitwrite: the index will not write: {err}"))
}

/// One directory level of a tree being assembled from a path list.
#[derive(Default)]
struct Node {
    files: std::collections::BTreeMap<String, (gix::objs::tree::EntryKind, gix::ObjectId)>,
    dirs: std::collections::BTreeMap<String, Node>,
    /// The tree id the index's cache-tree already holds for this directory,
    /// so [`Node::write`] returns it without building the level (CLOUD-2974).
    cached: Option<gix::ObjectId>,
}

impl Node {
    /// How many blobs this level holds, recursively: what a cache-tree entry's
    /// `num_entries` counts.
    fn count(&self) -> usize {
        self.files.len() + self.dirs.values().map(Node::count).sum::<usize>()
    }

    /// Take the cache-tree's id for every directory whose entry is valid, counts
    /// this level's blobs exactly, and names a tree the odb holds, as `git
    /// write-tree` reuses it: a hook's index differs from `HEAD` in a few
    /// paths, so all but their directories are written by no one.
    fn adopt(&mut self, cached: &gix::index::extension::Tree, repo: &gix::Repository) {
        if cached.num_entries.and_then(|n| usize::try_from(n).ok()) == Some(self.count())
            && repo.has_object(cached.id)
        {
            self.cached = Some(cached.id);
            return;
        }
        for child in &cached.children {
            let Ok(name) = std::str::from_utf8(&child.name) else {
                continue;
            };
            if let Some(dir) = self.dirs.get_mut(name) {
                dir.adopt(child, repo);
            }
        }
    }

    fn insert(&mut self, path: &str, blob: (gix::objs::tree::EntryKind, gix::ObjectId)) {
        match path.split_once('/') {
            Some((head, rest)) => self
                .dirs
                .entry(head.to_owned())
                .or_default()
                .insert(rest, blob),
            None => {
                self.files.insert(path.to_owned(), blob);
            }
        }
    }

    fn write(&self, repo: &gix::Repository) -> Result<gix::ObjectId> {
        if let Some(id) = self.cached {
            return Ok(id);
        }
        let mut entries: Vec<gix::objs::tree::Entry> = Vec::new();
        for (name, (kind, oid)) in &self.files {
            entries.push(gix::objs::tree::Entry {
                mode: (*kind).into(),
                filename: name.as_str().into(),
                oid: *oid,
            });
        }
        for (name, child) in &self.dirs {
            entries.push(gix::objs::tree::Entry {
                mode: gix::objs::tree::EntryKind::Tree.into(),
                filename: name.as_str().into(),
                oid: child.write(repo)?,
            });
        }
        // GIT'S OWN ORDER: a tree entry sorts as its name with a trailing `/`,
        // so `a.rs` precedes the directory `a` only by that rule.
        entries.sort_by(|left, right| {
            let key = |entry: &gix::objs::tree::Entry| {
                let mut name = entry.filename.to_vec();
                if entry.mode.is_tree() {
                    name.push(b'/');
                }
                name
            };
            key(left).cmp(&key(right))
        });
        // A TREE THE ODB HOLDS IS NOT WRITTEN AGAIN (CLOUD-2974): gix's loose
        // write compresses, writes a tempfile and renames it even over an
        // existing object, and `index_commit` rebuilds every tree of the index
        // on every git hook, where all but the changed paths' trees exist.
        let tree = gix::objs::Tree { entries };
        let mut encoded = Vec::new();
        gix::objs::WriteTo::write_to(&tree, &mut encoded)
            .map_err(|err| anyhow::anyhow!("gitwrite: a tree will not encode: {err}"))?;
        let id = gix::objs::compute_hash(repo.object_hash(), gix::object::Kind::Tree, &encoded)
            .map_err(|err| anyhow::anyhow!("gitwrite: a tree will not hash: {err}"))?;
        if repo.has_object(id) {
            return Ok(id);
        }
        Ok(repo
            .write_object(tree)
            .map_err(|err| anyhow::anyhow!("gitwrite: a tree will not write: {err}"))?
            .detach())
    }
}

/// Give a directory a git repository carrying its current contents as one
/// commit.
///
/// **In-process, because CLOUD-740's terminal assertion holds.** Nothing in this
/// crate spawns `git`, and a benchmark fixture is no exception: the previous
/// shape ran `git init`, `git add -A` and `git commit` as three children, which
/// is three spawns of the one program the crate stopped invoking. The subject of
/// `bench tokens` is what a capability COSTS, and seeding its fixture is not
/// part of that measurement — so there is nothing here that must be an external
/// process.
///
/// **Whatever branch `HEAD` already names.** The reference is `HEAD` rather than
/// a literal `refs/heads/main`, so the commit lands on the branch `gix::init`
/// chose from the host's own config. No caller reads the name; what they need is
/// a repository root that resolves and a commit for `HEAD` to point at.
///
/// Idempotent: a directory that already carries `.git` is left alone.
///
/// # Errors
///
/// A directory that will not initialise, a file that will not read, or an object
/// the odb refuses.
pub fn seed(dir: &Path) -> Result<()> {
    if dir.join(".git").exists() {
        return Ok(());
    }
    let repo = gix::init(dir).map_err(|err| {
        anyhow::anyhow!("gitwrite: could not initialise {}: {err}", dir.display())
    })?;
    let tree = tree_from_dir(&repo, dir)?;
    let signature = gix::actor::Signature {
        name: "batten".into(),
        email: "batten@localhost".into(),
        time: gix::date::Time::now_utc(),
    };
    repo.commit_as(
        signature.to_ref(&mut gix::date::parse::TimeBuf::default()),
        signature.to_ref(&mut gix::date::parse::TimeBuf::default()),
        "HEAD",
        "fixture",
        tree,
        gix::commit::NO_PARENT_IDS,
    )
    .map_err(|err| anyhow::anyhow!("gitwrite: could not commit the fixture: {err}"))?;
    Ok(())
}

/// Write `dir`'s contents as a tree object, recursing into subdirectories.
///
/// `.git` is skipped: a repository's own store is not part of what it tracks,
/// and walking into it would hash every object twice.
fn tree_from_dir(repo: &gix::Repository, dir: &Path) -> Result<gix::ObjectId> {
    let mut entries: Vec<gix::objs::tree::Entry> = Vec::new();
    let listing = std::fs::read_dir(dir)
        .map_err(|err| anyhow::anyhow!("gitwrite: cannot read {}: {err}", dir.display()))?;
    for entry in listing {
        let entry = entry
            .map_err(|err| anyhow::anyhow!("gitwrite: cannot read {}: {err}", dir.display()))?;
        let name = entry.file_name();
        if name == std::ffi::OsStr::new(".git") {
            continue;
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|err| anyhow::anyhow!("gitwrite: cannot stat {}: {err}", path.display()))?;
        let (mode, oid) = if meta.is_dir() {
            (
                gix::objs::tree::EntryKind::Tree,
                tree_from_dir(repo, &path)?,
            )
        } else {
            let id = blob_from_file(repo, &path).map_err(|why| match why {
                BlobFrom::Read(err) => {
                    anyhow::anyhow!("gitwrite: cannot read {}: {err}", path.display())
                }
                BlobFrom::Write(err) => {
                    anyhow::anyhow!("gitwrite: {} will not write: {err}", path.display())
                }
            })?;
            (executable_kind(&meta), id)
        };
        entries.push(gix::objs::tree::Entry {
            mode: mode.into(),
            filename: name.to_string_lossy().as_ref().into(),
            oid,
        });
    }
    // GIT'S OWN ORDER, which the odb does not impose: an unsorted tree hashes to
    // an id no other reader agrees with.
    entries.sort_by(|left, right| left.filename.cmp(&right.filename));
    Ok(repo
        .write_object(gix::objs::Tree { entries })
        .map_err(|err| anyhow::anyhow!("gitwrite: the fixture tree will not write: {err}"))?
        .detach())
}

/// Why a file did not become a blob: it would not open, or the store refused it.
enum BlobFrom {
    /// The file could not be opened or stat'ed, or it changed length mid-read.
    Read(std::io::Error),
    /// The object store would not take it.
    Write(String),
}

/// Write the file at `path` as a blob STREAMED into the object store (S1):
/// `write_blob` and gix's `write_blob_stream` both hold the whole file. The
/// loose writer stamps `size` into the header before it copies, so the reader
/// yields exactly that many bytes or fails, never a short or long object.
fn blob_from_file(repo: &gix::Repository, path: &Path) -> Result<gix::ObjectId, BlobFrom> {
    /// A reader that yields exactly `left` bytes, failing if its source ends
    /// early or holds more.
    struct Exact<R> {
        source: R,
        left: u64,
    }
    impl<R: std::io::Read> std::io::Read for Exact<R> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.left == 0 {
                let mut probe = [0_u8; 1];
                return match self.source.read(&mut probe)? {
                    0 => Ok(0),
                    _ => Err(std::io::Error::other("the file grew while it was read")),
                };
            }
            let want = out
                .len()
                .min(usize::try_from(self.left).unwrap_or(usize::MAX));
            let count = self.source.read(&mut out[..want])?;
            if count == 0 {
                return Err(std::io::Error::other("the file shrank while it was read"));
            }
            self.left -= u64::try_from(count).unwrap_or(u64::MAX);
            Ok(count)
        }
    }
    let stream = crate::fsio::stream::open(path).map_err(BlobFrom::Read)?;
    let size = std::fs::metadata(path).map_err(BlobFrom::Read)?.len();
    let mut exact = Exact {
        source: stream,
        left: size,
    };
    repo.objects
        .write_stream(gix::objs::Kind::Blob, size, &mut exact)
        .map_err(|err| BlobFrom::Write(err.to_string()))
}

/// A file's blob kind, which is its executable bit and nothing else. On a
/// platform with no executable bit, every blob is a plain one — which is what git
/// itself records there.
fn executable_kind(meta: &std::fs::Metadata) -> gix::objs::tree::EntryKind {
    if crate::git::executable_bit_or(meta, false) {
        gix::objs::tree::EntryKind::BlobExecutable
    } else {
        gix::objs::tree::EntryKind::Blob
    }
}

/// The conflict-marker width, as the merge driver takes it: the width the
/// shapes in [`crate::propose`] read.
const MARKER_SIZE: std::num::NonZeroU8 = match std::num::NonZeroU8::new(crate::propose::MARKER) {
    Some(size) => size,
    None => unreachable!(),
};

/// The three-way text merge with every conflict kept as diff3 markers, or
/// `None` for a merge with no conflict or bytes that are not UTF-8 (CLOUD-1956).
///
/// HERE, IN A GIT MODULE, and not beside the shapes in `batten-base`: it runs
/// gix's merge driver, and reaching the backend is what `GIT_MODULES` keeps
/// enumerable (`git::tests::gix_is_confined_to_the_git_modules`). The split
/// moved it out once (CLOUD-2789) and the gate, then scoped to one crate, did
/// not see it go.
#[must_use]
pub fn diff3(ancestor: &[u8], ours: &[u8], theirs: &[u8]) -> Option<String> {
    use gix::merge::blob::builtin_driver::text;
    let mut out = Vec::new();
    let mut input = gix_diff::blob::InternedInput::default();
    let options = text::Options {
        conflict: text::Conflict::Keep {
            style: text::ConflictStyle::Diff3,
            marker_size: MARKER_SIZE,
        },
        ..Default::default()
    };
    let resolution = gix::merge::blob::builtin_driver::text(
        &mut out,
        &mut input,
        text::Labels::default(),
        ours,
        ancestor,
        theirs,
        options,
    );
    if resolution != gix::merge::blob::Resolution::Conflict {
        return None;
    }
    String::from_utf8(out).ok()
}

/// The patch identities a replay drops rather than re-applies (CLOUD-1586,
/// CLOUD-2086): the base's, and on a bet's unwind the upstream's too. Split out
/// of [`replay_range`] to keep that function a readable length.
fn drop_set(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    branch: &str,
    upstream: &str,
    onto: &str,
    widen: bool,
) -> std::collections::BTreeSet<String> {
    let mut already = crate::git::patch_identities(
        env,
        dir,
        crate::git::Window::DEFAULT,
        &format!("{branch}..{onto}"),
    )
    .unwrap_or_default();
    // **AND THE UPSTREAM'S OWN CHANGES, WHERE THE UPSTREAM IS NOT THE BASE**
    // (CLOUD-2086). They differ only on a bet's unwind, where `upstream` is the
    // lease holder's published tip. The holder republishes its range under new
    // shas, so this branch's copies of the holder's commits are neither on the
    // trunk nor ancestors of the upstream, and the trunk drop set above kept
    // them: measured on #1065, two of another branch's commits were replayed as
    // this branch's own and voided a fresh verify receipt. Patch identity is the
    // same question `git cherry` asks, asked of the side the commits came from.
    // Could-not-look is an empty set, as above.
    if widen {
        already.extend(
            crate::git::patch_identities(
                env,
                dir,
                crate::git::Window::DEFAULT,
                &format!("{branch}..{upstream}"),
            )
            .unwrap_or_default(),
        );
    }
    already
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails by: the committer's own zone kept, so two hosts replaying one
    /// range mint different ids; or its instant replaced, so a supplied date
    /// is lost. Kolkata's half-hour offset keeps a sign-only bug visible.
    #[test]
    fn a_stamped_committer_keeps_its_instant_and_identity_in_utc() {
        let who = gix::actor::Signature {
            name: "Fixture".into(),
            email: "fixture@example.invalid".into(),
            time: gix::date::Time::new(1_700_000_000, 19_800),
        };
        let stamped = stamped_in_utc(&who);
        assert_eq!(
            (stamped.time.seconds, stamped.time.offset),
            (1_700_000_000, 0)
        );
        assert_eq!((stamped.name, stamped.email), (who.name, who.email));
    }

    /// CLOUD-2526: an ancestry question opens fresh but writes nothing, so it
    /// leaves the hook call's remembered opens standing.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn an_ancestry_read_leaves_the_memo_standing() {
        let dir = crate::scratch::scratch("gitwrite-memo-read");
        init_on_main(&dir).expect("init");
        let left = crate::git::memo_after(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            |dir| {
                let _ = carries(
                    &batten_ambient::host::HostEnv::default(),
                    dir,
                    "HEAD",
                    "HEAD",
                );
                let _ = merges_in(
                    &batten_ambient::host::HostEnv::default(),
                    dir,
                    "HEAD",
                    "HEAD",
                );
            },
        );
        assert_eq!(left, Some(1), "a read spends nothing");
    }

    /// CLOUD-2526: a commit writes the index and refs through its own handle,
    /// so it spends the memo as `open_for_write` does.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "a fixture that cannot be written is a broken test"
    )]
    fn a_commit_spends_the_scopes_memo() {
        let dir = crate::scratch::scratch("gitwrite-memo-commit");
        init_on_main(&dir).expect("init");
        let left = crate::git::memo_after(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            |dir| {
                commit_paths(dir, &[], "spend").expect("commit");
            },
        );
        assert_eq!(left, Some(0), "a commit forgets what the call remembered");
    }

    /// Every line of ours, then each line of theirs ours lacks, never a blank.
    #[test]
    fn a_union_keeps_ours_then_appends_what_only_theirs_carries() {
        assert_eq!(union_of(b"a\nb", b"b\nc\n\n"), b"a\nb\nc\n");
        assert_eq!(union_of(b"a\n", b"b"), b"a\nb\n");
        assert_eq!(union_of(b"", b"x"), b"x\n");
    }

    #[test]
    fn only_a_literal_path_given_merge_union_is_a_union_path() {
        let dir = crate::scratch::scratch("gitwrite-union");
        std::fs::write(
            dir.join(".gitattributes"),
            "CHANGELOG.md merge=union\n*.lock merge=union\n# notes.md merge=union\nother.txt text\n",
        )
        .unwrap_or_else(|err| panic!("attributes: {err}"));
        assert_eq!(
            union_paths(&dir),
            std::collections::BTreeSet::from([String::from("CHANGELOG.md")])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A conflict is kept with its ancestor, in diff3's markers; a merge both
    /// sides agree on is none.
    #[test]
    fn a_conflict_is_kept_as_diff3_and_a_clean_merge_is_none() {
        let merged = diff3(b"a\nb\nc\n", b"a\nours\nc\n", b"a\ntheirs\nc\n")
            .unwrap_or_else(|| panic!("a conflict"));
        assert!(
            merged.contains("ours") && merged.contains("theirs") && merged.contains("|||||||"),
            "{merged}"
        );
        assert_eq!(diff3(b"a\nb\nc\n", b"a\nb\nc\nd\n", b"z\na\nb\nc\n"), None);
    }

    /// The executable bit, and nothing else of the mode, decides the kind.
    #[test]
    fn a_blob_is_executable_by_its_bit_alone() {
        let dir = crate::scratch::scratch("gitwrite-kind");
        let path = dir.join("tool");
        std::fs::write(&path, "x").unwrap_or_else(|err| panic!("fixture file: {err}"));
        let kind = || {
            executable_kind(&std::fs::metadata(&path).unwrap_or_else(|err| panic!("stat: {err}")))
        };
        set_mode(&path, false).unwrap_or_else(|err| panic!("to 644: {err}"));
        assert_eq!(kind(), gix::objs::tree::EntryKind::Blob);
        set_mode(&path, true).unwrap_or_else(|err| panic!("to 755: {err}"));
        let executable = if cfg!(unix) {
            gix::objs::tree::EntryKind::BlobExecutable
        } else {
            gix::objs::tree::EntryKind::Blob
        };
        assert_eq!(kind(), executable);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A seeded fixture commits the directory's files, never its own store.
    #[test]
    fn a_seed_commits_the_directory_as_it_stands() {
        let dir = crate::scratch::scratch("gitwrite-seed");
        std::fs::write(dir.join("a.txt"), "a\n").unwrap_or_else(|err| panic!("fixture: {err}"));
        seed(&dir).unwrap_or_else(|err| panic!("seed: {err}"));
        assert_eq!(
            crate::git::show(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "HEAD",
                "a.txt"
            )
            .unwrap_or_else(|err| panic!("show: {err}")),
            "a\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The trunk is `main` whatever the host's git says, and each commit carries
    /// the one before it.
    #[test]
    fn a_fixture_is_on_main_and_each_commit_carries_its_parent() {
        let dir = crate::scratch::scratch("gitwrite-refs");
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        assert_eq!(
            crate::fsio::stream::source_text(dir.join(".git/HEAD")).unwrap_or_default(),
            "ref: refs/heads/main\n"
        );
        let head = || {
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "HEAD",
            )
            .unwrap_or_else(|err| panic!("resolve: {err}"))
            .unwrap_or_else(|| panic!("a commit"))
        };
        commit_paths(&dir, &[], "one").unwrap_or_else(|err| panic!("commit: {err}"));
        let first = head();
        commit_paths(&dir, &[], "two").unwrap_or_else(|err| panic!("commit: {err}"));
        let second = head();
        assert!(carries(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            &first,
            &second
        ));
        assert!(!carries(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            &second,
            &first
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A write's repository is found under the ceiling the RUN states
    /// (CLOUD-2904 AU30): two runs in one process, one fenced and one not, each
    /// get their own answer, whatever the process's environment holds.
    ///
    /// Fails by: a `gitwrite` function opening its repository under the
    /// process's environment instead of the one it is handed — the fenced run
    /// then writes past its ceiling.
    #[test]
    fn a_ceiling_stated_on_the_run_fences_a_write() {
        let repo = crate::scratch::scratch("gitwrite-ceiling-run");
        init_on_main(&repo).unwrap_or_else(|err| panic!("init: {err}"));
        commit_paths(&repo, &[], "one").unwrap_or_else(|err| panic!("commit: {err}"));
        let nested = repo.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap_or_else(|err| panic!("nested: {err}"));
        // The unfenced run's environment is `env`, the spelling every recipe
        // threading an environment counts as already handed.
        let env = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("HOME", repo.join("home").display().to_string());
        let fenced_run = env.clone().set(
            "GIT_CEILING_DIRECTORIES",
            repo.join("a").display().to_string(),
        );
        let head = crate::git::resolve_ref(&env, &repo, "HEAD")
            .unwrap_or_else(|err| panic!("resolve: {err}"))
            .unwrap_or_else(|| panic!("a commit"));
        assert!(
            set_ref(&env, &nested, "refs/heads/open", &head).is_ok(),
            "the premise: an unfenced run writes through the nested directory"
        );
        assert!(
            set_ref(&fenced_run, &nested, "refs/heads/fenced", &head).is_err(),
            "the run's own ceiling fences its write"
        );
        let _ = std::fs::remove_dir_all(&repo);
    }

    /// A materialised copy reads as the checkout it came from: the same branch,
    /// commit and tracked set, clean, with a rewritten file reading as changed —
    /// and a commit made in it never lands in the source's store.
    #[test]
    fn a_borrowed_copy_reads_as_its_checkout_and_writes_only_to_itself() {
        let source = crate::scratch::scratch("gitwrite-borrow-source");
        init_on_main(&source).unwrap_or_else(|err| panic!("init: {err}"));
        std::fs::write(source.join("a.txt"), "a\n").unwrap_or_else(|err| panic!("{err}"));
        commit_paths(&source, &["a.txt".to_owned()], "one")
            .unwrap_or_else(|err| panic!("commit: {err}"));
        let copy = crate::scratch::scratch("gitwrite-borrow-copy");
        crate::git::materialize_rev(
            &batten_ambient::host::current().unwrap_or_default(),
            &source,
            "HEAD",
            &copy,
        )
        .unwrap_or_else(|err| panic!("materialise: {err}"));
        borrow_repository(&source, &copy).unwrap_or_else(|err| panic!("borrow: {err}"));
        let head = |dir: &Path| {
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                dir,
                "HEAD",
            )
            .ok()
            .flatten()
        };
        assert_eq!(head(&copy), head(&source));
        assert_eq!(
            crate::git::current_branch(&batten_ambient::host::current().unwrap_or_default(), &copy)
                .ok()
                .flatten()
                .as_deref(),
            Some("main")
        );
        assert_eq!(
            crate::git::tracked_paths(&batten_ambient::host::current().unwrap_or_default(), &copy)
                .ok(),
            crate::git::tracked_paths(
                &batten_ambient::host::current().unwrap_or_default(),
                &source
            )
            .ok()
        );
        let status = |dir: &Path| {
            crate::git::status_fact(&batten_ambient::host::HostEnv::default().sealed(), dir)
                .unwrap_or_else(|err| panic!("status: {err}"))
                .changed
        };
        assert!(status(&copy).is_empty(), "{:?}", status(&copy));
        std::fs::write(copy.join("a.txt"), "b\n").unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(status(&copy), vec!["a.txt".to_owned()]);
        commit_paths(&copy, &["a.txt".to_owned()], "two")
            .unwrap_or_else(|err| panic!("commit: {err}"));
        let written = head(&copy).unwrap_or_else(|| panic!("a commit"));
        let source_repo = gix::open(&source).unwrap_or_else(|err| panic!("open: {err}"));
        let id = gix::ObjectId::from_hex(written.as_bytes()).unwrap_or_else(|err| panic!("{err}"));
        assert!(
            !source_repo.has_object(id),
            "a write in the copy reached the source"
        );
        let _ = std::fs::remove_dir_all(&source);
        let _ = std::fs::remove_dir_all(&copy);
    }

    /// A shared clone is a checkout of the source's `HEAD`: every tracked file
    /// on disk, an index carrying each one's stat (so a status compares sizes,
    /// not contents), and nothing staged — until a path is staged, and then
    /// exactly that path. A path the index does not track is refused.
    ///
    /// Fails by: the checkout skipped (no file, or a zero-stat index), the
    /// staging writing nothing, or staging an untracked path answering `Ok`.
    #[test]
    fn a_shared_clone_is_a_clean_checkout_that_stages_only_what_it_is_told() {
        let source = crate::scratch::scratch("gitwrite-clone-source");
        init_on_main(&source).unwrap_or_else(|err| panic!("init: {err}"));
        for (path, body) in [("a.txt", "a\n"), ("dir/b.txt", "b\n")] {
            std::fs::create_dir_all(source.join(path).parent().unwrap_or(&source))
                .unwrap_or_else(|err| panic!("{err}"));
            std::fs::write(source.join(path), body).unwrap_or_else(|err| panic!("{err}"));
        }
        commit_paths(
            &source,
            &["a.txt".to_owned(), "dir/b.txt".to_owned()],
            "one",
        )
        .unwrap_or_else(|err| panic!("commit: {err}"));
        let copy = crate::scratch::scratch("gitwrite-clone-copy");
        let _ = std::fs::remove_dir_all(&copy);
        clone_shared(&batten_ambient::host::HostEnv::default(), &source, &copy)
            .unwrap_or_else(|err| panic!("clone: {err}"));
        assert_eq!(
            crate::fsio::stream::source_text(copy.join("dir/b.txt"))
                .ok()
                .as_deref(),
            Some("b\n")
        );
        let repo = gix::open(&copy).unwrap_or_else(|err| panic!("open: {err}"));
        let index = repo
            .open_index()
            .unwrap_or_else(|err| panic!("index: {err}"));
        assert!(
            index.entries().iter().all(|entry| entry.stat.size > 0),
            "every entry carries the stat of the file it wrote"
        );
        let staged = |dir: &Path| {
            crate::git::staged_paths(&batten_ambient::host::HostEnv::default().sealed(), dir)
                .unwrap_or_else(|err| panic!("staged: {err}"))
        };
        assert!(staged(&copy).is_empty(), "{:?}", staged(&copy));
        std::fs::write(copy.join("a.txt"), "a\none line\n").unwrap_or_else(|err| panic!("{err}"));
        stage_paths(
            &batten_ambient::host::HostEnv::default(),
            &copy,
            &["a.txt".to_owned()],
        )
        .unwrap_or_else(|err| panic!("stage: {err}"));
        assert_eq!(staged(&copy).into_iter().collect::<Vec<_>>(), ["a.txt"]);
        assert!(
            stage_paths(
                &batten_ambient::host::HostEnv::default(),
                &copy,
                &["absent.txt".to_owned()]
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&source);
        let _ = std::fs::remove_dir_all(&copy);
    }

    /// An object lands under the id it was read as, once: a second write of an
    /// object the odb holds is skipped, and bytes that hash elsewhere refuse.
    #[test]
    fn an_object_is_written_once_and_only_under_its_own_id() {
        let dir = crate::scratch::scratch("gitwrite-objects");
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        let hello = |id: &str| Object {
            id: id.to_owned(),
            kind: gix::object::Kind::Blob,
            body: b"hello\n".to_vec(),
        };
        let held = [hello("ce013625030ba8dba906f756967f9e9ca394464a")];
        assert_eq!(
            write_objects(&batten_ambient::host::HostEnv::default(), &dir, &held)
                .unwrap_or_else(|err| panic!("{err}")),
            1
        );
        assert_eq!(
            write_objects(&batten_ambient::host::HostEnv::default(), &dir, &held)
                .unwrap_or_else(|err| panic!("{err}")),
            0
        );
        let misnamed = [hello("1111111111111111111111111111111111111112")];
        assert!(write_objects(&batten_ambient::host::HostEnv::default(), &dir, &misnamed).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The cloud checkout's shape (CLOUD-2840): `main` behind at `b`, its
    /// upstream at `c`, and `HEAD` detached at `c`. Answers `(b, c)`.
    fn cloud_checkout(case: &str) -> (std::path::PathBuf, String, String) {
        let dir = replayable(case);
        commit_tool(&dir, "a\n", "a");
        let b = commit_tool(&dir, "b\n", "b");
        let c = commit_tool(&dir, "c\n", "c");
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/remotes/origin/main",
            &c,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        for (key, value) in [
            ("remote.origin.url", "https://example.invalid/repo.git"),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
            ("branch.main.remote", "origin"),
            ("branch.main.merge", "refs/heads/main"),
        ] {
            crate::git::set_config_local(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                key,
                value,
            )
            .unwrap_or_else(|err| panic!("{err}"));
        }
        std::fs::write(dir.join(".git/HEAD"), format!("{c}\n"))
            .unwrap_or_else(|err| panic!("{err}"));
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
            &b,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        (dir, b, c)
    }

    /// Fails by: `land` keeping its refusal on the cloud checkout, so a cold
    /// container cannot reach `verify` without a hand-run `git switch`.
    #[test]
    fn a_detached_head_its_branch_fast_forwards_to_is_attached() {
        let (dir, _b, c) = cloud_checkout("gitwrite-attach-cloud");
        assert_eq!(
            attach_detached(&batten_ambient::host::HostEnv::default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            Some(String::from("main"))
        );
        assert_eq!(
            crate::git::current_branch(&batten_ambient::host::current().unwrap_or_default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            Some(String::from("main"))
        );
        assert_eq!(
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "refs/heads/main"
            )
            .unwrap_or_else(|err| panic!("{err}")),
            Some(c)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fails by: a branch holding a commit `HEAD` lacks being moved anyway —
    /// the commit lost from the branch, the shape `checkout -B` would take.
    #[test]
    fn a_branch_with_its_own_commit_is_never_moved() {
        let (dir, b, c) = cloud_checkout("gitwrite-attach-diverged");
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n")
            .unwrap_or_else(|err| panic!("{err}"));
        let own = commit_tool(&dir, "own\n", "own");
        assert_ne!(own, b);
        std::fs::write(dir.join(".git/HEAD"), format!("{c}\n"))
            .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            attach_detached(&batten_ambient::host::HostEnv::default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            None
        );
        assert_eq!(
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "refs/heads/main"
            )
            .unwrap_or_else(|err| panic!("{err}")),
            Some(own)
        );
        assert_eq!(
            crate::git::current_branch(&batten_ambient::host::current().unwrap_or_default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The rewrite shape (CLOUD-2840, measured): the branch sits on a commit off
    /// `HEAD`'s line that the remote once held and then force-replaced. Fails by:
    /// attaching only a strict ancestor, so every cloud checkout cut before a
    /// rewrite refuses `land` for good.
    #[test]
    fn a_branch_on_history_the_remote_replaced_is_attached() {
        let (dir, _b, c) = cloud_checkout("gitwrite-attach-rewritten");
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n")
            .unwrap_or_else(|err| panic!("{err}"));
        let replaced = commit_tool(&dir, "replaced\n", "replaced");
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/remotes/origin/main",
            &replaced,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/remotes/origin/main",
            &c,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(dir.join(".git/HEAD"), format!("{c}\n"))
            .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            attach_detached(&batten_ambient::host::HostEnv::default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            Some(String::from("main"))
        );
        assert_eq!(
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "refs/heads/main"
            )
            .unwrap_or_else(|err| panic!("{err}")),
            Some(c)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fails by: a detached `HEAD` past what the remote holds being claimed for
    /// the branch — a bisect or a review checkout taken over.
    #[test]
    fn a_head_the_upstream_does_not_carry_stays_detached() {
        let (dir, b, _c) = cloud_checkout("gitwrite-attach-unpushed");
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/remotes/origin/main",
            &b,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            attach_detached(&batten_ambient::host::HostEnv::default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            None
        );
        assert_eq!(
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "refs/heads/main"
            )
            .unwrap_or_else(|err| panic!("{err}")),
            Some(b)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fails by: one of two equally qualified branches chosen for the caller.
    #[test]
    fn two_branches_that_qualify_attach_neither() {
        let (dir, b, _c) = cloud_checkout("gitwrite-attach-two");
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/other",
            &b,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        for (key, value) in [
            ("branch.other.remote", "origin"),
            ("branch.other.merge", "refs/heads/main"),
        ] {
            crate::git::set_config_local(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                key,
                value,
            )
            .unwrap_or_else(|err| panic!("{err}"));
        }
        assert_eq!(
            attach_detached(&batten_ambient::host::HostEnv::default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            None
        );
        assert_eq!(
            crate::git::current_branch(&batten_ambient::host::current().unwrap_or_default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_deleted_ref_no_longer_resolves() {
        let dir = crate::scratch::scratch("gitwrite-delete-ref");
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        commit_paths(&dir, &[], "one").unwrap_or_else(|err| panic!("commit: {err}"));
        delete_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
        )
        .unwrap_or_else(|err| panic!("delete: {err}"));
        assert_eq!(
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "refs/heads/main"
            )
            .unwrap_or_else(|err| panic!("{err}")),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A named directory is no file to commit, and a nested path lands under its
    /// directory.
    #[test]
    fn a_commit_skips_a_directory_and_nests_a_path() {
        let dir = crate::scratch::scratch("gitwrite-nested");
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        std::fs::create_dir_all(dir.join("sub")).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(dir.join("sub/a.txt"), "a\n").unwrap_or_else(|err| panic!("{err}"));
        commit_paths(
            &dir,
            &[String::from("sub"), String::from("sub/a.txt")],
            "one",
        )
        .unwrap_or_else(|err| panic!("commit: {err}"));
        assert_eq!(
            crate::git::show(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                "HEAD",
                "sub/a.txt"
            )
            .unwrap_or_else(|err| panic!("show: {err}")),
            "a\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A path already gone is no refusal, and neither is a directory still
    /// holding a file; a path that is not the kind being removed is.
    #[test]
    fn removing_gone_paths_tolerates_only_absence_and_occupancy() {
        let dir = crate::scratch::scratch("gitwrite-gone");
        std::fs::create_dir_all(dir.join("kept/inner")).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(dir.join("kept/untracked"), "x").unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(dir.join("file"), "x").unwrap_or_else(|err| panic!("{err}"));
        let paths = |names: &[&str]| -> std::collections::BTreeSet<Vec<u8>> {
            names.iter().map(|name| name.as_bytes().to_vec()).collect()
        };
        assert!(remove_gone(&dir, &paths(&["missing"]), vec![b"kept".to_vec()]).is_ok());
        assert!(dir.join("kept/untracked").exists());
        assert!(remove_gone(&dir, &paths(&["kept"]), Vec::new()).is_err());
        assert!(remove_gone(&dir, &paths(&[]), vec![b"file".to_vec()]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A symlink lands as a link to its blob's path, and a regular file takes
    /// exactly the executable bit its mode names.
    #[test]
    fn a_path_materialises_in_its_mode() {
        let dir = crate::scratch::scratch("gitwrite-materialise");
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        let repo = gix::open(&dir).unwrap_or_else(|err| panic!("open: {err}"));
        let (mut pipeline, _) = repo
            .filter_pipeline(None)
            .unwrap_or_else(|err| panic!("pipeline: {err}"));
        let blob = |body: &[u8]| {
            repo.write_blob(body)
                .unwrap_or_else(|err| panic!("blob: {err}"))
                .detach()
        };
        let mode = gix::index::entry::Mode::SYMLINK;
        materialise(
            &repo,
            &mut pipeline,
            &dir,
            b"link",
            blob(b"elsewhere"),
            mode,
        )
        .unwrap_or_else(|err| panic!("symlink: {err}"));
        let meta =
            std::fs::symlink_metadata(dir.join("link")).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(meta.file_type().is_symlink(), cfg!(unix));
        let tool = blob(b"x");
        for (mode, executable) in [
            (gix::index::entry::Mode::FILE_EXECUTABLE, true),
            (gix::index::entry::Mode::FILE, false),
        ] {
            materialise(&repo, &mut pipeline, &dir, b"tool", tool, mode)
                .unwrap_or_else(|err| panic!("file: {err}"));
            let landed =
                std::fs::metadata(dir.join("tool")).unwrap_or_else(|err| panic!("stat: {err}"));
            assert_eq!(
                executable_kind(&landed) == gix::objs::tree::EntryKind::BlobExecutable,
                executable && cfg!(unix)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository with a committer, so a replay can mint commits.
    fn replayable(case: &str) -> std::path::PathBuf {
        let dir = crate::scratch::scratch(case);
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        for (key, value) in [("user.name", "t"), ("user.email", "t@example.com")] {
            crate::git::set_config_local(
                &batten_ambient::host::current().unwrap_or_default(),
                &dir,
                key,
                value,
            )
            .unwrap_or_else(|err| panic!("{err}"));
        }
        dir
    }

    /// Commit `tool` holding `text`, executable, on `HEAD`; answer the commit.
    fn commit_tool(dir: &Path, text: &str, message: &str) -> String {
        let path = dir.join("tool");
        std::fs::write(&path, text).unwrap_or_else(|err| panic!("{err}"));
        set_mode(&path, true).unwrap_or_else(|err| panic!("{err}"));
        commit_paths(dir, &[String::from("tool")], message).unwrap_or_else(|err| panic!("{err}"));
        crate::git::resolve_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            dir,
            "HEAD",
        )
        .unwrap_or_else(|err| panic!("{err}"))
        .unwrap_or_else(|| panic!("a HEAD"))
    }

    /// `main` holding `ours` on the root `tool` commit, and `refs/heads/base`
    /// holding `base` on that same root: a replay of `main` onto `base`.
    /// Answers the root.
    fn diverged(dir: &Path, base: &str, ours: Option<&str>) -> String {
        let root = commit_tool(dir, "1\n", "root");
        commit_tool(dir, base, "base");
        let moved = crate::git::resolve_ref(
            &batten_ambient::host::current().unwrap_or_default(),
            dir,
            "HEAD",
        )
        .unwrap_or_else(|err| panic!("{err}"))
        .unwrap_or_else(|| panic!("a HEAD"));
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            dir,
            "refs/heads/base",
            &moved,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        reset_hard(
            &batten_ambient::host::HostEnv::default(),
            dir,
            "refs/heads/main",
            &root,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        commit_tool(dir, ours.unwrap_or("1\n"), "ours");
        root
    }

    /// The entry `path` names in `rev`'s tree.
    fn entry_at(dir: &Path, rev: &str, path: &str) -> gix::objs::tree::EntryKind {
        let repo = gix::open(dir).unwrap_or_else(|err| panic!("open: {err}"));
        let tree = repo
            .rev_parse_single(rev)
            .unwrap_or_else(|err| panic!("{err}"))
            .object()
            .unwrap_or_else(|err| panic!("{err}"))
            .peel_to_tree()
            .unwrap_or_else(|err| panic!("{err}"));
        tree.lookup_entry_by_path(path)
            .unwrap_or_else(|err| panic!("{err}"))
            .unwrap_or_else(|| panic!("{path} in {rev}"))
            .mode()
            .kind()
    }

    /// An ordinary commit whose replay changes nothing is still replayed; only
    /// a catch-up merge the base already holds is skipped (CLOUD-2477).
    #[test]
    fn an_empty_ordinary_commit_is_replayed_not_skipped() {
        let dir = replayable("gitwrite-replay-empty");
        diverged(&dir, "2\n", None);
        let replayed = rebase(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
            "refs/heads/base",
        )
        .unwrap_or_else(|err| panic!("rebase: {err}"));
        let Rebase::Replayed { commits, .. } = replayed else {
            panic!("a replay: {replayed:?}");
        };
        assert_eq!(commits, 1);
    }

    /// A replayed commit drops its signature, which signs bytes that no longer
    /// exist (CLOUD-2477).
    #[test]
    fn a_replayed_commit_carries_no_signature() {
        let dir = replayable("gitwrite-replay-signed");
        diverged(&dir, "1\n", Some("1\nmore\n"));
        let repo = gix::open(&dir).unwrap_or_else(|err| panic!("open: {err}"));
        let head = repo
            .rev_parse_single("refs/heads/main")
            .unwrap_or_else(|err| panic!("{err}"))
            .detach();
        let mut signed = repo
            .find_commit(head)
            .unwrap_or_else(|err| panic!("{err}"))
            .decode()
            .unwrap_or_else(|err| panic!("{err}"))
            .into_owned()
            .unwrap_or_else(|err| panic!("{err}"));
        signed
            .extra_headers
            .push(("gpgsig".into(), "-----BEGIN PGP SIGNATURE-----".into()));
        let signed = repo
            .write_object(&signed)
            .unwrap_or_else(|err| panic!("{err}"))
            .detach();
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
            &signed.to_hex().to_string(),
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let replayed = rebase(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
            "refs/heads/base",
        )
        .unwrap_or_else(|err| panic!("rebase: {err}"));
        let Rebase::Replayed { head, .. } = replayed else {
            panic!("a replay: {replayed:?}");
        };
        let repo = gix::open(&dir).unwrap_or_else(|err| panic!("open: {err}"));
        let minted = repo
            .find_commit(
                gix::ObjectId::from_hex(head.as_bytes()).unwrap_or_else(|err| panic!("{err}")),
            )
            .unwrap_or_else(|err| panic!("{err}"));
        let decoded = minted.decode().unwrap_or_else(|err| panic!("{err}"));
        assert!(
            decoded.extra_headers().find("gpgsig").is_none(),
            "the signature rode the replay"
        );
    }

    /// A tree's blob is read back as its own bytes, and a path the tree does
    /// not hold as none (CLOUD-2789). The three-way candidate and the union
    /// merge are built from these bytes.
    ///
    /// Fails by: every path read as an empty blob, which proposes from three
    /// empty texts and unions two empty sides.
    #[test]
    fn a_blob_is_read_as_its_bytes_and_an_absent_path_as_none() {
        let dir = replayable("gitwrite-blob-at");
        diverged(&dir, "2\n", Some("3\n"));
        let repo = gix::open(&dir).unwrap_or_else(|err| panic!("open: {err}"));
        let tree = |rev: &str| {
            repo.rev_parse_single(rev)
                .unwrap_or_else(|err| panic!("{err}"))
                .object()
                .unwrap_or_else(|err| panic!("{err}"))
                .peel_to_tree()
                .unwrap_or_else(|err| panic!("{err}"))
                .id
        };
        assert_eq!(
            blob_at(&repo, tree("refs/heads/base"), "tool"),
            Some(b"2\n".to_vec())
        );
        assert_eq!(
            blob_at(&repo, tree("refs/heads/main"), "tool"),
            Some(b"3\n".to_vec())
        );
        assert_eq!(blob_at(&repo, tree("refs/heads/main"), "absent"), None);
    }

    /// A conflict at a path every tree holds gets a candidate, and a placed
    /// resolution keeps the path's executable mode (CLOUD-2477).
    #[test]
    fn a_conflict_proposes_a_candidate_and_a_resolution_keeps_the_mode() {
        let dir = replayable("gitwrite-replay-conflict");
        diverged(&dir, "2\n", Some("3\n"));
        let into = crate::scratch::scratch("gitwrite-replay-candidates");
        let (stopped, candidates) = rebase_proposing(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
            "refs/heads/base",
            &[],
            &into,
        )
        .unwrap_or_else(|err| panic!("propose: {err}"));
        assert!(matches!(stopped, Rebase::Conflicted { .. }), "{stopped:?}");
        assert_eq!(
            candidates
                .iter()
                .map(|found| found.path.as_str())
                .collect::<Vec<_>>(),
            vec!["tool"]
        );
        std::fs::write(dir.join("tool"), "resolved\n").unwrap_or_else(|err| panic!("{err}"));
        let resolved = rebase_resolving(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "refs/heads/main",
            "refs/heads/base",
            &[String::from("tool")],
        )
        .unwrap_or_else(|err| panic!("resolve: {err}"));
        assert!(matches!(resolved, Rebase::Replayed { .. }), "{resolved:?}");
        assert_eq!(
            entry_at(&dir, "refs/heads/main", "tool"),
            entry_at(&dir, "refs/heads/base", "tool")
        );
        assert_eq!(
            entry_at(&dir, "refs/heads/main", "tool") == gix::objs::tree::EntryKind::BlobExecutable,
            cfg!(unix)
        );
    }

    /// A symlink over a path that will not unlink refuses with the removal's
    /// own error, not the link's that would follow it (CLOUD-2509).
    #[test]
    fn a_symlink_over_an_unremovable_path_names_the_removal() {
        let dir = crate::scratch::scratch("gitwrite-materialise-occupied");
        init_on_main(&dir).unwrap_or_else(|err| panic!("init: {err}"));
        let repo = gix::open(&dir).unwrap_or_else(|err| panic!("open: {err}"));
        let (mut pipeline, _) = repo
            .filter_pipeline(None)
            .unwrap_or_else(|err| panic!("pipeline: {err}"));
        std::fs::create_dir_all(dir.join("occupied/inside"))
            .unwrap_or_else(|err| panic!("fixture dir: {err}"));
        let destination = repo
            .write_blob(b"elsewhere")
            .unwrap_or_else(|err| panic!("blob: {err}"))
            .detach();
        let refused = match materialise(
            &repo,
            &mut pipeline,
            &dir,
            b"occupied",
            destination,
            gix::index::entry::Mode::SYMLINK,
        ) {
            Ok(_) => panic!("a non-empty directory does not unlink"),
            Err(err) => err.to_string(),
        };
        assert!(refused.starts_with("gitwrite: occupied: "), "{refused}");
        assert!(!refused.contains("will not link"), "{refused}");
    }

    /// A replay that moves a path from 100755 to 100644 must leave it 0644:
    /// `durable::replace` keeps the replaced file's bits, so a mode set in one
    /// direction only left the worktree executable where the index said not.
    #[test]
    fn a_path_leaving_the_executable_mode_loses_the_bit() {
        let dir = std::env::temp_dir().join(format!("batten-gitwrite-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|err| panic!("fixture dir: {err}"));
        let path = dir.join("tool");
        std::fs::write(&path, "x").unwrap_or_else(|err| panic!("fixture file: {err}"));
        set_mode(&path, true).unwrap_or_else(|err| panic!("to 755: {err}"));
        set_mode(&path, false).unwrap_or_else(|err| panic!("to 644: {err}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .unwrap_or_else(|err| panic!("stat: {err}"))
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o644);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fails by: a bare repository left uninitialised, or its `HEAD` not
    /// naming `main`.
    #[test]
    fn a_bare_repository_is_initialised_on_main() {
        let dir = crate::scratch::scratch("gitwrite-bare-main");
        init_bare_on_main(&dir).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            crate::fsio::stream::source_text(dir.join("HEAD"))
                .unwrap_or_else(|err| panic!("{err}")),
            "ref: refs/heads/main\n"
        );
    }

    /// Fails by: any one malformed name admitted, or a target whose directory
    /// or admin directory alone exists reused (CLOUD-2581).
    #[test]
    fn a_worktree_name_must_be_relative_and_its_target_new() {
        let top = crate::scratch::scratch("gitwrite-link-names");
        init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        commit_paths(&top, &[], "seed").unwrap_or_else(|err| panic!("{err}"));
        let common = top.join(".git");
        for name in ["", "/abs", "a/../b"] {
            let refused = link_worktree(
                &batten_ambient::host::HostEnv::default(),
                &common,
                &top,
                name,
            )
            .err()
            .unwrap_or_else(|| panic!("must be refused"));
            assert!(
                refused.to_string().contains("not a relative name"),
                "{name:?}: {refused}"
            );
        }
        std::fs::create_dir_all(top.join(".claude").join("worktrees").join("dir"))
            .unwrap_or_else(|err| panic!("{err}"));
        std::fs::create_dir_all(common.join("worktrees").join("admin"))
            .unwrap_or_else(|err| panic!("{err}"));
        for name in ["dir", "admin"] {
            let refused = link_worktree(
                &batten_ambient::host::HostEnv::default(),
                &common,
                &top,
                name,
            )
            .err()
            .unwrap_or_else(|| panic!("must be refused"));
            assert!(refused.to_string().contains("exists"), "{name}: {refused}");
        }
    }

    /// Fails by: a well-formed name refused, a created worktree answered by any
    /// path but its own, or a removal answering any common dir or branch but
    /// the ones it created (CLOUD-2581).
    #[test]
    fn a_linked_worktree_round_trips_its_directory_common_dir_and_branch() {
        let top = crate::scratch::scratch("gitwrite-link-round-trip");
        init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        commit_paths(&top, &[], "seed").unwrap_or_else(|err| panic!("{err}"));
        let common = top.join(".git");
        let dir = link_worktree(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &top,
            "feat",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(dir, top.join(".claude").join("worktrees").join("feat"));
        assert!(dir.join(".git").is_file());
        let (answered, branch) = unlink_worktree(&dir).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(answered, crate::git::canonical(&common));
        assert_eq!(branch.as_deref(), Some("refs/heads/worktree-feat"));
        assert!(!dir.exists());
    }

    /// A seeded repository with one file, one executable and one symlink.
    /// Fails by: a lap that moved the branch leaving the checkout's index and
    /// files at the old commit, which `git pull --rebase` refuses (CLOUD-3013).
    #[test]
    fn a_moved_branch_leaves_the_checkout_at_its_ref() {
        let (top, first) = seeded("follow-branch");
        let common = top.join(".git");
        let lap = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &lap,
            &first,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(lap.join("plain"), "two\n").unwrap_or_else(|err| panic!("{err}"));
        commit_paths(&lap, &["plain".to_owned()], "two").unwrap_or_else(|err| panic!("{err}"));
        let second =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &lap)
                .unwrap_or_else(|err| panic!("{err}"));
        assert_ne!(first, second);
        // The branch moved under the checkout, as a lap's publish moves it.
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &top,
            "refs/heads/main",
            &second,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_ne!(
            crate::git::uncommitted(&batten_ambient::host::HostEnv::default().sealed(), &top).ok(),
            Some(0)
        );
        assert!(
            follow_branch(
                &batten_ambient::host::HostEnv::default(),
                &top,
                "main",
                &first,
                &second
            )
            .unwrap_or_else(|err| panic!("{err}"))
        );
        assert_eq!(
            crate::git::uncommitted(&batten_ambient::host::HostEnv::default().sealed(), &top).ok(),
            Some(0)
        );
        assert_eq!(
            crate::fsio::stream::source_text(top.join("plain"))
                .unwrap_or_else(|err| panic!("{err}")),
            "two\n"
        );
    }

    /// Fails by: a checkout moved to a commit that is not a fast-forward.
    #[test]
    fn a_checkout_follows_only_a_fast_forward() {
        let (top, first) = seeded("follow-branch-back");
        std::fs::write(top.join("plain"), "two\n").unwrap_or_else(|err| panic!("{err}"));
        commit_paths(&top, &["plain".to_owned()], "two").unwrap_or_else(|err| panic!("{err}"));
        let second =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .unwrap_or_else(|err| panic!("{err}"));
        assert!(
            !follow_branch(
                &batten_ambient::host::HostEnv::default(),
                &top,
                "main",
                &second,
                &first
            )
            .unwrap_or_else(|err| panic!("{err}"))
        );
        assert!(
            !follow_branch(
                &batten_ambient::host::HostEnv::default(),
                &top,
                "other",
                &first,
                &second
            )
            .unwrap_or_else(|err| panic!("{err}"))
        );
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .ok(),
            Some(second)
        );
    }

    /// Fails by: an uncommitted edit to a path the follow writes overwritten
    /// by it, while the lap ran and the agent kept working.
    #[test]
    fn a_checkout_edit_is_never_written_over_by_the_follow() {
        let (top, first) = seeded("follow-branch-dirty");
        let common = top.join(".git");
        let lap = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &lap,
            &first,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(lap.join("plain"), "two\n").unwrap_or_else(|err| panic!("{err}"));
        commit_paths(&lap, &["plain".to_owned()], "two").unwrap_or_else(|err| panic!("{err}"));
        let second =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &lap)
                .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "edited\n").unwrap_or_else(|err| panic!("{err}"));
        assert!(
            !follow_branch(
                &batten_ambient::host::HostEnv::default(),
                &top,
                "main",
                &first,
                &second
            )
            .unwrap_or_else(|err| panic!("{err}"))
        );
        assert_eq!(
            crate::fsio::stream::source_text(top.join("plain"))
                .unwrap_or_else(|err| panic!("{err}")),
            "edited\n"
        );
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .ok(),
            Some(first)
        );
    }

    /// Fails by: a lap worktree that cannot move a shared tracking ref, which
    /// stops its first lap at "Could not update reflog" (CLOUD-2971).
    #[test]
    fn a_lap_worktree_moves_a_tracking_ref() {
        let (top, first) = seeded("lap-tracking-ref");
        let common = top.join(".git");
        let lap = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &lap,
            &first,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        set_ref(
            &batten_ambient::host::HostEnv::default(),
            &lap,
            "refs/remotes/origin/main",
            &first,
        )
        .unwrap_or_else(|err| panic!("{err:#?}"));
        assert_eq!(
            crate::git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &top,
                "refs/remotes/origin/main"
            )
            .ok()
            .flatten(),
            Some(first)
        );
    }

    fn seeded(name: &str) -> (std::path::PathBuf, String) {
        let top = crate::scratch::scratch(name);
        init_on_main(&top).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("plain"), "one\n").unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("run"), "#!/bin/sh\n").unwrap_or_else(|err| panic!("{err}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(top.join("run"), std::fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|err| panic!("{err}"));
            std::os::unix::fs::symlink("plain", top.join("link"))
                .unwrap_or_else(|err| panic!("{err}"));
        }
        let paths = ["plain", "run", "link"].map(str::to_owned);
        commit_paths(&top, &paths, "seed").unwrap_or_else(|err| panic!("{err}"));
        let head =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .unwrap_or_else(|err| panic!("{err}"));
        (top, head)
    }

    /// Fails by: a branch made, a mode or symlink lost, or `HEAD` anything but
    /// the commit (CLOUD-2971).
    #[test]
    fn link_detached_checks_out_the_commit_with_modes_and_symlinks() {
        let (top, head) = seeded("gitwrite-link-detached");
        let common = top.join(".git");
        let dir = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &dir,
            &head,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            head
        );
        assert_eq!(
            crate::fsio::stream::source_text(common.join("worktrees/batten-lap-0/HEAD"))
                .unwrap_or_else(|err| panic!("{err}")),
            format!("{head}\n")
        );
        assert!(!common.join("refs/heads/worktree-batten-lap-0").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("run"))
                .unwrap_or_else(|err| panic!("{err}"))
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
            assert_eq!(
                std::fs::read_link(dir.join("link")).unwrap_or_else(|err| panic!("{err}")),
                std::path::PathBuf::from("plain")
            );
        }
        assert_eq!(
            crate::git::uncommitted(&batten_ambient::host::HostEnv::default().sealed(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            0
        );
    }

    /// Fails by: an unchanged file rewritten, or a changed one not (CLOUD-2971).
    #[test]
    fn move_detached_keeps_unchanged_mtimes() {
        let (top, first) = seeded("gitwrite-move-detached");
        let common = top.join(".git");
        let dir = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &dir,
            &first,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        // A FIXED PAST STAMP, NOT A PAUSE (CLOUD-2980). The assertion below can
        // only tell "kept" from "rewritten" if a rewrite could not land in the same
        // mtime tick as `before`. Dating `plain` to one second past the epoch
        // makes any rewrite stamp the present, with no sleep standing in for that.
        std::fs::File::options()
            .write(true)
            .open(dir.join("plain"))
            .and_then(|file| {
                file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            })
            .unwrap_or_else(|err| panic!("{err}"));
        let before = std::fs::metadata(dir.join("plain"))
            .and_then(|meta| meta.modified())
            .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(top.join("run"), "#!/bin/sh\nexit 0\n")
            .unwrap_or_else(|err| panic!("{err}"));
        let all = ["plain", "run", "link"].map(str::to_owned);
        commit_paths(&top, &all, "two").unwrap_or_else(|err| panic!("{err}"));
        let second =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .unwrap_or_else(|err| panic!("{err}"));
        move_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            "batten-lap-0",
            &second,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            second
        );
        let after = std::fs::metadata(dir.join("plain"))
            .and_then(|meta| meta.modified())
            .unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(before, after);
        assert_eq!(
            crate::fsio::stream::source_text(dir.join("run")).unwrap_or_else(|err| panic!("{err}")),
            "#!/bin/sh\nexit 0\n"
        );
    }

    /// Fails by: a removal that needs the `.git` file a kill left unwritten
    /// (CLOUD-2971).
    #[test]
    fn remove_worktree_tolerates_a_missing_git_file() {
        let (top, head) = seeded("gitwrite-remove-worktree");
        let common = top.join(".git");
        let dir = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &dir,
            &head,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        std::fs::remove_file(dir.join(".git")).unwrap_or_else(|err| panic!("{err}"));
        let env = batten_ambient::host::HostEnv::default();
        remove_worktree(&env, &common, "batten-lap-0", &dir).unwrap_or_else(|err| panic!("{err}"));
        assert!(!dir.exists());
        assert!(!common.join("worktrees/batten-lap-0").exists());
        remove_worktree(&env, &common, "batten-lap-0", &dir).unwrap_or_else(|err| panic!("{err}"));
    }

    /// Fails by: a live, a locked or another checkout's entry pruned, or this
    /// checkout's dead one kept (CLOUD-2971).
    #[test]
    fn prune_worktrees_removes_only_this_checkouts_dead_entry_and_keeps_a_locked_one() {
        let (top, head) = seeded("gitwrite-prune-worktrees");
        let common = top.join(".git");
        let ours = top.with_extension("ours");
        let other = top.with_extension("other");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &ours,
            &head,
            "batten-lap-a",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &other,
            &head,
            "batten-lap-b",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        assert!(!prune_worktrees(&common, "batten-lap-a").unwrap_or_else(|err| panic!("{err}")));
        std::fs::remove_dir_all(&ours).unwrap_or_else(|err| panic!("{err}"));
        std::fs::remove_dir_all(&other).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(common.join("worktrees/batten-lap-a/locked"), "")
            .unwrap_or_else(|err| panic!("{err}"));
        assert!(!prune_worktrees(&common, "batten-lap-a").unwrap_or_else(|err| panic!("{err}")));
        std::fs::remove_file(common.join("worktrees/batten-lap-a/locked"))
            .unwrap_or_else(|err| panic!("{err}"));
        assert!(prune_worktrees(&common, "batten-lap-a").unwrap_or_else(|err| panic!("{err}")));
        assert!(!common.join("worktrees/batten-lap-a").exists());
        assert!(common.join("worktrees/batten-lap-b").exists());
    }

    /// Fails by: the replay moving any branch, or not moving the worktree's
    /// detached `HEAD` onto the base (CLOUD-2971).
    #[test]
    fn replay_detached_moves_no_branch_ref() {
        let (top, base) = seeded("gitwrite-replay-detached");
        let common = top.join(".git");
        let config = crate::fsio::stream::source_text(common.join("config")).unwrap_or_default();
        std::fs::write(
            common.join("config"),
            format!("{config}[user]\n\tname = t\n\temail = t@localhost\n"),
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let seed = ["plain", "run", "link"].map(str::to_owned);
        // The trunk moves on from the base in a side worktree.
        let trunk = top.with_extension("trunk");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &trunk,
            &base,
            "trunk",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(trunk.join("other"), "o\n").unwrap_or_else(|err| panic!("{err}"));
        let mut with_other = seed.to_vec();
        with_other.push("other".to_owned());
        commit_paths(&trunk, &with_other, "trunk").unwrap_or_else(|err| panic!("{err}"));
        let moved =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &trunk)
                .unwrap_or_else(|err| panic!("{err}"));
        // The branch adds a feature on the base.
        std::fs::write(top.join("feature"), "f\n").unwrap_or_else(|err| panic!("{err}"));
        let mut with_feature = seed.to_vec();
        with_feature.push("feature".to_owned());
        commit_paths(&top, &with_feature, "feature").unwrap_or_else(|err| panic!("{err}"));
        let tip =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .unwrap_or_else(|err| panic!("{err}"));
        let branch_ref = crate::fsio::stream::source_text(common.join("refs/heads/main"))
            .unwrap_or_else(|err| panic!("{err}"));
        let dir = top.with_extension("lap");
        link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &dir,
            &tip,
            "batten-lap-0",
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let answer = replay_detached(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            &tip,
            &base,
            &moved,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        let Rebase::Replayed { head, commits } = answer else {
            panic!("expected a replay, got {answer:?}");
        };
        assert_eq!(commits, 1);
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &dir)
                .unwrap_or_else(|err| panic!("{err}")),
            head
        );
        assert!(dir.join("other").is_file() && dir.join("feature").is_file());
        assert_eq!(
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .unwrap_or_else(|err| panic!("{err}")),
            tip
        );
        assert_eq!(
            crate::fsio::stream::source_text(common.join("refs/heads/main"))
                .unwrap_or_else(|err| panic!("{err}")),
            branch_ref
        );
    }
}

/// The replay's whole proposal path — [`diff3`], then [`crate::propose`]'s
/// shapes — moved here with `diff3` from `batten-base`'s `propose` (CLOUD-2789),
/// which can no longer reach it.
#[cfg(test)]
#[allow(clippy::expect_used)]
mod proposal_tests {
    use crate::propose::{Proposal, Shape};

    /// The replay's own path: `diff3`, then the shapes.
    fn propose(ancestor: &[u8], ours: &[u8], theirs: &[u8]) -> Option<Proposal> {
        crate::propose::propose(&super::diff3(ancestor, ours, theirs)?)
    }

    fn text(proposal: &Proposal) -> &str {
        std::str::from_utf8(&proposal.bytes).expect("utf-8")
    }

    #[test]
    fn a_list_both_sides_grew_keeps_trunks_order_and_appends_the_branchs_addition() {
        let base = b"GATES = \"b,a,c\"\n";
        let ours = b"GATES = \"b,a,c,trunk\"\n";
        let theirs = b"GATES = \"b,a,branch,c\"\n";
        let proposal = propose(base, ours, theirs).expect("a list-union region");
        assert_eq!(text(&proposal), "GATES = \"b,a,c,trunk,branch\"\n");
        assert_eq!(proposal.shapes, vec![Shape::ListUnion]);
    }

    #[test]
    fn a_branch_removal_from_the_list_is_kept() {
        let base = b"GATES = \"a,old,c\"\n";
        let ours = b"GATES = \"a,old,c,trunk\"\n";
        let theirs = b"GATES = \"a,c\"\n";
        let proposal = propose(base, ours, theirs).expect("a list-union region");
        assert_eq!(text(&proposal), "GATES = \"a,c,trunk\"\n");
    }

    #[test]
    fn a_json_allow_list_both_sides_grew_is_unioned() {
        let base = b"[\n  \"a\",\n  \"z\"\n]\n";
        let ours = b"[\n  \"a\",\n  \"trunk\",\n  \"z\"\n]\n";
        let theirs = b"[\n  \"a\",\n  \"branch\",\n  \"z\"\n]\n";
        let proposal = propose(base, ours, theirs).expect("a json-array-union region");
        assert_eq!(
            text(&proposal),
            "[\n  \"a\",\n  \"trunk\",\n  \"branch\",\n  \"z\"\n]\n"
        );
        assert_eq!(proposal.shapes, vec![Shape::JsonArrayUnion]);
    }

    #[test]
    fn a_comment_both_sides_reworded_takes_trunks_text() {
        let base = b"# old\nx = 1\n";
        let ours = b"# trunk wording\nx = 1\n";
        let theirs = b"# branch wording\nx = 1\n";
        let proposal = propose(base, ours, theirs).expect("a comment-only region");
        assert_eq!(text(&proposal), "# trunk wording\nx = 1\n");
        assert_eq!(proposal.shapes, vec![Shape::CommentOnly]);
    }

    /// ALL OR NOTHING: a code change both sides made matches no shape, so the
    /// path gets no candidate at all — even though another region would.
    #[test]
    fn one_unshaped_region_withholds_the_whole_candidate() {
        let base = b"# old\nx = 1\n\n\n\ny = 1\n";
        let ours = b"# trunk\nx = 1\n\n\n\ny = 2\n";
        let theirs = b"# branch\nx = 1\n\n\n\ny = 3\n";
        assert_eq!(propose(base, ours, theirs), None);
    }

    #[test]
    fn a_clean_merge_is_not_a_proposal() {
        assert_eq!(propose(b"a\n", b"a\nb\n", b"a\n"), None);
    }
}
