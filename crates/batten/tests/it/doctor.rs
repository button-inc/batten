//! End-to-end tests over the compiled binary for `batten doctor` and the
//! documented exit-code table (CLOUD-66).
//!
//! Two obligations from the issue, and one property that carries both:
//!
//! * `doctor --json` works, and is byte-stable;
//! * the exit codes are documented **and** test-backed — where "documented"
//!   means *derived from* `exit.rs`, never a second copy that drifts. The
//!   README assertion below is what makes that claim true rather than stated.
//!
//! Kept out of `tests/cli.rs` deliberately — that file is the exit-code and
//! output-contract suite, and other work appends to it.
//!
//! # CLOUD-1753: the egress pair retires here
//!
//! `doctor egress` was written as a PARALLEL authority to
//! `mise-tasks/egress-check.sh` and this module said so in as many words — "not a
//! widening, and deliberately not an edit to it". That was the right posture
//! while the shell was live: a migration replaces a shell gate, it does not
//! maintain one. The retirement is what settles it, and the three-arm
//! classification wins.
//!
//! WHAT CHANGES, STATED RATHER THAN ABSORBED. The shell answered two verdicts and
//! this answers three: `Partial` — a proxy fencing the GitHub hosts and carrying
//! everything else — is a state the shell could not express, and it is the one
//! that reads as health. And the two disagree on `*.api.github.com`: the shell
//! matched the host as a SUBSTRING, so a wildcard covering only subdomains read
//! as fenced, while `fetch::is_direct` compares whole entries and reads it
//! `Unfenced`. The successor is the stricter of the two in the direction that
//! matters, which is why the disagreement is a `// changed:` arm rather than a
//! carry.
//!
//! `container-preflight` is the shell's one caller, and it retires with it. Its
//! egress half becomes the `session-container-preflight` handler running this verb; its
//! credential half becomes `session-credential` running `gh-preflight`, which is
//! not this campaign's to retire and is invoked directly rather than through a
//! wrapper that only forwarded it. Splitting the row is what the port BUYS: the
//! shell collected both causes so a reader saw the whole list, and two handlers
//! report both in one reply for the same reason, with each failure named by the
//! row that owns it instead of by a script that owned neither.
//
// carried: mise-tasks/egress-check.sh crates/batten/src/doctor.rs kind:mechanism crates/batten/tests/it/doctor.rs runs:batten+doctor+egress
// carried: tests/egress-check.bats crates/batten/src/doctor.rs kind:mechanism crates/batten/tests/it/doctor.rs runs:batten+doctor+egress
// carried: mise-tasks/container-preflight.sh crates/batten/src/doctor.rs kind:mechanism crates/batten/tests/it/doctor.rs runs:batten+doctor+egress
// carried: tests/container-preflight.bats crates/batten/src/doctor.rs kind:mechanism crates/batten/tests/it/doctor.rs runs:batten+doctor+egress
//
// carried: "the check is executable" crates/batten/src/doctor.rs
// carried: "no proxy is ok — the ordinary machine has nothing to fence" crates/batten/src/doctor.rs
// carried: "no proxy is ok even with an unrelated NO_PROXY" crates/batten/src/doctor.rs
// carried: "a proxy with api.github.com fenced is ok" crates/batten/src/doctor.rs
// carried: "a proxy without the fence is unfenced — the measured broken container" crates/batten/src/doctor.rs
// carried: "a proxy with an empty NO_PROXY is unfenced" crates/batten/src/doctor.rs
// changed: "wildcard and dot-prefixed NO_PROXY forms are honoured" crates/batten/src/doctor.rs from `tests/egress-check.bats`. The dot-prefixed half carries: `.api.github.com` is a suffix entry and `fetch::bypassed` honours it. The WILDCARD half does not, and the successor is deliberately stricter — the shell read `*.api.github.com` as fenced by matching the host anywhere in the list, and `fetch::bypassed` compares whole entries, so a wildcard covering only subdomains leaves the bare host proxied. `a_wildcard_entry_is_neither_a_total_bypass_nor_a_fence_for_the_bare_host` is where the two answers are written down side by side
// changed: "a malformed call is exit 2, distinct from any verdict" crates/batten/src/doctor.rs from `tests/egress-check.bats`. The shell took the two values as ARGUMENTS, so it had a malformed call to refuse. The verb takes none — it reads the environment, which is the whole reason it exists (a value passed through a task runner is the REPAIRED value, which is the defect `container-preflight` had) — so the malformed call is not representable. What survives is the exit contract itself, and `Egress::code` is where §7's mapping lives
// carried: "it never reads the live environment" crates/batten/src/doctor.rs
// carried: "it makes no network call" crates/batten/src/doctor.rs
//
// carried: "the task is executable" crates/batten/src/doctor.rs
// carried: "a fenced container with every claim passes, quietly" crates/batten/src/doctor.rs
// carried: "a missing read claim halts with exit 1" crates/batten/src/doctor.rs
// carried: "the credential failure names land and ci-wait, the tasks that break" crates/batten/src/doctor.rs
// carried: "an unreachable API is reported as a fork, never as a bad token" crates/batten/src/doctor.rs
// carried: "an unfenced proxy halts, and names the ambient NO_PROXY as the repair" crates/batten/src/doctor.rs
// changed: "both causes are reported together, not one at a time" crates/batten/src/doctor.rs from `tests/container-preflight.bats`. The property survives and its MECHANISM is the opposite one. The shell collected causes into an array and printed the list, which is why it could not use `set -e`; two handlers reach the same outcome because the door dispatches every row and reports every refusal in one reply, so neither failure can hide the other and neither needs a script to remember to keep looking
// withdrawn: "--degraded skips the GitHub probes — a missing gh is not a missing permission" crates/batten/src/doctor.rs from `tests/container-preflight.bats`. The arm it tested is already gone and `batten.toml` records why: handlers do not share state, so no row can be told that an earlier one failed. Recovering it needs a fact the door does not carry today. Keeping the case would be testing an argument nothing passes
// changed: "it halts and never repairs — the opposite of doctor" crates/batten/src/doctor.rs from `tests/container-preflight.bats`. The property is now structural rather than asserted: `doctor egress` is `Effect::Read` and `Egress` has no repair arm at all, where the shell had to be trusted not to grow one. `a_proxy_with_no_github_fence_is_unfenced` shows the refusal without a write
// withdrawn: "it tells the reader not to rewrite the repo around a broken container" crates/batten/src/doctor.rs from `tests/container-preflight.bats`. The case asserted a paragraph of advisory prose in the script's output, and non-negotiable rule 4 is why it cannot be carried: the successor emits one pointer line and a reason id. The advice it carried is true and its home is the issue, not a gate's stdout

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use common::{at_root, batten, stdout};

/// A scratch directory, optionally a git repository, optionally with a config.
///
/// Rooted in the **system** temp dir rather than `CARGO_TARGET_TMPDIR`, which
/// lives under this repository's `target/`. `git::repo_root` scrubs
/// `GIT_CEILING_DIRECTORIES` from its child on purpose — discovery must depend
/// on the path and the filesystem, never on ambient state — so a "not a
/// repository" fixture inside the tree would discover *this* repository and the
/// check would pass by accident.
fn scratch(name: &str, git: bool, config: Option<&str>) -> PathBuf {
    let dir = common::scratch_outside_tree("batten-doctor-e2e", name);
    if git {
        batten::gitwrite::init_on_main(&dir).expect("a repository on main");
    }
    if let Some(text) = config {
        common::write(&dir, "batten.toml", text);
    }
    if git {
        seed_wiring(&dir);
    }
    dir
}

/// Write every harness's committed wiring, so plain `doctor`'s `hook-wiring`
/// check judges a wired fixture (CLOUD-2676). No session and no disposable
/// home, so only the committed half can write.
fn seed_wiring(dir: &Path) {
    let output = crate::common::in_process()
        .args(["wiring", "register", "--all"])
        .current_dir(dir)
        .env_remove("CLAUDE_PID")
        .env_remove("BATTEN_ENVIRONMENT")
        .streamed_output()
        .expect("run batten wiring register --all");
    assert!(
        output.status.success(),
        "seeding the wiring failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn doctor(dir: &Path, extra: &[&str]) -> Output {
    let mut command = batten();
    command.arg("doctor");
    command.args(extra);
    command
        .current_dir(dir)
        .env_remove("CLAUDE_PID")
        .env_remove("BATTEN_STRICTNESS")
        .env_remove("BATTEN_FAIL_ON_WARNING")
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor")
}

// --- doctor mediator: WHICH engine the registrations reach (CLOUD-1349) -------

/// A checkout that builds a mediator, with `batten` on `PATH` resolving to
/// `planted`.
///
/// The whole fixture is two files plus a `PATH` reaching one of them: the
/// comparison is over CONTENT, so a case only has to control what those files
/// hold. Nothing is executed, so neither needs to be a real program — which is
/// also what keeps these cases fast and portable.
fn mediator_fixture(name: &str, planted: &[u8], built: &[u8]) -> PathBuf {
    let dir = scratch(name, true, Some("version = 1\n"));
    // The manifest is what says "this tree builds a mediator". Its contents are
    // never parsed — only its existence decides the question is askable — so the
    // marker is deliberately minimal.
    fs::create_dir_all(dir.join("crates/batten")).unwrap();
    fs::write(dir.join("crates/batten/Cargo.toml"), "# marker\n").unwrap();
    fs::create_dir_all(dir.join("target/release")).unwrap();
    fs::write(dir.join("target/release/batten"), built).unwrap();
    let bin = dir.join("planted-bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("batten"), planted).unwrap();
    dir
}

fn mediator(dir: &Path, bin: Option<&Path>, extra: &[&str]) -> Output {
    let mut command = batten();
    command.arg("doctor").arg("mediator");
    command.args(extra);
    if let Some(bin) = bin {
        command.env("PATH", bin);
    }
    command
        .current_dir(dir)
        // A FIXTURE DESCRIBES A WHOLE CHECKOUT, SO IT OWNS THIS TOO. The
        // fixtures write their build at a literal `target/release/batten`, and
        // the verb resolves it through `CARGO_TARGET_DIR` because the operator's
        // own `build:release` does. Letting the RUNNER's value through described
        // a checkout that cannot exist — a build at one path and a config saying
        // it is at another — and every mediator case went red under
        // `cargo-mutants`, which sets it. Removed here so the fixture's layout is
        // the one the verb reads; the case below sets it deliberately.
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("BATTEN_STRICTNESS")
        .env_remove("BATTEN_FAIL_ON_WARNING")
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor mediator")
}

#[test]
fn a_mediator_that_is_not_this_trees_build_is_refused() {
    // The measured failure reduced to its decidable core: the binary answering
    // calls is not the one this source produces. No version appears in the
    // fixture at all, because the version is exactly what could NOT tell these
    // two apart in the field — both sides read 0.0.137 while one of them refused
    // the tree's own config.
    let dir = mediator_fixture("mediator-stale", b"an older build", b"this tree's build");
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "mediator failed mediator-stale\n");
}

#[test]
fn a_mediator_built_from_this_tree_passes() {
    // THE ANTI-VACUITY MIRROR, and it is what makes the case above mean
    // anything: a check that refused unconditionally would satisfy that one
    // exactly as well. Same fixture shape, same PATH, identical bytes.
    let dir = mediator_fixture("mediator-current", b"same bytes", b"same bytes");
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "mediator ok\n");
}

/// `doctor hooks` COUNTS THE MERGED SURFACES UNDER THE HOME IT RESOLVES. A home
/// holding none of them is the ordinary developer's box: every declared surface
/// is absent, and a report of all zeroes would be the "could not look" this
/// count exists to tell apart.
#[test]
fn doctor_hooks_counts_each_merged_surface_under_the_resolved_home() {
    use common::StateHome as _;

    let dir = scratch("doctor-merged-home", true, Some("version = 1\n"));
    let home = common::scratch_outside_tree("batten-doctor-e2e", "doctor-merged-home-empty");
    let output = batten()
        .current_dir(&dir)
        .args(["doctor", "hooks", "-J"])
        .at_home(&home)
        .streamed_output()
        .expect("run batten doctor hooks");
    let document: batten_facts::json::Value =
        batten_facts::json::from_str(&stdout(&output)).expect("the report is JSON");
    let rows = document["harnesses"]
        .as_array()
        .expect("harnesses is a list");
    let count = |field: &str| -> u64 {
        rows.iter()
            .map(|row| {
                row[field]
                    .as_u64()
                    .expect("every merged-surface count is a number")
            })
            .sum()
    };
    assert!(
        count("merged_surfaces_absent") > 0,
        "an empty home leaves every merged surface absent: {document}"
    );
    assert_eq!(count("merged_surfaces_unresolvable"), 0, "{document}");
}

#[test]
fn the_mediator_is_compared_against_the_build_this_tree_actually_writes() {
    // THE ESCAPE THE TWO CASES ABOVE CANNOT SEE (CLOUD-2376). Neither sets
    // `CARGO_TARGET_DIR`, so both read the same file whether the verb consults
    // it or not. The verb must consult it: its only production caller passes
    // `.`, so it is asking about the tree the operator builds, and that build
    // obeys the variable. A reader that ignored it would answer `Unbuilt` over
    // a checkout whose binary was just written — which is what this repository's
    // own worktree setup does on every run.
    //
    // So the redirect points where the build IS, and the conventional path is
    // left EMPTY. A reader of the literal finds nothing and fails; only a reader
    // of the variable finds the build and matches it.
    let dir = scratch("mediator-redirected-target", true, Some("version = 1\n"));
    fs::create_dir_all(dir.join("crates/batten")).unwrap();
    fs::write(dir.join("crates/batten/Cargo.toml"), "# marker\n").unwrap();
    let elsewhere = dir.join("written-elsewhere");
    fs::create_dir_all(elsewhere.join("release")).unwrap();
    fs::write(elsewhere.join("release/batten"), b"same bytes").unwrap();
    let bin = dir.join("planted-bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("batten"), b"same bytes").unwrap();
    assert!(
        !dir.join("target/release/batten").exists(),
        "the only build is the redirected one"
    );

    let output = crate::common::in_process()
        .arg("doctor")
        .arg("mediator")
        .current_dir(&dir)
        .env("PATH", &bin)
        .env("CARGO_TARGET_DIR", &elsewhere)
        .env_remove("BATTEN_STRICTNESS")
        .env_remove("BATTEN_FAIL_ON_WARNING")
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor mediator");
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));
    assert_eq!(stdout(&output), "mediator ok\n");
}

#[test]
fn equal_length_binaries_that_differ_are_still_refused() {
    // The length compare is a short-circuit, never the predicate. Two builds of
    // the same source at the same length is the ordinary case for a change to a
    // constant, so a check that stopped at the length would pass over precisely
    // the drift hardest to notice by eye.
    let dir = mediator_fixture("mediator-same-length", b"aaaaaaaaaa", b"bbbbbbbbbb");
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "mediator failed mediator-stale\n");
}

// --- doctor mediator: the build against the SOURCE (CLOUD-1630) --------------
//
// The arm above answers "does the install match the build". These answer the
// question it cannot: whether that build is itself behind the tree. Measured in
// the field, `session:batten` builds and installs once at session start and a
// later rebase, `reset` or `land` speculative linearization moves the checkout
// underneath BOTH copies — they agree, and the check read `ok` over an engine
// old enough to leave three mediated gates permitting for a whole session.

/// Write `path` with an mtime strictly after `after`, so a case decides on
/// ordering rather than on whichever write happened to land in the same
/// filesystem tick.
fn write_newer_than(path: &Path, body: &[u8], after: &Path) {
    let stamp = after.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(2);
    write_stamped(path, body, stamp);
}

/// Write `path` and set its mtime to `stamp`.
///
/// `std::fs::File::set_times` rather than a sleep: the predicate is over an
/// ordering, so a case should STATE the ordering rather than race a filesystem
/// tick into producing it. It also keeps these cases instant.
fn write_stamped(path: &Path, body: &[u8], stamp: std::time::SystemTime) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    let handle = fs::File::options().write(true).open(path).unwrap();
    handle
        .set_times(fs::FileTimes::new().set_modified(stamp))
        .unwrap();
}

#[test]
fn a_build_behind_its_own_source_is_refused_even_when_the_install_matches() {
    // THE CASE THE CHECK MISSED, and the one this row exists for. Both copies
    // are byte-identical, so every comparison the original made agrees — and the
    // source is newer than the artifact they both came from.
    let dir = mediator_fixture("mediator-behind-source", b"same bytes", b"same bytes");
    write_newer_than(
        &dir.join("crates/batten/src/lib.rs"),
        b"fn changed() {}\n",
        &dir.join("target/release/batten"),
    );
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "mediator failed mediator-build-behind-source\n",
        "its own verdict rather than `mediator-stale`: that one says reinstall \
         what is built, this one says rebuild first"
    );
}

#[test]
fn a_build_newer_than_its_source_passes() {
    // THE ANTI-VACUITY MIRROR. Same fixture, same file, written BEFORE the
    // artifact — so a predicate that refused on the mere existence of a source
    // tree, or that compared the wrong direction, fails here.
    let dir = mediator_fixture("mediator-source-older", b"same bytes", b"same bytes");
    let stamp = dir
        .join("target/release/batten")
        .metadata()
        .unwrap()
        .modified()
        .unwrap()
        - std::time::Duration::from_secs(2);
    write_stamped(
        &dir.join("crates/batten/src/lib.rs"),
        b"fn unchanged() {}\n",
        stamp,
    );

    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "mediator ok\n");
}

#[test]
fn a_newer_test_file_does_not_make_the_build_stale() {
    // THE SCOPING, AND IT IS THE WHOLE REASON THIS PREDICATE IS SOUND. The
    // release binary contains no tests, so a newer test file says nothing about
    // it. Measured 2026-09-07 on a real checkout one branch switch old: five
    // source files were newer than the artifact and THREE were under `tests/` —
    // an unscoped predicate would have called a current binary stale, which is
    // the false positive `Mediator`'s own doc predicted and refused to accept.
    let dir = mediator_fixture("mediator-tests-excluded", b"same bytes", b"same bytes");
    write_newer_than(
        &dir.join("crates/batten/tests/it/whatever.rs"),
        b"fn a_new_case() {}\n",
        &dir.join("target/release/batten"),
    );
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "mediator ok\n");
}

#[test]
fn a_newer_manifest_makes_the_build_stale() {
    // A manifest is a source too: a dependency bump or a version change rebuilds
    // the binary without touching one `.rs`, and the version bump is exactly the
    // shape that produced the measured 0.0.148-against-0.0.149 skew.
    let dir = mediator_fixture("mediator-manifest-newer", b"same bytes", b"same bytes");
    write_newer_than(
        &dir.join("Cargo.toml"),
        b"[workspace.package]\nversion = \"9.9.9\"\n",
        &dir.join("target/release/batten"),
    );
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "mediator failed mediator-build-behind-source\n"
    );
}

#[test]
fn a_tree_that_builds_no_mediator_abstains_rather_than_refusing() {
    // A consumer checkout never builds one, so "was this built from this tree"
    // has no referent there. Abstaining is the honest answer; refusing would
    // redden every consumer over a question that does not apply to them — and it
    // is reported as `not-applicable` rather than as a bare ok, so abstention is
    // legible rather than indistinguishable from a real comparison.
    let dir = scratch("mediator-not-applicable", true, Some("version = 1\n"));
    let output = mediator(&dir, None, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "mediator ok not-applicable\n");
}

#[test]
fn a_tree_that_builds_one_but_has_not_is_could_not_look_never_clean() {
    // The distinction the two named variants exist to keep: this tree SHOULD
    // have an artifact to compare and does not, which is a different claim from
    // a consumer checkout that never had one. Reading it as clean is the exact
    // shape — an unanswerable question passing — this verb is against.
    let dir = scratch("mediator-unbuilt", true, Some("version = 1\n"));
    fs::create_dir_all(dir.join("crates/batten")).unwrap();
    fs::write(dir.join("crates/batten/Cargo.toml"), "# marker\n").unwrap();
    let bin = dir.join("planted-bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("batten"), b"whatever").unwrap();
    let output = mediator(&dir, Some(&bin), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "mediator failed mediator-unbuilt\n");
}

#[test]
fn a_tree_that_builds_one_with_no_mediator_on_path_is_could_not_look() {
    // Distinct from unbuilt for the same reason `NotAcquired` keeps `Absent` and
    // `Unparsed` apart: nothing to compare AGAINST and nothing to compare WITH
    // have different remedies, so one reason id for both sends the reader to the
    // wrong place.
    let dir = mediator_fixture("mediator-unresolvable", b"planted", b"built");
    let empty = dir.join("empty-bin");
    fs::create_dir_all(&empty).unwrap();
    let output = mediator(&dir, Some(&empty), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "mediator failed mediator-unresolvable\n");
}

#[test]
fn two_equally_stale_binaries_no_longer_agree_into_a_clean_verdict() {
    // THE BOUND THIS CASE PINNED HAS BEEN LIFTED, DELIBERATELY (CLOUD-1630).
    //
    // It read `two_equally_stale_binaries_agree_and_this_reports_current` and
    // asserted exit 0: the comparison was install-against-build, so when the
    // BUILD was itself behind the source both sides agreed and the verdict was
    // `ok`. Measured 2026-09-02: `land` rebased onto a `main` carrying a new
    // `[[rule.review]]` key, the engine refused the tree's own batten.toml, and
    // this verb answered `mediator ok` one command later. That measurement is
    // kept here because it is the reason the predicate exists.
    //
    // Its own instruction was to revisit it "deliberately, and not by
    // discovering the comment was already false" — so the assertion is inverted
    // rather than the case deleted. The manifest is still rewritten after both
    // binaries are planted, which is still the source moving underneath a
    // matched pair. Only the verdict changes.
    //
    // THE STAMP IS STATED, NOT RACED, and that correction is worth recording.
    // Written as a bare `fs::write`, this case decided differently on two
    // consecutive runs of unchanged code — exit 1 once and exit 0 the next —
    // because whether the manifest lands with a STRICTLY greater mtime than the
    // artifact is a matter of microseconds. It read as a Linux-versus-Windows
    // difference and was nothing of the kind. A predicate over an ordering must
    // be given an ordering.
    let dir = mediator_fixture("mediator-both-stale", b"old build", b"old build");
    write_newer_than(
        &dir.join("crates/batten/Cargo.toml"),
        b"# moved on\n",
        &dir.join("target/release/batten"),
    );
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "mediator failed mediator-build-behind-source\n",
        "the pair still agrees with itself — what changed is that agreeing with \
         itself is no longer sufficient to report ok"
    );
}

#[test]
fn the_verdict_carries_no_path_and_no_digest() {
    // §6 and rule 4 over this verb specifically: it is about two absolute paths
    // and two hashes, which is the shape most likely to leak one into output.
    // A digest is stable per content but varies per machine, so emitting one
    // would defeat byte-stability while telling the reader nothing actionable.
    let dir = mediator_fixture("mediator-no-path", b"older", b"newer");
    let text = stdout(&mediator(&dir, Some(&dir.join("planted-bin")), &[]));
    assert!(!text.contains('/'), "the verdict carried a path: {text}");
    assert!(
        !text
            .chars()
            .any(|c| c.is_ascii_hexdigit() && !c.is_ascii_alphabetic()),
        "the verdict carried a digest: {text}"
    );
}

#[test]
fn the_data_channel_emits_a_document_even_when_current() {
    // A data channel emits unconditionally: JSON that is sometimes absent is
    // unparseable. Asserted on the passing arm because that is the one a caller
    // is tempted to make silent.
    let dir = mediator_fixture("mediator-json", b"same", b"same");
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &["--json"]);
    assert_eq!(output.status.code(), Some(0));
    let report: batten_facts::json::Value =
        batten_facts::json::from_slice(&output.stdout).expect("the verdict is JSON");
    assert_eq!(report["state"], "current");
}

#[test]
fn the_sub_verb_never_renders_a_policy_verdict() {
    // A sub-verb inherits the promise the parent makes: a mediating harness
    // reads `2` as a deny, and "your install is out of date" is not "policy says
    // no". Every failing arm above asserts 1; this pins that 2 is unreachable.
    let dir = mediator_fixture("mediator-never-two", b"older", b"newer");
    let output = mediator(&dir, Some(&dir.join("planted-bin")), &[]);
    assert_ne!(output.status.code(), Some(2));
}

#[test]
fn the_bare_report_is_unchanged_by_this_sub_verb() {
    // THE REGRESSION THIS VERB EXISTS AS A SUB-VERB TO AVOID. An earlier revision
    // put the comparison in `diagnose()`'s check list, and `this_repository_is_healthy`
    // went red whenever a rebuild had outpaced the install — a world-property
    // deciding a commit gate (`rules/toolchain.md`, from `lock-check`).
    // Bare `doctor` must not mention the mediator at all.
    let dir = mediator_fixture("mediator-bare-unchanged", b"older", b"newer");
    let output = doctor(&dir, &[]);
    let text = stdout(&output);
    assert!(
        !text.contains("mediator"),
        "the bare report grew it: {text}"
    );
    assert_eq!(output.status.code(), Some(0));
}

// --- the diagnosis -----------------------------------------------------------

#[test]
fn a_healthy_repository_exits_zero() {
    let dir = scratch("doctor-healthy", true, Some("version = 1\n"));
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        "config ok\ncodemods ok\ngit-repo ok\ncommand-programs ok\npin-record ok\nhook-handlers ok\nplan-surface ok\nhook-wiring ok\nrule-loaders ok\ndoctor: 9 check(s), 0 failed\n"
    );
}

// --- doctor config: the `config` check, asked alone ----------------------------

/// A config whose second row names a key no build knows, so this build drops it.
const DROPPED_ROW: &str = r#"version = 1

[[hook.handler]]
id = "from-a-newer-schema"
on = "user-prompt-submit"
run = ["true"]
owner = "CLOUD-1775"
this_key_does_not_exist_in_any_version = true
"#;

/// THE SKEW NO STARTUP ROW COULD SEE: an installed engine older than the tree
/// loads the committed config and drops every row naming a key it does not know.
/// `config show` exits `0` over that by design, so a `[[startup]]` row needs a
/// verb whose exit status IS the drop.
#[test]
fn doctor_config_fails_on_a_row_this_build_cannot_resolve() {
    let dir = scratch("doctor-config-dropped", true, Some(DROPPED_ROW));
    let output = doctor(&dir, &["config"]);
    assert_eq!(output.status.code(), Some(1), "got: {}", stdout(&output));
    assert_eq!(stdout(&output), "config failed config-rows-dropped\n");
}

/// The anti-vacuity half: a verb that always failed would pass the case above and
/// fail every startup forever with a repair that cannot clear it.
#[test]
fn doctor_config_passes_a_config_this_build_resolves() {
    let dir = scratch("doctor-config-clean", false, Some("version = 1\n"));
    let output = doctor(&dir, &["config"]);
    assert_eq!(output.status.code(), Some(0), "got: {}", stdout(&output));
    assert_eq!(
        stdout(&output),
        "config ok\n",
        "asked alone: no git or program check rides along"
    );
}

#[test]
fn a_missing_config_exits_one_and_names_the_reason() {
    let dir = scratch("doctor-no-config", true, None);
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("config failed config-missing"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn an_invalid_config_is_named_distinctly_from_a_missing_one() {
    // Two different remedies — write one, or fix one — so one reason id for both
    // would send the reader to the wrong place.
    let dir = scratch("doctor-bad-config", true, Some("this is not toml\n"));
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("config failed config-invalid"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn a_directory_outside_a_repository_is_reported() {
    let dir = scratch("doctor-not-a-repo", false, Some("version = 1\n"));
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("git-repo failed not-a-repository"),
        "got: {}",
        stdout(&output)
    );
}

#[test]
fn every_check_is_reported_not_just_the_first_failure() {
    // A diagnostic that stops at the first problem reports one symptom when the
    // operator wants the list.
    let dir = scratch("doctor-all-fail", false, None);
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(1));
    let text = stdout(&output);
    assert!(text.contains("config failed"), "got: {text}");
    assert!(text.contains("git-repo failed"), "got: {text}");
    // Five checks now; still two failures, because a checkout with no config
    // declares no handlers and `hook-handlers` passes vacuously over an empty
    // table, and a checkout with no pin record has no stale one. That is the
    // honest answer — there is nothing there to be wrong — and it is why the
    // count moved while the failure count did not.
    //
    // `plan-surface` passes for a different reason worth keeping distinct: it
    // reads the COMMITTED harness table rather than this checkout, so it says
    // the same thing in every scratch repository. What it can fail on is a
    // harness declaring neither a fetched spelling nor the row that owes the
    // survey (CLOUD-472), which is a defect in the crate and not in a tree.
    //
    // `hook-wiring` is the third (CLOUD-2676): a directory with no wiring files
    // is unwired, whatever else it lacks.
    //
    // `rule-loaders` passes: a directory that is no repository owes no loader.
    assert!(text.contains("doctor: 9 check(s), 3 failed"), "got: {text}");
    // AND EACH FAILURE IS LABELLED ON STDERR (CLOUD-2078), where an agent reads
    // it: the class and the check it names, one finding per failing check.
    let said = common::stderr(&output);
    for check in ["config", "git-repo", "hook-wiring"] {
        assert!(
            said.lines()
                .any(|line| line.contains("workspace state broken") && line.contains(check)),
            "{check} is labelled: {said}"
        );
    }
}

// --- doctor never renders a policy verdict -----------------------------------

#[test]
fn no_reachable_input_makes_doctor_exit_two() {
    // The load-bearing guarantee (§7): a mediating harness reads `2` as deny,
    // and "this checkout is misconfigured" is not "policy says no". Asserted
    // across every failure shape doctor can reach, not argued from the code.
    let cases = [
        ("doctor-verdict-none", false, None),
        ("doctor-verdict-nogit", false, Some("version = 1\n")),
        ("doctor-verdict-bad", true, Some("nonsense\n")),
        ("doctor-verdict-version", true, Some("version = 99\n")),
        (
            "doctor-verdict-minver",
            true,
            Some("version = 1\nmin_batten_version = \"99.0.0\"\n"),
        ),
        // A config carrying a policy smell: `config lint` calls this exit 2, and
        // doctor deliberately does not run that check — folding it in would make
        // the same condition answer 1 here and 2 there.
        (
            "doctor-verdict-smell",
            true,
            Some("version = 1\nprotected = []\n"),
        ),
    ];
    for (name, git, config) in cases {
        let dir = scratch(name, git, config);
        let code = doctor(&dir, &[]).status.code();
        assert_ne!(code, Some(2), "{name} produced a policy verdict");
        assert!(
            matches!(code, Some(0 | 1)),
            "{name} produced an unexpected code: {code:?}"
        );
    }
}

#[test]
fn a_command_rule_naming_a_missing_program_is_reported() {
    // §9's premise is that a rule "names a command already on the operator's
    // PATH". This is the probe that says whether it holds — before `enforce`
    // discovers it mid-run as a failure of the gate rather than of the setup.
    let dir = scratch(
        "doctor-missing-program",
        true,
        Some(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"command\"\nglob = \"**/*.rs\"\n             check = \"definitely-not-a-real-program-xyz\"\nseverity = \"deny\"\n",
        ),
    );
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("command-programs failed program-not-on-path"),
        "got: {}",
        stdout(&output)
    );
}

/// THE TWO CHECKS AGREE, OR THE READER IS SENT TO THE WRONG REPAIR (CLOUD-1371).
///
/// `pin-record` and `command-programs` were split apart precisely so "this
/// program is missing" and "I cannot tell whether it is" have different remedies.
/// Measured in this repository's own container, they disagreed: the pin record
/// was gone, `pin-record` reported **ok**, and `command-programs` named a tool the
/// pin provides — sending the reader to install something already installed.
///
/// The same fixture as the case above, so the only thing that changes between the
/// two assertions is which check is being read.
#[test]
fn an_absent_pin_record_is_reported_when_a_program_needs_it() {
    let dir = scratch(
        "doctor-absent-pin-record",
        true,
        Some(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"command\"\nglob = \"**/*.rs\"\n             check = \"definitely-not-a-real-program-xyz\"\nseverity = \"deny\"\n",
        ),
    );
    let output = doctor(&dir, &[]);
    let seen = stdout(&output);
    assert!(
        seen.contains("pin-record failed pin-record-absent"),
        "an absent record that something needed is a fault, not silence: {seen}"
    );
    assert!(
        seen.contains("command-programs failed program-not-on-path"),
        "and the sibling still names the program, so the two agree: {seen}"
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "still the config-or-usage class, never the policy verdict"
    );
}

/// AND SILENCE IS PRESERVED FOR THE TREE THE ORIGINAL READING WAS WRITTEN FOR.
///
/// **The anti-vacuity mirror, and the case that stops this becoming noise.** A
/// project with no pin has no record and nothing to repair; reporting a fault
/// there would redden every fixture and every unpinned consumer. What makes the
/// case above a finding is not the absence — it is that a declared program could
/// not be resolved without it.
#[test]
fn an_absent_pin_record_is_silent_when_nothing_needed_it() {
    // `sh` is on PATH anywhere this suite can run, so nothing is unreachable and
    // the absent record costs this tree nothing.
    let dir = scratch(
        "doctor-absent-pin-record-unneeded",
        true,
        Some(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"command\"\nglob = \"**/*.rs\"\n             check = \"sh -c true\"\nseverity = \"deny\"\n",
        ),
    );
    let output = doctor(&dir, &[]);
    let seen = stdout(&output);
    assert!(
        seen.contains("pin-record ok"),
        "no pin, nothing unreachable, nothing to repair: {seen}"
    );
    assert_eq!(output.status.code(), Some(0), "{seen}");
}

#[test]
fn a_command_rule_naming_a_present_program_passes() {
    // `sh` is on PATH anywhere this suite can run.
    let dir = scratch(
        "doctor-present-program",
        true,
        Some(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"command\"\nglob = \"**/*.rs\"\n             check = \"sh -c true\"\nseverity = \"deny\"\n",
        ),
    );
    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(0), "got: {}", stdout(&output));
}

#[test]
fn the_probe_never_executes_the_program_it_checks() {
    // A `read` verb may not reach user-supplied code (§5, CLOUD-170), so the
    // probe stats and never spawns. Asserted by naming a program that would
    // leave a file behind if it ran, and finding no file.
    let dir = scratch("doctor-no-exec", true, None);
    let marker = dir.join("ran");
    let script = dir.join("writes-a-file");
    fs::write(&script, format!("#!/bin/sh\ntouch {}\n", marker.display())).expect("write script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    // A TOML *literal* string for the path, and that is not style. A basic
    // string processes escapes, so a Windows path interpolated into one —
    // `D:\a\batten\…` — reads `\a` and `\b` as control characters and rejects
    // `\U` outright. The config then fails to parse, `doctor` reports
    // `config-invalid`, and this case fails having never reached the probe it
    // is about (CLOUD-113's Windows job). Literal strings process nothing,
    // which is what a path wants.
    fs::write(
        dir.join("batten.toml"),
        format!(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"command\"\nglob = \"**/*.rs\"\n             check = '{}'\nseverity = \"deny\"\n",
            script.display()
        ),
    )
    .expect("write config");

    let output = doctor(&dir, &[]);
    assert_eq!(output.status.code(), Some(0), "got: {}", stdout(&output));
    assert!(
        !marker.exists(),
        "the probe executed the program instead of stat-ing it"
    );
}

// --- the JSON channel --------------------------------------------------------

#[test]
fn json_is_valid_and_carries_every_check() {
    let dir = scratch("doctor-json", true, Some("version = 1\n"));
    let output = doctor(&dir, &["--json"]);
    assert_eq!(output.status.code(), Some(0));
    let report: batten_facts::json::Value =
        batten_facts::json::from_slice(&output.stdout).expect("the report is JSON");
    assert_eq!(report["ok"], true);
    let checks = report["checks"].as_array().expect("checks is an array");
    let names: Vec<&str> = checks.iter().filter_map(|c| c["name"].as_str()).collect();
    assert_eq!(
        names,
        vec![
            "config",
            "codemods",
            "git-repo",
            "command-programs",
            "pin-record",
            "hook-handlers",
            "plan-surface",
            "hook-wiring",
            "rule-loaders"
        ]
    );
}

#[test]
fn json_is_emitted_even_for_a_healthy_repository() {
    // A data channel emits its document unconditionally: JSON that is sometimes
    // absent is unparseable. "Prints nothing when clean" is the human channel's
    // contract, not this one.
    let dir = scratch("doctor-json-healthy", true, Some("version = 1\n"));
    let output = doctor(&dir, &["--json"]);
    assert!(!output.stdout.is_empty());
}

#[test]
fn json_is_byte_stable_across_runs() {
    let dir = scratch("doctor-json-stable", true, Some("version = 1\n"));
    let first = doctor(&dir, &["--json"]);
    let second = doctor(&dir, &["--json"]);
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn json_carries_a_failure_reason_and_no_path() {
    // Rule 4 and §6 together: a message would embed an absolute path, which
    // differs per machine and leaks disk layout into a log.
    let dir = scratch("doctor-json-reason", false, None);
    let output = doctor(&dir, &["--json"]);
    let text = String::from_utf8_lossy(&output.stdout);
    let report: batten_facts::json::Value =
        batten_facts::json::from_str(&text).expect("the report is JSON");
    assert_eq!(report["ok"], false);
    assert_eq!(report["checks"][0]["reason"], "config-missing");
    assert!(
        !text.contains('/'),
        "the report leaked a filesystem path: {text}"
    );
}

#[test]
fn a_passing_check_omits_the_reason_rather_than_nulling_it() {
    // An absent field says "there is no reason"; a null one invites a consumer
    // to render the word "null" as though it were one.
    let dir = scratch("doctor-json-omit", true, Some("version = 1\n"));
    let report: batten_facts::json::Value =
        batten_facts::json::from_slice(&doctor(&dir, &["--json"]).stdout).expect("JSON");
    assert!(report["checks"][0].get("reason").is_none());
}

// --- the exit-code table is documented by derivation -------------------------

/// The table as the binary itself renders it, read out of `--help`.
fn rendered_table() -> String {
    let output = crate::common::in_process()
        .arg("--help")
        .streamed_output()
        .expect("run batten --help");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn help_prints_the_exit_code_table() {
    let help = rendered_table();
    assert!(help.contains("Exit codes:"), "got: {help}");
    for (code, meaning) in EXPECTED {
        assert!(
            help.contains(&format!("{code}  {meaning}")),
            "`--help` is missing exit {code}: {help}"
        );
    }
}

#[test]
fn the_readme_documents_every_code_the_binary_renders() {
    // The drift gate behind "documented". A hand-written second copy of the
    // table is exactly what renumbering (CLOUD-226) left silently wrong across
    // every issue body that had restated it; this makes the same mistake in the
    // README a failing test instead.
    let readme = batten::fsio::stream::source_text(at_root("README.md")).expect("read README.md");
    for (code, meaning) in EXPECTED {
        assert!(
            readme.contains(meaning),
            "README.md does not carry exit {code}'s meaning as the binary renders it: {meaning:?}"
        );
        assert!(
            readme.contains(&format!("`{code}`")),
            "README.md does not name exit code {code}"
        );
    }
}

/// Every code and the meaning the binary renders for it.
///
/// Duplicated here **on purpose**: this is the assertion's independent side. If
/// it merely read `exit::table()`, a wrong meaning changed in one place would
/// still match itself and the test would pass over the drift.
const EXPECTED: [(i32, &str); 4] = [
    (0, "clean — nothing to report; a mediated call is allowed"),
    (1, "config or usage error — fail loud, do not block"),
    (2, "policy verdict — a violation, or a mediated call denied"),
    (3, "internal error — fail loud, do not block"),
];

// --- the surface -------------------------------------------------------------

#[test]
fn doctor_is_declared_read_in_the_spec() {
    let output = crate::common::in_process()
        .arg("spec")
        .streamed_output()
        .expect("run batten spec");
    let spec: batten_facts::json::Value =
        batten_facts::json::from_slice(&output.stdout).expect("spec is JSON");
    let doctor = spec["subcommands"]
        .as_array()
        .expect("subcommands")
        .iter()
        .find(|node| node["path"] == "doctor")
        .expect("doctor is in the spec");
    assert_eq!(doctor["effect"], "read");
    assert_eq!(doctor["flags"][0]["long"], "json");
}

#[test]
fn doctor_writes_no_file() {
    // `read` is structural, not a promise: run it in a directory with nothing in
    // it and the directory stays empty.
    let dir = scratch("doctor-writes-nothing", false, None);
    let before = fs::read_dir(&dir).expect("read dir").count();
    let _ = doctor(&dir, &[]);
    assert_eq!(fs::read_dir(&dir).expect("read dir").count(), before);
}

/// Consumer #1: the self-check Batten ships, run against Batten's own tree.
///
/// **THE TREE, NOT THE HOST'S SESSION.** The `transcript` check reads
/// `.claude/.transcript.jsonl`, a link the host points at its own live session
/// log: absent on every CI runner, and torn locally whenever a container reclaim
/// interrupts a write (measured 2026-09-30: three undecodable lines, one per
/// reclaim). Counting it here made local `verify` red in exactly the sessions CI
/// cannot reproduce, over a file no commit can repair. Its verdicts are pinned by
/// the three `transcript` cases below, torn, absent and readable alike.
#[test]
fn this_repository_is_healthy() {
    let repo = common::committed_repo().to_path_buf();
    let output =
        crate::common::run_in_output(&repo, ["doctor", "--json"]).expect("run batten doctor");
    let report: batten_facts::json::Value =
        batten_facts::json::from_slice(&output.stdout).expect("the report is JSON");
    let checks = report["checks"].as_array().expect("checks");
    // Excluding a check this run never saw would pass vacuously.
    let transcript = checks
        .iter()
        .find(|check| check["name"] == "transcript")
        .expect("doctor reports the transcript check");
    let failing: Vec<&batten_facts::json::Value> = checks
        .iter()
        .filter(|check| check["ok"] != true && check["name"] != "transcript")
        .map(|check| &check["name"])
        .collect();
    assert!(
        failing.is_empty(),
        "this repository fails its own doctor: {failing:?}"
    );
    if transcript["ok"] == true {
        assert_eq!(
            output.status.code(),
            Some(0),
            "every check ok, yet doctor did not exit 0"
        );
    }
}

// --- the declared evidence capability (CLOUD-1035) ---------------------------

/// A repository whose configured transcript holds `body`.
fn with_transcript(name: &str, body: Option<&str>) -> PathBuf {
    let dir = scratch(
        name,
        true,
        Some("version = 1\n\n[transcript]\npath = \"session.jsonl\"\nharness = \"claude-code\"\n"),
    );
    if let Some(body) = body {
        common::write(&dir, "session.jsonl", body);
    }
    dir
}

/// An undecodable transcript is named, and the run is still not a policy verdict.
///
/// **The exit code is the row that stops this becoming a deny channel.** An
/// unreadable transcript is an environment fact, and a `2` here would be read by
/// a mediating harness as a refusal. CLOUD-1035's acceptance says "exits 0"; the
/// landed contract is that a failing check exits `1` like every other one, and
/// what actually matters — never `Violation` — is asserted directly rather than
/// inferred from a number.
#[test]
fn an_undecodable_transcript_is_named_and_never_a_policy_verdict() {
    let dir = with_transcript(
        "doctor-transcript-torn",
        Some("{\"type\":\"user\"}\nnot json at all\n"),
    );
    let output = doctor(&dir, &[]);
    assert!(
        stdout(&output).contains("transcript failed transcript-unreadable"),
        "got: {}",
        stdout(&output)
    );
    assert_ne!(
        output.status.code(),
        Some(2),
        "a diagnostic must never render a policy verdict"
    );
    // POINTER-ONLY: the capability carries a `<label>:<line>`, and none of it
    // reaches the report. Asserted over the line number rather than the path,
    // because the path is the one part a reader could reconstruct anyway.
    assert!(
        !stdout(&output).contains("session.jsonl:"),
        "the reason id must not republish the pointer: {}",
        stdout(&output)
    );
}

/// A configured-but-absent transcript is `ok`, on the committed config's own
/// terms — `batten.toml` states absent is ordinary and changes no verdict.
#[test]
fn a_configured_but_absent_transcript_is_ok() {
    let dir = with_transcript("doctor-transcript-absent", None);
    let output = doctor(&dir, &[]);
    assert!(
        stdout(&output).contains("transcript ok"),
        "got: {}",
        stdout(&output)
    );
}

/// THE ANTI-VACUITY TWIN. Without it, the failing case above is satisfied by a
/// check that reports `transcript-unreadable` over every transcript there is.
#[test]
fn a_present_and_readable_transcript_is_ok() {
    let dir = with_transcript(
        "doctor-transcript-present",
        Some("{\"type\":\"user\",\"message\":{\"role\":\"user\"}}\n"),
    );
    let output = doctor(&dir, &[]);
    assert!(
        stdout(&output).contains("transcript ok"),
        "got: {}",
        stdout(&output)
    );
}

/// A repository that never named a transcript emits NO row, which is the arm
/// that keeps the check a diagnosis rather than a fixed line everyone carries.
/// `a_healthy_repository_exits_zero`'s golden is the other half of this: it
/// declares no transcript and still lists exactly six checks.
#[test]
fn an_unconfigured_transcript_emits_no_check_at_all() {
    let dir = scratch(
        "doctor-transcript-unconfigured",
        true,
        Some("version = 1\n"),
    );
    let output = doctor(&dir, &[]);
    assert!(
        !stdout(&output).contains("transcript"),
        "an undeclared capability is not a missing one: {}",
        stdout(&output)
    );
}

// --- doctor egress: would the agent proxy carry this container? (CLOUD-1399) --

/// Run `doctor egress` with a fully controlled proxy environment.
///
/// **Every one of the four spellings is removed before any is set**, and that is
/// the property the suite is worthless without: this container exports
/// `HTTPS_PROXY` and a `NO_PROXY` with no GitHub host, so a case that set only
/// what it cared about would be answering about the machine. It is the same
/// reasoning `mise-tasks/egress-check.sh` follows by taking both values as
/// arguments — and the reason `container-preflight` was wrong, since it read a
/// value `mise` had already corrected.
/// The `state` `doctor egress -J` names, under `proxy` and `no_proxy`.
fn egress_state(dir: &Path, proxy: Option<&str>, no_proxy: Option<&str>) -> String {
    let mut command = batten();
    command.arg("doctor").arg("egress").arg("-J");
    for name in ["HTTPS_PROXY", "https_proxy", "NO_PROXY", "no_proxy"] {
        command.env_remove(name);
    }
    if let Some(value) = proxy {
        command.env("HTTPS_PROXY", value);
    }
    if let Some(value) = no_proxy {
        command.env("NO_PROXY", value);
    }
    let json = command
        .current_dir(dir)
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor egress -J");
    let parsed: batten_facts::json::Value =
        batten_facts::json::from_str(&stdout(&json)).expect("the data channel is parseable");
    parsed["state"].as_str().unwrap_or_default().to_owned()
}

fn egress(dir: &Path, proxy: Option<&str>, no_proxy: Option<&str>) -> Output {
    let mut command = batten();
    command.arg("doctor").arg("egress");
    for name in ["HTTPS_PROXY", "https_proxy", "NO_PROXY", "no_proxy"] {
        command.env_remove(name);
    }
    if let Some(value) = proxy {
        command.env("HTTPS_PROXY", value);
    }
    if let Some(value) = no_proxy {
        command.env("NO_PROXY", value);
    }
    command
        .current_dir(dir)
        .env_remove("BATTEN_STRICTNESS")
        .env_remove("BATTEN_FAIL_ON_WARNING")
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor egress")
}

#[test]
fn an_unproxied_container_is_ok() {
    let dir = scratch("egress-none", true, Some("version = 1\n"));
    let output = egress(&dir, None, None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn an_unrelated_no_proxy_says_nothing_without_a_proxy() {
    // A developer machine that has ever exported NO_PROXY must not be reported
    // as fenced-or-not: with no proxy in play there is nothing to fence.
    let dir = scratch("egress-none-list", true, Some("version = 1\n"));
    let output = egress(&dir, None, Some("localhost,127.0.0.1,.internal"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn a_total_bypass_is_the_only_other_ok() {
    let dir = scratch("egress-star", true, Some("version = 1\n"));
    let output = egress(&dir, Some("http://proxy:8080"), Some("*"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn a_total_bypass_is_honoured_among_other_entries() {
    let dir = scratch("egress-star-list", true, Some("version = 1\n"));
    let output = egress(
        &dir,
        Some("http://proxy:8080"),
        Some("localhost,*,.internal"),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn fencing_only_the_github_hosts_is_partial() {
    // The state that reads as health. The toolchain resolves, so nothing
    // downstream fails loudly, and every other request is still carried.
    let dir = scratch("egress-partial", true, Some("version = 1\n"));
    let output = egress(
        &dir,
        Some("http://proxy:8080"),
        Some("api.github.com,objects.githubusercontent.com"),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress failed egress-partial");
}

#[test]
fn this_containers_own_shape_is_partial_once_mise_has_corrected_it() {
    // Measured 2026-09-03: `mise.toml`'s `[env]` prepends the GitHub hosts, and
    // this is the value a task run under `mise` then grades. It answered `ok`
    // before the split, which is what let a commit delete the rest of the fence.
    let dir = scratch("egress-this-container", true, Some("version = 1\n"));
    let output = egress(
        &dir,
        Some("http://127.0.0.1:33137"),
        Some("api.github.com,pypi.org"),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress failed egress-partial");
}

#[test]
fn a_wildcard_entry_is_neither_a_total_bypass_nor_a_fence_for_the_bare_host() {
    // TWO TRAPS IN ONE INPUT, and it is the case most likely to be "fixed" wrongly.
    //
    // `*.api.github.com` contains a `*`, so a wildcard matched as a SUBSTRING
    // would read it as a total bypass. It is not: `bypassed` compares whole
    // entries. This container's own ambient list carries `*.svc.cluster.local`,
    // so that trap is reachable rather than theoretical.
    //
    // And it does not fence the BARE host either — `*.api.github.com` covers
    // subdomains, not `api.github.com` itself, which is how curl and every client
    // in this class read it. So the honest verdict is `unfenced`.
    //
    // THIS IS WHERE THIS VERB AND `mise-tasks/egress-check.sh` DISAGREE, and the
    // disagreement is deliberate rather than drift, because the two have different
    // SUBJECTS. That task grades what mise's release resolver will do and matches
    // `api.github.com` generously, on the stated grounds that some client honours
    // some spelling — so it reads this input as fenced. This verb grades what
    // BATTEN will do, and the authority for that is `fetch::proxy_for`, the code
    // that carries the request. Asking the carrier rather than re-deriving its
    // list semantics is the whole reason `fetch::is_direct` exists; making either
    // one match the other would put a second authority in front of one of the two
    // subjects.
    //
    // WITH NO LIVE CREDENTIAL THE PROXY IS THE ROUTE (#1276, admitted by the
    // owner): unfenced is a failure only while a credential would go direct.
    let dir = scratch("egress-wildcard-host", true, Some("version = 1\n"));
    let output = egress(&dir, Some("http://proxy:8080"), Some("*.api.github.com"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
    // ROUTED, NOT A TOTAL BYPASS: both read `egress ok`, so the data channel's
    // state is what still tells the substring-wildcard trap apart, which would
    // read this list as bypassing everything (`unproxied`).
    assert_eq!(
        egress_state(&dir, Some("http://proxy:8080"), Some("*.api.github.com")),
        "routed"
    );
}

/// Fails by: an unfenced proxy passed while a LIVE credential would go
/// direct, through the binary rather than `egress_of`'s closure. The credential
/// is proved live by a fresh receipt for its value, which is what
/// `credential_usable` reads before it would probe (#1276).
#[test]
fn a_live_credential_with_an_unfenced_proxy_still_fails() {
    const TOKEN: &str = "egress-live-credential-token";
    let config = "version = 1\n\n[credential]\n\
                  probe_url = \"https://api.github.com/rate_limit\"\n\
                  names = [\"BATTEN_EGRESS_TEST_TOKEN\"]\n";
    let dir = scratch("egress-live-credential", true, Some(config));
    let receipts = dir.join(".git").join("batten-receipts");
    std::fs::create_dir_all(&receipts).expect("the receipt store");
    std::fs::write(
        receipts.join(format!(
            "credential.{}",
            batten::digest::sha256_hex(TOKEN.as_bytes())
        )),
        "live\n",
    )
    .expect("the receipt");
    let mut command = batten();
    command.arg("doctor").arg("egress");
    for name in ["HTTPS_PROXY", "https_proxy", "NO_PROXY", "no_proxy"] {
        command.env_remove(name);
    }
    let output = command
        .env("HTTPS_PROXY", "http://proxy:8080")
        .env("NO_PROXY", "localhost,127.0.0.1")
        .env("BATTEN_EGRESS_TEST_TOKEN", TOKEN)
        .current_dir(&dir)
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor egress");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress failed egress-unfenced");
}

#[test]
fn a_proxy_with_no_github_fence_is_unfenced() {
    // No live credential, so the proxy is the route (#1276, admitted).
    let dir = scratch("egress-unfenced", true, Some("version = 1\n"));
    let output = egress(&dir, Some("http://proxy:8080"), Some("localhost,127.0.0.1"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn a_proxy_with_an_empty_no_proxy_is_unfenced() {
    // No live credential, so the proxy is the route (#1276, admitted).
    let dir = scratch("egress-unfenced-empty", true, Some("version = 1\n"));
    let output = egress(&dir, Some("http://proxy:8080"), Some(""));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn the_data_channel_emits_a_document_even_when_unproxied() {
    // JSON that is sometimes absent is unparseable, so the document is
    // unconditional — including on the passing arm, which is the one a caller is
    // most likely to meet and the one an `if` would have skipped.
    let dir = scratch("egress-json-ok", true, Some("version = 1\n"));
    let output = egress(&dir, None, None);
    let mut command = batten();
    command.arg("doctor").arg("egress").arg("-J");
    for name in ["HTTPS_PROXY", "https_proxy", "NO_PROXY", "no_proxy"] {
        command.env_remove(name);
    }
    let json = command
        .current_dir(&dir)
        .streamed_output()
        .expect("run batten doctor egress -J");
    assert_eq!(json.status.code(), Some(0), "{json:?}");
    let parsed: batten_facts::json::Value =
        batten_facts::json::from_str(&stdout(&json)).expect("the data channel is parseable");
    assert_eq!(parsed["state"], "unproxied", "{parsed:?}");
    // The pointer channel and the data channel agree about the same verdict.
    assert_eq!(stdout(&output).trim(), "egress ok");
}

#[test]
fn the_data_channel_names_the_failing_state() {
    let dir = scratch("egress-json-partial", true, Some("version = 1\n"));
    let mut command = batten();
    command.arg("doctor").arg("egress").arg("-J");
    for name in ["HTTPS_PROXY", "https_proxy", "NO_PROXY", "no_proxy"] {
        command.env_remove(name);
    }
    let json = command
        .env("HTTPS_PROXY", "http://proxy:8080")
        .env("NO_PROXY", "api.github.com")
        .current_dir(&dir)
        .streamed_output()
        .expect("run batten doctor egress -J");
    assert_eq!(json.status.code(), Some(1), "{json:?}");
    let parsed: batten_facts::json::Value =
        batten_facts::json::from_str(&stdout(&json)).expect("the data channel is parseable");
    assert_eq!(parsed["state"], "partial", "{parsed:?}");
}

#[test]
fn the_lowercase_spellings_are_honoured() {
    // Every client in this class resolves lower case first, then upper. A reader
    // that only knew the upper-case names would report a proxied container as
    // unproxied.
    //
    // No live credential, so the proxy is the route (#1276, admitted): `ok`,
    // and the data channel names it `routed` — a reader blind to the lower-case
    // names would say `unproxied` instead.
    let dir = scratch("egress-lowercase", true, Some("version = 1\n"));
    let run = |json: bool| {
        let mut command = batten();
        command.arg("doctor").arg("egress");
        if json {
            command.arg("-J");
        }
        for name in ["HTTPS_PROXY", "https_proxy", "NO_PROXY", "no_proxy"] {
            command.env_remove(name);
        }
        command
            .env("https_proxy", "http://proxy:8080")
            .env("no_proxy", "localhost")
            .current_dir(&dir)
            .streamed_output()
            .expect("run batten doctor egress")
    };
    let output = run(false);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output).trim(), "egress ok");
    let parsed: batten_facts::json::Value =
        batten_facts::json::from_str(&stdout(&run(true))).expect("the data channel is parseable");
    assert_eq!(parsed["state"], "routed", "{parsed:?}");
}

#[test]
fn the_verdict_never_carries_the_values_it_read() {
    // Non-negotiable rule 4: a pointer, never the payload. A `NO_PROXY` list is
    // long, machine-specific and would defeat the byte-stability §6 requires —
    // and it is exactly what a reader would be tempted to dump here.
    let dir = scratch("egress-pointer-only", true, Some("version = 1\n"));
    let secret_looking = "api.github.com,internal.corp.example,10.0.0.0/8";
    let output = egress(
        &dir,
        Some("http://proxy.internal:8080"),
        Some(secret_looking),
    );
    let seen = stdout(&output);
    assert!(!seen.contains("internal.corp.example"), "{seen}");
    assert!(!seen.contains("proxy.internal"), "{seen}");
    assert_eq!(seen.trim(), "egress failed egress-partial");
}

/// AGENTS.md MUST NOT EQUATE `doctor session` WITH "SAFE TO END?" (CLOUD-1476).
///
/// The verb answers whether declared tasks are open — a real object, and it
/// answers it correctly. What it cannot answer is whether landed work FUNCTIONS,
/// which is not an object a gate resolves over at all (non-negotiable rule 3).
/// So a line promising it settles "safe to end?" promises something no mechanism
/// here can deliver, and the failure is in the promise rather than in the verb.
///
/// Measured 2026-09-05: asked whether it was safe to archive, an agent ran this
/// verb, read `0 of 16 declared task(s) open`, and reported safe over work that
/// was merged and broken — `main` declared config keys the released binary could
/// not parse, so the one-line Setup script's second half failed. The owner's own
/// container diagnostic found it; this verb reported clean and was cited.
///
/// This case is the wording only. Whether a reader draws the right conclusion is
/// a judgement and is deliberately ungated — the same bound
/// `.claude/rules/scanning.md` records for its own suitability axis.
#[test]
fn agents_md_does_not_promise_that_this_verb_answers_whether_the_work_works() {
    let agents = batten::fsio::stream::source_text(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("AGENTS.md"),
    )
    .expect("AGENTS.md is readable");

    assert!(
        !agents.contains(r#""safe to end?" is"#),
        "AGENTS.md equates `batten doctor session` with the broadest question a \
         session can ask. It answers whether declared work is unsaved; it has no \
         object to decide `does it work?` over, and a reader arriving on the \
         reclaim question reads the quoted phrase as the general one."
    );
    // THE ANTI-VACUITY HALF. Without it the assertion above is satisfied by
    // deleting the sentence, which loses the reclaim-survival answer the
    // paragraph exists to give — so the file must still route the question the
    // verb DOES answer to the verb.
    assert!(
        agents.contains(r#""unsaved?" is `batten doctor session`"#),
        "the paragraph must still send the unsaved question to the verb that answers it"
    );
}

// --- what plan mode refused, counted (CLOUD-2292) ----------------------------

/// A repository enabling the two presets whose refusals these cases tell apart:
/// `claude-code-cloud` (plan mode) and `trunk-based` (a forced push).
fn gaps_fixture(name: &str) -> PathBuf {
    common::Fixture::new(name)
        .config(
            "version = 1\n\n\
             [[rule]]\nid = \"cloud\"\nkind = \"policy\"\nscope = \"mediated_call\"\n\
             preset = \"claude-code-cloud\"\nseverity = \"deny\"\n\n\
             [[rule]]\nid = \"trunk\"\nkind = \"policy\"\nscope = \"mediated_call\"\n\
             preset = \"trunk-based\"\nseverity = \"deny\"\n",
        )
        .git()
        .base_commit()
        .build()
}

/// One `PreToolUse` shell call in `mode`, adjudicated in a Claude Code cloud
/// session (the plan-mode preset's detection); returns what the host saw.
fn adjudicate_shell(dir: &Path, mode: &str, command: &str) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "permission_mode": mode,
        "tool_name": "Bash",
        "tool_input": { "command": command },
    })
    .to_string();
    let outcome = common::in_process()
        .args(["adjudicate", "--harness", "claude-code"])
        .env(common::CLOUD_SESSION.0, common::CLOUD_SESSION.1)
        .current_dir(dir)
        .stdin_text(&payload)
        .output()
        .expect("an in-process run answers");
    format!("{}{}", stdout(&outcome), common::stderr(&outcome))
}

/// Every byte under `path`, whatever its layout inside.
fn read_all(path: &Path, into: &mut String) {
    if path.is_dir() {
        for entry in fs::read_dir(path).expect("a store directory") {
            read_all(&entry.expect("an entry").path(), into);
        }
    } else if let Ok(text) = batten::fsio::stream::source_text(path) {
        into.push_str(&text);
    }
}

fn gaps(dir: &Path) -> String {
    let outcome = crate::common::run_in_output(dir, ["doctor", "gaps"]).expect("run");
    assert!(outcome.status.success(), "{}", common::stderr(&outcome));
    stdout(&outcome)
}

#[test]
fn two_plan_mode_refusals_of_one_program_are_one_line_counted_twice() {
    let dir = gaps_fixture("gaps-counted");
    for _ in 0..2 {
        let said = adjudicate_shell(&dir, "plan", "python3 tools/x.py");
        assert!(said.contains("plan write refused"), "the premise: {said}");
    }
    let report = gaps(&dir);
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines.len(), 1, "{report}");
    assert!(
        lines[0].starts_with("plan write refused at python3 2 last "),
        "{report}"
    );
}

#[test]
fn a_refusal_by_another_rule_records_nothing() {
    let dir = gaps_fixture("gaps-other-rule");
    let said = adjudicate_shell(&dir, "default", "git push --force origin main");
    assert!(said.contains("trunk push forced"), "the premise: {said}");
    assert_eq!(gaps(&dir), "", "only plan mode's refusals are counted");
}

#[test]
fn the_gap_record_holds_no_argument_text() {
    let dir = gaps_fixture("gaps-pointer-only");
    let secret = "s3cr3t-argument-text";
    let said = adjudicate_shell(&dir, "plan", &format!("python3 tools/x.py {secret}"));
    assert!(said.contains("plan write refused"), "the premise: {said}");
    let mut stored = String::new();
    read_all(
        &dir.join(".git/batten-journals/counted-refusal"),
        &mut stored,
    );
    assert!(
        stored.contains("python3"),
        "the program is recorded: {stored}"
    );
    assert!(!stored.contains(secret), "the argv is not: {stored}");
    assert!(!stored.contains("tools/x.py"), "nor any operand: {stored}");
    assert!(!gaps(&dir).contains(secret));
}

// --- plain doctor judges the hook wiring (CLOUD-2676) --------------------------

#[test]
fn plain_doctor_fails_hook_wiring_on_an_unwired_checkout() {
    // Built by hand rather than through `scratch`, which seeds the wiring.
    let dir = common::scratch_outside_tree("batten-doctor-e2e", "hook-wiring-unwired");
    crate::common::init_main(&dir);
    common::write(&dir, "batten.toml", "version = 1\n");
    let output = doctor(&dir, &[]);
    let out = stdout(&output);
    assert!(
        out.contains("hook-wiring failed hook-wiring-unwired"),
        "plain doctor runs the wiring census: {out}"
    );
    assert_eq!(output.status.code(), Some(1), "{out}");
}

#[test]
fn plain_doctor_ignores_a_merged_home_registration() {
    let dir = scratch("hook-wiring-merged-home", true, Some("version = 1\n"));
    let home = common::scratch_outside_tree("batten-doctor-e2e", "hook-wiring-home");
    common::write(
        &home,
        ".claude/settings.json",
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"batten adjudicate --harness claude-code"}]}]}}"#,
    );
    let plain = doctor_with_home(&dir, &home, &[]);
    let out = stdout(&plain);
    assert!(out.contains("hook-wiring ok"), "{out}");
    assert_eq!(plain.status.code(), Some(0), "{out}");

    let hooks = doctor_with_home(&dir, &home, &["hooks", "--json"]);
    assert_eq!(hooks.status.code(), Some(1));
    let report: batten_facts::json::Value = batten_facts::json::from_str(&stdout(&hooks)).unwrap();
    let merged = report["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|harness| harness["findings"].as_array().unwrap().iter())
        .any(|finding| {
            finding["reason"] == "hook-wiring-merged-registration"
                && finding["file"] == "~/.claude/settings.json"
        });
    assert!(merged, "doctor hooks keeps the merged finding: {report}");
}

fn doctor_with_home(dir: &Path, home: &Path, extra: &[&str]) -> Output {
    crate::common::in_process()
        .arg("doctor")
        .args(extra)
        .current_dir(dir)
        .env("HOME", home)
        .env_remove("CLAUDE_PID")
        .env_remove("BATTEN_STRICTNESS")
        .env_remove("BATTEN_FAIL_ON_WARNING")
        .env_remove("BATTEN_CONFIG_FROM")
        .streamed_output()
        .expect("run batten doctor")
}
