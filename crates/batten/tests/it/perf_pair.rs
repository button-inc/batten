//! The paired measurement's contract, over the compiled engine (CLOUD-875).
//!
//! # Why this tier
//!
//! `crates/batten/src/perf.rs` unit-tests the skip predicate directly, which is
//! the right home for it: the predicate is pure, and keeping it exercisable
//! without a build is the whole reason it is separable from the measurement.
//! What those cases cannot establish is that the BINARY answers the way a caller
//! reads it: a skip must exit 0 and print no record, and only a could-not-look
//! may be non-zero. Nothing below the boundary can assert that.
//!
//! **The caller that forced this contract is retired, and the contract is not**
//! (CLOUD-1163 unit 10). `mise-tasks/perf-gate.sh` redirected this command to a
//! file and told a skip from a measurement **by looking for `^arm=`, never by a
//! second exit code**, because flattening the two "would make a shallow clone
//! indistinguishable from a branch that made the hook slower, which is the
//! difference `verify` needs in order to tell 'fix your change' from 'fix your
//! checkout'." `perf gate` makes that a variant rather than a reading — but `perf
//! pair` is still invoked alone whenever the noise floor is re-measured, and this
//! is the tier that holds it to answering the same way.
//!
//! # What is deliberately not here
//!
//! The measurement itself needs two release builds and a worktree, so it is not
//! exercised — the predecessor suite made the same call for the same reason.
//! `perf_compare.rs` covers the decision over the records.
//!
//! # The retirement ledger
//!
//! `mise-tasks/perf-pair.sh` and `tests/perf-pair.bats` are retired here under
//! CLOUD-1059. The rows below are what `shell retire partial`'s arm C reads.
//!
//! WHY IT WAS MIGRATED AT ALL, which is the campaign working on its author a
//! second time (after `semver`). CLOUD-875 is a repair to the SKIP, and making it
//! meant editing an authored shell rule, which `shell edit refused` refuses with
//! no override route. It is also a repair a shell skip could not express: the
//! widened set is DERIVED from the loaded config — every path a `policy` row
//! registers — rather than written down, and that is exactly what a `grep -cE`
//! over a literal alternation cannot do.
//
// The file granularity: each deleted path, and the two successors that hold what
// it held.
//
// changed: mise-tasks/perf-pair.sh crates/batten/src/perf.rs kind:verb crates/batten/tests/it/perf_pair.rs
// changed: tests/perf-pair.bats crates/batten/src/perf.rs kind:verb crates/batten/tests/it/perf_pair.rs
//
// The case granularity. Six of the eleven were TEXT ASSERTIONS OVER SHELL — they
// grepped the task's own source for a spelling — and a Rust port does not merely
// re-implement them, it makes most of them unrepresentable. That is `subsumed`
// rather than `carried`, and the distinction is the honest one: the property
// still holds, but nothing is checking a string any more because there is no
// string to check.
//
// subsumed: "no arm is measured in the checkout — a stale binary must not read HEAD's config" crates/batten/src/perf.rs kind:verb
// subsumed: "every arm is measured in the pinned fixture repo" crates/batten/src/perf.rs kind:verb
// subsumed: "the wired arms pin their binary per arm, not by resolution order" crates/batten/src/perf.rs kind:verb
// subsumed: "the helper cannot reach an arm's binary except through its parameter" crates/batten/src/perf.rs kind:verb
// subsumed: "each wired arm runs in its OWN tree, which is what replaced the cd" crates/batten/src/perf.rs kind:verb
// subsumed: "failures are not ignored — a broken binary is timeable and must not pass" crates/batten/src/perf.rs kind:verb
//
// The arm census. `path measure wrong` still budgets the paths, and the port must still
// pair every one of them — but the assertion moved from counting `^pair ` lines
// in a shell file to the plan the module builds.
//
// carried: "every path path measure wrong budgets is paired here" crates/batten/tests/it/perf_pair.rs
//
// The worktree recovery, and this pair is the most interesting entry in the
// ledger. Both cases guarded a MEASURED defect (2026-08-14): `git worktree add`
// leaves an admin entry under the git dir, this gate is killed routinely, and a
// killed run left the entry with its directory gone — after which every later
// `verify` in the clone failed at "could not create a worktree", having measured
// nothing. The predecessor answered with a prune-before-add recovery, and these
// two cases pinned it.
//
// The port does not carry that recovery, because it does not create a worktree:
// `git::materialize_rev` writes the base tree out instead, so there is no admin
// entry to leak and nothing to prune. `subsumed` rather than `carried` is the
// honest arm — the property still holds, and it holds by construction, which is
// why no case replaces them.
//
// subsumed: "a leaked worktree entry cannot wedge the next run: prune precedes add" crates/batten/src/perf.rs kind:verb
// subsumed: "the recovery prunes rather than removing, so a live worktree is untouched" crates/batten/src/perf.rs kind:verb
//
// And the two the ticket is about. `changed`, not `carried`: the predicate is
// deliberately WIDER than the one it replaces, which is the whole of CLOUD-875.
//
// changed: "the skip is keyed to the paths that can change the binary" crates/batten/src/perf.rs kind:verb the key is deliberately wider: crate source and the manifests bound four of the five arms, but `wired` adjudicates against the committed config, so the config and every path a `policy` row registers are consulted too. That is CLOUD-875, and a `carried` arm would claim the predicate is the same one.
// changed: "the skip also sees the wiring, not only the binary" crates/batten/src/perf.rs kind:verb the wiring half is no longer two literal paths but the set `Harness::wiring` already declares, so a repository wired to another host is covered by the same predicate rather than by a second list nobody updated.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use batten::perf::{
    PAIR_PROFILE_DIR, base_arm_is_built, base_binary, base_target_dir, built_for, perf_dir,
};
use common::{Fixture, run, stdout};

/// A checkout with a committed base and nothing after it, so HEAD IS its merge
/// base — the one skip path reachable without a network or a second commit.
fn repo(name: &str) -> std::path::PathBuf {
    Fixture::new(name)
        // `version = 1` since CLOUD-2188: the base ref defaults to the declared
        // trunk, so `pair` reads the authority before it can skip.
        .config("version = 1\n\n[[rule]]\nid = \"noop\"\nkind = \"forbid\"\nglob = \"*.nothing\"\npattern = \"x\"\nseverity = \"warn\"\nscope = \"tree\"\n")
        .git()
        .base_commit()
        .build()
}

#[test]
fn a_skip_exits_zero_and_prints_no_record() {
    // THE CONTRACT `perf-gate.sh` READS, and the reason this tier exists. It
    // greps `^arm=` to tell a skip from a measurement, so a skip that exited
    // non-zero would be reported as "the paired measurement did not complete" and
    // a skip that printed a record would be handed to `perf-compare` as a
    // comparison of nothing.
    let repo = repo("perf-pair-skip");
    let output = run(&repo, &["perf", "pair"]);
    assert!(
        output.status.success(),
        "a skip is a pass: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let said = stdout(&output);
    assert!(
        !said.lines().any(|line| line.starts_with("arm=")),
        "a skip prints no record: {said}"
    );
}

#[test]
fn the_skip_says_why_rather_than_only_that() {
    // CLOUD-875 §5. The predecessor's line claimed "neither the binary nor its
    // wiring changed" having consulted neither the config nor the modules — a
    // sentence wider than its evidence, which is how the next surface added
    // outside the set stays silent instead of visible.
    let repo = repo("perf-pair-skip-names");
    let said = stdout(&run(&repo, &["perf", "pair"]));
    assert!(said.contains("Nothing measured."), "{said}");
}

/// `perf measure` builds the repository it was asked about, and no other
/// (CLOUD-2025).
///
/// The fixture carries no `Cargo.toml` and lives under `target/tmp`, INSIDE this
/// checkout. Without `--manifest-path`, cargo walked up from it and built this
/// checkout's release binary instead — 634 CPU-seconds of `rustc` inside
/// `pointer_only`'s sweep on a lap whose prune had evicted `target/release`, and
/// then a bail anyway, because the binary landed in the enclosing tree's
/// `target/` rather than the fixture's. A stub `cargo` first on `PATH` records the
/// argv and refuses, so this case builds nothing either way.
///
/// COMPILED ON EVERY TARGET, and the off-unix contract is stated here rather than
/// gated away (`policy/cfg-gated-test.rego`). A `#!/bin/sh` stub cannot stand in
/// for `cargo.exe`, so off unix the real cargo runs — and with the manifest pinned
/// it refuses the fixture's absent `Cargo.toml` at once, which is still the verb
/// failing without building anything.
#[test]
fn a_measurement_builds_the_repository_it_was_asked_about() {
    let repo = repo("perf-measure-confined");
    let bin = repo.join("stub-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let recorded = repo.join("cargo-argv");
    let stub = bin.join("cargo");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nexit 1\n",
            recorded.display()
        ),
    )
    .unwrap();
    make_executable(&stub);
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(
            &batten_ambient::host::var("PATH")
                .map(std::ffi::OsString::from)
                .unwrap(),
        )),
    )
    .unwrap();

    let output = crate::common::in_process()
        .args(["perf", "measure"])
        .current_dir(&repo)
        .env("PATH", path)
        .streamed_output()
        .expect("run perf measure");
    assert!(
        !output.status.success(),
        "a build that failed is could-not-look, never a measurement"
    );
    if !cfg!(unix) {
        return;
    }

    let argv = batten::fsio::stream::source_text(&recorded).expect("perf measure ran cargo");
    let argv: Vec<&str> = argv.lines().collect();
    let manifest = repo
        .canonicalize()
        .unwrap()
        .join("Cargo.toml")
        .to_string_lossy()
        .into_owned();
    assert!(
        argv.windows(2)
            .any(|pair| pair[0] == "--manifest-path" && pair[1] == manifest),
        "the build must name the measured repository's own manifest ({manifest}), or cargo \
         walks up and builds whatever workspace encloses it: {argv:?}"
    );
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod the stub");
}

#[cfg(not(unix))]
fn make_executable(_path: &std::path::Path) {}

#[test]
fn the_verb_is_reachable_and_declares_its_flag() {
    // The surface half: a verb nothing can invoke is the same as no verb, and
    // `--null` is what keeps `perf-compare`'s threshold re-measurable rather than
    // a number in a comment.
    let repo = repo("perf-pair-surface");
    let said = stdout(&run(&repo, &["perf", "pair", "--help"]));
    assert!(said.contains("--null"), "{said}");
}

#[test]
fn perf_is_a_noun_that_performs_no_default_action() {
    // House-style §2, and `surface::is_noun`'s other half. A bare noun lists its
    // sub-verbs rather than doing something.
    let repo = repo("perf-noun");
    let output = run(&repo, &["perf"]);
    assert!(
        !output.status.success(),
        "a bare noun is a usage error, not an action"
    );
}

/// Stage a base arm as a completed build for `sha`, and answer with the binary
/// it wrote.
///
/// The bytes are a marker rather than an executable: every case below asks
/// whether the engine will REACH for this path, which is decided before anything
/// runs it.
fn stage_base_arm(repo: &std::path::Path, sha: &str) -> std::path::PathBuf {
    let cache = &batten::run_cache::ParseCache::off();
    let bin = base_binary(&perf_dir(cache, repo), sha);
    std::fs::create_dir_all(
        bin.parent()
            .expect("the binary sits under the pair profile's directory"),
    )
    .expect("stage the base arm's target directory");
    std::fs::write(&bin, b"a previously built base arm").expect("stage the base arm's binary");
    // A base build names the key it was built for (CLOUD-2068); a staged arm that
    // stands for one does the same.
    std::fs::write(built_for(&perf_dir(cache, repo), sha), sha).expect("mark the base arm built");
    bin
}

/// A base arm built from ANOTHER merge base is not this one's, and is rebuilt.
///
/// THE DISCRIMINATOR (CLOUD-1331 §7). Without the key the two directories are one
/// path, so the previous merge base's binary is handed to hyperfine as this
/// branch's baseline and the ratio is a comparison of two unrelated commits — a
/// wrong verdict that looks exactly like a right one, which is the class this
/// repository keeps re-meeting.
///
/// SHOWN ABLE TO FAIL by the mutation that is the natural wrong implementation:
/// drop `format!("base-{base_sha}")` back to a constant `"base-target"` in
/// `perf::base_target_dir` and this case goes red, while every other case in this
/// file stays green.
#[test]
fn a_base_arm_from_another_merge_base_is_not_reused() {
    let cache = batten::run_cache::ParseCache::off();
    let repo = repo("perf-pair-base-key");
    let built = "1111111111111111111111111111111111111111";
    let wanted = "2222222222222222222222222222222222222222";
    let stale = stage_base_arm(&repo, built);

    assert!(
        base_arm_is_built(&batten_fsio::disk::Disk, &perf_dir(&cache, &repo), built),
        "the fixture must actually stage an arm, or this case asserts nothing"
    );
    assert!(
        !base_arm_is_built(&batten_fsio::disk::Disk, &perf_dir(&cache, &repo), wanted),
        "an arm built from {built} is not an arm built from {wanted}"
    );
    assert_ne!(
        base_binary(&perf_dir(&cache, &repo), wanted),
        stale,
        "the two bases must not resolve to one path — that is the whole refusal"
    );
}

/// A base arm built from THIS merge base is reused, and cargo is not spawned.
///
/// The saving half. `measure` guards the `build(&base_tree, …)` call on exactly
/// this predicate, so a `true` here IS "no cargo runs for the base arm" — which
/// is what makes the job's `Compiling` count for that arm zero on a run whose
/// merge base matches its predecessor's.
#[test]
fn a_base_arm_from_this_merge_base_is_reused() {
    let cache = batten::run_cache::ParseCache::off();
    let repo = repo("perf-pair-base-reuse");
    let sha = "3333333333333333333333333333333333333333";
    let staged = stage_base_arm(&repo, sha);

    assert!(base_arm_is_built(
        &batten_fsio::disk::Disk,
        &perf_dir(&cache, &repo),
        sha
    ));
    assert_eq!(
        base_binary(&perf_dir(&cache, &repo), sha),
        staged,
        "the reused binary is the one the keyed directory holds"
    );
}

/// A directory with no binary in it is not a built arm.
///
/// This gate is killed routinely — `land` races it against `main-watch`, and the
/// harness kills a foreground command at ~2 minutes — so a base directory left
/// behind by a build that never linked is the ordinary case rather than the
/// exotic one. Reading its existence as "built" would hand hyperfine a path it
/// cannot execute and report the could-not-look as a measurement.
#[test]
fn a_base_directory_with_no_binary_is_not_a_built_arm() {
    let cache = batten::run_cache::ParseCache::off();
    let repo = repo("perf-pair-base-partial");
    let sha = "4444444444444444444444444444444444444444";
    std::fs::create_dir_all(base_target_dir(&perf_dir(&cache, &repo), sha).join(PAIR_PROFILE_DIR))
        .expect("stage a killed build's leftovers");
    assert!(
        !base_arm_is_built(&batten_fsio::disk::Disk, &perf_dir(&cache, &repo), sha),
        "an empty directory is not a build"
    );
}

/// THE ANTI-VACUITY MIRROR: a first run with nothing cached builds both arms.
///
/// Without it the three cases above are satisfied by a predicate that always
/// answers "rebuild", which would leave the measurement correct and buy nothing.
/// A checkout that has never run the pair has no keyed directory for any base, so
/// the guard in `measure` falls through to the build it always did.
#[test]
fn a_first_run_with_nothing_cached_builds_the_base_arm() {
    let cache = batten::run_cache::ParseCache::off();
    let repo = repo("perf-pair-base-cold");
    let sha = "5555555555555555555555555555555555555555";
    assert!(
        !perf_dir(&cache, &repo).join("pair").exists(),
        "the fixture must be cold, or this case asserts nothing"
    );
    assert!(
        !base_arm_is_built(&batten_fsio::disk::Disk, &perf_dir(&cache, &repo), sha),
        "a checkout that has never measured has no arm to reuse"
    );
}

/// The keyed directory is a SIBLING of the per-run one, not inside it.
///
/// CLOUD-1331's other half, and the one a key alone does not buy. `out_dir`
/// `remove_dir_all`s `<perf>/pair` at the start of every run, so a keyed
/// directory underneath it would be deleted microseconds before the base build
/// ran — which is precisely what made the restored bytes unusable on the two
/// measured CI runs. Asserting the containment directly is what keeps a later
/// tidy-up from moving it back under the wipe.
#[test]
fn the_keyed_base_directory_survives_the_per_run_wipe() {
    let cache = batten::run_cache::ParseCache::off();
    let repo = repo("perf-pair-base-lifetime");
    let sha = "6666666666666666666666666666666666666666";
    let keyed = base_target_dir(&perf_dir(&cache, &repo), sha);
    let wiped = perf_dir(&cache, &repo).join("pair");
    assert!(
        !keyed.starts_with(&wiped),
        "{} is inside {}, which every run deletes",
        keyed.display(),
        wiped.display()
    );
}

/// Every path `path measure wrong` budgets is still paired.
///
/// CARRIED from the retired suite, and the assertion had to move rather than be
/// dropped: it caught a real hole once already (CLOUD-697, where `path measure wrong`
/// budgeted four paths and the pair measured three, so `perf-compare` was blind
/// to `wired` — the entry point an agent actually waits on).
///
/// Read as a SET rather than a count, which is stronger than what it replaces:
/// the shell case compared two integers, so a path renamed on one side and added
/// on the other would have balanced out.
#[test]
fn every_path_perf_assert_budgets_is_paired() {
    // THE TABLE MOVED WITH THE GATE (CLOUD-1321). `mise-tasks/perf-assert.sh` is
    // retired onto `policy/perf-assert.rego`, so the budgets are a Rego object
    // rather than a single-quoted shell block. The OBLIGATION is unchanged and is
    // why this case survives the retirement rather than dying with the program:
    // every path the gate budgets must be a path the pair actually measures, or
    // the budget is enforced over a number nothing produces.
    let budgets = batten::fsio::stream::source_text(common::at_root("policy/perf-assert.rego"))
        .expect("the budget table is where the gate says it is");
    // READ THE BLOCK, NOT THE LINES, which is the retired case's own measured
    // lesson and still applies for a different reason: `budgets := {` shares its
    // line with the opening brace and the last entry is followed by `}` on its
    // own line, so anchoring on the braces is what keeps an entry from being lost
    // at either edge.
    let block = budgets
        .split_once("budgets := {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(block, _)| block)
        .expect("the budget table is a braced object");
    let budgeted: Vec<String> = block
        .lines()
        .filter_map(|line| {
            // `"noop": 100,` — the name is the quoted key and the value is the
            // ceiling. A line carrying anything else (a comment, a blank) yields
            // nothing rather than a bogus path.
            let (name, budget) = line.trim().split_once(':')?;
            let name = name.trim().strip_prefix('"')?.strip_suffix('"')?;
            let budget = budget.trim().trim_end_matches(',');
            (!name.is_empty()
                && name.chars().all(|c| c.is_ascii_lowercase())
                && !budget.is_empty()
                && budget.chars().all(|c| c.is_ascii_digit()))
            .then(|| name.to_owned())
        })
        .collect();
    assert!(
        !budgeted.is_empty(),
        "the budget table must parse, or this case asserts nothing"
    );

    let module = batten::fsio::stream::source_text(common::at_root("crates/batten/src/perf.rs"))
        .expect("the module is where the ledger says it is");
    for path in budgeted {
        assert!(
            module.contains(&format!("\"{path}\"")),
            "`path measure wrong` budgets `{path}` and the pair does not measure it"
        );
    }
}

/// **The default sample is at least what the null was re-measured at.**
///
/// A FLOOR, never an equality, and the difference is the whole case. Asserting
/// `== "300"` would pass any later edit back to a sample this comparison is
/// measured to fail at, so long as whoever made it moved the case too. A floor
/// says what was established rather than what is currently written.
///
/// # What was established
///
/// `perf pair --null` measures the identical binary as both arms, so every ratio
/// it produces is 1.0 plus pure noise. `REGRESSION_RATIO` records the original:
/// 2026-08-11, 100 runs after 10 warmups, spread 0.966 to 1.102. Re-measured
/// 2026-09-12 on a busier container at those same defaults the spread was 0.45
/// to 1.88 — a control at 1.88 against a 1.30 threshold, which is the gate
/// deciding about the machine. At 300 runs after 30 warmups: 0.95 to 1.145.
///
/// # Why this is a test and not only a comment
///
/// Because the number it defends is invisible in its effect. A sample too small
/// does not fail loudly — it makes a random budgeted path exceed the threshold on
/// a random run, which reads as a regression in whatever branch happened to be
/// measured. `scanner_taxonomy.rs`'s shape: the prose carries the measurement and
/// the assertion stops it evaporating. It does NOT re-run the null, for
/// `lease_namespace_premise.rs`'s reason — a case that benchmarked a real binary
/// would take minutes and would itself be the noisy measurement it is about.
#[test]
fn the_default_sample_is_at_least_what_the_null_was_remeasured_at() {
    /// The re-measured sample, below which the null is known to exceed the
    /// threshold on this class of container.
    const MEASURED_AT: u32 = 300;

    let module = batten::fsio::stream::source_text(common::at_root("crates/batten/src/perf.rs"))
        .expect("the module is where the ledger says it is");

    let declared = |name: &str| -> u32 {
        let needle = format!("const {name}: &str = \"");
        let rest = module
            .split_once(&needle)
            .unwrap_or_else(|| panic!("{name} is declared as a string constant"))
            .1;
        rest.split_once('"')
            .expect("the constant is closed")
            .0
            .parse()
            .expect("the constant is a count")
    };

    assert!(
        declared("DEFAULT_RUNS") >= MEASURED_AT,
        "the default run count is below the sample the null was re-measured at \
         ({MEASURED_AT}); at 100 runs the identical binary measured 1.88x against \
         a 1.30x threshold, so the gate decides about the machine — see CLOUD-1803"
    );
    assert!(
        declared("DEFAULT_WARMUP") >= MEASURED_AT / 10,
        "the warmups moved with the runs in the same pair of nulls, and a sample \
         grown without them re-admits the cold-start the warmups exist to drop"
    );

    // THE MEASUREMENT IS NAMED SO IT CAN BE RE-RUN, which is what separates this
    // from a bare constant somebody must trust. Both arms of the controlled pair
    // have to stay legible or the next reader re-derives instead of re-measuring.
    for evidence in ["--null", "1.88", "CLOUD-1803"] {
        assert!(
            module.contains(evidence),
            "crates/batten/src/perf.rs must keep naming {evidence:?}, so the \
             sample size reads as a measurement rather than a preference"
        );
    }
}

// ---------------------------------------------------------------------------
// The measurement end to end, over stubbed instruments (CLOUD-2509).
// ---------------------------------------------------------------------------

/// A `cargo` that builds by writing a `batten` that is the real one under
/// another name, stamped with the manifest it was asked to build so two arms
/// are never the same bytes; a `hyperfine` that writes one result per command
/// it was handed; and a `valgrind` that writes the cachegrind lines `perf`
/// parses. Each appends its argv to `instruments.log`.
///
/// Off unix a `#!/bin/sh` stub cannot stand in for a program, so the cases
/// built on this say so and assert nothing further there.
fn instruments(repo: &std::path::Path) -> std::ffi::OsString {
    let bin = repo.join("stub-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = repo.join("instruments.log");
    let cargo = format!(
        r#"#!/bin/sh
printf 'cargo %s\n' "$*" >> '{log}'
[ "$1" = clean ] && exit 0
profile=; manifest=; prev=
for word in "$@"; do
  case "$prev" in --profile) profile=$word ;; --manifest-path) manifest=$word ;; esac
  prev=$word
done
target=${{CARGO_TARGET_DIR:-$(dirname "$manifest")/target}}
# As cargo does: `dev` is the one profile whose directory is not its name.
dir=$profile; [ "$dir" = dev ] && dir=debug
mkdir -p "$target/$dir"
printf '#!/bin/sh\n# built from %s\nexec '"'"'%s'"'"' "$@"\n' "$manifest" '{batten}' > "$target/$dir/batten"
chmod +x "$target/$dir/batten"
"#,
        log = log.display(),
        batten = common::batten_exe(),
    );
    let hyperfine = format!(
        r#"#!/bin/sh
printf 'hyperfine %s\n' "$*" >> '{log}'
json=; take=; commands=0
for word in "$@"; do
  if [ -n "$take" ]; then [ "$take" = json ] && json=$word; take=; continue; fi
  case "$word" in
    --export-json) take=json ;;
    --warmup|--runs|--style|--input|--prepare) take=value ;;
    --*) ;;
    *) commands=$((commands + 1)) ;;
  esac
done
{{
  printf '{{"schema_version":2,"primary_metric":"time_wall_clock","results":['
  index=0
  while [ "$index" -lt "$commands" ]; do
    [ "$index" -gt 0 ] && printf ','
    printf '{{"measurements":[{{"time_wall_clock":{{"value":0.01,"unit":"second"}}}},{{"time_wall_clock":{{"value":0.02,"unit":"second"}}}},{{"time_wall_clock":{{"value":0.03,"unit":"second"}}}}],"summary":{{"time_wall_clock":{{"unit":"second","mean":0.01}}}}}}'
    index=$((index + 1))
  done
  printf ']}}'
}} > "$json"
"#,
        log = log.display(),
    );
    // A `valgrind` that runs the counted command and writes the two lines
    // `perf` reads from a cachegrind file (#1276): the arm's argv after
    // `cmd:`, and a fixed count after `summary:`. Without it the case counted
    // real instructions on whatever valgrind the host had installed.
    let valgrind = format!(
        r#"#!/bin/sh
printf 'valgrind %s\n' "$*" >> '{log}'
out=
while [ $# -gt 0 ]; do
  case "$1" in
    --cachegrind-out-file=*) out=${{1#--cachegrind-out-file=}}; shift ;;
    --*) shift ;;
    *) break ;;
  esac
done
"$@" >/dev/null 2>&1
code=$?
printf 'cmd: %s\nsummary: 1000\n' "$*" > "$out"
exit $code
"#,
        log = log.display(),
    );
    for (name, body) in [
        ("cargo", cargo),
        ("hyperfine", hyperfine),
        ("valgrind", valgrind),
    ] {
        let stub = bin.join(name);
        std::fs::write(&stub, body).unwrap();
        make_executable(&stub);
    }
    std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&common::ambient_path())))
        .unwrap()
}

/// Every argv the stubbed instruments were handed, in order.
fn instrumented(repo: &std::path::Path) -> String {
    batten::fsio::stream::source_text(repo.join("instruments.log")).unwrap_or_default()
}

/// A checkout carrying what the arms are measured against: the pinned fixture
/// and hook payloads, a wiring that reaches the binary, and a crate source the
/// arm key reads.
fn measurable(name: &str) -> std::path::PathBuf {
    let fixtures = common::at_root("crates/batten/tests/fixtures");
    let mut fixture = Fixture::new(name)
        .config("version = 1\n")
        .file(
            ".claude/settings.json",
            r#"{"hooks":{"PreToolUse":[{"matcher":"","hooks":[{"type":"command","command":"batten adjudicate --harness claude-code"}]}]}}"#,
        )
        .file("Cargo.toml", "[workspace]\n")
        .file("crates/batten/src/lib.rs", "// base\n")
        .file("crates/batten/src/hookcost.rs", "// base\n")
        .file("mise.toml", "[tools]\n")
        .file(".gitignore", "stub-bin/\ninstruments.log\ntarget/\n");
    for file in ["batten.toml.in", "lib.rs.in"] {
        let path = format!("crates/batten/tests/fixtures/repos/forbid-clean/{file}");
        fixture = fixture.file(
            &path,
            &batten::fsio::stream::source_text(fixtures.join("repos/forbid-clean").join(file))
                .unwrap(),
        );
    }
    for entry in std::fs::read_dir(fixtures.join("hooks")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        fixture = fixture.file(
            &format!("crates/batten/tests/fixtures/hooks/{name}"),
            &batten::fsio::stream::source_text(entry.path()).unwrap(),
        );
    }
    fixture.git().base_commit().build()
}

/// `batten perf <verb>` over the stubbed instruments, with `env` beside the
/// one-run sample.
fn perf(
    repo: &std::path::Path,
    path: &std::ffi::OsStr,
    args: &[&str],
    env: &[(&str, &str)],
) -> std::process::Output {
    let mut command = common::batten();
    command
        .arg("perf")
        .args(args)
        .current_dir(repo)
        .env("PATH", path)
        // The stubs write where cargo would, so an inherited target or binary
        // override must not point them at a real build.
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("BENCH_BIN")
        .env("BENCH_RUNS", "1")
        .env("BENCH_WARMUP", "0");
    for (key, value) in env {
        command.env(key, value);
    }
    command.streamed_output().expect("run batten perf")
}

/// Commit a change to the crate source on top of the base, and answer with
/// `(base, head)`.
fn committed_head(repo: &std::path::Path) -> (String, String) {
    let base = crate::common::head(repo);
    common::write(repo, "crates/batten/src/lib.rs", "// head\n");
    common::git_in(repo, &["commit", "-qam", "head"]);
    (base, crate::common::head(repo))
}

/// What a run said on both streams, for a failure message.
fn said(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        stdout(output),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The published measurement builds the release binary, finds it, and times
/// every path it budgets, emptying a store only for the arm that writes one.
///
/// Fails by: a build that succeeded read as one that failed, a binary that is
/// there read as missing, the paths measured and their records dropped, or a
/// prepare step on an arm that writes nothing.
#[test]
fn a_measurement_times_every_path_off_its_release_build() {
    if !cfg!(unix) {
        return;
    }
    let repo = measurable("perf-measure-whole");
    let path = instruments(&repo);
    let measured = perf(&repo, &path, &["measure"], &[]);
    assert!(measured.status.success(), "{}", said(&measured));
    let records = stdout(&measured);
    for id in [
        "noop",
        "check",
        "hook",
        "passthrough",
        "posttool",
        "stop",
        "wired",
        "session-start",
        "lap-corpus-clear",
        "cargo-fmt",
        "cargo-fmt-worst",
        "taplo",
        "taplo-format",
        "merge-conflict-markers",
        "conventional-commit",
        "commit-attribution",
    ] {
        assert!(
            records.contains(&format!("path={id} ")),
            "the {id} path is recorded: {records}"
        );
    }
    let argv = instrumented(&repo);
    assert!(argv.contains("--profile release"), "{argv}");
    let timed: Vec<&str> = argv
        .lines()
        .filter(|line| line.starts_with("hyperfine "))
        .collect();
    // 16 SINCE `lap-corpus-clear` (CLOUD-3123): `land corpus` untriggered.
    assert_eq!(timed.len(), 16, "{argv}");
    // THE ROW THE HOOK CALLS, WITH ITS STAGED FILE (CLOUD-2974): the arm that
    // timed `batten enforce --rule …` now times `step run
    // merge-conflict-markers -- <file>`, as `hk.pkl` runs it. Quoting a
    // multi-word argument is proven where it is implemented
    // (`perf::tests::a_word_with_a_space_or_quote_is_quoted_for_the_runner`).
    assert!(
        argv.contains("step run merge-conflict-markers -- crates/batten/src/hookcost.rs"),
        "{argv}"
    );
    // The steps that moved to `slow` are no commit-time arm (CLOUD-2852).
    for retired in ["config lint", "test cover missing"] {
        assert!(!argv.contains(retired), "{argv}");
    }
    // The formatter arms run the `cargo-fmt` row over ONE file each, as the
    // hook does: the median staged file, and the largest as the unbudgeted
    // worst case.
    for file in ["crates/batten/src/hookcost.rs", "crates/batten/src/lib.rs"] {
        assert!(
            argv.contains(&format!("step run cargo-fmt -- {file}")),
            "{argv}"
        );
    }
    // The commit fixture carries its one staged change per subject.
    let commit = repo.join("target/perf/commit-repo");
    let staged = common::git_in(&commit, &["diff", "--cached", "--name-only"]);
    assert_eq!(
        staged.lines().collect::<Vec<_>>(),
        ["batten.toml", "crates/batten/src/hookcost.rs", "mise.toml"]
    );
    for line in timed {
        assert_eq!(
            line.contains("--prepare"),
            line.contains("posttool.json"),
            "{line}"
        );
    }
}

/// A pair over a changed head builds both arms into the shared directory,
/// dropping the other arm's units between them, and measures every path. That
/// the clean head is then kept is decided in process, by
/// `only_a_clean_head_is_kept_as_a_base`.
///
/// Fails by: an arm built or reused on the wrong reading of what is built, a
/// succeeded `cargo clean` read as failed, arms that differ read as
/// identical, or the records dropped.
#[test]
fn a_pair_over_a_changed_head_measures_both_arms() {
    if !cfg!(unix) {
        return;
    }
    let repo = measurable("perf-pair-whole");
    let (base, _) = committed_head(&repo);
    let path = instruments(&repo);
    let paired = perf(&repo, &path, &["pair"], &[("BATTEN_LAP_BASE", &base)]);
    assert!(paired.status.success(), "{}", said(&paired));
    for arm in ["arm=base", "arm=head"] {
        assert!(stdout(&paired).contains(arm), "{}", said(&paired));
    }
    let argv = instrumented(&repo);
    assert_eq!(argv.matches("cargo build").count(), 2, "{argv}");
    // ONE SHARED TARGET, SO THE SWITCH DROPS THE OTHER ARM'S UNITS (CLOUD-2060):
    // both arms build where every lap build does (CLOUD-2907).
    assert!(argv.contains("cargo clean"), "{argv}");
    // Each arm is COUNTED as well as timed, under cachegrind.
    assert!(
        argv.lines()
            .any(|line| line.starts_with("valgrind ") && line.contains("--tool=cachegrind")),
        "{argv}"
    );
}

/// ONLY A CLEAN HEAD IS KEPT AS THE NEXT BASE (CLOUD-2097), decided in
/// process over the checkout: a dirty tree's binary is not the build of HEAD's
/// trees, so it is never filed under HEAD's key; the same head, clean, is.
///
/// Fails by: the clean-tree half of the keep dropped, or a clean head no
/// longer filed.
#[test]
fn only_a_clean_head_is_kept_as_a_base() {
    let cache = batten::run_cache::ParseCache::off();
    let repo = measurable("perf-pair-keep");
    let (base, head) = committed_head(&repo);
    let head_bin = repo.join("batten-head");
    common::write(&repo, "batten-head", "a head build\n");
    let head_key = batten::perf::base_key(&cache, &repo, &head).unwrap();
    let perf = perf_dir(&cache, &repo);
    assert!(
        !batten::perf::keep_head_as_base(&cache, &repo, &base, &head_bin, false).unwrap(),
        "a dirty head is not kept"
    );
    assert!(
        !base_arm_is_built(&batten_fsio::disk::Disk, &perf, &head_key),
        "nothing was filed"
    );
    assert!(
        batten::perf::keep_head_as_base(&cache, &repo, &base, &head_bin, true).unwrap(),
        "a clean head is kept"
    );
    assert!(
        base_arm_is_built(&batten_fsio::disk::Disk, &perf, &head_key),
        "it is filed under HEAD's key"
    );
}

/// A COMMIT ARM TIMES THE COMMAND THE HOOK RUNS (CLOUD-2974). Every step this
/// repository's hook config runs as `step run <id>` is timed as that argv, so
/// the arm pays the row's runner exactly as a commit does. Read here, in
/// `tests/`, because the hook config is this consumer's artifact (rule 1).
///
/// Fails by: an arm timing the command the row replaced (it timed `batten
/// enforce` while the hook paid 5.5 s in the runner).
#[test]
fn a_commit_arm_times_the_row_the_hook_calls() {
    let pkl = batten::fsio::stream::source_text(common::at_root("hk.pkl")).unwrap_or_default();
    assert!(!pkl.is_empty(), "hk.pkl reads");
    let arms = batten::perf::commit_arms("batten", "x.toml");
    let mut seen = 0;
    for (id, argv) in &arms {
        // The arm's own step: the first `check` after its first `["<id>"]`,
        // which is the commit-time one (a pre-push step of the same name comes
        // later in the file and is not this arm's).
        let Some(at) = pkl.find(&format!("[\"{id}\"]")) else {
            continue;
        };
        let check = pkl[at..]
            .lines()
            .find(|line| line.trim_start().starts_with("check ="))
            .unwrap_or_default();
        // The row bare, or with the staged files the hook passes after `--`.
        let with_files = check.contains(&format!("step run {id} -- {{{{files}}}}\""));
        if check.contains(&format!("step run {id}\"")) || with_files {
            seen += 1;
            // Compared as the command line it is: this case times nothing and
            // spawns nothing, so it reaches no tracer.
            let line = argv[1..].join(" ");
            if with_files {
                assert!(
                    line.starts_with(&format!("step run {id} -- ")),
                    "the `{id}` arm times what the hook runs, with a file: {line}"
                );
            } else {
                assert_eq!(
                    line,
                    format!("step run {id}"),
                    "the `{id}` arm times what the hook runs"
                );
            }
        }
    }
    assert!(seen > 0, "no commit arm's step calls a row: {arms:?}");
}
