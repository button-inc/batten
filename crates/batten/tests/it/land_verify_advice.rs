//! What a stopped lap TELLS the person who has to act on it (CLOUD-861, CLOUD-727).
//!
//! # Why this tier exists
//!
//! `run_land_verify`'s refusal arm printed one unconditional line, so three very
//! different failures were reported identically: a gate that refused about this
//! tree, a gate that died of the machine, and a gate that refused over a tree
//! carrying commits this branch did not write. Two of the three were told to
//! reproduce and fix locally, which is a wasted cycle in one case and a hunt
//! through somebody else's diff in the other.
//!
//! Both were measured rather than imagined. `mise-tasks/land.sh` carried four
//! cases pinning them (`CLOUD-861: an ENOSPC during verify is reported as the
//! environment…`, `a verify failure on a SPECULATIVE tree names the borrowed
//! base`, and each one's anti-vacuity twin) and the engine carried no successor
//! for any of them, which is what blocked that program's retirement.
//!
//! # Each case has its twin, and that is the whole design
//!
//! Every narrowing here can be got wrong in the same way: by swallowing the
//! general case. A classifier that called every refusal environmental would turn
//! every stop into *check your disk*, which is CLOUD-811's misattribution rebuilt
//! facing the other way. So no case asserts only that the new line appears — each
//! asserts the OTHER line does not, and its twin asserts the reverse.

#![cfg(unix)]
// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// A gate that fails, printing whatever the case needs on the way.
///
/// Failing is the precondition every case here shares: this file is about which
/// ADVICE a refusal earns, so a gate that passed would exercise nothing.
fn failing_gate(dir: &std::path::Path, says: &str) -> String {
    let gate = dir.join("gate.sh");
    std::fs::write(
        &gate,
        format!("#!/usr/bin/env bash\nprintf '%s\\n' {says}\nexit 1\n"),
    )
    .expect("write the gate");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o755))
            .expect("make the gate runnable");
    }
    gate.to_string_lossy().into_owned()
}

/// The classifier row every fixture here declares, in one place.
///
/// Extracted for the worktree case below rather than for brevity: that case
/// turns on the SAME row being found or not found, decided only by which root
/// the engine anchored on. Two copies could drift, and a drifted copy would make
/// the case pass by declaring nothing rather than by resolving the wrong tree.
const CLASSIFIER: &str = "\n[[verify_environment_pattern]]\n\
     id = \"disk-full\"\n\
     pattern = \"No space left on device\"\n\
     stream = \"both\"\n\
     reason = \"the disk filled. Reclaim something.\"\n";

/// A repository whose committed authority declares the disk-full classifier.
///
/// The row is written here rather than assumed from this repository's own
/// `batten.toml`, because a case reading the real one would pass for the wrong
/// reason the day somebody edits it — and because the whole point of the table is
/// that the literal is the CONSUMER's.
fn repo(name: &str, declare_classifier: bool) -> std::path::PathBuf {
    let classifier = if declare_classifier { CLASSIFIER } else { "" };
    // `Fixture … .git().base_commit()` rather than `init_repo`, which
    // initialises and does NOT commit: `land::verify` reads this clone's HEAD
    // before it runs anything, so an unborn HEAD refuses at the boundary and
    // every case here would be asserting over a lap that never reached the gate.
    common::Fixture::at(common::scratch(name).join("repo"))
        .config(&format!("version = 1\n{classifier}"))
        .file("lib.rs", "fine\n")
        .git()
        .base_commit()
        .build()
}

/// Run `batten land verify` in `dir` with the gate configured.
fn verify(dir: &std::path::Path, gate: &str) -> (i32, String) {
    common::declare_land_gate(dir, gate);
    let output = crate::common::in_process()
        .arg("land")
        .arg("verify")
        .current_dir(dir)
        .streamed_output()
        .expect("the compiled binary runs");
    let mut both = String::from_utf8_lossy(&output.stdout).into_owned();
    both.push_str(&String::from_utf8_lossy(&output.stderr));
    (
        output.status.code().expect("the child exited normally"),
        both,
    )
}

/// THE GATE'S OUTPUT IS STORED AND POINTED AT, NEVER STREAMED (CLOUD-2223).
///
/// Measured on #1132: one task log read whole was 57,764 tokens, of which two
/// lines were the verdict. The payload stays out of the lap's output, the lap
/// prints one line naming where it is, and that handle gives it back.
#[test]
fn a_gate_s_output_is_stored_and_pointed_at() {
    let dir = repo("land-verify-log-pointer", false);
    let gate = failing_gate(&dir, "payload-line-from-the-gate");
    let (code, said) = verify(&dir, &gate);
    assert_eq!(code, 2, "{said}");
    assert!(
        !said.contains("payload-line-from-the-gate"),
        "the log is not streamed: {said}"
    );
    assert!(
        gate_log_view(&said).contains("payload-line-from-the-gate"),
        "the view gives the output back: {said}"
    );
}

/// THE BYTE SEAM'S CONTRACT CASE (rules/rust.md, the trophy's e2e tier): one
/// refusing gate, run by a spawned `batten land verify` and by the in-process
/// lap, and both store the gate's own words behind the log pointer and stream
/// neither. In process, a node's children write into
/// the run's `Streams::collecting` rather than the caller's stream; this holds
/// that collection to what a spawned lap's captured stderr carried.
///
/// Fails by: the in-process log carrying only the graph's verdict lines, or
/// the collection leaking the gate's output into the caller's stream.
// CONTRACT: collecting_streams
#[test]
fn an_in_process_lap_stores_what_a_spawned_one_does() {
    let spawned_dir = repo("land-verify-contract-spawned", false);
    let gate = failing_gate(&spawned_dir, "payload-line-from-the-gate");
    common::declare_land_gate(&spawned_dir, &gate);
    // PROCESS-BOUNDARY: the spawned lap is the reference the in-process one is held to.
    let mut lap = crate::common::spawned_batten();
    // The gate's row names `batten`, which a spawned lap finds on its `PATH`.
    crate::lap_scenarios::batten_on_path(&mut lap);
    let spawned = lap
        .args(["land", "verify"])
        .current_dir(&spawned_dir)
        .streamed_output()
        .expect("run the spawned lap");
    let spawned_said = format!("{}{}", common::stdout(&spawned), common::stderr(&spawned));

    let in_process_dir = repo("land-verify-contract-in-process", false);
    let gate = failing_gate(&in_process_dir, "payload-line-from-the-gate");
    let (code, in_process_said) = verify(&in_process_dir, &gate);

    assert_eq!(
        spawned.status.code(),
        Some(code),
        "{spawned_said}\n{in_process_said}"
    );
    for said in [&spawned_said, &in_process_said] {
        assert!(
            !said.contains("payload-line-from-the-gate"),
            "the log is not streamed: {said}"
        );
        assert!(
            gate_log_view(said).contains("payload-line-from-the-gate"),
            "the view gives the gate's own words back: {said}"
        );
    }
    // THE RECORDED BASE: the log a spawned lap stored, committed as
    // `it__land_verify_advice__an_in_process_lap_stores_what_a_spawned_one_does.snap`.
    insta::assert_snapshot!(
        gate_log_view(&spawned_said)
            .replace(&*spawned_dir.to_string_lossy(), "<checkout>")
            .lines()
            .filter(|line| line.contains("payload-line-from-the-gate"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// A **linked worktree** whose own branch declares the classifier, off a main
/// checkout that declares none.
///
/// The asymmetry is the instrument. Both roots exist and both carry a
/// `batten.toml`, so neither anchor can fail to find a file — what differs is
/// only WHICH file, which is the one thing a case anchored at a single root
/// cannot see.
fn repo_with_declaring_worktree(name: &str) -> std::path::PathBuf {
    let main = repo(name, false);
    // Branched BEFORE the row lands, so the worktree's tree genuinely carries
    // its own authority rather than inheriting one and editing it.
    common::git_in(&main, &["branch", "declares-it"]);

    // `scratch` wipes and creates; `git worktree add` insists on creating the
    // directory itself, so it is removed again immediately — going through the
    // one helper is what keeps this under `target/tmp` with every other fixture.
    let linked = common::scratch(&format!("{name}-linked"));
    let _ = std::fs::remove_dir_all(&linked);
    common::git_in(
        &main,
        &[
            "worktree",
            "add",
            "--quiet",
            linked.to_str().unwrap_or_default(),
            "declares-it",
        ],
    );
    common::write(
        &linked,
        "batten.toml",
        &format!("version = 1\n{CLASSIFIER}"),
    );
    crate::common::commit_all(&linked, "declare the classifier");
    linked
}

/// **THE CLASSIFIER IS THE WORKING TREE'S, NOT THE MAIN CHECKOUT'S** (CLOUD-1586).
///
/// Red before the anchor moved to [`batten::git::worktree_root`]. `repo_root`
/// answers with the MAIN checkout by design — the common dir is shared, which is
/// what keeps per-repository STATE one store (CLOUD-164) — so anchoring a
/// committed config there read a `batten.toml` this branch does not own. Every
/// `[[verify_environment_pattern]]` row then failed to load, and
/// `verify_environment`'s own fail-safe turns an unreadable table into an EMPTY
/// one at exit 0, so the refusal classified as `Refusal::Tree` and the operator
/// was told to reproduce a defect the machine had caused.
///
/// `git::worktree_root`'s header states the rule this pins: *"committed config
/// is the WORKING TREE's, state is the REPOSITORY's."* The mirror image is
/// deliberately the other way one surface over — `hook_worktree_root.rs` asserts
/// a mediated call IS judged by the repository's authority, because that is the
/// repository binding the agent rather than a branch deciding its own toolchain
/// vocabulary.
///
/// **And a linked worktree is where agents work**, which is why this is a live
/// defect rather than a tidiness: the anchored-at-the-cwd fix that preceded it
/// looked correct from the main checkout and was wrong everywhere else.
#[test]
fn the_classifier_is_read_from_the_worktree_being_judged_not_the_main_checkout() {
    let linked = repo_with_declaring_worktree("verify-advice-worktree");
    let gate = failing_gate(
        &linked,
        "'rustc-LLVM ERROR: IO failure: No space left on device'",
    );
    let (code, said) = verify(&linked, &gate);

    assert_eq!(code, 2, "a gate that ran and refused is a verdict: {said}");
    // THE ASSERTIONS THAT FAILED BEFORE THIS LANDED — both, because an empty
    // table produces the ordinary advice rather than an error, so the tell is
    // the environment line's ABSENCE and the tree line's presence.
    assert!(
        said.contains("environment rather than of this tree"),
        "the worktree's own row should have classified this: {said}"
    );
    assert!(
        said.contains("Reclaim something"),
        "the row read back must be the worktree's, remedy and all: {said}"
    );
    assert!(
        !said.contains("fix the cause the gate log names, then run the lap again"),
        "the main checkout declares no row; reading it is what produced this \
         advice for a failure the branch did not cause: {said}"
    );
}

/// **ANTI-VACUITY: the worktree's SILENCE is respected too.**
///
/// Without this, an anchor that simply searched harder — or one that merged both
/// roots — would satisfy the case above. Here the main checkout declares the row
/// and the worktree does not, so the correct answer is the ordinary advice: a
/// branch that retired a classifier must not have the main checkout's reinstated
/// under it, which is the *"permanently unverifiable"* direction
/// `git::worktree_root`'s header names as equally bad.
#[test]
fn a_worktree_declaring_nothing_is_not_handed_the_main_checkouts_classifier() {
    // The classifier lands on the main checkout, and the branch the worktree
    // sits on predates it.
    let main = repo("verify-advice-worktree-silent", true);
    common::git_in(&main, &["branch", "-f", "declares-nothing", "HEAD"]);
    let linked = common::scratch("verify-advice-worktree-silent-linked");
    let _ = std::fs::remove_dir_all(&linked);
    common::git_in(
        &main,
        &[
            "worktree",
            "add",
            "--quiet",
            linked.to_str().unwrap_or_default(),
            "declares-nothing",
        ],
    );
    common::write(&linked, "batten.toml", "version = 1\n");
    crate::common::commit_all(&linked, "retire the classifier");

    let gate = failing_gate(
        &linked,
        "'rustc-LLVM ERROR: IO failure: No space left on device'",
    );
    let (code, said) = verify(&linked, &gate);

    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("fix the cause the gate log names, then run the lap again"),
        "this worktree declares no row, so nothing may be blamed on the \
         machine: {said}"
    );
    assert!(
        !said.contains("environment rather than of this tree"),
        "the main checkout's row must not reach a branch that retired it: {said}"
    );
}

/// **A REFUSAL MATCHING A DECLARED ROW IS THE ENVIRONMENT'S.**
///
/// Measured 2026-08-21: the reclaim passed the lap with 6242MB against its
/// 4096MB floor, the link step consumed all of it, and the stop said *"Reproduce
/// and fix locally"* over a tree with nothing wrong in it.
///
/// The remedy asserted is the ROW'S OWN, which is what proves the engine read it
/// back out rather than composing one — a composed remedy would be this
/// repository's vocabulary inside `crates/batten`.
#[test]
fn a_refusal_the_declared_row_matches_is_named_as_the_environment() {
    let dir = repo("verify-advice-environment", true);
    let gate = failing_gate(
        &dir,
        "'rustc-LLVM ERROR: IO failure: No space left on device'",
    );
    let (code, said) = verify(&dir, &gate);

    assert_eq!(code, 2, "a gate that ran and refused is a verdict");
    assert!(
        said.contains("environment rather than of this tree"),
        "the refusal should be named as the environment's: {said}"
    );
    assert!(
        said.contains("Reclaim something"),
        "the row's own remedy should be read back out: {said}"
    );
    // THE ASSERTION THAT FAILED BEFORE THIS LANDED.
    assert!(
        !said.contains("fix the cause the gate log names, then run the lap again"),
        "advice for a defect this branch did not write: {said}"
    );
}

/// **ANTI-VACUITY: a refusal matching nothing still gets the ordinary advice.**
///
/// Without this, a classifier that answered *environment* unconditionally would
/// satisfy the case above — and it would be CLOUD-811's defect facing the other
/// way, telling every author with a genuine test failure to check their disk.
#[test]
fn a_refusal_matching_no_declared_row_still_says_reproduce_it_locally() {
    let dir = repo("verify-advice-ordinary", true);
    let gate = failing_gate(&dir, "'tests/primitives.rs:1171 a real finding'");
    let (code, said) = verify(&dir, &gate);

    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("fix the cause the gate log names, then run the lap again"),
        "an ordinary refusal keeps the advice that is right for it: {said}"
    );
    assert!(
        !said.contains("environment rather than of this tree"),
        "nothing declared matched, so nothing may be blamed on the machine: {said}"
    );
}

/// **AN UNDECLARED TABLE CLASSIFIES NOTHING, and that is the safe direction.**
///
/// A consumer who declares no rows gets the advice that was always given. The
/// engine must not invent a classifier of its own — the literal is a toolchain's
/// wording and belongs to the repository that runs it (non-negotiable rule 1).
#[test]
fn a_consumer_declaring_no_rows_classifies_nothing_as_the_environment() {
    let dir = repo("verify-advice-undeclared", false);
    let gate = failing_gate(
        &dir,
        "'rustc-LLVM ERROR: IO failure: No space left on device'",
    );
    let (code, said) = verify(&dir, &gate);

    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("fix the cause the gate log names, then run the lap again"),
        "with no declared row the ordinary advice stands: {said}"
    );
    assert!(
        !said.contains("environment rather than of this tree"),
        "the engine must carry no classifier of its own: {said}"
    );
}

/// Leave a bet on disk: a `BASE_REF` naming a commit this HEAD is built on.
///
/// `speculation::recover` requires exactly that ancestry — a ref naming a commit
/// the tree is NOT built on is stale rather than stranded, and the two must not
/// be confused. So the fixture commits twice and records the first.
fn leave_a_bet(dir: &std::path::Path) -> String {
    let base = crate::common::head(dir).trim().to_owned();
    std::fs::write(dir.join("more.txt"), "more\n").expect("write a second file");
    crate::common::commit_all(dir, "second");
    // `speculation::BASE_REF` spelled through the constant, so a rename moves
    // this fixture with it rather than leaving it recording under a name nothing
    // reads — which would pass the anti-vacuity twin and fail nothing.
    let reference = dir.join(".git").join(batten::speculation::BASE_REF);
    let parent = reference.parent().expect("the ref has a directory");
    std::fs::create_dir_all(parent).expect("create the ref directory");
    std::fs::write(&reference, format!("{base}\n")).expect("record the bet");
    base
}

/// **A REFUSAL OVER A BORROWED TREE SAYS SO, AND SAYS IT AS A SUSPICION.**
///
/// CLOUD-727. Measured 2026-08-19: a two-commit branch touching only memories
/// failed on two findings in files neither commit touched, and rebasing off the
/// speculative base was green first try. On 2026-08-22 the masked failure was in
/// the lander's OWN suite — the most expensive possible wrong place to send
/// someone.
///
/// **The wording is the assertion.** That row retracted two attributions in one
/// day for treating *speculative* as the explanation because it was the salient
/// difference, so the message must say how to FIND OUT rather than deciding: the
/// failure *may not be yours*, and *if it still fails off the borrowed base, it
/// is yours*.
#[test]
fn a_refusal_over_a_borrowed_tree_names_the_base_and_offers_both_recoveries() {
    let dir = repo("verify-advice-speculative", true);
    let base = leave_a_bet(&dir);
    let gate = failing_gate(&dir, "'tests/primitives.rs:1171 a real finding'");
    let (code, said) = verify(&dir, &gate);

    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("this tree is SPECULATIVE"),
        "a borrowed tree must say so: {said}"
    );
    assert!(
        said.contains(&base[..7]),
        "the borrowed base is the pointer a reader follows: {said}"
    );
    // BOTH recoveries: `rebase --onto` is not the only one, and the cheaper one
    // is available whenever the remote still holds this branch unborrowed.
    assert!(said.contains("rebase --onto"), "{said}");
    assert!(said.contains("reset --hard"), "{said}");
    // A SUSPICION, NEVER A VERDICT.
    assert!(said.contains("may not be yours"), "{said}");
    assert!(
        said.contains("If it still fails off the borrowed base, it is yours"),
        "the message says how to find out rather than deciding: {said}"
    );
    // The advice that is wrong here must not also be present.
    assert!(
        !said.contains("fix the cause the gate log names, then run the lap again"),
        "pointing at a defect the author did not write: {said}"
    );
}

/// **ANTI-VACUITY: no bet, no borrowed-base advice.**
///
/// The twin that stops the fix widening a message which is already right in the
/// common case. Same failure, same gate, no bet on disk.
#[test]
fn a_refusal_with_no_bet_outstanding_gets_the_ordinary_advice() {
    let dir = repo("verify-advice-unspeculative", true);
    let gate = failing_gate(&dir, "'tests/primitives.rs:1171 a real finding'");
    let (code, said) = verify(&dir, &gate);

    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("fix the cause the gate log names, then run the lap again"),
        "{said}"
    );
    assert!(
        !said.contains("this tree is SPECULATIVE"),
        "there is no borrowed base to blame: {said}"
    );
}

/// **A GATE EXITING 2 OVER AN UNMOVED BASE IS A REFUSAL OF THE TREE** (CLOUD-843).
///
/// The consumer's `verify` stopped re-numbering its steps' codes, so a policy
/// verdict can reach the lap as `2` — the code the lap used to read, unasked, as
/// "main moved". This fixture has no forge to read the base from, so nothing
/// confirms a move: the lap must stop with the advice a refused tree earns, and
/// must NOT answer as the rebase race (`Internal`, which laps). Red before
/// `land::confirmed`: this exited `3` with no advice at all.
#[test]
fn a_gate_exiting_2_over_an_unmoved_base_is_a_refusal_of_the_tree() {
    let dir = repo("verify-advice-unconfirmed-two", true);
    let gate = dir.join("gate-two.sh");
    std::fs::write(
        &gate,
        "#!/usr/bin/env bash\nprintf '%s\\n' 'policy/x.rego:1 a real verdict'\nexit 2\n",
    )
    .expect("write the gate");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o755))
            .expect("make the gate runnable");
    }
    let (code, said) = verify(&dir, &gate.to_string_lossy());

    assert_eq!(
        code, 2,
        "a refused tree is a verdict, never the race: {said}"
    );
    assert!(
        said.contains("fix the cause the gate log names, then run the lap again"),
        "a verdict about the tree gets the tree's advice: {said}"
    );
}

/// **A REFUSED GATE IS ONE CLASSED FINDING WITH ITS CAUSE** (CLOUD-2078).
///
/// The stop used to print "was refused" on stdout and its advice as loose prose
/// beside it; now it is `check run red` on the error channel, carrying the
/// classified cause as its remedy, so a reader looks up one name.
#[test]
fn a_refused_gate_renders_its_verdict_with_its_cause() {
    let dir = repo("verify-advice-verdict", true);
    let gate = failing_gate(&dir, "'tests/primitives.rs:1171 a real finding'");
    let (code, said) = verify(&dir, &gate);

    assert_eq!(code, 2, "{said}");
    let line = said
        .lines()
        .find(|line| line.contains("batten deny check run red"))
        .unwrap_or_else(|| panic!("the stop names its class: {said}"));
    assert!(
        line.contains("fix the cause the gate log names, then run the lap again"),
        "the cause rides the same line: {line}"
    );
    assert!(
        !said.contains("was refused"),
        "the free-text stop line is gone: {said}"
    );
}

/// **WHY THE GATE REFUSED IS ONE COMMAND AWAY, NEVER LOST.**
///
/// This was a tee: `ExecConfig::DEFAULT`'s `tee: false` had hidden the gate's
/// output from a stopped lap entirely. CLOUD-2223 replaces the tee with a pointer
/// (57,764 tokens streamed for a two-line verdict), so the property kept is that
/// the operator can still read what the gate said, by the handle the lap prints.
#[test]
fn the_gate_that_refused_is_shown_saying_why() {
    let dir = repo("verify-advice-tee", true);
    let gate = failing_gate(&dir, "'tests/primitives.rs:1171 a real finding'");
    let (_, said) = verify(&dir, &gate);
    assert!(
        gate_log_view(&said).contains("a real finding"),
        "the operator can read what the gate said: {said}"
    );
}

/// The view the lap's `land: gate log` line names, read whole (CLOUD-2284).
///
/// Fails by: the line pointing at its log by any route but the view every
/// stored output takes, or naming a stream without its lines and tokens.
fn gate_log_view(said: &str) -> String {
    let line = said
        .lines()
        .find(|line| line.starts_with("land: gate log "))
        .unwrap_or_else(|| panic!("the lap names the log: {said}"));
    assert!(line.contains("output point now at /"), "{line}");
    assert!(line.contains("T)"), "each stream names its tokens: {line}");
    assert!(
        !line.contains("--raw") && !line.contains("--field"),
        "the view is the only route: {line}"
    );
    let view = line.rsplit_once("; read ").map_or_else(
        || panic!("the line names its view: {line}"),
        |(_, path)| path.trim(),
    );
    batten::fsio::stream::source_text(view).unwrap_or_else(|err| panic!("read {view}: {err}"))
}
