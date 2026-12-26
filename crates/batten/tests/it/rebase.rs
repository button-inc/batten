//! Replaying a branch onto a moved base, over the real engine (CLOUD-1274's
//! successor campaign, stage D3).
//!
//! # The case that has to exist, and why the clean one alone proves nothing
//!
//! `mem:workflow/landing-loop` gives the landing loop exactly one human stop:
//! *"the only stop is a rebase that conflicts."* `gix-merge` will happily resolve
//! a conflict with a strategy and report success, so a suite that exercises only
//! the clean replay passes **over an auto-resolving implementation** — which is
//! the one behaviour the design forbids. [`a_conflicting_replay_refuses`] is
//! therefore the load-bearing case here and the clean one is its control.
//!
//! **What that case does NOT discriminate, said plainly rather than left to be
//! assumed:** it separates *refusing* from *resolving*, and it does not separate
//! `TreatAsUnresolved::forced_resolution` from the laxer `git()` — a two-sided
//! edit of one line is unresolved under either. Catching a downgrade between
//! those two needs a fixture where a resolution STRATEGY is what settles it, and
//! the landed options configure no strategy, so there is nothing here to build
//! one from yet. The strict reading is still what the code asks for; this suite
//! is simply not the sensor on that half.
//!
//! # No `git` binary anywhere in this file
//!
//! The fixtures are built with `gix` and with `gitwrite`'s own writes, so what
//! these cases drive is the engine rather than a shell-out that happens to agree
//! with it. That is not tidiness: `git.rs`'s `no_second_git_invoker_exists` is
//! the property this whole campaign exists to keep, and a suite that reaches for
//! `git` to build its own fixtures is asserting nothing about a `git`-free
//! engine.
//!
//! # The declared mutation, and why the row is in THIS file
//!
//! `test name undefined` reads the declared file's own lines for a row beginning
//! `#MUTANT <slug>|`, and its `line_sources` covers `crates/batten/tests/**` and
//! not `crates/batten/src/**` — so the row lives here even though the expression
//! it applies belongs to `gitwrite::next_offer`. A block comment because the
//! match is on a line PREFIX and Rust has no line comment starting with `#`.
//!
//! It collapses the per-path QUEUE back to a set by never recording a spend, so
//! every conflict of a path is offered that path's FIRST entry — which is the
//! behaviour CLOUD-1670 replaced, exactly.
//!
//! **It reddens both of the same-path cases, and that is stated rather than
//! glossed.** The declaration names the chain case, because the content
//! assertion there is what says the entries were spent in order; the twin turns
//! red too, since a reused entry resolves the second merge it is supposed to
//! refuse. Both hinge on the one counter, so no mutation separates them — the
//! PAIR discriminates the fix, and this mutation discriminates the counter.

//! # What a row declared here does and does not buy (CLOUD-1486)
//!
//! The section above says why a `gitwrite` mutation is DECLARED here. What it
//! does not say is that such a row is **inert under the sweep**, and a reader who
//! assumes otherwise is reading coverage that nothing runs.
//!
//! `mutate::apply` seds `row.source`, which `mutate::resolve` sets to the file
//! that DECLARED the row — so a row here rewrites this file, not the engine. And
//! it never gets that far: `mutate::sources_for` resolves a gate name only to
//! `mise-tasks/<name>.sh`, `policy/<name>.rego`, `crates/batten/src/<module>.rs`
//! behind the `engine-` prefix, or a preset directory. No gate name resolves to a
//! test file.
//!
//! **Both placements are refused by something, which is why this one is chosen.**
//! Declared in `crates/batten-core/src/gitwrite.rs` the sed would be right and
//! `obligations-bound` could not see it — `test name undefined`'s `line_sources`
//! do not cover `crates/batten/src/**` — so the promise would read as unbound and
//! deny. Declared here the promise binds and the sweep does not exercise it. The
//! contradiction belongs to those two gates and is measured on CLOUD-1369.
//!
//! So each kill below was demonstrated BY HAND at implementation — the expression
//! applied to the engine file, the named case observed red, the file restored.
//! Nothing in CI re-derives that, and this paragraph is the only record of it.

#![cfg(unix)]

use crate::common;

use std::path::{Path, PathBuf};

use batten::gitwrite::{self, Rebase};

use common::scratch;

/// A commit's ingredients: the files its tree carries, flat.
type Files<'a> = &'a [(&'a str, &'a str)];

/// Initialise a repository with a worktree and a configured committer.
fn init(name: &str) -> (PathBuf, gix::Repository) {
    let dir = scratch(name);
    let repo = gix::init(&dir).expect("init");
    // A commit needs an identity, and the ambient one is not this test's to
    // depend on — a container with no `user.email` would otherwise fail here for
    // a reason that has nothing to do with the replay.
    let mut config =
        batten::fsio::stream::source_text(dir.join(".git/config")).expect("read config");
    config.push_str("[user]\n\tname = Fixture\n\temail = fixture@example.invalid\n");
    std::fs::write(dir.join(".git/config"), config).expect("write config");
    let repo = gix::open(repo.path()).expect("reopen");
    (dir, repo)
}

/// Write a flat tree and a commit on top of `parents`, returning the commit id.
fn commit(repo: &gix::Repository, parents: &[gix::ObjectId], files: Files<'_>) -> gix::ObjectId {
    let who = gix::actor::Signature {
        name: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        // A FIXED instant, so two fixture commits built in the same second are
        // still distinguishable only by their content — which is what makes an
        // assertion about a minted sha an assertion about the replay.
        time: gix::date::Time::new(1_700_000_000, 0),
    };
    commit_by(repo, parents, files, &who)
}

/// [`commit`] with the signature supplied, for a case whose subject is the
/// signature rather than the tree.
fn commit_by(
    repo: &gix::Repository,
    parents: &[gix::ObjectId],
    files: Files<'_>,
    who: &gix::actor::Signature,
) -> gix::ObjectId {
    let mut entries: Vec<gix::objs::tree::Entry> = files
        .iter()
        .map(|(name, body)| gix::objs::tree::Entry {
            mode: gix::objs::tree::EntryKind::Blob.into(),
            filename: (*name).into(),
            oid: repo.write_blob(body.as_bytes()).expect("blob").detach(),
        })
        .collect();
    // Git's tree format REQUIRES sorted entries, and an unsorted one still hashes
    // and still writes — so the fixture would be subtly invalid rather than
    // rejected.
    entries.sort_by(|left, right| left.filename.cmp(&right.filename));
    let tree = repo
        .write_object(&gix::objs::Tree { entries })
        .expect("tree")
        .detach();
    let who = who.clone();
    repo.write_object(&gix::objs::Commit {
        tree,
        parents: parents.iter().copied().collect(),
        author: who.clone(),
        committer: who,
        encoding: None,
        message: "fixture\n".into(),
        extra_headers: Vec::new(),
    })
    .expect("commit")
    .detach()
}

/// Put `files` on disk, so the fixture looks like a checked-out clone.
fn materialise(dir: &Path, files: Files<'_>) {
    for (name, body) in files {
        std::fs::write(dir.join(name), body).expect("write worktree file");
    }
}

fn point(dir: &Path, reference: &str, id: gix::ObjectId) {
    gitwrite::set_ref(
        &batten_ambient::host::current().unwrap_or_default(),
        dir,
        reference,
        &id.to_hex().to_string(),
    )
    .expect("set ref");
}

/// A branch replayed onto a base that moved underneath it lands every commit,
/// and the result carries BOTH sides' files.
#[test]
fn a_clean_replay_lands_every_commit() {
    let (dir, repo) = init("rebase-clean");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    let trunk: Files<'_> = &[("shared.txt", "base\n"), ("from-main.txt", "trunk\n")];
    let moved = commit(&repo, &[base], trunk);

    let side: Files<'_> = &[("shared.txt", "base\n"), ("from-branch.txt", "work\n")];
    let tip = commit(&repo, &[base], side);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("expected a clean replay, got {outcome:?}");
    };
    assert_eq!(commits, 1, "one commit was in the range");
    assert_ne!(
        head,
        tip.to_hex().to_string(),
        "a replay mints a new sha, or it did not replay"
    );

    // The REF moved, not just the return value: a function that reports a head it
    // did not write is the failure this asserts against.
    let landed = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert_eq!(landed.to_hex().to_string(), head);

    // The new commit descends from the moved base and carries both sides.
    let replayed = repo.find_commit(landed).expect("find replayed");
    assert_eq!(
        replayed
            .parent_ids()
            .map(gix::Id::detach)
            .collect::<Vec<_>>(),
        vec![moved],
        "the replayed commit sits on the moved base"
    );
    let names = tree_names(&repo, landed);
    assert!(
        names.contains(&"from-main.txt".to_owned())
            && names.contains(&"from-branch.txt".to_owned()),
        "the merged tree carries both sides, got {names:?}"
    );

    // And the WORKTREE carries the path the base introduced, which is the half a
    // tree-only assertion never reaches.
    assert!(
        dir.join("from-main.txt").is_file(),
        "the worktree was not updated"
    );
}

/// A replayed commit's committer is stamped in UTC, and its AUTHOR is not
/// (CLOUD-1486).
///
/// **The unit arm carries the weight and the end-to-end arm is its control**,
/// because the environment cannot create the failing condition here. A replay
/// resolves its committer from the repository, gix fills that signature's time
/// through `now_local_or_utc()`, and steering that needs `TZ` in the process
/// environment — `std::env::set_var`, `unsafe`, forbidden workspace-wide. So the
/// decision is fed a `+0530` signature directly, which is `rules/rust.md`'s named
/// route for exactly this shape.
///
/// **The author assertion is the anti-vacuity mirror.** `offset == 0` on the
/// committer would pass over an implementation that zeroed every offset in the
/// commit, and it would pass over one that did nothing at all on a host already in
/// UTC. The fixture's author carries `+0530` and must still carry it afterwards,
/// so the case separates *pinning the committer* from *flattening the object*
/// without depending on the runner's zone.
///
/// **What it does not assert:** that the instant is gix's own. Nothing here can
/// see what `repo.committer()` resolved, so the seconds-preserving half is the
/// unit arm's alone.
#[test]
fn a_replayed_committer_is_stamped_in_utc() {
    // Kolkata: a half-hour offset, so a sign-only or hours-only bug reads as a
    // failure rather than passing by arithmetic accident.
    const KOLKATA: i32 = 19_800;

    let who = gix::actor::Signature {
        name: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        time: gix::date::Time::new(1_700_000_000, KOLKATA),
    };

    let stamped = gitwrite::stamped_in_utc(&who);
    assert_eq!(stamped.time.offset, 0, "the committer is pinned to UTC");
    assert_eq!(
        stamped.time.seconds, who.time.seconds,
        "the instant is the caller's; only the offset is this function's business"
    );
    assert_eq!(
        (stamped.name, stamped.email),
        (who.name.clone(), who.email.clone()),
        "the identity is the repository's and is not rewritten"
    );

    // And the same property over the real replay, with an author the fixture — not
    // the host — gives a non-zero offset.
    let (dir, repo) = init("rebase-utc");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);
    let trunk: Files<'_> = &[("shared.txt", "base\n"), ("from-main.txt", "trunk\n")];
    let moved = commit(&repo, &[base], trunk);

    let side: Files<'_> = &[("shared.txt", "base\n"), ("from-branch.txt", "work\n")];
    let tip = commit_by(&repo, &[base], side, &who);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    let Rebase::Replayed { head, .. } = outcome else {
        panic!("expected a clean replay, got {outcome:?}");
    };
    let landed = repo
        .rev_parse_single(head.as_str())
        .expect("resolve replayed head")
        .detach();
    let object = repo.find_object(landed).expect("find replayed");
    let raw = String::from_utf8(object.data.clone()).expect("the fixture's commit is utf-8");

    // ON THE SERIALISED BYTES, not on a decoded signature: the id is a hash of
    // exactly these bytes, so the header is where byte-stability lives.
    assert_eq!(
        offset_in(&raw, "committer "),
        "+0000",
        "every replayed commit's committer is UTC"
    );
    assert_eq!(
        offset_in(&raw, "author "),
        "+0530",
        "the author is inherited whole, so this is a pin and not a flattening"
    );
}

/// The `+hhmm` a commit header carries for `field`.
///
/// Git's signature line ends `<seconds> <+hhmm>`, so the last whitespace-separated
/// token is the whole of what this asks about. Read off the raw header rather than
/// a decoded struct, because `SignatureRef::time` is a raw field here and the
/// header is what the object's id is computed over.
fn offset_in(raw: &str, field: &str) -> String {
    raw.lines()
        .find(|line| line.starts_with(field))
        .unwrap_or_else(|| panic!("the commit carries a `{field}` header"))
        .split_whitespace()
        .next_back()
        .expect("an offset token")
        .to_owned()
}

/// The conflict stop names every conflicted path and the route out (CLOUD-1537).
///
/// **Over the extracted renderer, because the verb cannot be reached from a
/// fixture.** `batten land replay` fetches the base reference before it can
/// conflict, and the fetch path speaks the wire protocol — a local repository
/// named as a `file://` remote is refused, measured here. So the binary route
/// cannot produce this text in a suite at all, and `land_conflict_stop` is the
/// decision extracted to where a case can reach it, exactly as `rules/rust.md`
/// prescribes where the environment cannot create the condition.
///
/// **Two paths, not one**, because the defect this replaces printed a count and
/// the FIRST path only — so a single-path fixture would pass over the old
/// behaviour and discriminate nothing.
///
/// **What it does not assert:** that `run_land_replay` actually writes these
/// lines. That wiring is one `writeln!` per returned line and is not reachable
/// from here for the reason above; a change that dropped the call would pass this
/// case.
#[test]
fn the_conflict_stop_names_every_path_and_the_route_out() {
    let paths = vec![String::from("beta.txt"), String::from("alpha.txt")];
    let said = batten::land_conflict_stop("work", "refs/heads/main", "abc1234", &paths);
    let whole = said.render_finding(batten::refusal::Arm::Full);
    // ONE CLASSED LINE (CLOUD-2078), with no rule label behind it.
    assert!(
        whole.contains("batten deny commit port blocked at ") && !whole.contains("rule '"),
        "{whole}"
    );

    assert!(
        whole.contains("alpha.txt") && whole.contains("beta.txt"),
        "every conflicted path is named, not a count and the first\n{whole}"
    );
    assert!(
        whole.contains("--resolve"),
        "the stop names the route out of it\n{whole}"
    );
    assert!(
        whole.contains("batten land replay refs/heads/main --resolve"),
        "the route is a command a reader can run, with the base already in it\n{whole}"
    );
    assert!(
        whole.contains("<path>=<file>"),
        "the repeatable form is named, or a path conflicting twice is a dead end\n{whole}"
    );

    // SORTED, so the text is comparable between runs. The fixture hands them in
    // reverse on purpose: an implementation that echoed the merge's own order
    // would pass every assertion above and fail this one.
    assert!(
        whole.find("alpha.txt") < whole.find("beta.txt"),
        "the paths are sorted, not echoed in the order the merge produced\n{whole}"
    );

    // ANTI-VACUITY: a conflict with no paths still says what happened, and names
    // no route it cannot spell.
    let empty = batten::land_conflict_stop("work", "refs/heads/main", "abc1234", &[])
        .render_finding(batten::refusal::Arm::Full);
    assert!(
        empty.contains("0 path(s)") && !empty.contains("--resolve"),
        "a pathless conflict names no route\n{empty}"
    );
}

/// **The case the design exists for.** Two sides edit one path, and the replay
/// REFUSES rather than resolving. Nothing moves.
#[test]
fn a_conflicting_replay_refuses() {
    let (dir, repo) = init("rebase-conflict");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    let trunk: Files<'_> = &[("shared.txt", "the trunk's line\n")];
    let moved = commit(&repo, &[base], trunk);

    let side: Files<'_> = &[("shared.txt", "the branch's line\n")];
    let tip = commit(&repo, &[base], side);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    let Rebase::Conflicted { commit, paths } = outcome else {
        panic!("a conflicting replay must refuse, got {outcome:?}");
    };
    assert_eq!(
        commit,
        tip.to_hex().to_string(),
        "the refusal names the ORIGINAL commit that would not replay"
    );
    assert_eq!(
        paths,
        vec!["shared.txt".to_owned()],
        "the refusal points at the path, and carries no content"
    );

    // NOTHING MOVED. A refusal that left a half-rebased branch would be worse
    // than one that resolved, because the next lap would start from it.
    let still = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert_eq!(still, tip, "the branch is untouched after a refusal");
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("shared.txt")).expect("read worktree"),
        "the branch's line\n",
        "the worktree is untouched after a refusal, and carries no conflict markers"
    );
}

/// **A commit whose change is ALREADY ON THE BASE is dropped, not replayed**
/// (CLOUD-1586).
///
/// This is `git rebase`'s own behaviour — it builds its list through
/// `git cherry`, which compares patch identities and omits what the upstream
/// already carries — and the port did not carry it. The consequence was not a
/// slow path but a PERMANENT one: the commit is not reachable from the base, so
/// it stays in the range, gets three-way merged against a base that already
/// contains its change, and conflicts. Every later lap re-derives the same range
/// and conflicts identically, so the loop can never make progress.
///
/// Measured on #848: `3f308039` and `main`'s `a7935a7b` share patch identity
/// `f185159e…`, and the lap stopped on it every time. Resolving it needed a hand
/// rebase, which `patch run loose` denies — so this engine gap presented
/// as a policy deadlock and cost a human override to get past.
///
/// # The fixture is shaped by what makes the bug visible
///
/// The two commits must share a patch identity while being different objects, so
/// they make the same single-file change from DIFFERENT parents — the fixture's
/// committer and instant are fixed, so same-parent-same-tree would collide into
/// one object and prove nothing.
///
/// And the trunk MOVES ON past its copy, which is the half that makes this
/// conflict at all. While the trunk's post-state still equals the branch
/// commit's, the three-way merge resolves cleanly and nothing is refused; it is
/// the later trunk commit that makes the two sides disagree about `shared.txt`.
/// That also rules out the cheaper predicate: comparing final trees reads this
/// as unrelated work, because by now they genuinely differ. Only the CHANGE is
/// the same.
#[test]
fn a_commit_whose_change_is_already_on_the_base_is_dropped_rather_than_conflicting() {
    let (dir, repo) = init("rebase-already-upstream");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    // An unrelated trunk commit, present only so the ported copy below has a
    // different parent from the branch's and therefore a different sha.
    let widened: Files<'_> = &[("shared.txt", "base\n"), ("unrelated.txt", "trunk\n")];
    let widen = commit(&repo, &[base], widened);

    // The trunk's copy of the change, and then the trunk moving past it.
    let ported_files: Files<'_> = &[("shared.txt", "changed\n"), ("unrelated.txt", "trunk\n")];
    let ported = commit(&repo, &[widen], ported_files);
    let later: Files<'_> = &[
        ("shared.txt", "changed\nand then more\n"),
        ("unrelated.txt", "trunk\n"),
    ];
    let moved = commit(&repo, &[ported], later);

    // The branch makes the IDENTICAL change to `shared.txt`, from the same base.
    let mine: Files<'_> = &[("shared.txt", "changed\n")];
    let tip = commit(&repo, &[base], mine);
    assert_ne!(tip, ported, "the fixture needs two distinct commits");

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, mine);

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("an already-upstream commit must be dropped, got {outcome:?}");
    };
    assert_eq!(
        commits, 0,
        "the one commit in the range was already on the base, so nothing replayed"
    );
    assert_eq!(
        head,
        moved.to_hex().to_string(),
        "with every commit dropped the branch IS the base"
    );

    // The trunk's own later work survives: a drop must not take the base's
    // content with it.
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("shared.txt")).expect("read worktree"),
        "changed\nand then more\n",
        "the worktree carries the base's content, not the dropped commit's"
    );
}

/// **The loop's one human stop, given a route to take it** (CLOUD-1586).
///
/// The caller edits the conflicting path in the worktree and names it; the
/// replay uses those bytes for that path and carries on. Nothing is persisted
/// and no half-replayed branch is left behind, so the module header's "nothing
/// moves on a conflict" survives — a run that resolves either completes or
/// refuses, exactly as before.
#[test]
fn a_named_path_takes_its_resolution_from_the_worktree() {
    let (dir, repo) = init("rebase-resolve");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    let trunk: Files<'_> = &[("shared.txt", "the trunk's line\n")];
    let moved = commit(&repo, &[base], trunk);

    let side: Files<'_> = &[("shared.txt", "the branch's line\n")];
    let tip = commit(&repo, &[base], side);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);

    // The human's work: a merge of both sides, written where they did it.
    materialise(&dir, &[("shared.txt", "both lines, reconciled\n")]);

    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &["shared.txt".to_owned()],
    )
    .expect("rebase resolving");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("a named resolution must let the replay finish, got {outcome:?}");
    };
    assert_eq!(
        commits, 1,
        "the conflicting commit was replayed, not dropped"
    );

    let landed = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert_eq!(landed.to_hex().to_string(), head);
    assert_eq!(
        repo.find_commit(landed)
            .expect("find replayed")
            .parent_ids()
            .map(gix::Id::detach)
            .collect::<Vec<_>>(),
        vec![moved],
        "the replayed commit sits on the trunk"
    );

    // THE RESOLUTION IS WHAT LANDED, not either side. A test asserting only that
    // the replay finished would pass over an engine that picked `ours`.
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("shared.txt")).expect("read worktree"),
        "both lines, reconciled\n",
        "the caller's bytes are the ones that landed"
    );
}

/// **A CHAIN resolves: two commits conflicting at two different paths.**
///
/// The case that drove the rule from "spend the offer at the first conflicting
/// commit" to "spend each PATH once". The first spelling enforced the same
/// no-reuse property and made this unresolvable: nothing moves on a conflict, so
/// every run resolved the first commit, refused at the second, moved nothing,
/// and the next run re-derived the identical range — the permanent-stop shape
/// [`a_commit_whose_change_is_already_on_the_base_is_dropped_rather_than_conflicting`]
/// exists to remove, reintroduced by its own remedy. Measured on #848, where a
/// real branch conflicted at `fetch.rs` on one commit and `egress-fencing.rego`
/// on another.
#[test]
fn a_chain_of_conflicts_at_different_paths_resolves_in_one_run() {
    let (dir, repo) = init("rebase-resolve-chain");
    let root: Files<'_> = &[("first.txt", "base\n"), ("second.txt", "base\n")];
    let base = commit(&repo, &[], root);

    // The trunk edits BOTH paths, so each branch commit below meets a changed side.
    let trunk: Files<'_> = &[("first.txt", "trunk\n"), ("second.txt", "trunk\n")];
    let moved = commit(&repo, &[base], trunk);

    // Two branch commits, each conflicting at a DIFFERENT path.
    let one: Files<'_> = &[("first.txt", "branch\n"), ("second.txt", "base\n")];
    let first = commit(&repo, &[base], one);
    let two: Files<'_> = &[("first.txt", "branch\n"), ("second.txt", "branch\n")];
    let tip = commit(&repo, &[first], two);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(
        &dir,
        &[
            ("first.txt", "first reconciled\n"),
            ("second.txt", "second reconciled\n"),
        ],
    );

    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &["first.txt".to_owned(), "second.txt".to_owned()],
    )
    .expect("rebase resolving");
    let Rebase::Replayed { commits, .. } = outcome else {
        panic!("a chain at two paths must resolve in one run, got {outcome:?}");
    };
    assert_eq!(commits, 2, "both commits replayed");

    // Each path kept ITS OWN resolution — a run that reused one set of bytes for
    // both merges would still land two files, so the content is the assertion.
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("first.txt")).expect("read first"),
        "first reconciled\n"
    );
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("second.txt")).expect("read second"),
        "second reconciled\n"
    );
}

/// **A CHAIN AT ONE PATH resolves, one authored entry per merge (CLOUD-1670).**
///
/// The case above drove the rule from "spend the offer at the first conflicting
/// commit" to "spend each PATH once", and per-path was a permanent stop of its
/// own for a path that conflicts TWICE. Measured on #848: one declared config
/// document conflicted at four commits, because four of them edit a single line
/// the base branch had also moved, and a second document conflicted at four
/// more. Every run resolved the first and refused at the second, moved nothing,
/// and the next run re-derived the identical range — the same shape, arrived at
/// through the path rather than through the offer. Naming the path four times
/// did not help, because the offer was a SET of paths.
///
/// The documents go unnamed for rule 1's reason rather than for brevity: they
/// are a consumer's own config and this file sits in `crates/batten`, where a
/// grep for a specific consumer's names must return zero hits.
///
/// So an entry may name a SOURCE, and entries naming one path are spent in the
/// order given. The no-reuse property is unchanged: each merge gets bytes
/// somebody wrote for it, and what changed is that a second version is now
/// writable at all.
#[test]
fn a_chain_of_conflicts_at_the_same_path_resolves_with_one_entry_each() {
    let (dir, repo) = init("rebase-resolve-same-path");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    let trunk: Files<'_> = &[("shared.txt", "trunk\n")];
    let moved = commit(&repo, &[base], trunk);

    // TWO branch commits editing THE SAME path, so each meets the moved trunk.
    let one: Files<'_> = &[("shared.txt", "branch one\n")];
    let first = commit(&repo, &[base], one);
    let two: Files<'_> = &[("shared.txt", "branch two\n")];
    let tip = commit(&repo, &[first], two);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    // One file per merge, which is the whole of what the row adds. `shared.txt`
    // itself is deliberately NOT the content of either: a run that fell back to
    // reading the path would land these bytes and pass for the wrong reason.
    materialise(
        &dir,
        &[
            ("shared.txt", "never read\n"),
            ("first.merged", "first merge\n"),
            ("second.merged", "second merge\n"),
        ],
    );

    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[
            "shared.txt=first.merged".to_owned(),
            "shared.txt=second.merged".to_owned(),
        ],
    )
    .expect("rebase resolving");
    let Rebase::Replayed { commits, .. } = outcome else {
        panic!("a chain at one path must resolve in one run, got {outcome:?}");
    };
    assert_eq!(commits, 2, "both commits replayed");

    // THE ORDER IS THE ASSERTION. The second entry is spent on the second
    // merge, so the tip carries it — a run that spent the first entry twice, or
    // spent them in the other order, lands `first merge` here.
    assert_eq!(
        batten::fsio::stream::source_text(dir.join("shared.txt")).expect("read shared"),
        "second merge\n"
    );
}

/// **AND ONE ENTRY FOR TWO CONFLICTS STILL REFUSES**, which is what says the
/// no-reuse rule survived the change rather than being widened out of it.
///
/// This is the case the per-occurrence spend must NOT pass. If a spent entry
/// were reused, the second merge would silently take bytes written for the
/// first — a resolution for a merge nobody looked at, which is the property the
/// whole mechanism exists to hold.
#[test]
fn one_entry_does_not_resolve_a_second_conflict_at_the_same_path() {
    let (dir, repo) = init("rebase-resolve-same-path-once");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);
    let moved = commit(&repo, &[base], &[("shared.txt", "trunk\n")]);
    let first = commit(&repo, &[base], &[("shared.txt", "branch one\n")]);
    let tip = commit(&repo, &[first], &[("shared.txt", "branch two\n")]);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, &[("shared.txt", "only answer\n")]);

    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &["shared.txt".to_owned()],
    )
    .expect("rebase resolving");
    let Rebase::Conflicted { paths, .. } = outcome else {
        panic!("one entry cannot answer two merges, got {outcome:?}");
    };
    assert_eq!(
        paths,
        vec!["shared.txt".to_owned()],
        "the second merge is refused, and it names the path it wants an answer for"
    );
}

/// **A conflict at a path the caller did not name still refuses.**
///
/// The vacuity twin, and the one that matters: resolving SOME paths would write
/// a tree carrying the engine's own pick for the rest, which is the
/// auto-resolution the module refuses — reached by omission rather than by a
/// flag, so nothing in the call site would look wrong.
#[test]
fn an_unnamed_conflicting_path_still_refuses_the_whole_replay() {
    let (dir, repo) = init("rebase-resolve-partial");
    let root: Files<'_> = &[("named.txt", "base\n"), ("unnamed.txt", "base\n")];
    let base = commit(&repo, &[], root);

    let trunk: Files<'_> = &[("named.txt", "trunk\n"), ("unnamed.txt", "trunk\n")];
    let moved = commit(&repo, &[base], trunk);

    let side: Files<'_> = &[("named.txt", "branch\n"), ("unnamed.txt", "branch\n")];
    let tip = commit(&repo, &[base], side);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(
        &dir,
        &[("named.txt", "reconciled\n"), ("unnamed.txt", "branch\n")],
    );

    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &["named.txt".to_owned()],
    )
    .expect("rebase resolving");
    let Rebase::Conflicted { paths, .. } = outcome else {
        panic!("a partial resolution must still refuse, got {outcome:?}");
    };
    assert_eq!(
        paths,
        vec!["named.txt".to_owned(), "unnamed.txt".to_owned()],
        "the refusal names every conflicting path, including the resolved one"
    );

    let still = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert_eq!(
        still, tip,
        "the branch is untouched after a partial refusal"
    );
}

/// A branch that already descends from the base mints nothing.
///
/// The receipts the landing loop runs on are keyed to the commit they validated,
/// so a replay that rewrote an already-current branch would throw away a `verify`
/// that is still good — the lap would cost a CI run to prove what it had proven.
#[test]
fn an_already_current_branch_is_left_alone() {
    let (dir, repo) = init("rebase-current");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);
    let side: Files<'_> = &[("shared.txt", "base\n"), ("work.txt", "work\n")];
    let tip = commit(&repo, &[base], side);

    point(&dir, "refs/heads/main", base);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    assert_eq!(outcome, Rebase::Current);
    let still = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert_eq!(still, tip, "an already-current branch keeps its sha");
}

/// A replay drops a file, and the worktree stops carrying it.
///
/// A checkout ADDS and OVERWRITES; nothing in it removes, so this is the one
/// worktree effect that has to be written by hand and is therefore the one that
/// can be silently missing. Left undone, the next `verify` compiles a file that
/// is not in the commit.
#[test]
fn a_path_the_base_deleted_leaves_the_worktree() {
    let (dir, repo) = init("rebase-delete");
    let root: Files<'_> = &[("kept.txt", "kept\n"), ("doomed.txt", "doomed\n")];
    let base = commit(&repo, &[], root);

    // The trunk deletes `doomed.txt`.
    let trunk: Files<'_> = &[("kept.txt", "kept\n")];
    let moved = commit(&repo, &[base], trunk);

    // The branch touches something else entirely.
    let side: Files<'_> = &[
        ("kept.txt", "kept\n"),
        ("doomed.txt", "doomed\n"),
        ("work.txt", "work\n"),
    ];
    let tip = commit(&repo, &[base], side);

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    assert!(
        matches!(outcome, Rebase::Replayed { .. }),
        "a delete on one side and an add on the other is not a conflict, got {outcome:?}"
    );
    assert!(
        !dir.join("doomed.txt").exists(),
        "the deleted path is still on disk"
    );
    assert!(
        dir.join("work.txt").is_file(),
        "the branch's own file survived"
    );
    let landed = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert!(
        !tree_names(&repo, landed).contains(&"doomed.txt".to_owned()),
        "the replayed tree still carries the deleted path"
    );
}

/// [`commit`] with ONE subdirectory, because a flat tree cannot carry the case
/// CLOUD-1948 measured: a base that deletes a whole directory.
fn commit_with_dir(
    repo: &gix::Repository,
    parents: &[gix::ObjectId],
    files: Files<'_>,
    dir: Option<(&str, Files<'_>)>,
) -> gix::ObjectId {
    let blob = |name: &str, body: &str| gix::objs::tree::Entry {
        mode: gix::objs::tree::EntryKind::Blob.into(),
        filename: name.into(),
        oid: repo.write_blob(body.as_bytes()).expect("blob").detach(),
    };
    let mut entries: Vec<gix::objs::tree::Entry> =
        files.iter().map(|(name, body)| blob(name, body)).collect();
    if let Some((name, children)) = dir {
        let mut inner: Vec<gix::objs::tree::Entry> = children
            .iter()
            .map(|(child, body)| blob(child, body))
            .collect();
        inner.sort_by(|left, right| left.filename.cmp(&right.filename));
        let subtree = repo
            .write_object(&gix::objs::Tree { entries: inner })
            .expect("subtree")
            .detach();
        entries.push(gix::objs::tree::Entry {
            mode: gix::objs::tree::EntryKind::Tree.into(),
            filename: name.into(),
            oid: subtree,
        });
    }
    // Git sorts a tree entry as if its name ended in `/`; the fixture's names are
    // chosen so plain byte order agrees, and a mismatch would still hash.
    entries.sort_by(|left, right| left.filename.cmp(&right.filename));
    let tree = repo
        .write_object(&gix::objs::Tree { entries })
        .expect("tree")
        .detach();
    let who = gix::actor::Signature {
        name: "Fixture".into(),
        email: "fixture@example.invalid".into(),
        time: gix::date::Time::new(1_700_000_000, 0),
    };
    repo.write_object(&gix::objs::Commit {
        tree,
        parents: parents.iter().copied().collect(),
        author: who.clone(),
        committer: who,
        encoding: None,
        message: "fixture\n".into(),
        extra_headers: Vec::new(),
    })
    .expect("commit")
    .detach()
}

/// **A DIRECTORY THE BASE DELETED LEAVES THE WORKTREE, AND SO DOES EVERYTHING
/// DELETED AFTER IT** (CLOUD-1948).
///
/// The delta reports a removed subtree as one deletion at the directory's path,
/// and `remove_file` on a directory is `EISDIR`. The replay used to return on
/// that first error, so `zz.txt` — deleted too, but ordered after the
/// directory — stayed on disk as an untracked file. Measured on #962's base: 50
/// retired programs stranded that way. Both halves are asserted: the directory
/// is gone, and the later deletion still happened.
#[test]
fn a_directory_the_base_deleted_leaves_the_worktree() {
    let (dir, repo) = init("rebase-delete-dir");
    let flat: Files<'_> = &[("kept.txt", "kept\n"), ("zz.txt", "zz\n")];
    let tools: Files<'_> = &[("a.sh", "a\n"), ("b.sh", "b\n")];
    let base = commit_with_dir(&repo, &[], flat, Some(("tools", tools)));

    // The trunk retires the whole `tools/` directory and `zz.txt`.
    let moved = commit_with_dir(&repo, &[base], &[("kept.txt", "kept\n")], None);

    // The branch adds a file of its own.
    let side: Files<'_> = &[
        ("kept.txt", "kept\n"),
        ("work.txt", "work\n"),
        ("zz.txt", "zz\n"),
    ];
    let tip = commit_with_dir(&repo, &[base], side, Some(("tools", tools)));

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);
    std::fs::create_dir_all(dir.join("tools")).expect("fixture dir");
    materialise(&dir.join("tools"), tools);
    // The index must hold the tracked children, as a real checkout's does.
    let mut index = repo
        .index_from_tree(&repo.find_commit(tip).expect("tip").tree_id().expect("tree"))
        .expect("index");
    index
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .expect("write index");

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    assert!(
        matches!(outcome, Rebase::Replayed { .. }),
        "a deleted directory on one side is not a conflict, got {outcome:?}"
    );
    assert!(
        !dir.join("tools").exists(),
        "the deleted directory is still on disk"
    );
    assert!(
        !dir.join("zz.txt").exists(),
        "a deletion ordered after the directory was stranded"
    );
    assert!(
        dir.join("work.txt").is_file(),
        "the branch's own file survived"
    );
}

/// **AN UNTRACKED FILE IN A DELETED DIRECTORY IS THE USER'S, AND STAYS.**
///
/// The tracked children go and the directory is kept holding the one file the
/// replay never owned — `remove_dir`, never `remove_dir_all`. "Not empty" is the
/// honest outcome there, so the replay still lands rather than refusing.
#[test]
fn an_untracked_file_keeps_its_deleted_directory() {
    let (dir, repo) = init("rebase-delete-dir-untracked");
    let tools: Files<'_> = &[("a.sh", "a\n")];
    let base = commit_with_dir(
        &repo,
        &[],
        &[("kept.txt", "kept\n")],
        Some(("tools", tools)),
    );
    let moved = commit_with_dir(&repo, &[base], &[("kept.txt", "kept\n")], None);
    let side: Files<'_> = &[("kept.txt", "kept\n"), ("work.txt", "work\n")];
    let tip = commit_with_dir(&repo, &[base], side, Some(("tools", tools)));

    point(&dir, "refs/heads/main", moved);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, side);
    std::fs::create_dir_all(dir.join("tools")).expect("fixture dir");
    materialise(&dir.join("tools"), tools);
    std::fs::write(dir.join("tools/mine.local"), "mine\n").expect("untracked file");
    let mut index = repo
        .index_from_tree(&repo.find_commit(tip).expect("tip").tree_id().expect("tree"))
        .expect("index");
    index
        .write(
            gix::index::write::Options::default(),
            gix_fs::SharedPermissions::Umask,
        )
        .expect("write index");

    let outcome = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    )
    .expect("rebase");
    assert!(
        matches!(outcome, Rebase::Replayed { .. }),
        "got {outcome:?}"
    );
    assert!(
        !dir.join("tools/a.sh").exists(),
        "the tracked child is still on disk"
    );
    assert!(
        dir.join("tools/mine.local").is_file(),
        "the replay deleted a file it never owned"
    );
}

// --- unwinding a speculation (CLOUD-862, CLOUD-1456) --------------------------
//
// The two primitives the lap's bet settle is built on, driven over a real
// repository rather than over the driver — which is the same reason the header
// gives for reaching `land::record` instead of `land::replay`: the composition
// above them reads a lease over the network, and a case that needed one would be
// a test of the network rather than of the unwind.

/// **An ADOPTED bet unwinds by replaying this branch's OWN commits.**
///
/// The bet has no undo point — the process that recorded it died — so the range
/// bound and the graft point are two different commits, which is the whole reason
/// [`gitwrite::replay_onto`] exists beside `rebase`. The bound is the borrowed
/// base and the graft is the trunk, so `base..HEAD` is precisely what this branch
/// authored.
///
/// The load-bearing assertion is the NEGATIVE one: the holder's file must be gone
/// from the replayed tree. A `rebase` onto the trunk would land the borrowed
/// commits too and pass every other assertion here — which is exactly the state
/// CLOUD-862 measured reaching a push.
#[test]
fn an_adopted_bet_replays_only_this_branchs_own_commits() {
    let (dir, repo) = init("rebase-adopted-bet");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    // The holder's commit, which this tree was speculatively linearized onto.
    let borrowed: Files<'_> = &[("shared.txt", "base\n"), ("from-holder.txt", "theirs\n")];
    let holder = commit(&repo, &[base], borrowed);

    // Our own commit, sitting on top of the borrowed one.
    let speculative: Files<'_> = &[
        ("shared.txt", "base\n"),
        ("from-holder.txt", "theirs\n"),
        ("ours.txt", "ours\n"),
    ];
    let tip = commit(&repo, &[holder], speculative);

    point(&dir, "refs/heads/main", base);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, speculative);

    let outcome = gitwrite::replay_onto(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        &holder.to_hex().to_string(),
        "refs/heads/main",
    )
    .expect("replay onto the trunk");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("the unwind must replay, got {outcome:?}");
    };
    assert_eq!(commits, 1, "only this branch's own commit was in the range");

    let landed = repo
        .rev_parse_single("refs/heads/work")
        .expect("resolve work")
        .detach();
    assert_eq!(landed.to_hex().to_string(), head);
    assert_eq!(
        repo.find_commit(landed)
            .expect("find replayed")
            .parent_ids()
            .map(gix::Id::detach)
            .collect::<Vec<_>>(),
        vec![base],
        "the unwound branch sits on the trunk rather than on the holder"
    );

    let names = tree_names(&repo, landed);
    assert!(
        !names.contains(&"from-holder.txt".to_owned()),
        "the borrowed commit came along, which is the state that must never push: {names:?}"
    );
    assert!(
        names.contains(&"ours.txt".to_owned()),
        "this branch's own work was dropped: {names:?}"
    );
    // And the WORKTREE, which is what the next lap's `verify` compiles.
    assert!(
        !dir.join("from-holder.txt").exists(),
        "the borrowed file is still on disk"
    );
    assert!(dir.join("ours.txt").is_file(), "our own file left the disk");
}

/// **A BORROWED COMMIT THE TRUNK HAS SINCE TAKEN IS DROPPED — AND A STALE TRUNK
/// CANNOT SEE THAT.**
///
/// The sibling above proves the unwind replays only this branch's own commits
/// when the range bound is the borrowed base. This proves the other half, which
/// is what the field actually hit: when the borrowed commit has LANDED under a
/// different sha, `replay_range`'s patch-id drop set removes it — but that set is
/// anchored on `onto`, so `onto`'s freshness IS the predicate.
///
/// Measured 2026-09-09. `6948ad54`, carried on a speculating branch, and
/// `ccb0c1bf`, its landed twin on the trunk, share patch-id
/// `efb28fa7c8c65aaa2a0d4b191676b567e192ec01`. The twin landed at 23:35:15; the
/// branch was still carrying the borrowed copy — and conflicting on it — three
/// and a half hours later, across roughly ten laps, each reporting another PR's
/// commits as its own. The cause was not the unwind's logic but its input: every
/// speculation read of the trunk ran inside `Precheck::BetSettled`, one step
/// before the lap's own fetch, so `onto` was always a lap behind.
///
/// Two arms over one shape, because the difference between them is the defect.
#[test]
fn a_borrowed_commit_the_trunk_took_is_dropped_only_when_onto_is_fresh() {
    // The twin carries the SAME CHANGE under a different sha, which is what
    // landing by rebase produces and what patch-id equality is for.
    let borrowed: Files<'_> = &[("shared.txt", "base\n"), ("from-holder.txt", "theirs\n")];
    let ours: Files<'_> = &[
        ("shared.txt", "base\n"),
        ("from-holder.txt", "theirs\n"),
        ("ours.txt", "ours\n"),
    ];

    // ARM ONE — the trunk has taken the twin. The borrowed commit is dropped.
    let (fresh_dir, fresh) = init("rebase-onto-fresh-trunk");
    let fresh_base = commit(&fresh, &[], &[("shared.txt", "base\n")]);
    let fresh_holder = commit(&fresh, &[fresh_base], borrowed);
    let fresh_tip = commit(&fresh, &[fresh_holder], ours);
    // THE TWIN NEEDS A DIFFERENT PARENT, or it is not a twin — it is the same
    // commit. `commit` fixes the timestamp and the message, so a tree and a
    // parent determine the sha exactly; parenting the twin on the holder's own
    // parent reproduces the holder bit for bit and leaves `work..trunk` empty,
    // which is a fixture that tests nothing. An unrelated trunk commit underneath
    // gives the twin a distinct sha while its DIFF — adding `from-holder.txt` —
    // stays the holder's, which is what patch-id equality is about and what a
    // rebased landing actually produces.
    let trunk_moved = commit(
        &fresh,
        &[fresh_base],
        &[("shared.txt", "base\n"), ("unrelated.txt", "trunk\n")],
    );
    let twin = commit(
        &fresh,
        &[trunk_moved],
        &[
            ("shared.txt", "base\n"),
            ("unrelated.txt", "trunk\n"),
            ("from-holder.txt", "theirs\n"),
        ],
    );
    point(&fresh_dir, "refs/heads/trunk", twin);
    point(&fresh_dir, "refs/heads/work", fresh_tip);
    materialise(&fresh_dir, ours);

    let outcome = gitwrite::replay_onto(
        &batten_ambient::host::current().unwrap_or_default(),
        &fresh_dir,
        "refs/heads/work",
        &fresh_base.to_hex().to_string(),
        "refs/heads/trunk",
    )
    .expect("replay onto a trunk carrying the twin");
    let Rebase::Replayed { commits, .. } = outcome else {
        panic!("a fresh trunk must replay, got {outcome:?}");
    };
    assert_eq!(
        commits, 1,
        "the borrowed commit's patch is already on the trunk, so only this \
         branch's own commit should replay"
    );

    // ARM TWO — the trunk is one lap behind and does NOT carry the twin. The
    // borrowed commit survives, which is the state that reached a push.
    let (stale_dir, stale) = init("rebase-onto-stale-trunk");
    let stale_base = commit(&stale, &[], &[("shared.txt", "base\n")]);
    let stale_holder = commit(&stale, &[stale_base], borrowed);
    let stale_tip = commit(&stale, &[stale_holder], ours);
    // THE TRUNK MUST HAVE MOVED, or the range is empty and `replay_range`
    // short-circuits to `Current` before any drop set is consulted — which is
    // correct behaviour and models nothing. Stale does not mean motionless: it
    // means this clone's view advanced far enough to be doing real work and still
    // predates the landing of the twin, which is exactly one lap behind.
    let stale_trunk = commit(
        &stale,
        &[stale_base],
        &[("shared.txt", "base\n"), ("unrelated.txt", "trunk\n")],
    );
    point(&stale_dir, "refs/heads/trunk", stale_trunk);
    point(&stale_dir, "refs/heads/work", stale_tip);
    materialise(&stale_dir, ours);

    let outcome = gitwrite::replay_onto(
        &batten_ambient::host::current().unwrap_or_default(),
        &stale_dir,
        "refs/heads/work",
        &stale_base.to_hex().to_string(),
        "refs/heads/trunk",
    )
    .expect("replay onto a stale trunk");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("a stale trunk must replay, got {outcome:?}");
    };
    assert_eq!(
        commits, 2,
        "a trunk that has not seen the twin cannot drop the borrowed commit"
    );
    let names = tree_names(&stale, head.parse().expect("replayed head resolves"));
    assert!(
        names.contains(&"from-holder.txt".to_owned()),
        "the borrowed file is what survives a stale trunk, and is what this \
         branch would then publish as its own: {names:?}"
    );
}

/// **A borrowed commit the HOLDER republished is dropped on an unwind, though
/// the trunk never took it** (CLOUD-2086).
///
/// Measured on #1065: a killed `land` left a bet on the holder's tip; the holder
/// had since republished its range under new shas; the next run adopted the bet
/// and replayed `holder..branch` onto the trunk. The branch's copies of the
/// holder's commits were not on the trunk and were not the holder's current
/// shas, so neither the trunk drop set nor ancestry removed them, and they were
/// replayed as this branch's own, voiding a fresh verify receipt.
#[test]
fn a_borrowed_commit_the_holder_republished_is_dropped_on_unwind() {
    let borrowed: Files<'_> = &[("shared.txt", "base\n"), ("from-holder.txt", "theirs\n")];
    let ours: Files<'_> = &[
        ("shared.txt", "base\n"),
        ("from-holder.txt", "theirs\n"),
        ("ours.txt", "ours\n"),
    ];
    let (dir, repo) = init("rebase-unwind-republished-holder");
    let base = commit(&repo, &[], &[("shared.txt", "base\n")]);
    let holder_old = commit(&repo, &[base], borrowed);
    let tip = commit(&repo, &[holder_old], ours);
    // The trunk moved, and the holder republished its change on top of it: same
    // diff, different sha, and the trunk does NOT carry it.
    let trunk = commit(
        &repo,
        &[base],
        &[("shared.txt", "base\n"), ("unrelated.txt", "trunk\n")],
    );
    let holder_new = commit(
        &repo,
        &[trunk],
        &[
            ("shared.txt", "base\n"),
            ("unrelated.txt", "trunk\n"),
            ("from-holder.txt", "theirs\n"),
        ],
    );
    point(&dir, "refs/heads/trunk", trunk);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, ours);

    let outcome = gitwrite::replay_onto(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        &holder_new.to_hex().to_string(),
        "refs/heads/trunk",
    )
    .expect("replay the unwound bet onto the trunk");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("the unwind must replay, got {outcome:?}");
    };
    assert_eq!(
        commits, 1,
        "the holder's change is in the bet's own upstream, so only this branch's \
         commit is this branch's to replay"
    );
    let names = tree_names(&repo, head.parse().expect("replayed head resolves"));
    assert!(
        !names.contains(&"from-holder.txt".to_owned()),
        "the borrowed file must not be published as this branch's own: {names:?}"
    );
}

/// **A bet this process PLACED unwinds exactly, to the sha it recorded.**
///
/// Not a replay: the undo point is this branch's own last non-speculative HEAD,
/// so restoring it mints nothing and throws no receipt away. A replay here would
/// produce a new sha for identical work and cost a CI run to re-prove it.
#[test]
fn a_placed_bet_unwinds_to_the_recorded_sha() {
    let (dir, repo) = init("rebase-placed-bet");
    let root: Files<'_> = &[("shared.txt", "base\n")];
    let base = commit(&repo, &[], root);

    // The undo point: where this branch stood before anything was borrowed.
    let mine: Files<'_> = &[("shared.txt", "base\n"), ("ours.txt", "ours\n")];
    let undo = commit(&repo, &[base], mine);

    let speculative: Files<'_> = &[
        ("shared.txt", "base\n"),
        ("ours.txt", "ours\n"),
        ("from-holder.txt", "theirs\n"),
    ];
    let tip = commit(&repo, &[undo], speculative);

    point(&dir, "refs/heads/work", tip);
    materialise(&dir, speculative);

    let restored = gitwrite::reset_hard(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        &undo.to_hex().to_string(),
    )
    .expect("reset to the undo point");
    assert_eq!(
        restored,
        undo.to_hex().to_string(),
        "the unwind lands on the EXACT recorded sha, minting nothing"
    );
    assert_eq!(
        repo.rev_parse_single("refs/heads/work")
            .expect("resolve work")
            .detach(),
        undo,
        "the ref did not move"
    );
    // The worktree is the half a ref-only assertion never reaches, and the
    // REMOVAL is the half a checkout does not do on its own.
    assert!(
        !dir.join("from-holder.txt").exists(),
        "the borrowed file survived the unwind"
    );
    assert!(dir.join("ours.txt").is_file(), "our own file was removed");
}

/// A branch that MERGED trunk once, over a trunk that has since moved again.
///
/// Returns the repository, the merge-carrying tip, the commit on the branch
/// before the merge, and the moved trunk. `conflict` makes the branch and the
/// moved trunk edit the same line after the merge, so the catch-up must stop.
fn merge_carrying(
    name: &str,
    conflict: bool,
) -> (
    PathBuf,
    gix::Repository,
    gix::ObjectId,
    gix::ObjectId,
    gix::ObjectId,
) {
    let (dir, repo) = init(name);
    let base = commit(&repo, &[], &[("shared.txt", "base\n")]);
    let first: Files<'_> = &[("shared.txt", "base\n"), ("from-main.txt", "one\n")];
    let trunk_one = commit(&repo, &[base], first);
    let own: Files<'_> = &[("shared.txt", "base\n"), ("from-branch.txt", "work\n")];
    let work = commit(&repo, &[base], own);
    let shared = if conflict { "branch\n" } else { "base\n" };
    let merged: Files<'_> = &[
        ("shared.txt", shared),
        ("from-main.txt", "one\n"),
        ("from-branch.txt", "work\n"),
    ];
    let tip = commit(&repo, &[work, trunk_one], merged);
    let moved_shared = if conflict { "trunk\n" } else { "base\n" };
    let second: Files<'_> = &[
        ("shared.txt", moved_shared),
        ("from-main.txt", "one\n"),
        ("from-main-again.txt", "two\n"),
    ];
    let trunk_two = commit(&repo, &[trunk_one], second);
    point(&dir, "refs/heads/main", trunk_two);
    point(&dir, "refs/heads/work", tip);
    materialise(&dir, merged);
    (dir, repo, tip, work, trunk_two)
}

/// The commits `trunk..head` holds that have more than one parent.
fn merges_over(repo: &gix::Repository, trunk: gix::ObjectId, head: gix::ObjectId) -> usize {
    repo.rev_walk([head])
        .with_hidden([trunk])
        .all()
        .expect("walk")
        .filter_map(Result::ok)
        .filter(|info| info.parent_ids().count() > 1)
        .count()
}

/// Assert `head` sits on `trunk` with no merge commit between, and holds the
/// branch's file beside both of trunk's.
fn assert_flat(dir: &Path, trunk: gix::ObjectId, head: &str) {
    let repo = gix::open(dir).expect("reopen");
    let head: gix::ObjectId = head.parse().expect("head is a sha");
    assert_eq!(
        repo.merge_base(trunk, head)
            .expect("merge base")
            .expect("a shared history")
            .detach(),
        trunk,
        "the head descends from the trunk"
    );
    assert_eq!(
        merges_over(&repo, trunk, head),
        0,
        "the trunk's ruleset refuses a merge commit"
    );
    let names = tree_names(&repo, head);
    for file in ["from-branch.txt", "from-main.txt", "from-main-again.txt"] {
        assert!(
            names.contains(&file.to_owned()),
            "{file} missing: {names:?}"
        );
    }
}

/// **`land` FLATTENS a merge-carrying branch onto a moved trunk**, because the
/// trunk's ruleset refuses a merge commit: the CLOUD-2054 merge of the moved
/// base was green and undeliverable on #1132 (`GH013 ... must not contain merge
/// commits`). The branch's own commit replays; the catch-up merge, whose change
/// the trunk already holds, is skipped rather than written empty.
#[test]
fn a_merge_carrying_branch_over_a_moved_trunk_is_flattened() {
    let (dir, _, _, _, trunk) = merge_carrying("rebase-merge-flattens", false);
    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[],
    )
    .expect("a merge-carrying branch is caught up, not refused");
    let Rebase::Replayed { head, commits } = outcome else {
        panic!("expected the branch to move, got {outcome:?}");
    };
    assert_eq!(
        commits, 1,
        "the branch's commit, and not the catch-up merge"
    );
    assert_flat(&dir, trunk, &head);
    assert!(
        dir.join("from-main-again.txt").is_file(),
        "the worktree was not caught up"
    );
}

/// **A BRANCH ALREADY ON THE TRUNK THAT CARRIES A MERGE IS NOT CURRENT.** It
/// descends, so the old check said "nothing replayed", and the fast-forward was
/// refused for the merge it carried, three laps running on #1132.
#[test]
fn a_branch_on_the_trunk_carrying_a_merge_is_flattened_not_current() {
    let (dir, repo, tip, _, _) = merge_carrying("rebase-merge-on-trunk", false);
    let trunk_one = repo
        .find_commit(tip)
        .expect("tip reads")
        .parent_ids()
        .nth(1)
        .expect("the merge's second parent is the trunk it carried")
        .detach();
    point(&dir, "refs/heads/main", trunk_one);
    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[],
    )
    .expect("a merge-carrying branch is caught up, not refused");
    let Rebase::Replayed { head, .. } = outcome else {
        panic!("a merge on the trunk must still be flattened, got {outcome:?}");
    };
    let repo = gix::open(&dir).expect("reopen");
    let head: gix::ObjectId = head.parse().expect("head is a sha");
    assert_eq!(merges_over(&repo, trunk_one, head), 0);
}

/// **`land linear` COUNTS MERGES, NOT ONLY DESCENT**: a branch on the trunk that
/// carries a merge is not linear, and `merges_in` names it; after the flattening
/// replay it names none. Measured on #1132: two merges passed as "built on
/// origin/main" and every fast-forward was refused.
#[test]
fn a_merge_on_the_branch_is_counted_and_the_flattened_branch_carries_none() {
    let (dir, repo, tip, _, _) = merge_carrying("linear-counts-merges", false);
    let trunk_one = repo
        .find_commit(tip)
        .expect("tip reads")
        .parent_ids()
        .nth(1)
        .expect("the merge's second parent")
        .detach();
    point(&dir, "refs/heads/main", trunk_one);
    assert!(gitwrite::carries(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/main",
        "refs/heads/work"
    ));
    assert_eq!(
        gitwrite::merges_in(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "refs/heads/main",
            "refs/heads/work"
        ),
        Some(vec![tip.to_hex().to_string()]),
        "descends, and still carries the merge"
    );
    gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[],
    )
    .expect("flattened");
    assert_eq!(
        gitwrite::merges_in(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "refs/heads/main",
            "refs/heads/work"
        ),
        Some(Vec::new())
    );
}

/// **A path `.gitattributes` marks `merge=union` takes both sides' lines**
/// rather than stopping: measured on #1132, `.batten/asked.jsonl`, appended on
/// the branch and on `main`, stopped the flattening at its first append.
#[test]
fn a_union_path_appended_on_both_sides_replays_with_both() {
    let (dir, repo) = init("rebase-union-append");
    let attributes = "log.jsonl merge=union\n";
    let base = commit(
        &repo,
        &[],
        &[(".gitattributes", attributes), ("log.jsonl", "a\n")],
    );
    let trunk = commit(
        &repo,
        &[base],
        &[(".gitattributes", attributes), ("log.jsonl", "a\nm\n")],
    );
    let ours: Files<'_> = &[(".gitattributes", attributes), ("log.jsonl", "a\nb\n")];
    let work = commit(&repo, &[base], ours);
    point(&dir, "refs/heads/main", trunk);
    point(&dir, "refs/heads/work", work);
    materialise(&dir, ours);
    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[],
    )
    .expect("a union path is merged, not refused");
    let Rebase::Replayed { head, .. } = outcome else {
        panic!("expected the branch to move, got {outcome:?}");
    };
    let repo = gix::open(&dir).expect("reopen");
    let tree = repo
        .find_commit(head.parse::<gix::ObjectId>().expect("sha"))
        .expect("head reads")
        .tree()
        .expect("tree");
    let entry = tree
        .lookup_entry_by_path("log.jsonl")
        .expect("lookup")
        .expect("present");
    let text = String::from_utf8(entry.object().expect("blob").data.clone()).expect("utf8");
    assert_eq!(text, "a\nm\nb\n", "both sides' lines, the trunk's first");
}

/// A path with no union attribute still stops: the union is taken only where
/// the repository declared it.
#[test]
fn a_path_without_the_union_attribute_still_stops() {
    let (dir, repo) = init("rebase-union-undeclared");
    let base = commit(&repo, &[], &[("log.jsonl", "a\n")]);
    let trunk = commit(&repo, &[base], &[("log.jsonl", "a\nm\n")]);
    let ours: Files<'_> = &[("log.jsonl", "a\nb\n")];
    let work = commit(&repo, &[base], ours);
    point(&dir, "refs/heads/main", trunk);
    point(&dir, "refs/heads/work", work);
    materialise(&dir, ours);
    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[],
    )
    .expect("a conflict is an answer, not an error");
    assert!(
        matches!(outcome, Rebase::Conflicted { .. }),
        "an undeclared append must stop, got {outcome:?}"
    );
}

/// The merge stops on a conflict exactly as a replay does, naming the tip and
/// moving nothing.
#[test]
fn a_merge_carrying_branch_that_conflicts_with_trunk_moves_nothing() {
    let (dir, repo, tip, _, _) = merge_carrying("rebase-merge-conflicts", true);
    let outcome = gitwrite::rebase_resolving(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
        &[],
    )
    .expect("a conflict is an answer, not an error");
    let Rebase::Conflicted { commit, paths } = outcome else {
        panic!("a two-sided edit must stop the merge, got {outcome:?}");
    };
    assert_eq!(
        commit,
        tip.to_hex().to_string(),
        "the stop names the branch tip"
    );
    assert_eq!(paths, vec!["shared.txt".to_owned()]);
    assert_eq!(
        repo.rev_parse_single("refs/heads/work")
            .expect("resolve")
            .detach(),
        tip,
        "nothing moves on a conflict"
    );
}

/// **The speculation bet's entry point keeps refusing a merge-carrying range**:
/// a bet merged into a branch could not be shed by its unwind.
#[test]
fn a_plain_rebase_still_refuses_a_merge_carrying_range() {
    let (dir, repo, tip, _, _) = merge_carrying("rebase-merge-plain-refuses", false);
    let refused = gitwrite::rebase(
        &batten_ambient::host::current().unwrap_or_default(),
        &dir,
        "refs/heads/work",
        "refs/heads/main",
    );
    assert!(refused.is_err(), "rebase() must not merge: {refused:?}");
    assert_eq!(
        repo.rev_parse_single("refs/heads/work")
            .expect("resolve")
            .detach(),
        tip,
        "a refusal moves nothing"
    );
}

/// **A BET REACHES THE GATE'S ENVIRONMENT, and the publication is a function of
/// the bet rather than a side effect kept in step with it.**
///
/// `land::verify` is the one metered step a speculation has to be visible to: a
/// gate cannot otherwise tell a commit this branch authored from one the lap
/// adopted, and CLOUD-748 measured the consequence twice in one session — the
/// consumer's race check reported the waiter as racing the very PR the bet was
/// placed on.
///
/// Driven through `land::verify` over a real repository, because the thing under
/// test is whether the pairs SURVIVE the exec boundary. A case asserting that
/// `Bet::published` returns the base would pass over a `verify` that dropped
/// them on the floor, which is the whole class the second tier exists for.
#[test]
fn a_published_bet_reaches_the_gate_and_an_absent_one_publishes_nothing() {
    let (dir, repo) = init("verify-publication");
    let base = commit(&repo, &[], &[("shared.txt", "base\n")]);
    point(&dir, "refs/heads/work", base);
    // `verify` reads HEAD, and the other cases in this file never do — so the
    // fixture's initial branch has to exist as well as `work`. Both spellings,
    // because which one `gix::init` writes into HEAD is the host git's default
    // and not this case's to depend on.
    point(&dir, "refs/heads/main", base);
    point(&dir, "refs/heads/master", base);
    materialise(&dir, &[("shared.txt", "base\n")]);
    // AN INDEX, AS EVERY LAP'S CHECKOUT HAS (CLOUD-2781): `verify` compares the
    // tree's dirty count at the gate's start and return, and a status nobody can
    // read is a move, never a clean answer. The other cases here never read it.
    common::git_in(&dir, &["reset", "-q"]);

    // A gate that passes only when the variable carries the expected value. The
    // gate is the assertion, so a dropped pair reddens the case rather than
    // leaving it to a follow-up read.
    let gate = dir.join("gate.sh");
    std::fs::write(
        &gate,
        format!(
            "#!/bin/sh\ntest \"${{{}}}\" = \"speculated-base\"\n",
            batten::speculation::PUBLISHED_AS
        ),
    )
    .expect("write the gate");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o755))
            .expect("make the gate runnable");
    }
    let command = vec![gate.to_string_lossy().into_owned()];

    let published = vec![(
        batten::speculation::PUBLISHED_AS.to_owned(),
        String::from("speculated-base"),
    )];
    let verified = batten::land::verify(
        (&batten::loader::config::ParseCache::off(), "work"),
        (&batten::mutate::schema::RunSuite::default(), &dir),
        &command,
        &published,
        &[],
        &batten::exec::Boundary::Group,
        None,
    )
    .expect("run the gate");
    assert!(
        matches!(verified, batten::land::Verified::Clean(_)),
        "the published pair did not reach the gate: {verified:?}"
    );

    // THE MIRROR, and it is not hygiene: without it the case passes over a
    // boundary that publishes the variable unconditionally from some other
    // source, which would make a settled bet stay visible to every later gate.
    assert!(
        matches!(
            batten::land::verify(
                (&batten::loader::config::ParseCache::off(), "work"),
                (&batten::mutate::schema::RunSuite::default(), &dir),
                &command,
                &[],
                &[],
                &batten::exec::Boundary::Group,
                None,
            )
            .expect("run the gate"),
            batten::land::Verified::Refused { .. }
        ),
        "the variable reached the gate with no bet outstanding"
    );
}

/// The filenames in a commit's tree.
fn tree_names(repo: &gix::Repository, id: gix::ObjectId) -> Vec<String> {
    let tree = repo
        .find_commit(id)
        .expect("find commit")
        .tree()
        .expect("tree");
    tree.iter()
        .filter_map(Result::ok)
        .map(|entry| entry.filename().to_string())
        .collect()
}
