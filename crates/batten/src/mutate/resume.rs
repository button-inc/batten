//! A step's `cargo nextest run` kept case by case, so no case that passed is ever
//! run twice over the same inputs (CLOUD-2772).
//!
//! CRASH-ONLY, CASE BY CASE. `test:cargo` was one all-or-nothing step: a run
//! stopped partway kept nothing, so a stopped landing lap re-ran every case it
//! had already passed. Here the suite runs under a nextest run-wrapper that is
//! this binary: each case's pass is written durably the moment it passes, keyed
//! on what decides it — the build's inputs (every Rust file the checkout holds,
//! by content id, the manifests, lockfile, build scripts, toolchain and build
//! flags), every non-Rust file a case may read, the case's test target and its
//! argv — and a case whose key holds reports a pass without running. A stopped
//! run resumes; a head that moves no input re-runs nothing.
//!
//! THE INPUTS, NEVER THE BINARY'S BYTES: incremental compilation is not
//! byte-reproducible, so a key over the bytes missed on every relink of an
//! unchanged tree (measured 2026-11-15: 9,817 new passes in one journal over an
//! unmoved tree, after the pruner forced a rebuild between laps).
//!
//! ACROSS HEADS, CASE BY CASE (Ekstazi, Gligoric et al. ISSTA 2015): where the
//! mutation sweep's reach run recorded a case — the functions it ran, the files
//! it read — and nothing of that moved since the tree it was recorded on, the
//! case's pass is keyed on that dependency digest, the build's inputs and the
//! environment instead of every Rust file the build reads, so a head that
//! moves any of them still skips each case its change cannot reach. A case with no such record, or one
//! whose record cannot be read, keeps the build key: unknown reruns.
//!
//! The wrapper is the running binary itself (`current_exe`), so the path is right
//! on every platform and the mechanism is the one under test, as every verify
//! step here is (`cargo run -p batten`). CI runs every case: `step::run` skips
//! the journal under `CI` (CLOUD-2850), because CI's job is to confirm
//! independently.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::schema;

/// The first argument of the run-wrapper the suite runs each case under; the
/// journal directory follows it, then the case's argv.
pub const CASE_ARG: &str = "__test-case";

/// The run-wrapper's name in the generated nextest config.
const WRAPPER: &str = "batten-resume";

/// Under the run state: one directory per input state ([`run_key`]), holding
/// the passes keyed on each case's target and argv.
const BIN: &str = "bin";

/// Under the run state: each selected case's dependency half of its key, by
/// [`expect_name`], rewritten at every run's start.
const EXPECT: &str = "expect";

/// Under the run state: the directory every dependency key a run passed over
/// an unmoved tree was once kept in, one empty file each. Now each is a row
/// of the `test_case` table ([`has_pass`]); the name stays so a run still
/// knows the directory as its own.
const PASS: &str = "pass";

/// Under the run state: the dependency keys this run passed, promoted into
/// [`PASS`] only if the tree it started on still stands when it ends.
const PENDING: &str = "pending";

/// Each expected case's red under its dependency key (CLOUD-2904): its exit
/// code and duration, as `code\ntook`. An expected case runs with no wrapper
/// (promise 1), so its red is read from the run's report, and the next run
/// replays it unless what the case reads moved (operator ruling, 8 Dec:
/// "if it can't have changed the receipt gets used. Red or green").
const DEP_RED: &str = "dep-red";

/// Under the run state: the tree the run started on ([`schema::tree_ids_digest`]).
const RUN: &str = "run";

/// The unit store the run state `state` keeps its dependency passes in
/// (CLOUD-2979). A read never makes one.
fn pass_store(
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    create: bool,
) -> Option<std::sync::Arc<batten_facts::unit_store::Units>> {
    let store = pass_home(state).join(batten_facts::unit_store::REACH_FILE);
    if !create && !stores.is_file(&store) {
        return None;
    }
    stores.open(&store).ok()
}

/// Whether a run under `state` passed dependency key `key`: one row of the
/// `test_case` table, kept until the commit it names lands, never by age.
/// Under the run state: one directory per journaled step (#1276, 11 Dec). A
/// lap runs `test:cargo` beside `test:config-schema`, `test:skill-contract` and
/// the rest, and while they shared one directory each start wiped the others'
/// selection and pass notes: census `selection held 0: No such file or
/// directory`, `reused=0` under a held census, a seed owed nothing it ran.
const STEPS: &str = "steps";

/// The run state's root in the checkout at `root`: the lap's seed marker and
/// the pass store every step shares ([`pass_home`]).
fn run_root(env: &batten_ambient::host::HostEnv, root: &Path) -> Result<PathBuf> {
    Ok(
        crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, root))?
            .join("test-run"),
    )
}

/// The run state of journaled `step` in the checkout at `root`.
fn step_state(env: &batten_ambient::host::HostEnv, root: &Path, step: &str) -> Result<PathBuf> {
    Ok(steps_state(&run_root(env, root)?, step))
}

/// Journaled `step`'s run state under the run root `runs`: a directory of
/// its own, so one step's start never clears another's (#1276, 11 Dec).
fn steps_state(runs: &Path, step: &str) -> PathBuf {
    runs.join(STEPS).join(step.replace('/', "_"))
}

/// Every journaled step's run state in the checkout at `root`.
fn step_states(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Vec<PathBuf> {
    let Ok(dir) = run_root(env, root).map(|root| root.join(STEPS)) else {
        return Vec::new();
    };
    files
        .read_dir_at(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| files.is_dir(path))
        .collect()
}

/// Where the passes of the run state `state` are kept: one store for every
/// step ([`STEPS`]), since a pass's key names its binary and argv.
fn pass_home(state: &Path) -> &Path {
    match state.parent() {
        Some(steps) if steps.file_name().is_some_and(|name| name == STEPS) => {
            steps.parent().unwrap_or(state)
        }
        _ => state,
    }
}

/// The duration dependency key `key`'s pass was sealed with, in
/// microseconds, where a run under `state` passed it and timed it. `None` both
/// where it is not held and where its row predates the timing (CLOUD-2904): a
/// pass of unknown duration is RUN, never replayed as fast.
fn held_took(
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    key: &str,
) -> Option<u64> {
    let took = |units: &batten_facts::unit_store::Units| {
        units
            .get(batten_facts::unit_store::TEST_CASE, key.as_bytes())
            .ok()
            .flatten()
            .and_then(|row| took_of(&row))
    };
    pass_store(stores, state, false)
        .and_then(|units| took(&units))
        .or_else(|| stores.published().and_then(|units| took(&units)))
}

/// A sealed duration as a journal file or store row spells it: its decimal
/// microseconds. `None` for anything else, an empty pre-timing seal above all.
fn took_of(text: &[u8]) -> Option<u64> {
    std::str::from_utf8(text).ok()?.trim().parse().ok()
}

#[cfg(test)]
fn has_pass(stores: &dyn batten_facts::unit_store::Stores, state: &Path, key: &str) -> bool {
    let held = |units: &batten_facts::unit_store::Units| {
        matches!(
            units.get(batten_facts::unit_store::TEST_CASE, key.as_bytes()),
            Ok(Some(_))
        )
    };
    pass_store(stores, state, false).is_some_and(|units| held(&units))
}

/// `stores` keeping passes in the checkout's own unit store too, the one its
/// receipts are published from and pulled into, found from the working directory
/// every caller runs in. Taken by the entry points a run goes through, never by
/// the functions beneath them, so a case driving one keeps its passes to its own
/// state and out of the checkout it runs in.
///
/// A CASE'S PASS IS CONTENT, NOT A RUN'S (CLOUD-2959): its key names the case,
/// the binary, what it tested, the build and the environment, and no branch,
/// commit or container. Kept only in the run's own state, a pass any other
/// container published under the same key was never found, and every fresh
/// container re-ran the whole suite. Here it is published with the receipts
/// and read back from whatever a pull brought.
fn publishing<'a>(
    cwd: &Path,
    stores: &'a dyn batten_facts::unit_store::Stores,
) -> batten_facts::unit_store::Published<'a> {
    let kept = crate::git::repo_root(cwd)
        .ok()
        .and_then(|root| crate::record::open_units(stores, &root));
    batten_facts::unit_store::Published { stores, kept }
}

/// Keep dependency key `key` as passed under `state`.
///
/// # Errors
///
/// The store will not open or take the row.
#[cfg(test)]
fn put_pass(stores: &dyn batten_facts::unit_store::Stores, state: &Path, key: &str) -> Result<()> {
    put_pass_took(stores, state, key, b"")
}

/// [`put_pass`] with the row's value `took`, the case's sealed duration
/// ([`took_of`]); empty where it is not known.
///
/// # Errors
///
/// The store will not open or take the row.
fn put_pass_took(
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    key: &str,
    took: &[u8],
) -> Result<()> {
    let units = pass_store(stores, state, true)
        .ok_or_else(|| anyhow::anyhow!("pass: the unit store will not open"))?;
    units
        .put(
            batten_facts::unit_store::TEST_CASE,
            key.as_bytes(),
            took,
            "-",
        )
        .map_err(|error| anyhow::anyhow!("pass: {error}"))?;
    // PUBLISHED WITH THE RECEIPTS ([`publishing`]). An economy: a shared
    // store that will not take the row costs another container a run, never
    // this run its verdict.
    // A PASS ALREADY HELD IS NOT WRITTEN AGAIN (F3): a lap re-keys every held
    // case under the key it already passed under, and a put of the same row
    // still marked it unexported, so each lap re-pushed one row per case of
    // the suite (300 for one changed unit). Store traffic follows what changed.
    // A ROW SEALED BEFORE ITS TIMING (CLOUD-2904) is written again once a
    // run has timed it, so the next head can replay it at its real duration.
    if let Some(shared) = stores.published()
        && !matches!(
            shared.get(batten_facts::unit_store::TEST_CASE, key.as_bytes()),
            Ok(Some(row)) if took.is_empty() || row == took
        )
    {
        let _ = shared.put(
            batten_facts::unit_store::TEST_CASE,
            key.as_bytes(),
            took,
            "-",
        );
    }
    Ok(())
}

/// As the run-wrapper: run the case unless its pass is journaled under its key,
/// and journal the pass. `None` when this process is not the wrapper.
pub fn wrapped(
    cache: &crate::run_cache::ParseCache,
    args: impl Iterator<Item = std::ffi::OsString>,
) -> Option<std::process::ExitCode> {
    let args: Vec<String> = args
        .skip(1)
        .filter_map(|arg| arg.into_string().ok())
        .collect();
    if args.first().map(String::as_str) != Some(CASE_ARG) {
        return None;
    }
    let stores = publishing(cache.cwd(), cache.stores());
    let code =
        case(cache.files(), &stores, args.get(1..).unwrap_or_default()).unwrap_or_else(|why| {
            let _ = std::io::Write::write_fmt(
                &mut crate::exec::stderr(),
                format_args!("batten: {CASE_ARG}: {why:#}\n"),
            );
            101
        });
    // THE PASS LEAVES WITH THE CASE (F6, crash-only): the wrapper is a process
    // per case and ended before its drainer pushed, so every pass a killed
    // lap had earned stayed in that container's store.
    if let Some(calls) = LAP_CALLS.get() {
        (calls.join_if_written)(cache);
    }
    Some(std::process::ExitCode::from(code))
}

/// What the journal needs of the lap it runs under, installed by the binary
/// so this module never names `land` (#1276, 10 Dec; CLOUD-2821's pattern for
/// `step`): named (a9a2e1e), the edge put `land`'s closure in every module
/// reaching `mutate`, and `module_closure` read 96 past the recorded worst of
/// 93. Uninstalled, a process is outside any lap: nothing exported or joined.
#[derive(Debug, Clone, Copy)]
pub struct LapCalls {
    /// Whether the run standing there, of that environment, is a lap's, over
    /// its own store.
    pub in_this_lap: fn(&Path, &batten_ambient::host::HostEnv) -> bool,
    /// Queue an export of the store at the root, pushed on that run's drainer.
    pub export_soon: fn(&crate::run_cache::ParseCache, &Path),
    /// Wait for that run's queued writes, where it wrote any.
    pub join_if_written: fn(&crate::run_cache::ParseCache),
}

// PROCESS-WIDE: a function table the binary installs once at startup, the same for every run
static LAP_CALLS: std::sync::OnceLock<LapCalls> = std::sync::OnceLock::new();

/// Install [`LapCalls`] for this process. A second install is ignored.
pub fn install_lap_calls(calls: LapCalls) {
    let _ = LAP_CALLS.set(calls);
}

/// Whether the run of `env` is a lap's, over its own store ([`LapCalls`]).
fn in_this_lap(cwd: &Path, env: &batten_ambient::host::HostEnv) -> bool {
    LAP_CALLS
        .get()
        .is_some_and(|calls| (calls.in_this_lap)(cwd, env))
}

/// `command`, a `cargo nextest run`, with every case journaled: the config that
/// wraps each case written under the state directory of the checkout at `root`,
/// and named by `--config-file` ahead of any `--`, past which nextest hands
/// arguments to the test binaries.
///
/// ONE JOURNAL PER INPUT STATE: the build's inputs and the non-Rust files every
/// case may read are digested once here ([`build_inputs`]), not by each of
/// ~10,000 wrappers, and a journal for any other state is stale by construction
/// and goes, so the store stays one run's worth.
///
/// # Errors
///
/// The state directory, the input digest, or the config cannot be made.
pub fn journaled(
    cache: &crate::run_cache::ParseCache,
    tree: &crate::git::WorktreeRoot,
    step_id: &str,
    command: &[String],
    artifacts: Option<&std::collections::BTreeMap<String, String>>,
    whole_tree: &[String],
) -> Result<Wrapped> {
    let root = tree.path();
    let state = step_state(&cache.env(), root, step_id)?;
    let resources = schema::resource_ids(cache.files(), &cache.env(), tree)?;
    // A RUN OVER AN ARCHIVE (CLOUD-2995) keys each case on its binary's digest
    // ([`case_target`]), so the journal's key leaves the Rust files out: a
    // comment edit that rebuilds a byte-identical binary keeps its passes.
    // EVERY RUN, ARCHIVED OR NOT, keys its journal without the Rust files
    // (CLOUD-2904, promise 4): each case's binary digest ([`case`]) proves
    // its code held, so a comment edit no binary sees reruns no case.
    let inputs = archived_inputs(cache, root, &resources)?;
    retire_legacy(cache.files(), &state)?;
    match artifacts {
        Some(artifacts) => {
            cache.files().create_dir_all_at(&state)?;
            cache
                .files()
                .replace_at(state.join(ARTIFACT), artifact_lines(artifacts))?;
        }
        None => match cache.files().remove_file_at(state.join(ARTIFACT)) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).context("retire the last run's binary digests"),
        },
    }
    // A CASE THE LAST RUN FAILED RUNS UNDER THE WRAPPER (CLOUD-2904), read
    // off that run's report before it is cleared: the wrapper replays its red
    // (operator ruling, 8 Dec), which a case run bare as expected never could.
    let last_red = report_text(cache, root)
        .and_then(|xml| failed_cases(&xml))
        .unwrap_or_default();
    clear_report(cache, root);
    // THE SELECTION IS AN ECONOMY: a store that cannot be read or a digest
    // that cannot be taken leaves every case on the build key, never a skip.
    // WHAT IT HELD is its [`EXPECT`], which the seed weighs against what passed.
    // WHAT IT HELD AND WHY THE REST WENT, one counted line (CLOUD-2784 part 1):
    // a selection that held 0 must name which test emptied it.
    // AN UNFINISHED RUN IS READ BEFORE SELECTION CLEARS IT (CLOUD-3123): a
    // stage that starts over a run that never settled was killed.
    let killed = killed_before(cache.files(), &state);
    let selected = select(
        (cache, &publishing(cache.cwd(), cache.stores())),
        root,
        &state,
        &resources,
        command,
        whole_tree,
    );
    probes_to_supervisor(cache, step_id, killed, selected.as_ref().ok());
    let line = census_said(selected.as_ref());
    let _ = std::io::Write::write_all(&mut cache.stderr(), line.as_bytes());
    record_census(cache, root, step_id, &line);
    // THE KEY'S INPUTS AS THE RUN FOUND THEM, so its end can name what moved
    // them under it ([`moved_since_start`], CLOUD-2961).
    cache
        .files()
        .replace_at(start_file(&state, root), id_lines(&resources))?;
    let (skip, unwrapped) = match selected {
        Ok(census) => (
            census.skip,
            census
                .expected
                .into_iter()
                .filter(|case| !last_red.contains(case))
                .collect(),
        ),
        Err(_) => (Vec::new(), Vec::new()),
    };
    wrap(
        cache,
        cache.shared_stores(),
        root,
        &state,
        &inputs,
        command,
        (&skip, &unwrapped),
    )
}

/// The marker a case with no binary digest is pointed at: a name no case key
/// spells and no run writes, so such a case is neither held nor replayed red.
const DIGESTLESS: &str = "digestless";

/// Under the run state: the cached digest of each test binary a run built,
/// one file per binary path, `len\tmtime\tdigest` ([`built_digest`]).
const DIGESTS: &str = "digests";

/// The digest ([`crate::artifact::artifact_digest`]) of the test binary at
/// `program`, cached under `state` while its length and mtime stand, so a
/// binary's ~hundreds of cases digest it once. `None` where it cannot be read.
fn built_digest(
    files: &dyn crate::fsio::files::Files,
    state: &Path,
    program: &str,
) -> Option<String> {
    let binary = Path::new(program);
    let mtime = files
        .modified(binary)?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let stamp = format!("{}\t{mtime}\t", files.meta(binary).ok()?.len);
    let cache = state
        .join(DIGESTS)
        .join(blake3::hash(program.as_bytes()).to_hex().as_str());
    if let Ok(text) = files.source_text_at(&cache)
        && let Some(digest) = text.strip_prefix(&stamp)
        && !digest.is_empty()
    {
        return Some(digest.to_owned());
    }
    let digest = crate::artifact::artifact_digest(files, Path::new(program)).ok()?;
    // An economy: a digest that cannot be cached is taken again next case.
    let _ = files.create_dir_all_at(state.join(DIGESTS));
    let _ = files.replace_at(&cache, format!("{stamp}{digest}"));
    Some(digest)
}

/// Under the run state: each archived test binary's file name and digest, one
/// `name\tdigest` line each (CLOUD-2995), read by every case ([`case`]).
const ARTIFACT: &str = "artifact";

/// `artifacts` as [`ARTIFACT`]'s lines.
fn artifact_lines(artifacts: &std::collections::BTreeMap<String, String>) -> String {
    artifacts
        .iter()
        .fold(String::new(), |mut lines, (name, digest)| {
            use std::fmt::Write as _;
            let _ = writeln!(lines, "{name}\t{digest}");
            lines
        })
}

/// The digest [`ARTIFACT`] under `state` holds for the binary at `program`, by
/// its file name; `None` where the file or the binary is absent.
fn archived_digest(
    files: &dyn crate::fsio::files::Files,
    state: &Path,
    program: &str,
) -> Option<String> {
    let name = Path::new(program).file_name()?.to_str()?;
    // THE FIRST MATCHING LINE ENDS THE READ (CLOUD-3134).
    files
        .fold_lines_at(state.join(ARTIFACT), None, |_, line| {
            match line.split_once('\t') {
                Some((file, digest)) if file == name => {
                    std::ops::ControlFlow::Break(Some(digest.to_owned()))
                }
                _ => std::ops::ControlFlow::Continue(None),
            }
        })
        .ok()
        .flatten()
}

/// [`build_inputs`] without the Rust files: the key of a run whose cases are
/// keyed on their archived binaries' digests (CLOUD-2995).
///
/// # Errors
///
/// The checkout cannot be read, or the compiler cannot be asked.
fn archived_inputs(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
) -> Result<String> {
    let non_rust = schema::resource_digest(cache.files(), &cache.env(), root)?;
    let build = build_digest(cache, root, resources).context("the compiler cannot be asked")?;
    Ok(run_key(
        &non_rust,
        &rustless(resources),
        &build,
        &run_variables(cache, root),
    ))
}

/// `resources` without its Rust files: what an archived run's journal is
/// keyed on, each binary's digest standing for its code ([`case_target`]).
fn rustless(
    resources: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    resources
        .iter()
        .filter(|(path, _)| {
            Path::new(path)
                .extension()
                .is_none_or(|extension| extension != "rs")
        })
        .map(|(path, id)| (path.clone(), id.clone()))
        .collect()
}

/// A journaled run's progress as its own directories hold it (CLOUD-2970 part
/// 11): cases reported from a pass and cases run. `None` when the run state
/// cannot be named.
#[must_use]
pub fn progress(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    step: &str,
) -> Option<(usize, usize)> {
    Some(progress_in(files, &step_state(env, root, step).ok()?))
}

/// [`progress`] over the run state `state` itself.
#[must_use]
pub fn progress_in(files: &dyn crate::fsio::files::Files, state: &Path) -> (usize, usize) {
    let count = |name: &str| {
        files
            .read_dir_at(state.join(name))
            .map_or(0, std::iter::Iterator::count)
    };
    (count(HIT), count(SPAWNED))
}

/// The run state journaled `step` keeps in the checkout at `root`, where
/// one can be named.
#[must_use]
pub fn run_state(env: &batten_ambient::host::HostEnv, root: &Path, step: &str) -> Option<PathBuf> {
    step_state(env, root, step).ok()
}

/// The two directories a case's finish is written into, created so a watch
/// can be put on each before the first case finishes.
#[must_use]
pub fn progress_dirs(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    step: &str,
) -> Option<[std::path::PathBuf; 2]> {
    progress_dirs_in(files, &step_state(env, root, step).ok()?)
}

/// [`progress_dirs`] under the run state `state` itself.
#[must_use]
pub fn progress_dirs_in(
    files: &dyn crate::fsio::files::Files,
    state: &Path,
) -> Option<[std::path::PathBuf; 2]> {
    let dirs = [state.join(HIT), state.join(SPAWNED)];
    dirs.iter()
        .all(|dir| files.create_dir_all_at(dir).is_ok())
        .then_some(dirs)
}

/// The line a journaled step prints as it runs: reused and ran, the counts
/// the journal holds.
///
/// NO `remaining` (#1276, 10 Dec): it was taken from [`EXPECT`], the cases
/// the census held, so a run holding none read `remaining 0` from its first
/// line while 12809 cases ran (lap 8a65bc2, CLOUD-3108). The selection's total
/// is nextest's, which its own `( n/total)` lines already carry.
#[must_use]
pub fn progress_line(step: &str, (hit, spawned): (usize, usize)) -> String {
    format!("stage {step} reused {hit}, ran {spawned}")
}

/// Under the run state: each path's content id as the run started
/// ([`id_lines`]), read back at its end by [`moved_since_start`].
const START: &str = "start";

/// The [`START`] file of the worktree at `root` (CLOUD-3037). The run state
/// is the owner checkout's for a lap too ([`crate::git::state_checkout`]),
/// so a run in the owner's checkout — a seed above all — rewrote the one
/// `start` a lap's run was comparing against, and the lap's `test:cargo` was
/// refused as "moved under the run by" files only the owner had edited. Each
/// worktree compares against its own.
fn start_file(state: &Path, root: &Path) -> PathBuf {
    let tree = crate::git::canonical(root);
    let tag = blake3::hash(tree.as_os_str().as_encoded_bytes()).to_hex();
    state.join(format!("{START}-{}", &tag[..16]))
}

/// Under the run state: one empty file per case this run reported from a
/// pass without running it, named by its [`case_key`].
const HIT: &str = "hit";

/// Under the run state: one empty file per case this run ran, by [`case_key`].
const SPAWNED: &str = "spawned";

/// Under the run state: one empty file per case whose test process started
/// only to replay a SELECTION hold (CLOUD-3123 M3). A replay of a pass or red
/// the step recorded itself is not a hold, and is not tallied here.
const HELD_STARTS: &str = "held-starts";

/// Under the run state: present once a run settled. A run that starts with a
/// [`RUN`] and without this started over an unfinished one (CLOUD-3123).
const FINISHED: &str = "finished";

/// Where a case's answer without running came from (CLOUD-3123).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replay {
    /// A pass or red this step itself recorded earlier: never a hold.
    Marker,
    /// A selection hold: a receipt the selection kept by dependency key.
    Hold,
}

/// The source a case replays from, in the wrapper's own order: its pass
/// marker, its red marker, then a selection hold. `None` runs the case.
#[must_use]
pub const fn replay_source(pass: bool, red: bool, held: bool) -> Option<Replay> {
    if pass || red {
        Some(Replay::Marker)
    } else if held {
        Some(Replay::Hold)
    } else {
        None
    }
}

/// Whether the run state `state` holds an unfinished run: one started and
/// never settled.
#[must_use]
pub fn killed_before(files: &dyn crate::fsio::files::Files, state: &Path) -> bool {
    files.exists(&state.join(RUN)) && !files.exists(&state.join(FINISHED))
}

/// What selection saw, held and dropped, and whether it could look, to the
/// supervising lap under `step` (CLOUD-3123). `None` is a FAILED selection,
/// told apart from one that found nothing.
pub fn probes_to_supervisor(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    killed: bool,
    census: Option<&Census>,
) {
    use crate::lap_counts::{Field, to_supervisor};
    let n = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
    to_supervisor(cache, Some(step), Field::Killed, u64::from(killed));
    let Some(census) = census else {
        to_supervisor(cache, Some(step), Field::Unread, 1);
        return;
    };
    to_supervisor(cache, Some(step), Field::Unread, u64::from(census.unswept));
    to_supervisor(cache, Some(step), Field::Seen, n(census.sealed));
    to_supervisor(
        cache,
        Some(step),
        Field::Dropped,
        n(census.unreadable + census.flags + census.version + census.unread),
    );
    to_supervisor(cache, Some(step), Field::Held, n(census.held));
}

/// `ids` as one `path\tid` line each.
fn id_lines(ids: &std::collections::BTreeMap<String, String>) -> String {
    ids.iter().fold(String::new(), |mut out, (path, id)| {
        let _ = writeln!(out, "{path}\t{id}");
        out
    })
}

/// Every path whose content id differs between `start` ([`id_lines`]) and
/// `now`: written, added or removed.
fn moved(start: &str, now: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let before: std::collections::BTreeMap<&str, &str> = start
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let mut paths: std::collections::BTreeSet<&str> = before.keys().copied().collect();
    paths.extend(now.keys().map(String::as_str));
    paths
        .into_iter()
        .filter(|path| before.get(path).copied() != now.get(*path).map(String::as_str))
        .map(str::to_owned)
        .collect()
}

/// The paths of the checkout at `root` whose content moved while its journaled
/// run ran, from the ids [`journaled`] noted at its start. A SUITE THAT WRITES
/// INTO ITS OWN INPUTS moves the key its passes were kept under, so every next
/// run re-runs them all: the step fails on it rather than caching around it
/// (CLOUD-2961). Empty where no start was noted.
///
/// # Errors
///
/// The checkout cannot be read.
pub fn moved_since_start(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    tree: &crate::git::WorktreeRoot,
    step: &str,
) -> Result<Vec<String>> {
    let root = tree.path();
    let state = step_state(env, root, step)?;
    let Ok(start) = files.source_text_at(start_file(&state, root)) else {
        return Ok(Vec::new());
    };
    Ok(moved(&start, &schema::resource_ids(files, env, tree)?))
}

/// How many cases the journaled run in the checkout at `root` held from a pass
/// and how many it ran.
#[must_use]
pub fn closing(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    step: &str,
) -> (usize, usize) {
    let Ok(state) = step_state(env, root, step) else {
        return (0, 0);
    };
    counts(files, &state)
}

/// Clear the held and ran tallies under the run state `state`, so a run that
/// reuses its state counts only its own cases. An economy: a tally that will
/// not clear overcounts the closing line, never a case's verdict.
pub fn clear_tallies(files: &dyn crate::fsio::files::Files, state: &Path) {
    let _ = files.remove_dir_all_at(state.join(HIT));
    let _ = files.remove_dir_all_at(state.join(SPAWNED));
    let _ = files.remove_dir_all_at(state.join(REPLAYED));
}

/// How many cases a run under the state `state` held from a pass and ran.
#[must_use]
pub fn tallies(files: &dyn crate::fsio::files::Files, state: &Path) -> (usize, usize) {
    counts(files, state)
}

/// [`closing`] over the run state `state`.
fn counts(files: &dyn crate::fsio::files::Files, state: &Path) -> (usize, usize) {
    let count = |dir: &str| {
        files
            .read_dir_at(state.join(dir))
            .map_or(0, Iterator::count)
    };
    (count(HIT), count(SPAWNED))
}

/// A journaled run of `step` in the checkout at `root` ended: seed the cases
/// it passed ([`seed`]), say `step`'s closing line ([`closing_line`]) on
/// `err`, and answer a violation where the run's key moved under it
/// ([`key_moved`]). `None` leaves the step's exit to its cases.
pub fn settle(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    tree: &crate::git::WorktreeRoot,
    err: &mut dyn std::io::Write,
) -> Option<crate::ExitCode> {
    let root = tree.path();
    // THE FOLD IS A RECORDED WAIT (CLOUD-1544 T9): a journal fold that never
    // returns leaves `wait fold <step>` as the lap record's last line.
    crate::exec::note_wait(cache, root, &format!("fold {step}"));
    batten_ambient::stop::at(&cache.env(), "F1");
    // M6 IS READ BEFORE ANY REWRITE (CLOUD-3123): a replayed case's reported
    // time replaced by its recorded time would make M6h read 1 every lap.
    if let Ok(state) = step_state(&cache.env(), root, step) {
        bare_to_supervisor(cache, root, step, &state);
        let _ = cache.files().replace_at(state.join(FINISHED), "");
    }
    // BEFORE ANY OTHER READER: a held case's report time is its sealed duration.
    if let Ok(state) = step_state(&cache.env(), root, step) {
        restore_times(cache, root, &state);
    }
    let _ = seed(cache, root);
    let (held, ran) = closing(cache.files(), &cache.env(), root, step);
    let _ = std::io::Write::write_fmt(err, format_args!("{}\n", closing_line(step, held, ran)));
    // THE CASES THIS RUN RAN, to a supervising lap (CLOUD-2982).
    crate::lap_counts::to_supervisor(
        cache,
        Some(step),
        crate::lap_counts::Field::Cases,
        u64::try_from(ran).unwrap_or(u64::MAX),
    );
    // AND ITS LEDGER ROW (plan G1): the cases it held are receipts reused, and
    // held plus ran is the stage's receipt count `N_s`.
    let held = u64::try_from(held).unwrap_or(u64::MAX);
    crate::lap_counts::to_supervisor(cache, Some(step), crate::lap_counts::Field::Reused, held);
    crate::lap_counts::to_supervisor(
        cache,
        Some(step),
        crate::lap_counts::Field::Receipts,
        held.saturating_add(u64::try_from(ran).unwrap_or(u64::MAX)),
    );
    key_moved(
        step,
        &moved_since_start(cache.files(), &cache.env(), tree, step).unwrap_or_default(),
        err,
    )
}

/// Where `moved` ([`moved_since_start`]) names any path, say each on `err`
/// under `step` and answer the step's exit: a violation, whatever its cases
/// did. `None` where the key held.
pub fn key_moved(
    step: &str,
    moved: &[String],
    err: &mut dyn std::io::Write,
) -> Option<crate::ExitCode> {
    if moved.is_empty() {
        return None;
    }
    for path in moved {
        let _ = std::io::Write::write_fmt(
            err,
            format_args!("{step} run key moved under the run by {path}\n"),
        );
    }
    Some(crate::ExitCode::Violation)
}

/// The step's closing line: `<step> held <held> ran <ran>`.
#[must_use]
pub fn closing_line(step: &str, held: usize, ran: usize) -> String {
    format!("{step} held {held} ran {ran}")
}

/// `command` under the journaling run-wrapper: each case's pass kept in the
/// journal for `key` under `state`'s [`BIN`], every other key's journal
/// removed, and the config — `config_root`'s nextest config with the wrapper
/// on every case ([`config_text`]) — written under `state` and named ahead of
/// any `--`.
///
/// ONE WRAPPER, TWO RUNS: `test:cargo` ([`journaled`]) and `test replay`'s
/// union run (`crate::replay`) keep their cases through the same wrapper, each
/// under its own state and key, so a case either finishes is durable the
/// moment it passes.
///
/// # Errors
///
/// The journal or the config cannot be written, or the config does not parse.
pub fn wrap(
    cache: &crate::run_cache::ParseCache,
    stores: std::sync::Arc<dyn batten_facts::unit_store::Stores>,
    config_root: &Path,
    state: &Path,
    key: &str,
    command: &[String],
    (skip, unwrapped): (CaseList<'_>, CaseList<'_>),
) -> Result<Wrapped> {
    let bins = state.join(BIN);
    let journal = bins.join(key.get(..16).unwrap_or(key));
    prune_others(cache.files(), &bins, &journal)?;
    cache.files().create_dir_all_at(&journal)?;
    let config = state.join("nextest.toml");
    let image = super::running_image()?;
    let exe = crate::own_image::named_image()?;
    let wrapper = pinned_wrapper(cache.files(), state, &exe, &image)?;
    cache.files().replace_at(
        &config,
        config_text(cache, config_root, &wrapper, &journal, (skip, unwrapped))?,
    )?;
    // WHAT IT CONFIGURED IS RETURNED WITH THE ARGV (CLOUD-2904, AU24): a
    // process-wide "last wrap" let a second journaled step in one process hand
    // the first's fake run the second's journal.
    Ok(Wrapped {
        argv: with_config(command, &config.to_string_lossy()),
        run: JournaledRun {
            promoter: Promoter::new(cache, stores, config_root, state),
            journal,
            skip: skip.to_vec(),
            unwrapped: unwrapped.to_vec(),
            report: report_path(cache, config_root),
        },
    })
}

/// A command under the journaling wrapper ([`wrap`]): the argv to run, and the
/// run it configured. Reads as the argv, which every caller runs.
#[derive(Debug, Clone)]
pub struct Wrapped {
    /// The command to run, its config named ahead of any `--`.
    pub argv: Vec<String>,
    /// What [`wrap`] configured for that run.
    pub run: JournaledRun,
}

impl std::ops::Deref for Wrapped {
    type Target = Vec<String>;

    fn deref(&self) -> &Vec<String> {
        &self.argv
    }
}

impl std::ops::DerefMut for Wrapped {
    fn deref_mut(&mut self) -> &mut Vec<String> {
        &mut self.argv
    }
}

/// What [`wrap`] configured for the run it wrapped, as data (CLOUD-3135): the
/// journal each wrapped case keeps its answer in, the cases the run leaves
/// out, the cases it runs bare and reads off its report, and that report.
/// A fake suite ([`schema::Suite::run_journaled`]) runs the lap from it,
/// never from the argv and config text nextest would parse.
#[derive(Debug, Clone)]
pub struct JournaledRun {
    /// The run's own promoter, holding the state its journal lives under
    /// ([`journaled`]'s step state).
    pub promoter: std::sync::Arc<Promoter>,
    /// The journal every wrapped case keeps its answer in.
    pub journal: PathBuf,
    /// The cases held, so left out of the run.
    pub skip: Vec<(String, String)>,
    /// The expected cases run without the wrapper, their passes read off
    /// [`Self::report`].
    pub unwrapped: Vec<(String, String)>,
    /// Where the run's `JUnit` report is read from.
    pub report: Option<PathBuf>,
}

/// One case of `run`, kept as its wrapper keeps it ([`case_with`]): the
/// binary `program` with the case's argv `test`, `passes` standing in for the
/// case's own process, run from the case's package directory `package_dir`,
/// as nextest runs each case from its own (a fake suite names it; the
/// test runner's working directory named the wrong package, so no pass note
/// ever matched and the seed keyed nothing, 18 Dec). The answer is the
/// wrapper's exit: 0 a pass, held or run.
///
/// # Errors
///
/// The journal cannot be read or written.
pub fn run_case(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    package_dir: &Path,
    run: &JournaledRun,
    program: &str,
    test: &[&str],
    passes: &dyn Fn() -> bool,
) -> Result<u8> {
    let mut args = vec![
        run.journal.to_string_lossy().into_owned(),
        program.to_owned(),
    ];
    args.extend(test.iter().map(|arg| (*arg).to_owned()));
    case_with(files, stores, package_dir, &args, &|_, _| {
        Ok((u8::from(!passes()), true))
    })
}

/// The wrapper every case execs, PINNED under `state` rather than named where
/// it was built (CLOUD-2789): a hard link to `exe` where the filesystem allows
/// one, else a copy of `image`, the running image ([`super::running_image`]),
/// replacing the last run's. NOT A COPY OF `exe` (CLOUD-2886): once a build
/// has replaced it, `exe` names a deleted file, and only the image still reads.
///
/// THE BUILD DIRECTORY MOVES UNDER A RUN. Cargo replaces `target/debug/batten`
/// by a new file on any build, and a run naming it then execs a path the kernel
/// reports as `… (deleted)`: every case failed `[double-spawn] failed to exec`
/// with exit 70, and the replay read 597 base bodies as expectation changes,
/// measured on #1276. A link keeps the inode the run started with; a copy keeps
/// its bytes.
fn pinned_wrapper(
    files: &dyn crate::fsio::files::Files,
    state: &Path,
    exe: &Path,
    image: &Path,
) -> Result<std::path::PathBuf> {
    let pinned = state.join("wrapper");
    match files.remove_file_at(&pinned) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).context("retire the last run's wrapper"),
    }
    if std::fs::hard_link(exe, &pinned).is_err() {
        files.copy(image, &pinned).context("pin the run-wrapper")?;
    }
    Ok(pinned)
}

/// The census decision over one format's sealed `records` (CLOUD-2904): each
/// record held under its key where `now`, today's selection digest by case,
/// still reads its recorded one; counted moved, unread or another digest
/// version where not, and keyed all the same. `relabelled` says the format
/// was stamped under another digest version; `build`, `folds` and `env` are
/// the key's build half, each package's unprobed fold and the environment.
/// Pure: no tree, no store, no render. Returns how many keyed records moved.
pub fn judge_sealed(
    records: &[&schema::Sealed],
    now: &std::collections::BTreeMap<(String, String), Option<String>>,
    (relabelled, build, folds, env): (
        bool,
        &str,
        &std::collections::BTreeMap<String, String>,
        &str,
    ),
    census: &mut Census,
    held: &mut HeldCases,
) -> usize {
    let mut keyed_moved = 0;
    for record in records {
        // A MOVED CASE IS KEYED TOO (F6, crash-only): its key is what its
        // recorded reach reads NOW, as a held case's is, so the pass it
        // earns this run is published under it and a container that pulls
        // it holds the case. Unkeyed, every case a change reached passed
        // into nothing, and a lap killed before its seed left none.
        let Some(tested) = now.get(&record.case).and_then(Option::as_deref) else {
            census.moved += 1;
            census.unread += 1;
            continue;
        };
        if tested != record.tested.as_str() {
            if relabelled {
                census.version += 1;
            } else {
                census.moved += 1;
            }
            keyed_moved += 1;
        }
        let (name, binary) = &record.case;
        // THE CASE'S OWN PACKAGE'S UNPROBED FOLD (CLOUD-2904, C6).
        let package = binary
            .split_once("::")
            .map_or(binary.as_str(), |(package, _)| package);
        let fold = folds
            .get(package)
            .or_else(|| folds.get(EVERY_UNPROBED))
            .map_or("", String::as_str);
        let build = format_build(build, fold);
        held.insert(
            record.case.clone(),
            expected(name, binary, tested, &build, env),
        );
    }
    keyed_moved
}

/// Cases by name and binary id: those a run holds, or those it runs with no
/// wrapper ([`wrap`]).
pub type CaseList<'a> = &'a [(String, String)];

/// The format tag of a run's journal key ([`run_key`]), moved whenever what
/// the key reads changes, so a journal of another reading is never this one's.
const RUN_KEY_FORMAT: &str = "rk1";

/// The key of one run's journal: what every case's build and run are a
/// function of, besides its own target and argv ([`case_key`]) — the non-Rust
/// inputs (`non_rust`, [`schema::resource_digest`]), every Rust file of
/// `resources` by content id, the build's inputs (`build`, [`build_digest`])
/// and the code-generation variables (`flags`, [`flags_digest`]).
#[must_use]
pub fn run_key(
    non_rust: &str,
    resources: &std::collections::BTreeMap<String, String>,
    build: &str,
    flags: &str,
) -> String {
    let mut hasher = blake3::Hasher::new();
    for part in [RUN_KEY_FORMAT, non_rust, build, flags] {
        hasher.update(part.as_bytes());
        hasher.update(b"\x1f");
    }
    for (path, id) in resources {
        if Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "rs")
        {
            hasher.update(format!("{path}\x1f{id}\x1e").as_bytes());
        }
    }
    hasher.finalize().to_hex().to_string()
}

/// [`run_key`] over the checkout at `root`, whose content ids are `resources`
/// ([`schema::resource_ids`]), under this process's build variables.
///
/// # Errors
///
/// The checkout cannot be read, or the compiler cannot be asked.
pub fn build_inputs(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
) -> Result<String> {
    let non_rust = schema::resource_digest(cache.files(), &cache.env(), root)?;
    let build = build_digest(cache, root, resources).context("the compiler cannot be asked")?;
    Ok(run_key(
        &non_rust,
        resources,
        &build,
        &run_variables(cache, root),
    ))
}

/// The variables a run's journal is a function of: the code-generation
/// variables ([`flags_digest`]) and the row's declared environment
/// ([`env_digest`] over [`journal_env`]), as a case's dependency key reads it
/// ([`expected`]). KEYED HERE TOO (#1276, 10 Dec): a case's pass is found by
/// its target in the run's journal before its dependency key, so with the
/// declared environment out of this key, another value of a declared variable
/// held every pass (`step_journal::key_a_declared_variable_reruns_every_case`).
fn run_variables(cache: &crate::run_cache::ParseCache, root: &Path) -> String {
    format!(
        "{}\x1f{}",
        flags_digest(&schema::build_flags(cache)),
        env_digest(cache.env().vars_os(), &journal_env(cache, root))
    )
}

/// The digest of the code-generation variables `flags` ([`schema::build_flags`]).
#[must_use]
pub fn flags_digest(flags: &std::collections::BTreeMap<String, String>) -> String {
    let mut hasher = blake3::Hasher::new();
    for (key, value) in flags {
        hasher.update(format!("{key}={value}\x1e").as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// `command` with `--config-file <config>` ahead of its first `--`, or last.
#[must_use]
pub fn with_config(command: &[String], config: &str) -> Vec<String> {
    let at = command
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(command.len());
    let mut out = command[..at].to_vec();
    out.extend([String::from("--config-file"), config.to_owned()]);
    out.extend(command[at..].iter().cloned());
    out
}

/// Write the run's selection under `state`: the start tree ([`RUN`]), an
/// empty [`PENDING`], [`PASS`] aged, and in [`EXPECT`] the dependency half of
/// the key of every case the sweep's reach store lets this tree select.
/// `resources` is the tree's content ids ([`schema::resource_ids`]).
///
/// # Errors
///
/// The state cannot be written, or the tree cannot be read.
fn select(
    (cache, stores): (
        &crate::run_cache::ParseCache,
        &dyn batten_facts::unit_store::Stores,
    ),
    root: &Path,
    state: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    command: &[String],
    whole_tree: &[String],
) -> Result<Census> {
    let expect = state.join(EXPECT);
    let _ = cache.files().remove_dir_all_at(&expect);
    // A RUN KILLED BEFORE ITS CLEAN END left its passes pending (CLOUD-2970
    // part 2): kept when the tree it started on is this one, which is
    // [`promote`]'s own test, so a pass of a moved tree still never outlives it.
    let now = schema::tree_ids_digest(resources);
    let started = cache.files().source_text_at(state.join(RUN)).ok();
    promote_pending(
        cache.files(),
        stores,
        state,
        stood(started.as_deref(), Some(&now)),
    )?;
    let _ = cache.files().remove_dir_all_at(state.join(RAN));
    let _ = cache.files().remove_dir_all_at(state.join(HIT));
    let _ = cache.files().remove_dir_all_at(state.join(SPAWNED));
    let _ = cache.files().remove_dir_all_at(state.join(REPLAYED));
    let _ = cache.files().remove_dir_all_at(state.join(HELD_STARTS));
    let _ = cache.files().remove_file_at(state.join(FINISHED));
    let _ = cache.files().remove_file_at(state.join(RUN_ENV));
    cache.files().create_dir_all_at(&expect)?;
    cache.files().create_dir_all_at(state.join(PENDING))?;
    cache.files().replace_at(state.join(RUN), now)?;
    if !builds_as_swept(command) {
        return Ok(Census {
            unswept: true,
            ..Census::default()
        });
    }
    let env = env_digest(cache.env().vars_os(), &journal_env(cache, root));
    // THE RUN'S ENVIRONMENT, for a seed that runs under its own to key the
    // passes this run leaves on ([`seed_passes`]).
    cache.files().replace_at(state.join(RUN_ENV), &env)?;
    let (held, mut census) = held_census(cache, stores, root, resources, &env)?;
    let expected = expectations(&held, whole_tree);
    census.held -= held.len() - expected.len();
    for ((name, binary), key) in &expected {
        cache
            .files()
            .replace_at(expect.join(expect_name(name, binary)), key)?;
    }
    census.skip = receipted(cache.files(), stores, state, &expected)?;
    // A CASE WITH A KEPT RED RUNS UNDER THE WRAPPER, which replays it
    // ([`DEP_RED`]); unwrapped, it would run and fail again.
    census.expected = expected
        .iter()
        .filter(|(_, key)| dep_red(cache.files(), state, &case_key(Key::Dep(key), &[])).is_none())
        .map(|(case, _)| case.clone())
        .collect();
    Ok(census)
}

/// Of `expected`, every case whose pass is already receipted under its
/// dependency key, each tallied a [`HIT`] under `state`.
///
/// HELD BEFORE THE RUN (CLOUD-2904, promise 2): such a case is filtered out
/// of the run ([`held_filter`]), never started to be replayed by the wrapper.
///
/// # Errors
///
/// A hit tally cannot be written.
fn receipted(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    expected: &HeldCases,
) -> Result<Vec<(String, String)>> {
    let mut skip = Vec::new();
    for ((name, binary), key) in expected {
        if held_took(stores, state, &case_key(Key::Dep(key), &[])).is_some() {
            files.create_dir_all_at(state.join(HIT))?;
            files.replace_at(state.join(HIT).join(expect_name(name, binary)), "")?;
            skip.push((name.clone(), binary.clone()));
        }
    }
    Ok(skip)
}

/// The pass keys a journaled run expects: `held` without every case the row
/// names in `whole_tree`.
///
/// A NAMED WHOLE-TREE CASE IS NEVER HELD (CLOUD-2784, kind 3): with no
/// expectation it runs on every head, which is the whole-tree key.
#[must_use]
pub fn expectations(held: &HeldCases, whole_tree: &[String]) -> HeldCases {
    held.iter()
        .filter(|((name, _), _)| !names_whole_tree(name, whole_tree))
        .map(|(case, key)| (case.clone(), key.clone()))
        .collect()
}

/// The census line a journaled step says of its selection: [`Census::line`],
/// or why selection held nothing.
#[must_use]
pub fn census_said(selected: std::result::Result<&Census, &anyhow::Error>) -> String {
    match selected {
        Ok(census) => census.line(),
        Err(why) => format!("batten note selection held 0: {why:#}\n"),
    }
}

/// Record the census `line` of `step_id` in the lap record of the checkout
/// at `root`.
///
/// THE CENSUS GOES TO THE LAP RECORD TOO, THE MOMENT IT IS TAKEN (#1276,
/// 10 Dec): on stderr alone it lived in one capture, and lap 53c156e's
/// `7956 tested digest moved` was resealed over by that lap's own seed
/// before anyone attributed it. The record survives restarts and reseals.
pub fn record_census(cache: &crate::run_cache::ParseCache, root: &Path, step_id: &str, line: &str) {
    crate::recorder::record_lap_line(
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        &format!(
            "census {step_id} {}",
            line.trim().trim_start_matches("batten note ")
        ),
    );
}

/// Whether the case `name` is one the row names as reading the whole tree:
/// the name itself, or a trailing `::` path of it.
fn names_whole_tree(name: &str, whole_tree: &[String]) -> bool {
    whole_tree.iter().any(|named| {
        name == named
            || name
                .strip_suffix(named.as_str())
                .is_some_and(|head| head.ends_with("::"))
    })
}

/// What one reading of the reach store held, and why each record it did not
/// hold went: the counts `ci-suite`'s gate log was missing when selection held
/// 0 of 12,128 (CLOUD-2784 part 1, open question 2).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Census {
    /// Sealed records the store holds.
    pub sealed: usize,
    /// Records held: their tested digest stands.
    pub held: usize,
    /// Dropped: their format cannot be read.
    pub unreadable: usize,
    /// Removed before reading: unreadable, and over another tree, so never
    /// readable again ([`schema::prune_unreadable`]).
    pub pruned: usize,
    /// Dropped: their suite was built under other flags.
    pub flags: usize,
    /// Dropped: keyed under another selection-digest version
    /// ([`schema::DIGEST_VERSION`]), a change to how a digest is taken rather
    /// than to the code it reads.
    pub version: usize,
    /// Dropped: their tested digest moved.
    pub moved: usize,
    /// Of [`Census::moved`]: no digest could be computed for them on this
    /// tree at all (step 1 (c), 8 Dec). A real change moves some cases; every
    /// case at once is this, and it names a different defect.
    pub unread: usize,
    /// The command does not build as the sweep did, so nothing was read.
    pub unswept: bool,
    /// Held cases whose pass is already receipted (name, binary id): filtered
    /// out of the run rather than started (CLOUD-2904, promise 2).
    pub skip: Vec<(String, String)>,
    /// Every case the run expects (name, binary id): each runs with no
    /// wrapper, its pass read from nextest's report ([`pending_from_report`],
    /// CLOUD-2904, promise 1).
    pub expected: Vec<(String, String)>,
}

impl Census {
    /// The one line the gate log carries: counts, never cases.
    #[must_use]
    pub fn line(&self) -> String {
        if self.unswept {
            return "batten note selection held 0: the command does not build as the sweep did\n"
                .to_owned();
        }
        format!(
            "batten note selection held {} of {} sealed; dropped {} unreadable format, {} other flags, {} other digest version, {} tested digest moved ({} unread now); pruned {} dead\n",
            self.held,
            self.sealed,
            self.unreadable,
            self.flags,
            self.version,
            self.moved,
            self.unread,
            self.pruned
        )
    }
}

/// Every case of the sweep's reach store under the checkout at `root` whose
/// sealed record still holds on that tree (its selection digest unmoved), with
/// the dependency half of its key ([`expected`]) under the environment digest
/// `env`. `resources` is the tree's content ids ([`schema::resource_ids`]).
///
/// ONE READING OF THE STORE, TWO CONSUMERS: [`select`] writes each into
/// [`EXPECT`] for the run-wrapper, and `test replay` keys each modified test's
/// verdict on it (`crate::replay`'s journal), so neither can drift from the other's
/// notion of what a case depends on. A case missing here is unknown, and each
/// consumer falls back to its own conservative key.
///
/// # Errors
///
/// The store's tree cannot be indexed, or the compiler cannot be asked.
pub fn held_cases(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    env: &str,
) -> Result<std::collections::BTreeMap<(String, String), String>> {
    held_census(cache, stores, root, resources, env).map(|(held, _)| held)
}

/// The cases a journaled run holds, keyed by binary and case, each with its
/// selection digest.
pub type HeldCases = std::collections::BTreeMap<(String, String), String>;

/// [`held_cases`] with the [`Census`] of what it held and why the rest went.
///
/// # Errors
///
/// As [`held_cases`].
pub fn held_census(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    env: &str,
) -> Result<(HeldCases, Census)> {
    let dump = cache.env().var(CENSUS_DUMP).map(std::ffi::OsString::from);
    // THE COMPILER IS ASKED ONLY WHERE A RECORD IS SEALED: an empty store
    // decides nothing a build could key.
    let judged = held_census_with(cache, stores, root, resources, env, || {
        case_build_digest(cache, root, resources).context("the compiler cannot be asked")
    })?;
    if let Some(dump) = dump {
        append_dump(cache.files(), std::path::Path::new(&dump), &judged.lines);
    }
    Ok((judged.held, judged.census))
}

/// What [`held_census_with`] judged of the reach store: each held case's pass
/// key, the counts, and one [`CENSUS_DUMP`] line per sealed record.
#[derive(Debug, Default)]
pub struct Judged {
    /// Each case's pass key ([`expected`]).
    pub held: HeldCases,
    /// The counts.
    pub census: Census,
    /// `<class>\t<first moved part>\t<name>\t<binary>`, one per record read.
    pub lines: Vec<String>,
}

/// [`held_census`] with the build half of every key taken from `build`, which
/// is called once and only when a record is sealed: the decision itself, over
/// the reach store of the checkout at `root`, no compiler asked.
///
/// # Errors
///
/// The state directory cannot be named, a format's index cannot be read, or
/// `build` fails.
pub fn held_census_with(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    env: &str,
    build: impl FnOnce() -> Result<String>,
) -> Result<Judged> {
    let base = crate::state::repo_state_dir_in(
        &cache.env(),
        &crate::git::state_checkout(&cache.env(), root),
    )?
    .join("mutate")
    .join("schema")
    .join("reach");
    held_census_in(cache, stores, root, &base, resources, env, build)
}

/// [`held_census_with`] over the reach store at `base`, named rather than
/// found through the checkout's state directory: the decision over a tree
/// and a store, neither of which need be a repository.
///
/// # Errors
///
/// As [`held_census_with`].
pub fn held_census_in(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    base: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    env: &str,
    build: impl FnOnce() -> Result<String>,
) -> Result<Judged> {
    held_census_over((cache, stores), root, base, resources, env, build, None)
}

/// [`held_census_in`] over `index`, the tree's [`schema::dependency_index`]
/// where the caller already built it for the store's one format, so a seal
/// and the judgement after it render each file once (CLOUD-2904); `None`
/// builds each format's here.
///
/// # Errors
///
/// As [`held_census_in`].
pub fn held_census_over(
    (cache, stores): (
        &crate::run_cache::ParseCache,
        &dyn batten_facts::unit_store::Stores,
    ),
    root: &Path,
    base: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    env: &str,
    build: impl FnOnce() -> Result<String>,
    index: Option<&schema::DependencyIndex>,
) -> Result<Judged> {
    let mut lines = Vec::new();
    let mut keyed_moved = 0;
    let mut held = std::collections::BTreeMap::new();
    let pruned = schema::prune_unreadable(cache.files(), stores, base)?;
    let sealed = schema::sealed_cases(stores, base);
    let mut census = Census {
        pruned,
        sealed: sealed.len(),
        ..Census::default()
    };
    if sealed.is_empty() {
        return Ok(Judged {
            held,
            census,
            lines,
        });
    }
    // THE CASE'S BUILD, NOT THE WORKSPACE'S (CLOUD-3044): a case's own
    // package closure, manifests and lockfile entries reach its key through
    // [`format_build`]'s fold; the build half here is only what every build
    // shares. Whole, one lockfile bump re-keyed all 12,732 cases (lap 21).
    let build = build()?;
    let flags = schema::build_flags(cache);
    let mut formats: std::collections::BTreeMap<&str, Vec<&schema::Sealed>> =
        std::collections::BTreeMap::new();
    for record in &sealed {
        formats.entry(&record.format).or_default().push(record);
    }
    for (key, records) in formats {
        // A FORMAT THAT CANNOT BE READ, OR A SUITE BUILT UNDER OTHER FLAGS, is
        // unknown for every record read in it.
        let Some(format) = schema::Format::load(cache.files(), base, key) else {
            census.unreadable += records.len();
            continue;
        };
        if schema::stored_flags(&format.flags) != flags {
            census.flags += records.len();
            continue;
        }
        // EVERY FORMAT IS JUDGED BY ITS DIGESTS (#1276, 10 Dec): a label names
        // HOW a digest was taken and is no input of one, so a format stamped
        // with another label over digests the current formula reproduces holds
        // its records. Dropped whole by label, the 12,547 records sealed at
        // 12:51 would read as another version though the formula took them.
        // A record that moved under another label is counted as that version.
        let relabelled = !format.digest.is_empty() && format.digest != schema::DIGEST_VERSION;
        // THE INDEX ONLY WHERE A CENSUS IS TAKEN (CLOUD-2904): one kept for
        // these inputs needs none, and building it was most of a warm case.
        let folds = unprobed_folds(cache.files(), root, resources, &format);
        let cases: std::collections::BTreeMap<(String, String), schema::Ran> = records
            .iter()
            .map(|record| (record.case.clone(), record.ran.clone()))
            .collect();
        let keyed = keyed_resources(resources, &format);
        // THE CENSUS OF A TREE AND FORMAT ONCE PER MACHINE (CLOUD-2904), kept
        // whole with its parts ([`schema::census_over`]).
        let (now, parts) = schema::census_over(
            cache.files(),
            &schema::Sources::on(&cache.env(), cache.shared_files(), root),
            index,
            &format,
            &cases,
            &keyed,
        )?;
        lines.extend(census_lines(&records, &now, &parts));
        keyed_moved += judge_sealed(
            &records,
            &now,
            (relabelled, &build, &folds, env),
            &mut census,
            &mut held,
        );
    }
    census.held = held.len() - keyed_moved;
    Ok(Judged {
        held,
        census,
        lines,
    })
}

/// The variable naming a file the census appends one line per record to:
/// `<class>\t<first moved part>\t<name>\t<binary>`, the class `held`,
/// `moved` or `unread`, the part `-` where none moved or none was recorded
/// (#1276, 10 Dec: a drop names its component, never only a count).
pub const CENSUS_DUMP: &str = "BATTEN_CENSUS_DUMP";

/// The census of `records` against `now`, one [`CENSUS_DUMP`] line each.
fn census_lines(
    records: &[&schema::Sealed],
    now: &std::collections::BTreeMap<(String, String), Option<String>>,
    parts: &std::collections::BTreeMap<(String, String), schema::Parts>,
) -> Vec<String> {
    records
        .iter()
        .map(|record| {
            let (class, part) = match now.get(&record.case).and_then(Option::as_deref) {
                None => ("unread", String::from("ran")),
                Some(tested) if tested == record.tested => ("held", String::from("-")),
                Some(_) => (
                    "moved",
                    parts
                        .get(&record.case)
                        .and_then(|parts| schema::first_moved_part(&record.parts, parts))
                        .unwrap_or_else(|| String::from("-")),
                ),
            };
            let (name, binary) = &record.case;
            format!("{class}\t{part}\t{name}\t{binary}")
        })
        .collect()
}

/// Append `lines` to `dump` ([`CENSUS_DUMP`]). An economy: a dump that
/// cannot be written is skipped.
fn append_dump(files: &dyn crate::fsio::files::Files, dump: &Path, lines: &[String]) {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    // ONE write of whole lines with a torn tail dropped, so a dump cut short by a
    // crash never glues a fragment to the next run's lines.
    let _ = files.append_whole_lines_as(dump, &text, crate::durable::Persist::Atomic);
}

/// The resources a format's records are keyed against: the index's, plus
/// the build's outputs as the sweep that sealed them keyed them.
///
/// THE BUILD'S OUTPUTS COME FROM THE FORMAT (CLOUD-2784): this reader never
/// builds, so the index alone names none of them, and every case including
/// one keyed on the whole tree and was never held (8967 of 8967 moved).
fn keyed_resources(
    resources: &std::collections::BTreeMap<String, String>,
    format: &schema::Format,
) -> std::collections::BTreeMap<String, String> {
    let mut keyed = resources.clone();
    keyed.extend(format.built.clone());
    keyed
}

/// The build half of a key for records read in one format: the build's inputs
/// and the sources of every package that format never probed.
fn format_build(build: &str, unprobed: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(build.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(unprobed.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// The key of every unprobed package folded into all cases alike
/// ([`unprobed_folds`]): a case whose package is not a workspace member's.
pub const EVERY_UNPROBED: &str = "*";

/// Each workspace package's unprobed fold: by package name, the digest of
/// the unprobed packages in its dependency closure (normal, dev and build
/// dependencies, itself included), each as [`unprobed_packages_digest`]
/// reads one; and under [`EVERY_UNPROBED`], every unprobed package.
///
/// PER PACKAGE, NEVER GLOBAL (CLOUD-2904, stage audit C6): folded into every
/// case alike, the first lap touching a crate no case reaches re-keyed every
/// record and cleared every reach record (640 s each time). A case runs code
/// of an unprobed package only through its own package's dependencies.
#[must_use]
pub fn unprobed_folds(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    format: &schema::Format,
) -> std::collections::BTreeMap<String, String> {
    let manifests: Vec<(String, String, toml::Table)> = resources
        .keys()
        .filter_map(|path| {
            let dir = match path.strip_suffix("Cargo.toml")? {
                "" => "",
                dir => dir.strip_suffix('/')?,
            };
            let table = files
                .source_text_at(root.join(path))
                .ok()?
                .parse::<toml::Table>()
                .ok()?;
            let name = table.get("package")?.get("name")?.as_str()?.to_owned();
            Some((name, dir.to_owned(), table))
        })
        .collect();
    let dirs: std::collections::BTreeMap<&str, &str> = manifests
        .iter()
        .map(|(name, dir, _)| (name.as_str(), dir.as_str()))
        .collect();
    let mut digests: std::collections::BTreeMap<&str, String> = std::collections::BTreeMap::new();
    for (_, dir, _) in &manifests {
        digests.insert(
            dir.as_str(),
            one_package_unprobed_digest(files, root, resources, format, dir),
        );
    }
    let depends: std::collections::BTreeMap<&str, Vec<&str>> = manifests
        .iter()
        .map(|(name, _, table)| (name.as_str(), workspace_dependencies(table, &dirs)))
        .collect();
    let lock = Lock::read(files, root);
    let workspace = root_manifest(files, root);
    let manifest_digests: std::collections::BTreeMap<&str, String> = manifests
        .iter()
        .map(|(name, dir, table)| {
            (
                name.as_str(),
                package_manifest_digest(files, root, resources, (dir, table), &workspace, &lock),
            )
        })
        .collect();
    let mut folds = std::collections::BTreeMap::new();
    let mut every = blake3::Hasher::new();
    for (dir, digest) in &digests {
        every.update(format!("{dir}\x1f{digest}\x1e").as_bytes());
    }
    for (name, manifest) in &manifest_digests {
        every.update(format!("\x1d{name}\x1f{manifest}").as_bytes());
    }
    folds.insert(
        String::from(EVERY_UNPROBED),
        every.finalize().to_hex().to_string(),
    );
    for (name, _, _) in &manifests {
        let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        let mut frontier = vec![name.as_str()];
        while let Some(next) = frontier.pop() {
            if seen.insert(next) {
                frontier.extend(depends.get(next).into_iter().flatten().copied());
            }
        }
        let mut hasher = blake3::Hasher::new();
        for package in seen {
            if let Some(dir) = dirs.get(package)
                && let Some(digest) = digests.get(dir)
            {
                hasher.update(format!("{dir}\x1f{digest}\x1e").as_bytes());
            }
            if let Some(manifest) = manifest_digests.get(package) {
                hasher.update(format!("\x1d{package}\x1f{manifest}").as_bytes());
            }
        }
        folds.insert(name.clone(), hasher.finalize().to_hex().to_string());
    }
    folds
}

/// The workspace packages `manifest` depends on, by name: each entry of its
/// dependency tables, top-level or under a target, that names a workspace
/// package (`dirs`), directly or through `package = ..`.
fn workspace_dependencies<'d>(
    manifest: &toml::Table,
    dirs: &std::collections::BTreeMap<&'d str, &'d str>,
) -> Vec<&'d str> {
    let mut tables: Vec<&toml::Table> = Vec::new();
    for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
        tables.extend(manifest.get(key).and_then(toml::Value::as_table));
        for target in manifest
            .get("target")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::values)
        {
            tables.extend(target.get(key).and_then(toml::Value::as_table));
        }
    }
    tables
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let named = value
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key);
            dirs.get_key_value(named).map(|(name, _)| *name)
        })
        .collect()
}

/// The digest of one unprobed package at `package` (a tree directory), as
/// [`unprobed_packages_digest`] reads it; empty where `format` probed it.
fn one_package_unprobed_digest(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    format: &schema::Format,
    package: &str,
) -> String {
    let only: std::collections::BTreeMap<String, String> = resources
        .iter()
        .filter(|(path, _)| {
            package.is_empty()
                || path.starts_with(&format!("{package}/"))
                || **path == format!("{package}/Cargo.toml")
        })
        .map(|(path, id)| (path.clone(), id.clone()))
        .collect();
    unprobed_packages_digest(files, root, &only, format)
}

/// The digest of every Rust source, by content id, of every workspace package
/// none of whose files `format` probed: everything under the package's
/// directory but its own `tests/`, `benches/` and `examples/`, which no other
/// crate links.
///
/// CONSERVATIVE BY CONSTRUCTION: a record names only the functions the sweep
/// probed, so code a case runs in a package the sweep never rendered (a
/// helper crate it links) is in no record. Folded into every key read in the
/// format, an edit there reruns every selected case rather than skipping one
/// that ran it.
#[must_use]
pub fn unprobed_packages_digest(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    format: &schema::Format,
) -> String {
    let packages: Vec<String> = resources
        .keys()
        .filter_map(|path| {
            let dir = match path.strip_suffix("Cargo.toml")? {
                "" => "",
                dir => dir.strip_suffix('/')?,
            };
            let manifest = files.source_text_at(root.join(path)).ok()?;
            manifest
                .parse::<toml::Table>()
                .ok()?
                .contains_key("package")
                .then(|| dir.to_owned())
        })
        .collect();
    // EACH FILE BELONGS TO ITS INNERMOST PACKAGE, so a nested crate is its own.
    let owner = |path: &str| -> Option<&String> {
        packages
            .iter()
            .filter(|dir| dir.is_empty() || path.starts_with(&format!("{dir}/")))
            .max_by_key(|dir| dir.len())
    };
    let probed: std::collections::BTreeSet<&String> = format
        .probed
        .iter()
        .filter_map(|file| owner(file))
        .collect();
    let mut hasher = blake3::Hasher::new();
    // EVERY FILE OF AN UNPROBED PACKAGE, NOT ITS RUST ALONE (CLOUD-2904,
    // round 4b): an `include_str!` there reads data no other key holds.
    for (path, id) in resources {
        let Some(dir) = owner(path).filter(|dir| !probed.contains(dir)) else {
            continue;
        };
        let inner = if dir.is_empty() {
            path.as_str()
        } else {
            &path[dir.len() + 1..]
        };
        // THE MANIFEST IS ITS FOLD'S, NORMALIZED (CLOUD-2959): its bytes move
        // on every release's version bump, which builds nothing different;
        // [`package_manifest_digest`] carries what it says the build reads.
        if inner == "Cargo.toml"
            || ["tests/", "benches/", "examples/"]
                .iter()
                .any(|own| inner.starts_with(own))
        {
            continue;
        }
        hasher.update(format!("{path}\x1f{id}\x1e").as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// Whether `command` builds the suite as the sweep's reach run did, so what a
/// record saw is what the suite runs: no feature, profile or target chosen
/// on its command line. One that does selects nothing.
#[must_use]
pub fn builds_as_swept(command: &[String]) -> bool {
    let tail = command
        .iter()
        .position(|arg| arg == "--")
        .map_or(command, |at| &command[..at]);
    !tail.iter().any(|arg| {
        let flag = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
        matches!(
            flag,
            "--features"
                | "--all-features"
                | "--no-default-features"
                | "--release"
                | "-r"
                | "--cargo-profile"
                | "--target"
                | "--config"
        ) || flag.starts_with("-F")
    })
}

/// The file in [`EXPECT`] a case's selection is written to.
#[must_use]
pub fn expect_name(name: &str, binary: &str) -> String {
    blake3::hash(format!("{name}\t{binary}").as_bytes())
        .to_hex()
        .to_string()
}

/// The dependency half of a case's key: its name and binary id, its selection
/// digest, the build's inputs and the environment.
#[must_use]
pub fn expected(name: &str, binary: &str, tested: &str, build: &str, env: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    for part in ["tc1", name, binary, tested, build, env] {
        hasher.update(part.as_bytes());
        hasher.update(b"\x1f");
    }
    hasher.finalize().to_hex().to_string()
}

/// The files whose bytes decide what the suite's build is, besides the Rust
/// a case's selection digest reads: every manifest and build script and what
/// each script includes by `#[path]`, the lockfile, cargo's and nextest's
/// config and the toolchain pin, with the compiler's own `-vV`. `None` where
/// the compiler cannot be asked.
#[must_use]
pub fn build_digest(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    Some(build_digest_with(
        cache.files(),
        root,
        resources,
        &compiler_version(cache, root)?,
    ))
}

/// The build inputs every case of the workspace shares: the root manifest, the
/// toolchain pin, cargo's and nextest's config, and the compiler. A member's
/// manifest, build script and lockfile entries are its own package's, and reach
/// only that package's cases, through [`unprobed_folds`]. `None` where the
/// compiler cannot be asked.
#[must_use]
pub fn case_build_digest(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    Some(case_build_digest_with(
        resources,
        &compiler_version(cache, root)?,
    ))
}

/// [`case_build_digest`] with the compiler's `-vV` already in hand.
#[must_use]
pub fn case_build_digest_with(
    resources: &std::collections::BTreeMap<String, String>,
    compiler: &[u8],
) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, id) in resources {
        if path == "Cargo.toml"
            || path == "rust-toolchain"
            || path == "rust-toolchain.toml"
            || path.starts_with(".cargo/config")
            || path == ".config/nextest.toml"
        {
            hasher.update(format!("{path}\x1f{id}\x1e").as_bytes());
        }
    }
    hasher.update(compiler);
    hasher.finalize().to_hex().to_string()
}

/// [`build_digest`] with the compiler's `-vV` already in hand.
#[must_use]
pub fn build_digest_with(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    compiler: &[u8],
) -> String {
    let mut paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for path in resources.keys() {
        let file = path.rsplit('/').next().unwrap_or(path);
        if matches!(
            file,
            "Cargo.toml" | "Cargo.lock" | "build.rs" | "rust-toolchain" | "rust-toolchain.toml"
        ) || path.starts_with(".cargo/config")
            || path == ".config/nextest.toml"
        {
            paths.insert(path.clone());
        }
        if file == "build.rs" {
            let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
            let script = files.lines_at(root.join(path)).into_iter().flatten();
            for line in script.map_while(Result::ok) {
                if let Some(rest) = line.trim().strip_prefix("#[path = \"")
                    && let Some((included, _)) = rest.split_once('"')
                {
                    paths.insert(if dir.is_empty() {
                        included.to_owned()
                    } else {
                        format!("{dir}/{included}")
                    });
                }
            }
        }
    }
    let mut hasher = blake3::Hasher::new();
    for path in &paths {
        hasher.update(format!("{path}\x1f").as_bytes());
        hasher.update(resources.get(path).map_or("-", String::as_str).as_bytes());
        hasher.update(b"\x1e");
    }
    hasher.update(compiler);
    hasher.finalize().to_hex().to_string()
}

/// The workspace-wide half of a sweep's build key (CLOUD-2959): the toolchain
/// pin, cargo's and nextest's configuration, the root manifest's profiles and
/// patches, and the compiler. What one package's build reads alone — its
/// manifest, build script and resolved dependencies — is that package's
/// ([`package_manifest_digest`]), folded per case, so a version bump or an
/// unrelated crate's lock entry leaves every other package's records whole.
///
/// The resume keys keep [`build_digest_with`]: they fold no package.
#[must_use]
pub fn toolchain_digest(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    compiler: &[u8],
) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, id) in resources {
        let file = path.rsplit('/').next().unwrap_or(path);
        if matches!(file, "rust-toolchain" | "rust-toolchain.toml")
            || path.starts_with(".cargo/config")
            || path == ".config/nextest.toml"
        {
            hasher.update(format!("{path}\x1f{id}\x1e").as_bytes());
        }
    }
    let mut workspace = root_manifest(files, root);
    for key in [
        "package",
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "target",
    ] {
        workspace.remove(key);
    }
    if let Some(table) = workspace
        .get_mut("workspace")
        .and_then(toml::Value::as_table_mut)
    {
        for key in [
            "members",
            "exclude",
            "default-members",
            "dependencies",
            "metadata",
        ] {
            table.remove(key);
        }
        if let Some(package) = table.get_mut("package").and_then(toml::Value::as_table_mut) {
            package.remove("version");
        }
    }
    hasher.update(b"\x1c");
    hasher.update(workspace.to_string().as_bytes());
    hasher.update(b"\x1c");
    hasher.update(compiler);
    hasher.finalize().to_hex().to_string()
}

/// The root `Cargo.toml` as a table, empty where there is none.
fn root_manifest(files: &dyn crate::fsio::files::Files, root: &Path) -> toml::Table {
    files
        .source_text_at(root.join("Cargo.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .unwrap_or_default()
}

/// What one package's build reads beyond its sources: its manifest with its
/// own version removed, the `[workspace.dependencies]` entries it inherits,
/// its build script and what that script includes, and every `Cargo.lock`
/// entry it reaches, a workspace package's by name alone. A version field is
/// the release's, never the build's: release-plz moves every one on a bump.
fn package_manifest_digest(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    (dir, table): (&str, &toml::Table),
    workspace: &toml::Table,
    lock: &Lock,
) -> String {
    let mut table = table.clone();
    let name = table
        .get("package")
        .and_then(|package| package.get("name"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if let Some(package) = table.get_mut("package").and_then(toml::Value::as_table_mut) {
        package.remove("version");
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(table.to_string().as_bytes());
    let inherited = workspace
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table);
    for dependency in dependency_names(&table) {
        if let Some(spec) = inherited.and_then(|deps| deps.get(&dependency)) {
            hasher.update(format!("\x1e{dependency}\x1f{spec}").as_bytes());
        }
    }
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let script = format!("{prefix}build.rs");
    if let Some(id) = resources.get(&script) {
        hasher.update(format!("\x1d{script}\x1f{id}").as_bytes());
        let text = files.lines_at(root.join(&script)).into_iter().flatten();
        for line in text.map_while(Result::ok) {
            if let Some(rest) = line.trim().strip_prefix("#[path = \"")
                && let Some((included, _)) = rest.split_once('"')
            {
                let path = format!("{prefix}{included}");
                let id = resources.get(&path).map_or("-", String::as_str);
                hasher.update(format!("\x1d{path}\x1f{id}").as_bytes());
            }
        }
    }
    hasher.update(b"\x1c");
    hasher.update(lock.closure(&name).as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// Every dependency key a manifest names, in any table, under a target or not.
fn dependency_names(manifest: &toml::Table) -> Vec<String> {
    let mut tables: Vec<&toml::Table> = Vec::new();
    for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
        tables.extend(manifest.get(key).and_then(toml::Value::as_table));
        for target in manifest
            .get("target")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::values)
        {
            tables.extend(target.get(key).and_then(toml::Value::as_table));
        }
    }
    tables
        .into_iter()
        .flat_map(|table| table.keys().cloned())
        .collect()
}

/// `Cargo.lock`'s resolved graph: each entry by name, as `(version, source,
/// checksum, dependencies)`.
#[derive(Debug, Default)]
struct Lock {
    entries: std::collections::BTreeMap<String, Vec<LockEntry>>,
}

/// One `[[package]]` of a `Cargo.lock`.
#[derive(Debug)]
struct LockEntry {
    version: String,
    source: Option<String>,
    checksum: String,
    dependencies: Vec<String>,
}

impl Lock {
    /// The lock at `root`, empty where there is none or it does not parse.
    fn read(files: &dyn crate::fsio::files::Files, root: &Path) -> Self {
        let mut lock = Self::default();
        let Some(table) = files
            .source_text_at(root.join("Cargo.lock"))
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok())
        else {
            return lock;
        };
        for package in table
            .get("package")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
            let Some(name) = field("name") else { continue };
            lock.entries
                .entry(name.to_owned())
                .or_default()
                .push(LockEntry {
                    version: field("version").unwrap_or_default().to_owned(),
                    source: field("source").map(str::to_owned),
                    checksum: field("checksum").unwrap_or_default().to_owned(),
                    dependencies: package
                        .get("dependencies")
                        .and_then(toml::Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                });
        }
        lock
    }

    /// The entry a dependency string names: `name`, `name version` or
    /// `name version (source)`, as cargo writes them.
    fn entry(&self, spec: &str) -> Option<&LockEntry> {
        let mut words = spec.split(' ');
        let candidates = self.entries.get(words.next()?)?;
        match words.next() {
            None => candidates.first(),
            Some(version) => candidates.iter().find(|entry| entry.version == version),
        }
    }

    /// Every entry `package` reaches, its own included, one line each in a
    /// fixed order: a workspace package (no `source`) by name alone, any other
    /// by name, version, source and checksum.
    fn closure(&self, package: &str) -> String {
        let mut seen = std::collections::BTreeSet::new();
        let mut frontier = vec![package.to_owned()];
        while let Some(spec) = frontier.pop() {
            let Some(entry) = self.entry(&spec) else {
                continue;
            };
            let name = spec.split(' ').next().unwrap_or_default();
            let line = match &entry.source {
                None => format!("{name}\n"),
                Some(source) => format!("{name} {} {source} {}\n", entry.version, entry.checksum),
            };
            if seen.insert(line) {
                frontier.extend(entry.dependencies.iter().cloned());
            }
        }
        seen.into_iter().collect()
    }
}

/// `rustc -vV` as the toolchain ladder resolves the compiler, through the
/// placed adapter.
#[must_use]
pub fn compiler_version(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<Vec<u8>> {
    let argv = ["rustc", "-vV"].map(str::to_owned);
    let (code, said) =
        crate::exec::piped_argv(cache, root, &argv, "", crate::exec::Diagnostics::Drop, &[])?;
    // A SUCCESSFUL `-vV` ALWAYS PRINTS its release line; the exit is the test.
    (code == 0).then(|| said.into_bytes())
}

/// The variables a journaled case is keyed on where no step declares its own
/// ([`journal_env`]): Rust's and cargo's, CI and home. NEVER `PATH`
/// (CLOUD-2973): its first entry differs per container while every tool on it
/// is the same, and the tools a run finds are keyed by its tool lines.
///
/// NEVER `BATTEN_*` (CLOUD-2959): the engine's own variables describe the run,
/// not the code under test, and several change on every one of them
/// (`BATTEN_TASK_PID`, `BATTEN_LAND_LAP`, `BATTEN_LAP_TREE`, …). Keyed, no
/// journaled pass ever matched the next lap's key: F3 held 299 of 300 cases
/// and still ran all 300, and ran 1 once the engine's variables were out.
pub const DEFAULT_ENV: [&str; 4] = ["RUST*", "CARGO_*", "CI", "HOME"];

/// The job count, which a wildcard pattern never keys (conformance C11: "the
/// job count" changes, `ran=0`). How many jobs build or run a unit is the
/// container's, not the unit's input; `CARGO_*` and `RUST*` would otherwise
/// sweep these in and re-run every unit on a host with another core count.
/// A row that declares one BY NAME still keys it.
pub const JOB_COUNT: [&str; 3] = [
    "CARGO_BUILD_JOBS",
    "RUST_TEST_THREADS",
    "NEXTEST_TEST_THREADS",
];

/// The tool line a step declares its keyed environment with (CLOUD-2786):
/// `batten step env [--exclude NAME]... -- PATTERN...`, an entry of the row's
/// committed `tools` array, answered in-process by the step cache as
/// `step base` is. ONE COMMITTED AUTHORITY: the declaration is the row's own
/// tool line, so it needs no key of its own and no task-runner variable.
pub const ENV: [&str; 3] = ["batten", "step", "env"];

/// A step's declared environment: the names and `PREFIX*` patterns its key
/// reads, and the names it leaves out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredEnv {
    /// Names, or prefixes ending `*`, whose variables are keyed.
    pub env: Vec<String>,
    /// Names a pattern of `env` matches that are never keyed.
    pub exclude: Vec<String>,
}

impl DeclaredEnv {
    /// Whether the variable `name` is keyed: a declaration matches it and no
    /// exclusion names it.
    ///
    /// A PATTERN NEVER KEYS PLUMBING (10 Dec): the lap's own variables
    /// ([`crate::step::LAP_PLUMBING`]) and what every unit is passed unkeyed
    /// ([`crate::step::PASSED_UNKEYED`]) are locations and process basics, not
    /// inputs. `BATTEN_*` keyed `BATTEN_LAND_STORE`, a path, so every case key
    /// differed per container and moved when an engine began to set it: lap
    /// `7449f54` held 9,303 expected keys and reused 0. A row that names one
    /// exactly still keys it.
    #[must_use]
    pub fn keys(&self, name: &str) -> bool {
        let by_name = self.env.iter().any(|pattern| pattern == name);
        let plumbing = JOB_COUNT.contains(&name)
            || crate::step::LAP_PLUMBING.contains(&name)
            || crate::step::PASSED_UNKEYED.contains(&name);
        let by_pattern = !plumbing
            && self
                .env
                .iter()
                .any(|pattern| crate::exec::env_matches(name, pattern));
        (by_name || by_pattern) && !self.exclude.iter().any(|excluded| excluded == name)
    }

    /// [`DEFAULT_ENV`], excluding nothing.
    #[must_use]
    pub fn fallback() -> Self {
        Self {
            env: DEFAULT_ENV.map(String::from).to_vec(),
            exclude: Vec::new(),
        }
    }
}

/// Whether `name` is `^[A-Z_][A-Z0-9_]*$`.
fn variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_uppercase() || first == '_')
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The declaration `env` and `exclude` make, `None` when `env` is empty, an
/// entry of `env` is neither a name nor a `PREFIX*` pattern, or an entry of
/// `exclude` is not a name (an exclusion never carries a `*`).
#[must_use]
pub fn declare(env: Vec<String>, exclude: Vec<String>) -> Option<DeclaredEnv> {
    let patterns_valid = env
        .iter()
        .all(|entry| variable_name(entry.strip_suffix('*').unwrap_or(entry)));
    let names_valid = exclude.iter().all(|entry| variable_name(entry));
    (!env.is_empty() && patterns_valid && names_valid).then_some(DeclaredEnv { env, exclude })
}

/// The [`DeclaredEnv`] a tool line's words after [`ENV`] spell, or `None` for
/// any other shape — which keys nothing, so the step runs. Only the canonical
/// spelling is read: `--exclude NAME` as separate tokens, then `--`.
#[must_use]
pub fn env_ask(words: &[String]) -> Option<DeclaredEnv> {
    let mut exclude = Vec::new();
    let mut rest = words.iter();
    loop {
        match rest.next()?.as_str() {
            "--exclude" => exclude.push(rest.next()?.clone()),
            "--" => break,
            _ => return None,
        }
    }
    declare(rest.cloned().collect(), exclude)
}

/// The environment a row's `tools` declare: its first entry spelled
/// `batten step env ...` ([`ENV`], [`env_ask`]); `None` when it has none or
/// that entry does not parse.
#[must_use]
pub fn declared_env(tools: &[Vec<String>]) -> Option<DeclaredEnv> {
    tools
        .iter()
        .find_map(|tool| {
            tool.get(..ENV.len())
                .filter(|head| head.iter().map(String::as_str).eq(ENV))
                .and_then(|_| tool.get(ENV.len()..))
        })
        .and_then(env_ask)
}

/// The environment a journaled case is keyed on in the checkout at `root`:
/// what the committed `[[step]]` row with `journal = "nextest"` declares in
/// its `tools` ([`declared_env`]), or [`DeclaredEnv::fallback`] where no row
/// is journaled, the authority will not load, or the row declares nothing
/// readable.
#[must_use]
pub fn journal_env(cache: &crate::run_cache::ParseCache, root: &Path) -> DeclaredEnv {
    crate::resolve::committed(cache, root, &crate::resolve::Overrides::default())
        .ok()
        .and_then(|config| {
            config
                .steps()
                .iter()
                .find(|row| row.journal == Some(crate::step_table::Journal::Nextest))
                .cloned()
        })
        .and_then(|row| declared_env(row.tools()))
        .unwrap_or_else(DeclaredEnv::fallback)
}

/// The digest of every variable of `vars` that `declared` keys.
#[must_use]
pub fn env_digest(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    declared: &DeclaredEnv,
) -> String {
    let kept: std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString> = vars
        .filter(|(key, _)| key.to_str().is_some_and(|key| declared.keys(key)))
        .collect();
    let mut hasher = blake3::Hasher::new();
    for (key, value) in kept {
        hasher.update(key.as_encoded_bytes());
        hasher.update(b"=");
        hasher.update(value.as_encoded_bytes());
        hasher.update(b"\x1e");
    }
    hasher.finalize().to_hex().to_string()
}

/// Remove what an earlier layout left directly under `state`: a binary
/// journal named by its input state, which [`prune_others`] no longer sees.
///
/// # Errors
///
/// A directory cannot be removed.
fn retire_legacy(files: &dyn crate::fsio::files::Files, state: &Path) -> Result<()> {
    let Ok(entries) = files.read_dir_at(state) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry?.path();
        let ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| [BIN, EXPECT, PASS, PENDING, RAN, DEP_RED].contains(&name));
        if files.is_dir(&path) && !ours {
            files
                .remove_dir_all_at(&path)
                .with_context(|| format!("prune {}", path.display()))?;
        }
    }
    Ok(())
}

/// End a journaled run in the checkout at `root`: move every dependency pass
/// it left pending into [`PASS`] if the tree it started on still stands, and
/// drop them otherwise. A pass over a tree that moved mid-run may be a pass
/// of a binary built from neither tree, so it never outlives its run.
///
/// # Errors
///
/// The state cannot be read or written.
pub fn promote(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    tree: &crate::git::WorktreeRoot,
) -> Result<usize> {
    let root = tree.path();
    let stores = &publishing(cache.cwd(), stores);
    let now = schema::resource_ids(cache.files(), &cache.env(), tree)
        .map(|ids| schema::tree_ids_digest(&ids))
        .ok();
    let mut promoted = 0;
    for state in step_states(cache.files(), &cache.env(), root) {
        pending_from_report(cache, &state, root);
        let started = cache.files().source_text_at(state.join(RUN)).ok();
        promoted += promote_pending(
            cache.files(),
            stores,
            &state,
            stood(started.as_deref(), now.as_deref()),
        )?;
    }
    Ok(promoted)
}

/// Whether the tree a run `started` on is the tree there is `now`: never where
/// either is unknown, which is a pass of an unknown tree.
fn stood(started: Option<&str>, now: Option<&str>) -> bool {
    started.is_some() && started == now
}

/// What [`stood_digest`] last read: each keyed path's and each of its
/// directories' stat, and the tree's digest they stood for.
type TreeMemo = (
    std::path::PathBuf,
    Vec<(std::path::PathBuf, Option<(u64, std::time::SystemTime)>)>,
    String,
);

// PROCESS-WIDE: keyed by the tree it read and checked against every keyed path's stat on each read, so it never answers for a tree that moved; any run asking is owed it
static TREE_MEMO: std::sync::Mutex<Option<TreeMemo>> = std::sync::Mutex::new(None);

/// The tree's [`schema::tree_ids_digest`], read whole only when a stat moved.
///
/// ONE TREE READ PER CHANGE, NEVER ONE PER PASS (CLOUD-2904): the promoter
/// woke once a case and re-read every file's id to learn the tree still
/// stood, 300 whole-tree reads over F6's 300 serial cases. Every path the
/// last read keyed, and every directory above one (a created or removed file
/// moves its directory's mtime), is stat'd; any difference reads again.
fn stood_digest(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    tree: &crate::git::WorktreeRoot,
) -> Option<String> {
    let root = tree.path();
    let stat = |path: &std::path::Path| {
        files
            .symlink_meta(path)
            .ok()
            .and_then(|meta| Some((meta.len, files.modified(path)?)))
    };
    // KEYED BY THE TREE IT READ (#1276): a root named relative stats the
    // same paths in whichever directory the next caller runs from.
    let here = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    if let Ok(memo) = TREE_MEMO.lock()
        && let Some((read, stats, digest)) = memo.as_ref()
        && *read == here
        && stats.iter().all(|(path, was)| stat(path) == *was)
    {
        return Some(digest.clone());
    }
    let ids = schema::resource_ids(files, env, tree).ok()?;
    let digest = schema::tree_ids_digest(&ids);
    let mut paths: std::collections::BTreeSet<std::path::PathBuf> =
        std::collections::BTreeSet::new();
    for path in ids.keys() {
        let mut at = root.join(path);
        paths.insert(at.clone());
        while at.pop() && at.starts_with(root) {
            if !paths.insert(at.clone()) {
                break;
            }
        }
    }
    let stats = paths.into_iter().map(|path| {
        let was = stat(&path);
        (path, was)
    });
    if let Ok(mut memo) = TREE_MEMO.lock() {
        *memo = Some((here, stats.collect(), digest.clone()));
    }
    Some(digest)
}

/// The passes a journaled run in the checkout at `root` has left pending so far,
/// moved to the store while the tree the run started on still stands: each
/// pending pass on its own, and the directory kept for the cases still running.
///
/// PUBLISHED AS THEY PASS (F6, crash-only): a pass held pending until the
/// run's end was lost with a killed run's container. This runs in the step's
/// own process, never a case's, so its tree read is not one of the step's.
///
/// # Errors
///
/// The state cannot be read or written.
pub fn promote_passed(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    tree: &crate::git::WorktreeRoot,
    state: &Path,
) -> Result<usize> {
    let stores = &publishing(cache.cwd(), stores);
    let started = cache.files().source_text_at(state.join(RUN)).ok();
    let now = stood_digest(cache.files(), &cache.env(), tree);
    if !stood(started.as_deref(), now.as_deref()) {
        return Ok(0);
    }
    promote_written(cache.files(), stores, state, |path| {
        cache.files().remove_file_at(path)
    })
}

/// Put every pass written pending under `state` into the store, `taken` told
/// of each one's file once the store holds it. Returns how many.
///
/// A WRITE IN FLIGHT IS NOT A PASS (conformance N2): a pass is written to a
/// temp beside it and renamed, and the promoter lists while cases still pass.
/// Taken as a pass, the temp was removed, the rename failed, and the case's
/// pass was lost: a killed lap's rerun ran 4 cases where 1 was owed.
fn promote_written(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    mut taken: impl FnMut(&Path) -> std::io::Result<()>,
) -> Result<usize> {
    let Ok(entries) = files.read_dir_at(state.join(PENDING)) else {
        return Ok(0);
    };
    let mut promoted = 0;
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !crate::durable::is_temp(name))
        else {
            continue;
        };
        put_pass_took(
            stores,
            state,
            name,
            files.source_text_at(&path).unwrap_or_default().as_bytes(),
        )?;
        taken(&path)?;
        promoted += 1;
    }
    Ok(promoted)
}

/// One nextest status line's pass, as its live output prints it: the case's
/// binary id, its name and its duration in microseconds. `None` for any other
/// line. Colour escapes are ignored.
///
/// A BARE CASE'S PASS LEAVES AS IT PASSES (CLOUD-2904, promise 2): an expected
/// case runs with no wrapper (promise 1), and its pass was read only from the
/// run's report, which nextest writes at the run's end. A lap killed partway
/// never wrote one, and its rerun ran every case it had passed.
#[must_use]
pub fn pass_of_line(line: &str) -> Option<(String, String, u64)> {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            for end in chars.by_ref() {
                if end.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(ch);
        }
    }
    let rest = plain.trim_start().strip_prefix("PASS")?.trim_start();
    let rest = rest.strip_prefix('[')?;
    let (secs, rest) = rest.split_once(']')?;
    let secs: f64 = secs.trim().strip_suffix('s')?.trim().parse().ok()?;
    // THE COUNTER IS PADDED: nextest prints `( 1/30)` for the first nine of
    // thirty, so it is skipped to its `)`, never as one word (conformance N2:
    // the first nine passes of every run were read as no pass).
    let rest = rest.trim_start();
    let rest = match rest.strip_prefix('(') {
        Some(counted) => counted.split_once(')')?.1,
        None => rest,
    };
    let mut words = rest.split_whitespace();
    let (binary, name) = (words.next()?, words.next()?);
    if words.next().is_some() {
        return None;
    }
    // Saturating: a duration past u64 microseconds is no real case's.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative duration, saturating"
    )]
    let took = (secs * 1_000_000.0) as u64;
    Some((binary.to_owned(), name.to_owned(), took))
}

/// Leave pending, under the run state of the journaled step this process
/// runs, the pass of every expected case `chunk`'s nextest lines report
/// ([`pass_of_line`]), keyed as the wrapper keys it ([`dependency_key`]).
/// Returns how many it left. A case with no expectation leaves none.
pub fn pending_from_output(
    files: &dyn crate::fsio::files::Files,
    tail: &std::sync::Mutex<Vec<u8>>,
    state: &Path,
    chunk: &[u8],
) -> usize {
    // A LINE SPLIT ACROSS TWO CHUNKS IS READ WHOLE: its head is kept until
    // the chunk holding its end arrives. Read per chunk, 9 of 29 passes a
    // killed lap had earned were lost (conformance N2). The head is the
    // RUN's (`tail`), never the process's: two runs' output never splices.
    let Ok(mut tail) = tail.lock() else {
        return 0;
    };
    tail.extend_from_slice(chunk);
    let Some(end) = tail.iter().rposition(|byte| *byte == b'\n') else {
        return 0;
    };
    let whole: Vec<u8> = tail.drain(..=end).collect();
    pending_from_lines(files, state, &String::from_utf8_lossy(&whole))
}

/// [`pending_from_output`] over the run state `state` and `text`.
fn pending_from_lines(files: &dyn crate::fsio::files::Files, state: &Path, text: &str) -> usize {
    let mut left = 0;
    for (binary, name, took) in text.lines().filter_map(pass_of_line) {
        let Some(expected) = files
            .source_text(&state.join(EXPECT).join(expect_name(&name, &binary)))
            .ok()
            .filter(|held| !held.is_empty())
        else {
            continue;
        };
        let pending = state.join(PENDING);
        // An economy: a pending pass that cannot be written costs the next
        // run this case, never this run its verdict.
        if files.create_dir_all(&pending).is_ok()
            && files
                .replace(
                    &pending.join(case_key(Key::Dep(&expected), &[])),
                    took.max(1).to_string().as_bytes(),
                )
                .is_ok()
        {
            left += 1;
        }
    }
    left
}

/// ONE JOURNALED RUN'S PROMOTER (CLOUD-2904, AU24): the tree it runs in, the
/// state its passes leave pending under, and its own coalesced worker. Once
/// one per process, reading a process-wide run state and the working
/// directory, so two journaled steps in one process promoted into whichever
/// state was set last.
pub struct Promoter {
    /// The checkout the run's tree stands in.
    tree: PathBuf,
    /// The run state its passes leave pending under.
    state: PathBuf,
    /// A pass line was seen since the worker last read the pending passes.
    passed: std::sync::atomic::AtomicBool,
    /// The one pass in flight, while it runs.
    worker: crate::exec::Coalesced,
    /// The unfinished last line of this run's output read so far.
    tail: std::sync::Mutex<Vec<u8>>,
    /// Where the run keeps its unit stores, which its passes are promoted
    /// into (AU31): the run's own, held for the worker's life.
    stores: std::sync::Arc<dyn batten_facts::unit_store::Stores>,
    /// The run: its environment keys the tree, and its drainer pushes what is
    /// promoted (AU30).
    cache: crate::run_cache::ParseCache,
}

impl std::fmt::Debug for Promoter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Promoter")
            .field("tree", &self.tree)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Promoter {
    /// The promoter of the run under `state` in the checkout at `tree`.
    #[must_use]
    pub fn new(
        cache: &crate::run_cache::ParseCache,
        stores: std::sync::Arc<dyn batten_facts::unit_store::Stores>,
        tree: &Path,
        state: &Path,
    ) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            tree: tree.to_path_buf(),
            state: state.to_path_buf(),
            passed: std::sync::atomic::AtomicBool::new(false),
            worker: crate::exec::Coalesced::new(),
            tail: std::sync::Mutex::new(Vec::new()),
            stores,
            cache: cache.clone(),
        })
    }

    /// The passes `chunk` of this run's output leaves pending (see
    /// [`pending_from_output`]), its split line kept for this run alone.
    pub fn pending_from_output(&self, chunk: &[u8]) -> usize {
        let left = pending_from_output(self.cache.files(), &self.tail, &self.state, chunk);
        // FROM HERE A KILLED RUN KEEPS THE PASS: its pending file is named, and
        // the next run's selection promotes it.
        for _ in 0..left {
            batten_ambient::stop::nth(&self.cache.env(), "J1");
        }
        left
    }

    /// The run state its passes leave pending under.
    #[must_use]
    pub fn state(&self) -> &Path {
        &self.state
    }

    /// A case passed: run [`promote_passed`] for this run, once per pass of
    /// its worker however many lines arrive during it.
    pub fn wake(self: &std::sync::Arc<Self>) {
        self.passed.store(true, std::sync::atomic::Ordering::SeqCst);
        let promoter = std::sync::Arc::clone(self);
        self.worker.wake(move || promoter.promote_while_passing());
    }

    /// The worker's pass: [`promote_passed`] until no pass arrived during one.
    fn promote_while_passing(&self) {
        while self.passed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            if let Ok(tree) = crate::git::WorktreeRoot::at(&self.tree) {
                // EACH PASS LEAVES AS ITS CASE PASSED (conformance F6): a
                // lap killed mid-suite must leave its passes in the shared
                // store, so a fresh container runs only what was open.
                // Inside a lap only the graph exported (6d8a4c8), at a node's
                // end, which a killed long node never reaches. This driver
                // arms one drainer for the step; its wakes coalesce, so the
                // pushes follow the push round trip, never one per case.
                let env = self.cache.env();
                if promote_passed(&self.cache, &*self.stores, &tree, &self.state)
                    .is_ok_and(|promoted| promoted > 0)
                    && in_this_lap(self.cache.cwd(), &env)
                    && let Some(calls) = LAP_CALLS.get()
                {
                    (calls.export_soon)(&self.cache, tree.path());
                }
            }
        }
    }

    /// Wait for the worker's last pass, so the run's own end reads what it
    /// left.
    pub fn join(&self) {
        self.worker.join();
    }
}

/// [`promote`]'s move, `stood` saying whether the run's tree still stands.
///
/// # Errors
///
/// The state cannot be read or written.
pub fn promote_pending(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    stood: bool,
) -> Result<usize> {
    let pending = state.join(PENDING);
    if !files.exists(&pending) {
        return Ok(0);
    }
    let promoted = if stood {
        promote_written(files, stores, state, |_| Ok(()))?
    } else {
        0
    };
    files.remove_dir_all_at(&pending)?;
    Ok(promoted)
}

/// Under the run state: a reach seed is owed and waits for the lap that holds
/// the land singleton to end ([`lap_ended`]).
const SEED_PENDING: &str = "seed-pending";

/// The variable that makes `batten mutate cargo` the reach seed: the reach
/// phase over every workspace package, not a change's (CLOUD-2842).
pub const SEED_ENV: &str = batten_facts::unit_store::SEED_ENV;

/// The singleton and registry name a running seed holds, so two never stack
/// and a lap can find the one to preempt.
pub const SEED_TASK: &str = "reach-seed";

/// The singleton a landing lap holds (`batten land lap`).
const LAND_TASK: &str = "land";

/// What [`seed`] did after a passing journaled run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seeded {
    /// On CI: no reader restores the store there, so a seed spends metered
    /// minutes for nothing.
    NotOnCi,
    /// Inside a reach or sweep run, or a seed itself: a nested seed would
    /// sweep a fixture and stack under the running one.
    Nested,
    /// The selection held every case that passed: nothing to seed.
    Covered,
    /// A lap holds the land singleton: the seed waits for it to end.
    Deferred,
    /// The seed was spawned detached, or one already runs.
    Spawned,
    /// The lap's own stage ran the seed to its end, inline (9 Dec).
    Ran,
}

/// Whether this process runs a stage of the lap holding the land singleton in
/// `git_dir`: [`seeds_inline`] over `BATTEN_LAND_LAP` and that holder.
pub(crate) fn lap_stage_here(cache: &crate::run_cache::ParseCache, git_dir: &Path) -> bool {
    seeds_inline(
        cache
            .env()
            .var(batten_facts::unit_store::LAP_PID_ENV)
            .as_deref(),
        batten_base::task::singleton_holder(cache.files(), git_dir, LAND_TASK).as_deref(),
    )
}

/// Whether the seed runs inline, in the calling stage's own time: only where
/// `lap`, the land pid this process was started under, is `holder`, the pid
/// holding the land singleton of the store being seeded.
///
/// NEVER `BATTEN_LAND_LAP` ALONE (9 Dec): every unit of a lap inherits it, a
/// test case included, so a suite case calling `seed` over its own fixture ran
/// a whole-workspace reach seed inline, wrote ~11 GB in a burst and stopped
/// the lap at its disk floor. A fixture's store is held by no land, or by the
/// case's own pid; only the lap's own stage seeds the store its land holds.
fn seeds_inline(lap: Option<&str>, holder: Option<&str>) -> bool {
    lap.is_some() && lap == holder
}

/// After a passing journaled run in the checkout at `root`: seed the reach
/// store when the selection held fewer cases than the run passed, so the next
/// head selects what this one could not (CLOUD-2842).
///
/// AN ECONOMY, NEVER A VERDICT: whatever it decides, the step's exit stands,
/// and a seed that fails leaves the selection as it was, which re-runs.
#[must_use]
pub fn seed(cache: &crate::run_cache::ParseCache, root: &Path) -> Seeded {
    seed_with(cache, root, |name| {
        cache.env().var(name).map(std::ffi::OsString::from)
    })
}

/// [`seed`], its environment read through `var`: what a case passes as data
/// where the process's own cannot be set ([`nested`]).
fn seed_with(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Seeded {
    if ci_named(var("CI").as_deref()) {
        return Seeded::NotOnCi;
    }
    if nested(&var) {
        return Seeded::Nested;
    }
    if step_states(cache.files(), &cache.env(), root)
        .iter()
        .all(|state| owed(cache.files(), state).is_empty())
    {
        return Seeded::Covered;
    }
    request_seed(cache, root)
}

/// The cases a seed owes the run state `state`: each the run passed (a [`RAN`]
/// note, written only on a pass) that its selection did not hold ([`EXPECT`]).
/// A FAILING CASE IS NEVER OWED (CLOUD-2961): it left no note, so a red run
/// seeds every case that passed in it and nothing else, and the failing one
/// runs again.
fn owed(files: &dyn crate::fsio::files::Files, state: &Path) -> std::collections::BTreeSet<String> {
    let names = |dir: &str| -> std::collections::BTreeSet<String> {
        files
            .read_dir_at(state.join(dir))
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect()
    };
    let held = names(EXPECT);
    names(RAN)
        .into_iter()
        .filter(|case| !covered(&held, case))
        .collect()
}

/// Whether the selection `held` holds the passed case `case`.
///
/// APART FROM [`seed`] so a case can reach it: every case the reach recorder
/// runs carries the recorder's environment, so [`seed`] answers `Nested` there
/// before this question is asked (CLOUD-2789).
fn covered(held: &std::collections::BTreeSet<String>, case: &str) -> bool {
    held.contains(case)
}

/// Whether a `CI` value names a CI run: present and not empty. Apart from
/// the read so a case judges it without setting the process's environment.
/// Its callers read `CI` inline rather than through a wrapper, whose own
/// `-> bool` mutant no case outside CI could tell apart (CLOUD-2789).
fn ci_named(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|ci| !ci.is_empty())
}

/// Whether this process runs inside a reach or sweep run, or is a seed, read
/// through `var`. A PARAMETER RATHER THAN THE PROCESS ENVIRONMENT (CLOUD-2789):
/// a sweep sets [`schema::ACTIVE`] on every case it judges, so a case reading
/// the real environment there always sees "nested", and the workspace forbids
/// the `unsafe` that `set_var` would need to make it see anything else.
fn nested(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    [SEED_ENV, schema::REACH, schema::RECORD, schema::ACTIVE]
        .iter()
        .any(|name| var(name).is_some())
}

/// Spawn the seed, or leave it owed while a lap holds the land singleton.
fn request_seed(cache: &crate::run_cache::ParseCache, root: &Path) -> Seeded {
    let Ok(git_dir) = crate::git::store_git_dir(&cache.env(), root) else {
        return Seeded::Covered;
    };
    // THE LAP'S OWN STAGE SEEDS IN ITS OWN TIME (9 Dec, crash-only): deferred
    // to `lap_ended` whenever a lap held the singleton, the seed never ran in a
    // land loop, whose lap always holds it and whose crash never ends it, so
    // the reach store stood at 4 Dec and every engine change re-ran all 12,772
    // cases. A stage of the lap is the lap's work, not a process beside it.
    if lap_stage_here(cache, &git_dir) {
        let Ok(exe) = crate::own_image::running_image() else {
            return Seeded::Covered;
        };
        let argv = [
            exe.to_string_lossy().into_owned(),
            String::from("mutate"),
            String::from("cargo"),
        ];
        let published = [
            (String::from(SEED_ENV), Some(String::from("1"))),
            (String::from(schema::PHASE), Some(String::from("reach"))),
        ];
        // ITS OUTCOME IS THE STAGE'S EVIDENCE (9 Dec): dropped, a lap that
        // closed with the store still at 4 Dec could not say whether the seed
        // ran, failed or sealed nothing. Its stderr passes to the stage's own,
        // and its exit and last lines follow it.
        let ran = crate::exec::piped_argv(
            cache,
            root,
            &argv,
            "",
            crate::exec::Diagnostics::Pass,
            &published,
        );
        let said = ran.as_ref().map_or_else(
            || String::from("reach seed: inline, not started, or ended before it could exit"),
            |(code, out)| {
                let tail: Vec<&str> = out.lines().rev().take(5).collect();
                let tail: Vec<&str> = tail.into_iter().rev().collect();
                format!("reach seed: inline, exit {code}\n{}", tail.join("\n"))
            },
        );
        let _ = std::io::Write::write_fmt(&mut cache.stderr(), format_args!("{said}\n"));
        return Seeded::Ran;
    }
    if lap_live(cache.files(), &cache.env(), root) {
        return Seeded::Deferred;
    }
    if batten_base::task::singleton_holder(cache.files(), &git_dir, SEED_TASK).is_some() {
        return Seeded::Spawned;
    }
    let Ok(exe) = crate::own_image::running_image() else {
        return Seeded::Covered;
    };
    crate::exec::detached(
        &cache.env(),
        &exe,
        &[String::from("mutate"), String::from("cargo")],
        &[(SEED_ENV, "1"), (schema::PHASE, "reach")],
    );
    Seeded::Spawned
}

/// Whether a lap holds the land singleton in the checkout at `root`; when one
/// does, the seed is left owed ([`lap_ended`] spawns it).
#[must_use]
pub fn lap_live(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    let Ok(git_dir) = crate::git::store_git_dir(env, root) else {
        return false;
    };
    if batten_base::task::singleton_holder(files, &git_dir, LAND_TASK).is_none() {
        return false;
    }
    if let Ok(state) = crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, root))
        .map(|dir| dir.join("test-run"))
    {
        let _ = files.create_dir_all_at(&state);
        let _ = files.replace_at(state.join(SEED_PENDING), "");
    }
    true
}

/// A landing lap in the checkout at `root` released the land singleton: spawn
/// the seed a run during it left owed. `None` when none was owed.
#[must_use]
pub fn lap_ended(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<Seeded> {
    let state = crate::state::repo_state_dir_in(
        &cache.env(),
        &crate::git::state_checkout(&cache.env(), root),
    )
    .ok()?
    .join("test-run");
    cache
        .files()
        .remove_file_at(state.join(SEED_PENDING))
        .ok()?;
    if ci_named(
        cache
            .env()
            .var("CI")
            .map(std::ffi::OsString::from)
            .as_deref(),
    ) {
        return Some(Seeded::NotOnCi);
    }
    Some(request_seed(cache, root))
}

/// A landing lap in the checkout at `root` took the land singleton: end a
/// running seed's process group and leave the seed owed, so it starts over
/// once the lap ends. Whether a seed was ended.
///
/// THE LAP COMES FIRST: a first seed is a schema build and a whole reach run,
/// minutes of every core, and the lap's own gates must not queue behind it.
/// `carry_forward` keeps what the ended seed finished.
#[must_use]
pub fn preempt(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    let Ok(git_dir) = crate::git::store_git_dir(env, root) else {
        return false;
    };
    let Some(holder) = batten_base::task::singleton_holder(files, &git_dir, SEED_TASK) else {
        return false;
    };
    // A DETACHED SEED LEADS ITS OWN GROUP (`exec::detached`), so its pid is
    // the group's id and every build and case it spawned goes with it.
    let ended = crate::exec::terminate_group(&holder);
    batten_base::task::unregister(files, &git_dir, &holder);
    batten_base::task::singleton_release(files, &git_dir, SEED_TASK);
    if let Ok(state) = crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, root))
        .map(|dir| dir.join("test-run"))
    {
        let _ = files.create_dir_all_at(&state);
        let _ = files.replace_at(state.join(SEED_PENDING), "");
    }
    ended
}

/// Remove every journal under `state` but `keep`.
fn prune_others(files: &dyn crate::fsio::files::Files, state: &Path, keep: &Path) -> Result<()> {
    let Ok(entries) = files.read_dir_at(state) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry?.path();
        if files.is_dir(&path) && path != keep {
            files
                .remove_dir_all_at(&path)
                .with_context(|| format!("prune {}", path.display()))?;
        }
    }
    Ok(())
}

/// The repository's nextest config with the journaling wrapper on every case of
/// the default profile, so each keeps its setup scripts, report and settings.
///
/// # Errors
///
/// The repository's nextest config does not parse.
pub fn config_text(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    wrapper: &Path,
    journal: &Path,
    (skip, unwrapped): (CaseList<'_>, CaseList<'_>),
) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = super::cover::wrapper_experimental(cache.files(), root)?
        .parse()
        .context("parse nextest.toml")?;
    // A `JUnit` REPORT ON EVERY JOURNALED RUN (CLOUD-2786): a failing run's
    // cases are read from it ([`flaky_suspects`]). One the profile already
    // writes is kept where it is, so no other reader of it moves.
    // A STANZA APPENDED AS TEXT where the profile has no `junit` table: an
    // index into a missing table makes an inline one, which the
    // `[[profile.default.scripts]]` appended below may not extend.
    let profile = journal_profile(cache);
    let mut stanza = String::new();
    if report_name(cache, &doc).is_none() {
        let report = owned_report(&cache.env(), root);
        let has_junit = doc
            .get("profile")
            .and_then(|profiles| profiles.get(&profile))
            .and_then(|table| table.get("junit"))
            .is_some();
        if has_junit {
            doc["profile"][&profile]["junit"]["path"] = toml_edit::value(report.as_str());
        } else {
            stanza = format!(
                "\n[profile.{}.junit]\npath = {}\n",
                toml_edit::Key::new(profile.as_str()),
                toml_edit::Value::from(report.as_str())
            );
        }
    }
    // NEXTEST'S STORE BESIDE THE REPORT (CLOUD-3044, conformance F3): where
    // the repository names none, nextest makes `target/nextest/<profile>`
    // under the workspace, which for a step declaring its package as input is
    // inside that input, and the engine refused the run for writing it.
    if doc
        .get("store")
        .and_then(|store| store.get("dir"))
        .is_none()
        && let Ok(state) = crate::state::repo_state_dir_in(&cache.env(), root)
    {
        doc["store"]["dir"] = toml_edit::value(state.join("nextest-store").display().to_string());
    }
    // A HELD CASE IS NEVER STARTED (CLOUD-2904, promise 2): a case whose
    // dependency key already has a pass is filtered out of the run by the
    // profile's `default-filter`, which nextest intersects with any filter
    // the command names, rather than started and answered by the wrapper.
    // AS STANDARD TABLES, NEVER INLINE: an index into a missing table makes
    // an inline one, and the `junit` stanza and `[[profile.default.scripts]]`
    // appended as text below may not extend it — a config with no `[profile]`
    // of its own then failed to parse on the first run that held a case.
    if let Some(filter) = held_filter(&doc, &profile, skip) {
        let profiles = doc.entry("profile").or_insert_with(|| {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            toml_edit::Item::Table(table)
        });
        if let Some(profiles) = profiles.as_table_mut() {
            profiles
                .entry(&profile)
                .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
        }
        doc["profile"][&profile]["default-filter"] = toml_edit::value(filter);
    }
    let mut config = doc.to_string();
    config.push_str(&stanza);
    // NO WRAPPER ON AN EXPECTED CASE (CLOUD-2904, promise 1): its pass is
    // read from the run's report, so it pays no wrapper process.
    let wrapper_filter = toml_edit::Value::from(
        held_filter(&toml_edit::DocumentMut::new(), "default", unwrapped)
            .unwrap_or_else(|| String::from("all()")),
    );
    let wrapper = toml_edit::Value::from(wrapper.to_string_lossy().into_owned());
    let journal = toml_edit::Value::from(journal.to_string_lossy().into_owned());
    let _ = write!(
        config,
        "\n[scripts.wrapper.{WRAPPER}]\ncommand = [{wrapper}, \"{CASE_ARG}\", {journal}]\n\n\
         [[profile.default.scripts]]\nfilter = {wrapper_filter}\nrun-wrapper = \"{WRAPPER}\"\n"
    );
    Ok(config)
}

/// The `default-filter` for `profile` that leaves out every case of `skip`
/// (name, binary id), intersected with the one `doc` already gives it (or,
/// failing that, `default`'s, which nextest would inherit). `None` with
/// nothing to skip, so a run with no receipts keeps its config as it was.
fn held_filter(
    doc: &toml_edit::DocumentMut,
    profile: &str,
    skip: &[(String, String)],
) -> Option<String> {
    if skip.is_empty() {
        return None;
    }
    let existing = [profile, "default"].iter().find_map(|name| {
        doc.get("profile")
            .and_then(|profiles| profiles.get(name))
            .and_then(|table| table.get("default-filter"))
            .and_then(|filter| filter.as_str())
            .map(str::to_owned)
    });
    let held = skip
        .iter()
        .map(|(name, binary)| {
            format!(
                "(binary_id(={}) & test(={}))",
                filter_atom(binary),
                filter_atom(name)
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    let base = existing.unwrap_or_else(|| String::from("all()"));
    Some(format!("({base}) - ({held})"))
}

/// `text` as a nextest filterset equality argument: written in the
/// `/regex/`-free form, with the characters the parser treats as closing
/// the argument escaped.
fn filter_atom(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, ')' | ',' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// The `JUnit` report a journaled run writes where its profile names none.
const REPORT: &str = "junit.xml";

/// Where the journal's OWN report goes (CLOUD-3044, conformance F3): an
/// absolute path in `root`'s state directory, which nextest's join onto its
/// store leaves as it is. A relative name landed under the workspace's
/// `target/nextest`, which for a step declaring its package as input is
/// inside that input, so the engine refused the run its own report moved.
/// [`REPORT`] relative to the store where `root` has no state directory. The
/// state directory is the run's (27 Dec, CLOUD-2904 AU30), never the process's.
fn owned_report(env: &batten_ambient::host::HostEnv, root: &Path) -> String {
    crate::state::repo_state_dir_in(env, root).map_or_else(
        |_| REPORT.to_owned(),
        |state| {
            state
                .join(format!("journal-{REPORT}"))
                .display()
                .to_string()
        },
    )
}

/// The nextest profile a journaled run uses: `NEXTEST_PROFILE`, or `default`.
fn journal_profile(cache: &crate::run_cache::ParseCache) -> String {
    profile_or_default(cache.env().var("NEXTEST_PROFILE"))
}

/// `named`, or `default` where it is unset or empty: [`journal_profile`]'s
/// decision, apart from the environment it reads.
fn profile_or_default(named: Option<String>) -> String {
    named
        .filter(|profile| !profile.is_empty())
        .unwrap_or_else(|| String::from("default"))
}

/// The `JUnit` report name `doc` gives the journal's profile, or `default`'s,
/// which every profile inherits.
fn report_name(
    cache: &crate::run_cache::ParseCache,
    doc: &toml_edit::DocumentMut,
) -> Option<String> {
    let profiles = doc.get("profile")?;
    [journal_profile(cache), String::from("default")]
        .iter()
        .find_map(|profile| {
            profiles
                .get(profile)?
                .get("junit")?
                .get("path")?
                .as_str()
                .filter(|path| !path.is_empty())
                .map(str::to_owned)
        })
}

/// Where a journaled run in the checkout at `root` leaves its `JUnit` report:
/// nextest's store (the config's `store.dir`, else `<target>/nextest`), the
/// profile, then the report's name ([`config_text`]).
pub(crate) fn report_path(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<PathBuf> {
    let text = super::cover::wrapper_experimental(cache.files(), root).ok()?;
    let doc: toml_edit::DocumentMut = text.parse().ok()?;
    let store = doc
        .get("store")
        .and_then(|store| store.get("dir"))
        .and_then(toml_edit::Item::as_str)
        .map_or_else(
            || {
                default_store(
                    root,
                    cache
                        .env()
                        .var("CARGO_TARGET_DIR")
                        .map(std::ffi::OsString::from),
                )
            },
            |dir| root.join(dir),
        );
    // THE JOURNAL'S OWN REPORT is absolute ([`owned_report`]); a join keeps
    // it as it is, and a name the repository's profile gives stays relative.
    let name = report_name(cache, &doc).unwrap_or_else(|| owned_report(&cache.env(), root));
    Some(store.join(journal_profile(cache)).join(name))
}

/// Nextest's store where the config names none: `<target>/nextest`, where
/// `<target>` is the caller's `target` (`$CARGO_TARGET_DIR`) when set and
/// non-empty, else `target`.
fn default_store(root: &Path, target: Option<std::ffi::OsString>) -> PathBuf {
    let target = target
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| "target".into());
    root.join(target).join("nextest")
}

/// Remove the last journaled run's report, so a run that writes none (a build
/// that failed) is never read as the last run's verdicts.
pub fn clear_report(cache: &crate::run_cache::ParseCache, root: &Path) {
    if let Some(report) = report_path(cache, root) {
        let _ = cache.files().remove_file_at(report);
    }
}

/// Every case a nextest `JUnit` report names as failed (a `<failure>` or
/// `<error>` child), by name and binary id; `None` when it is not XML.
fn failed_cases(xml: &str) -> Option<std::collections::BTreeSet<(String, String)>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    Some(
        doc.descendants()
            .filter(|node| node.has_tag_name("testcase"))
            .filter(|case| {
                case.children()
                    .any(|child| child.has_tag_name("failure") || child.has_tag_name("error"))
            })
            .filter_map(|case| {
                Some((
                    case.attribute("name")?.to_owned(),
                    case.attribute("classname")?.to_owned(),
                ))
            })
            .collect(),
    )
}

/// After a failing journaled run in the checkout at `root`: every failed case
/// by name and binary id, in order. `None` where the report cannot be read.
#[must_use]
pub fn failed(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<Vec<(String, String)>> {
    Some(
        failed_cases(&report_text(cache, root)?)?
            .into_iter()
            .collect(),
    )
}

/// The last journaled run's `JUnit` report in the checkout at `root`, as text.
fn report_text(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<String> {
    cache.files().source_text_at(report_path(cache, root)?).ok()
}

/// Every case a nextest `JUnit` report names as passed (no `<failure>`,
/// `<error>` or `<skipped>` child), by name and binary id, with its `time` in
/// microseconds; `None` when it is not XML.
fn passed_cases(xml: &str) -> Option<Vec<((String, String), u64)>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    Some(
        doc.descendants()
            .filter(|node| node.has_tag_name("testcase"))
            .filter(|case| {
                !case.children().any(|child| {
                    child.has_tag_name("failure")
                        || child.has_tag_name("error")
                        || child.has_tag_name("skipped")
                })
            })
            .filter_map(|case| {
                let seconds: f64 = case.attribute("time")?.parse().ok()?;
                // A `time` is a few decimals of seconds; whole microseconds
                // are kept, and a negative or absurd one is no pass time.
                let took = (seconds * 1_000_000.0).round();
                if !(0.0..1e15).contains(&took) {
                    return None;
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "bounded to 0..1e15 above"
                )]
                let took = took as u64;
                Some((
                    (
                        case.attribute("name")?.to_owned(),
                        case.attribute("classname")?.to_owned(),
                    ),
                    took,
                ))
            })
            .collect(),
    )
}

/// Each passed case of the last journaled run under `state` that the run
/// expected ([`EXPECT`]), left pending under its dependency key with its
/// reported time and tallied [`SPAWNED`] (CLOUD-2904, promise 1): such a case
/// runs with no wrapper, so its pass is read from nextest's own report rather
/// than written by a wrapper process per case. Returns how many it recorded.
fn pending_from_report(cache: &crate::run_cache::ParseCache, state: &Path, root: &Path) -> usize {
    report_text(cache, root).map_or(0, |xml| {
        reds_from_xml(cache.files(), state, &xml);
        pending_from_xml(cache.files(), state, &xml)
    })
}

/// Each failed case of the report `xml` that the run expected ([`EXPECT`]),
/// its red kept under its dependency key ([`DEP_RED`]). Returns how many.
fn reds_from_xml(files: &dyn crate::fsio::files::Files, state: &Path, xml: &str) -> usize {
    let Some(failed) = failed_reds(xml) else {
        return 0;
    };
    let mut recorded = 0;
    for ((name, binary), code, took) in failed {
        let expect = expect_name(&name, &binary);
        let Ok(key) = files.source_text_at(state.join(EXPECT).join(&expect)) else {
            continue;
        };
        let _ = files.create_dir_all_at(state.join(DEP_RED));
        // An economy: a red that cannot be kept runs again next time.
        let red = case_key(Key::Dep(key.trim()), &[]);
        if files
            .replace_at(state.join(DEP_RED).join(red), format!("{code}\n{took}"))
            .is_ok()
        {
            recorded += 1;
        }
    }
    recorded
}

/// The red kept under the dependency key `key` ([`DEP_RED`]): its exit code
/// and duration, or `None`.
fn dep_red(files: &dyn crate::fsio::files::Files, state: &Path, key: &str) -> Option<(u8, u64)> {
    files
        .source_text_at(state.join(DEP_RED).join(key))
        .ok()
        .and_then(|text| red_of(&text))
}

/// A failed case by name and binary id, its exit code and duration.
type FailedRed = ((String, String), u8, u64);

/// Every case the report `xml` names as failed, with its exit code (nextest's
/// failure `type`, `… exit code N`; 101, libtest's panic, where it names
/// none) and its `time` in microseconds; `None` when it is not XML.
fn failed_reds(xml: &str) -> Option<Vec<FailedRed>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    Some(
        doc.descendants()
            .filter(|node| node.has_tag_name("testcase"))
            .filter_map(|case| {
                let failure = case
                    .children()
                    .find(|child| child.has_tag_name("failure") || child.has_tag_name("error"))?;
                let code = failure
                    .attribute("type")
                    .and_then(|kind| kind.rsplit_once("exit code "))
                    .and_then(|(_, code)| code.trim().parse().ok())
                    .unwrap_or(101);
                let took = time_micros(case.attribute("time")?)?;
                Some((
                    (
                        case.attribute("name")?.to_owned(),
                        case.attribute("classname")?.to_owned(),
                    ),
                    code,
                    took,
                ))
            })
            .collect(),
    )
}

/// A report `time` (decimal seconds) in whole microseconds; `None` for a
/// negative or absurd one.
fn time_micros(seconds: &str) -> Option<u64> {
    let seconds: f64 = seconds.parse().ok()?;
    let took = (seconds * 1_000_000.0).round();
    if !(0.0..1e15).contains(&took) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bounded to 0..1e15 above"
    )]
    Some(took as u64)
}

/// [`pending_from_report`] over the report text `xml`.
fn pending_from_xml(files: &dyn crate::fsio::files::Files, state: &Path, xml: &str) -> usize {
    let Some(passed) = passed_cases(xml) else {
        return 0;
    };
    let mut recorded = 0;
    for ((name, binary), took) in passed {
        let expect = expect_name(&name, &binary);
        let Ok(key) = files.source_text_at(state.join(EXPECT).join(&expect)) else {
            continue;
        };
        let _ = files.create_dir_all_at(state.join(PENDING));
        let _ = files.create_dir_all_at(state.join(SPAWNED));
        // An economy: a pass that cannot be left pending runs again next head.
        let pass = case_key(Key::Dep(key.trim()), &[]);
        if files
            .replace_at(state.join(PENDING).join(pass), took.to_string())
            .is_ok()
        {
            let _ = files.replace_at(state.join(SPAWNED).join(&expect), "");
            recorded += 1;
        }
    }
    recorded
}

/// After a failing journaled run in the checkout at `root`: the failed cases
/// whose sealed reach record still holds on this tree — nothing any of them
/// ran or read moved since it was recorded, so no change here can have caused
/// the failure (`DeFlaker`, Bell et al. ICSE 2018) — and how many cases failed.
/// `None` where the run's report cannot be read.
///
/// A LABEL, NEVER A VERDICT: the step's exit stands. It decides only whether
/// the failure receipt the step records re-runs (CLOUD-2253): a failure whose
/// every failing case is a suspect does, any other is red until its inputs move.
#[must_use]
pub fn flaky_suspects(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    tree: &crate::git::WorktreeRoot,
) -> Option<(Vec<(String, String)>, usize)> {
    let root = tree.path();
    let report = cache
        .files()
        .source_text_at(report_path(cache, root)?)
        .ok()?;
    let held = schema::resource_ids(cache.files(), &cache.env(), tree)
        .ok()
        .and_then(|resources| held_cases(cache, stores, root, &resources, "").ok())
        .unwrap_or_default();
    flaky_suspects_in(&report, &held)
}

/// [`flaky_suspects`] over a run's `report` and the cases `held` on this tree:
/// each failed case `held` still holds, and how many failed. `None` where the
/// report is not one.
fn flaky_suspects_in(report: &str, held: &HeldCases) -> Option<(Vec<(String, String)>, usize)> {
    let failed = failed_cases(report)?;
    let suspects = failed
        .iter()
        .filter(|case| held.contains_key(*case))
        .cloned()
        .collect();
    Some((suspects, failed.len()))
}

/// Run one case as the wrapper, or report its journaled pass: under its
/// target in the run's journal, or under its dependency key where the run
/// selected it.
///
/// THE WRAPPER'S OWN PROCESS BOUNDARY: nextest starts each case in its
/// package's directory, so this is the one place the working directory is
/// read; everything under [`case_with`] takes it as a value (CLOUD-2904).
fn case(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    args: &[String],
) -> Result<u8> {
    case_with(files, stores, &std::env::current_dir()?, args, &spawn_case)
}

/// [`case`], running a case through `run` (its program and the rest of its
/// argv, answering its exit and whether the case itself said it).
/// How a case is run: its program and the rest of its argv in, its exit and
/// whether the case itself said it out.
type RunCase<'a> = dyn Fn(&str, &[String]) -> Result<(u8, bool)> + 'a;

fn case_with(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    package_dir: &Path,
    args: &[String],
    run: &RunCase<'_>,
) -> Result<u8> {
    // A CASE OUTLIVES NO RUNNER (CLOUD-2970): nextest runs each case in its own
    // group, so a killed run's nextest left this wrapper and its case under
    // init. At 60 s libtest's "running for over 60 seconds" line hit the dead
    // pipe, it panicked 101, and that was sealed as the case's red. The parent
    // watch ends the case's group and this process when nextest goes.
    super::watch_parent_as("case");
    let (journal, test) = args.split_first().context("no journal named")?;
    let journal = PathBuf::from(journal);
    let (program, rest) = test.split_first().context("no case to run")?;
    let state = journal.parent().and_then(Path::parent);
    // EVERY RUN KEYS ITS CASES ON THEIR BINARY'S DIGEST (CLOUD-2904, promise
    // 4): an archive names it ([`archived_digest`]); otherwise the case takes
    // it of its own binary, cached per binary ([`built_digest`]). A case with
    // no digest neither reads nor writes a target marker, since the journal's
    // key leaves the Rust files out and only the digest proves they held.
    let digest = state.and_then(|state| {
        archived_digest(files, state, program).or_else(|| built_digest(files, state, program))
    });
    let target = case_target(program, package_dir, digest.as_deref())?;
    let marker = journal.join(case_key(Key::Target(&target), test));
    let marker = if digest.is_some() {
        marker
    } else {
        journal.join(DIGESTLESS)
    };
    let tally = |dir: &str| {
        if let Some(state) = state {
            let _ = files.create_dir_all_at(state.join(dir));
            let _ = files.replace_at(
                state.join(dir).join(case_key(Key::Target(&target), test)),
                "",
            );
        }
    };
    // A HELD CASE REPORTS ITS SEALED DURATION (CLOUD-2904): nextest times this
    // wrapper, so each replay leaves its real time for [`restore_times`]. A
    // seal with no time (one written before this) is RUN, never read as fast.
    let replayed = |took: u64| {
        tally(HIT);
        if let Some(state) = state {
            note_replayed(files, package_dir, state, program, test, took);
        }
    };
    if let Some(took) = files
        .source_text_at(&marker)
        .ok()
        .and_then(|text| took_of(text.as_bytes()))
    {
        replayed(took);
        if let Some(state) = state {
            note_ran(files, package_dir, state, program, test, took);
        }
        return Ok(0);
    }
    // A RED REPLAYS AS RED (operator ruling, 8 Dec: "if it can't have changed
    // the receipt gets used. Red or green"): the same binary and argv failed
    // before, so it answers that code without running.
    let red = red_marker(&marker);
    if let Some((code, took)) = files
        .source_text_at(&red)
        .ok()
        .and_then(|text| red_of(&text))
    {
        replayed(took);
        let _ = std::io::Write::write_fmt(
            &mut crate::exec::stderr(),
            format_args!("batten: replayed red {code}: the same binary failed this case before\n"),
        );
        return Ok(code);
    }
    let dependency =
        state.and_then(|state| dependency_key(files, package_dir, state, program, test));
    if let Some((code, took)) = state
        .zip(dependency.as_deref())
        .and_then(|(state, key)| dep_red(files, state, key))
    {
        replayed(took);
        let _ = std::io::Write::write_fmt(
            &mut crate::exec::stderr(),
            format_args!(
                "batten: replayed red {code}: nothing this case reads moved since it failed\n"
            ),
        );
        return Ok(code);
    }
    if let Some(took) = state
        .zip(dependency.as_deref())
        .and_then(|(state, key)| held_took(stores, state, key))
    {
        replayed(took);
        if replay_source(false, false, true) == Some(Replay::Hold) {
            tally(HELD_STARTS);
        }
        return Ok(0);
    }
    tally(SPAWNED);
    // THE HOST'S CLOCK: this process is a runner's wrapper holding no run, and
    // what it times is a live child.
    let started = batten_ambient::clock::Clock::host().mark();
    let (code, said) = run(program, rest)?;
    let took = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    // ONLY A CASE'S OWN EXIT IS A VERDICT: one killed by a signal (its run
    // stopped, CLOUD-2970) or a timeout answered nothing about this binary,
    // so it is run again, never replayed red.
    if code != 0 && said && digest.is_some() {
        // An economy: a red that cannot be kept is run again next time.
        let _ = files.replace_at(&red, format!("{code}\n{took}"));
    }
    if code == 0 && digest.is_some() {
        files.replace_at(&marker, took.to_string())?;
    }
    if code == 0 {
        // An economy: a pending pass that cannot be written costs the next head
        // a rerun, never this case its pass.
        if let (Some(state), Some(key)) = (state, dependency.as_deref()) {
            // LEFT PENDING FOR THE STEP'S PROMOTER, NEVER PUSHED HERE (#1276,
            // 11 Dec): waiting for its own push held each case a round trip
            // behind one lock, and the `0e79b81` lap's `test:cargo` ran a
            // 0.03 s unit test in 2.7 to 9.5 s. The promoter, which outlives
            // every case, moves it to the store and wakes its drainer.
            let _ = files.replace_at(state.join(PENDING).join(key), took.to_string());
        }
        if let Some(state) = state {
            note_ran(files, package_dir, state, program, test, took);
        }
    }
    Ok(code)
}

/// Where a case's red is kept beside its pass marker: the same key, `.red`.
fn red_marker(marker: &Path) -> PathBuf {
    let mut name = marker.file_name().unwrap_or_default().to_os_string();
    name.push(".red");
    marker.with_file_name(name)
}

/// A red marker's exit code and sealed duration: `code\ntook`. `None` for a
/// pass, and for a red sealed before its timing (CLOUD-2904), which is run.
fn red_of(text: &str) -> Option<(u8, u64)> {
    let (code, took) = text.trim().split_once('\n')?;
    let code = code.trim().parse::<u8>().ok().filter(|code| *code != 0)?;
    Some((code, took_of(took.as_bytes())?))
}

/// Under the run state: one record per case this run replayed rather than
/// ran, its binary id, name and sealed duration ([`note_replayed`]).
const REPLAYED: &str = "replayed";

/// Note that case `test` of `program` was replayed at its sealed duration
/// `took` (microseconds). An economy that fails toward the wrapper's time.
fn note_replayed(
    files: &dyn crate::fsio::files::Files,
    package_dir: &Path,
    state: &Path,
    program: &str,
    test: &[String],
    took: u64,
) {
    let Some(name) = super::cover::test_name(test) else {
        return;
    };
    let binary = super::cover::binary_id(program, package_dir);
    let _ = files.create_dir_all_at(state.join(REPLAYED));
    let _ = files.replace_at(
        state.join(REPLAYED).join(expect_name(name, &binary)),
        format!("{binary}\n{name}\n{took}"),
    );
}

/// Every replayed case under `state`, by name and binary id, at its sealed
/// duration in microseconds.
fn replayed_times(
    files: &dyn crate::fsio::files::Files,
    state: &Path,
) -> std::collections::BTreeMap<(String, String), u64> {
    files
        .read_dir_at(state.join(REPLAYED))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let text = files.source_text_at(entry.ok()?.path()).ok()?;
            let mut lines = text.splitn(3, '\n');
            let (binary, name) = (lines.next()?, lines.next()?);
            let took = took_of(lines.next()?.as_bytes())?;
            Some(((name.to_owned(), binary.to_owned()), took))
        })
        .collect()
}

/// Nextest's own time against the bare time, from a report not yet rewritten
/// (CLOUD-3123 M6), in microseconds: `(run_next, run_wrap, held_next,
/// held_seal)`. A replayed case is compared with its sealed run time, a case
/// whose test ran with the wrapper's own timing of it. A case in neither is
/// left out: it measures nothing.
#[must_use]
pub fn bare_times(
    xml: &str,
    replayed: &std::collections::BTreeMap<String, u64>,
    ran: &std::collections::BTreeMap<String, u64>,
) -> (u64, u64, u64, u64) {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return (0, 0, 0, 0);
    };
    let mut sums = (0_u64, 0_u64, 0_u64, 0_u64);
    for case in doc
        .descendants()
        .filter(|node| node.has_tag_name("testcase"))
    {
        let (Some(name), Some(class), Some(time)) = (
            case.attribute("name"),
            case.attribute("classname"),
            case.attribute("time").and_then(|t| t.parse::<f64>().ok()),
        ) else {
            continue;
        };
        let key = expect_name(name, class);
        let next = std::time::Duration::try_from_secs_f64(time)
            .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX));
        if let Some(sealed) = replayed.get(&key) {
            sums.2 = sums.2.saturating_add(next);
            sums.3 = sums.3.saturating_add(*sealed);
        } else if let Some(took) = ran.get(&key) {
            sums.0 = sums.0.saturating_add(next);
            sums.1 = sums.1.saturating_add(*took);
        }
    }
    sums
}

/// Every case the run under `state` ran, by its [`expect_name`], at the
/// wrapper's timing in microseconds ([`note_ran`]).
fn ran_times(
    files: &dyn crate::fsio::files::Files,
    state: &Path,
) -> std::collections::BTreeMap<String, u64> {
    files
        .read_dir_at(state.join(RAN))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let last = files
                .fold_lines_at(entry.path(), String::new(), |_, line| {
                    std::ops::ControlFlow::Continue(line.to_owned())
                })
                .ok()?;
            let took = took_of(last.as_bytes())?;
            Some((entry.file_name().to_str()?.to_owned(), took))
        })
        .collect()
}

/// M3's and M6's probes for `step`'s run under `state`, read before the
/// report is rewritten.
fn bare_to_supervisor(cache: &crate::run_cache::ParseCache, root: &Path, step: &str, state: &Path) {
    use crate::lap_counts::{Field, to_supervisor};
    let starts = cache
        .files()
        .list(&state.join(HELD_STARTS))
        .map_or(0, |names| names.len());
    to_supervisor(
        cache,
        Some(step),
        Field::HeldStarts,
        u64::try_from(starts).unwrap_or(u64::MAX),
    );
    let Some(xml) =
        report_path(cache, root).and_then(|path| cache.files().source_text_at(path).ok())
    else {
        return;
    };
    let (run_next, run_wrap, held_next, held_seal) = bare_times(
        &xml,
        &replayed_times(cache.files(), state)
            .into_iter()
            .map(|((name, binary), took)| (expect_name(&name, &binary), took))
            .collect(),
        &ran_times(cache.files(), state),
    );
    to_supervisor(cache, Some(step), Field::RunNext, run_next);
    to_supervisor(cache, Some(step), Field::RunWrap, run_wrap);
    to_supervisor(cache, Some(step), Field::HeldNext, held_next);
    to_supervisor(cache, Some(step), Field::HeldSeal, held_seal);
}

/// Rewrite the journaled run's report in the checkout at `root` so each case
/// replayed under `state` reads at its sealed duration, not the wrapper's
/// (CLOUD-2904). CHOSEN OVER TEACHING EACH READER THE JOURNAL: the report is
/// the one surface every reader of case times shares (the flag ratchet, the
/// per-module corpus, any later one), so none needs a change of its own. An
/// economy: a report that cannot be rewritten keeps the wrapper's times.
pub fn restore_times(cache: &crate::run_cache::ParseCache, root: &Path, state: &Path) {
    let times = replayed_times(cache.files(), state);
    if times.is_empty() {
        return;
    }
    let Some(report) = report_path(cache, root) else {
        return;
    };
    let Ok(xml) = cache.files().source_text_at(&report) else {
        return;
    };
    if let Some(rewritten) = with_sealed_times(&xml, &times) {
        let _ = cache.files().replace_at(&report, rewritten);
    }
}

/// `xml`, a nextest `JUnit` report, with the `time` of each `testcase` that
/// `times` names (by name and binary id) set to its sealed microseconds, in
/// seconds. `None` where it is not XML or its `testcase` tags cannot be
/// matched one for one with its elements, so nothing is rewritten blind.
fn with_sealed_times(
    xml: &str,
    times: &std::collections::BTreeMap<(String, String), u64>,
) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let cases: Vec<Option<u64>> = doc
        .descendants()
        .filter(|node| node.has_tag_name("testcase"))
        .map(|case| {
            let key = (
                case.attribute("name")?.to_owned(),
                case.attribute("classname")?.to_owned(),
            );
            times.get(&key).copied()
        })
        .collect();
    let starts: Vec<usize> = xml
        .match_indices("<testcase")
        .map(|(at, _)| at)
        .filter(|at| {
            xml[at + "<testcase".len()..]
                .starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>')
        })
        .collect();
    if starts.len() != cases.len() {
        return None;
    }
    let mut out = String::with_capacity(xml.len());
    let mut done = 0;
    for (start, took) in starts.into_iter().zip(cases) {
        let Some(took) = took else {
            continue;
        };
        let end = start + xml[start..].find('>')?;
        let tag = &xml[start..end];
        let at = tag.find(" time=\"")? + " time=\"".len();
        let close = at + tag[at..].find('"')?;
        out.push_str(&xml[done..start + at]);
        let _ = write!(
            out,
            "{:.6}",
            std::time::Duration::from_micros(took).as_secs_f64()
        );
        done = start + close;
    }
    out.push_str(&xml[done..]);
    Some(out)
}

/// Fails by: a held case reported at the wrapper's milliseconds rather than
/// the duration its journal sealed (CLOUD-2904), or a case that ran rewritten.
/// THE LAP'S OWN SWEEP KEYS THE NEXT HEAD'S SELECTION (CLOUD-2789, CLOUD-2842):
/// after a sweep seals reach over a tree, every held case whose last run
/// passed it over that same tree takes a pass, keyed as the run itself keys
/// it, so the next head selects it at once; a note over another tree keys
/// nothing.
///
/// IN PROCESS (CLOUD-2904): the case ran a suite, a lap's sweep and a second
/// suite over a toy crate, 2.8 s solo; the keying over the run's notes is the
/// decision ([`key_ran_passes`]).
///
/// Fails by: the sweep sealing reach but keying none of the passes the suite
/// left, so the next head reruns each held case to earn it; or a pass keyed
/// from a run over another tree.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[test]
fn a_laps_own_sweep_keys_the_next_heads_selection() {
    let state = crate::fixture_root::fixture_root("test-run-key-ran");
    std::fs::create_dir_all(state.join(RAN)).unwrap();
    let note = |name: &str, over: &str| {
        std::fs::write(
            state.join(RAN).join(expect_name(name, "fix")),
            format!("{over}\n--exact\x1f{name}\n1500000"),
        )
        .unwrap();
    };
    note("tests::uses_alpha", "tree-now");
    note("tests::uses_beta", "tree-before");
    let held = [
        (
            (String::from("tests::uses_alpha"), String::from("fix")),
            String::from("alpha-dep"),
        ),
        (
            (String::from("tests::uses_beta"), String::from("fix")),
            String::from("beta-dep"),
        ),
        (
            (String::from("tests::unrecorded"), String::from("fix")),
            String::from("none-dep"),
        ),
    ]
    .into();
    assert_eq!(
        key_ran_passes(
            &batten_fsio::disk::Disk,
            &batten_facts::unit_store::OnDisk,
            &state,
            "tree-now",
            &held
        )
        .expect("keyed"),
        1,
        "the one case run over this tree"
    );
    let key = |name: &str, expected: &str| {
        case_key(
            Key::Dep(expected),
            &[String::new(), String::from("--exact"), name.to_owned()],
        )
    };
    assert!(
        has_pass(
            &batten_facts::unit_store::OnDisk,
            &state,
            &key("tests::uses_alpha", "alpha-dep")
        ),
        "keyed as the run keys it"
    );
    assert!(
        !has_pass(
            &batten_facts::unit_store::OnDisk,
            &state,
            &key("tests::uses_beta", "beta-dep")
        ),
        "a run over another tree keys nothing"
    );
}

/// A SEED THAT KEYS NOTHING SAYS WHAT EMPTIED IT (CLOUD-2959): no run
/// environment, or the held cases and how many have a ran note over this
/// tree; one that keys says no such note.
///
/// Fails by: a zero said with no word of why, or a note said over a seed that
/// keyed, which reads as a failed seed.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[test]
fn a_seed_that_keys_nothing_says_what_emptied_it() {
    let state = crate::fixture_root::fixture_root("test-run-seed-note");
    let held: HeldCases = [(
        (String::from("tests::t"), String::from("fix")),
        String::from("t-dep"),
    )]
    .into();
    let census = |_: &str| Ok((held.clone(), Census::default()));
    let resources = std::collections::BTreeMap::from([(String::from("a"), String::from("1"))]);
    let tree = schema::tree_ids_digest(&resources);
    let seed = || {
        let mut said = Vec::new();
        let keyed = seed_step_passes(
            &batten_fsio::disk::Disk,
            &batten_facts::unit_store::OnDisk,
            &state,
            &resources,
            &census,
            &mut said,
        )
        .unwrap();
        (keyed, String::from_utf8(said).unwrap())
    };
    let (keyed, said) = seed();
    assert_eq!(keyed, 0);
    assert!(said.contains("seed keyed 0: no run environment"), "{said}");
    std::fs::write(state.join(RUN_ENV), "env").unwrap();
    std::fs::create_dir_all(state.join(RAN)).unwrap();
    let note = state.join(RAN).join(expect_name("tests::t", "fix"));
    std::fs::write(&note, "another-tree\n--exact\n1").unwrap();
    let (keyed, said) = seed();
    assert_eq!(keyed, 0);
    assert!(
        said.contains("reach seed keyed 0: 1 case(s) held, 1 with a ran note"),
        "{said}"
    );
    std::fs::write(&note, format!("{tree}\n--exact\n1")).unwrap();
    let (keyed, said) = seed();
    assert_eq!(keyed, 1);
    assert_eq!(said, "", "a seed that keys says no zero");
}

/// EACH JOURNALED STEP KEEPS ITS OWN RUN STATE (#1276, 11 Dec): a lap runs
/// `test:cargo` beside `test:config-schema` and the rest, and every one wrote
/// one shared `test-run` directory, so each start wiped the others' selection
/// and pass notes. Two steps' states are two directories, and one step's
/// start ([`select`]) leaves the other's passes where its seed reads them.
///
/// IN PROCESS (CLOUD-2904): the case ran two journaled steps over a toy
/// crate and a seed between laps, 3.2 s solo; the start is the decision.
///
/// Fails by: the steps sharing one state, or a start clearing past its own,
/// so the seed reruns cases the edit never reached.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[test]
fn another_journaled_step_leaves_a_steps_passes_to_its_seed() {
    let runs = crate::fixture_root::fixture_root("test-run-steps");
    let (suite, other) = (steps_state(&runs, "suite"), steps_state(&runs, "other"));
    assert_ne!(suite, other, "each step its own state");
    assert_eq!(
        steps_state(&runs, "test/cargo"),
        steps_state(&runs, "test_cargo"),
        "a step's slash is no directory of its own"
    );
    std::fs::create_dir_all(suite.join(PASS)).unwrap();
    std::fs::write(suite.join(PASS).join("uses_alpha"), "passed").unwrap();
    std::fs::create_dir_all(other.join(HIT)).unwrap();
    // A feature flag builds unlike the sweep, so the start ends before any
    // census: what it clears is the whole of what is under test.
    let command = ["cargo", "nextest", "run", "--features", "x"].map(String::from);
    let census = select(
        (
            &crate::run_cache::ParseCache::off(),
            &batten_facts::unit_store::OnDisk,
        ),
        &runs,
        &other,
        &std::collections::BTreeMap::new(),
        &command,
        &[],
    )
    .expect("other's start");
    assert!(census.unswept);
    assert!(!other.join(HIT).exists(), "a start clears its own state");
    assert_eq!(
        crate::fsio::stream::source_text(suite.join(PASS).join("uses_alpha")).unwrap(),
        "passed",
        "and leaves the other step's passes for its seed"
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[test]
fn a_held_cases_report_time_is_its_sealed_duration() {
    let memory = batten_fsio::memory::Memory::new();
    let state = memory.scratch("test-run-replayed-time");
    memory.create_dir_all_at(state.join(REPLAYED)).unwrap();
    memory
        .write_at(
            state.join(REPLAYED).join(expect_name("slow", "batten::it")),
            "batten::it\nslow\n1500000",
        )
        .unwrap();
    let xml = concat!(
        "<testsuites><testsuite name=\"batten::it\">\n",
        "<testcase name=\"slow\" classname=\"batten::it\" time=\"0.003\"/>\n",
        "<testcase name=\"ran\" classname=\"batten::it\" time=\"0.004\">",
        "<system-out>&lt;testcase time=\"9\"</system-out></testcase>\n",
        "</testsuite></testsuites>\n",
    );
    let rewritten = with_sealed_times(xml, &replayed_times(&memory, &state)).expect("rewritten");
    let times: Vec<(String, String)> = roxmltree::Document::parse(&rewritten)
        .unwrap()
        .descendants()
        .filter(|node| node.has_tag_name("testcase"))
        .map(|case| {
            (
                case.attribute("name").unwrap().to_owned(),
                case.attribute("time").unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        times,
        [("slow", "1.500000"), ("ran", "0.004")].map(|(a, b)| (a.to_owned(), b.to_owned()))
    );
}

/// Fails by: a seal written before its timing read as a duration (0, fast)
/// rather than unknown, which the wrapper runs (CLOUD-2904).
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[test]
fn a_seal_with_no_time_is_unknown_never_fast() {
    assert_eq!(took_of(b""), None);
    assert_eq!(took_of(b"12"), Some(12));
    assert_eq!(red_of("101"), None);
    assert_eq!(red_of("101\n5"), Some((101, 5)));
    assert_eq!(red_of("0\n5"), None);
    let state = crate::scratch::scratch("test-run-untimed-pass");
    put_pass(&batten_facts::unit_store::OnDisk, &state, "old").unwrap();
    put_pass_took(&batten_facts::unit_store::OnDisk, &state, "new", b"12").unwrap();
    assert_eq!(
        (
            held_took(&batten_facts::unit_store::OnDisk, &state, "old"),
            held_took(&batten_facts::unit_store::OnDisk, &state, "new")
        ),
        (None, Some(12))
    );
}

/// Fails by: a published run's pass kept only in its own state, so another
/// container re-runs the case; its row marked unexported again by a put of what
/// it already holds; or a run that publishes nothing reaching the shared store.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[test]
fn a_pass_reaches_another_run_only_through_the_store_it_is_published_to() {
    use batten_facts::unit_store::{InMemory, Published, Stores as _};
    let stores = InMemory::default();
    let shared = stores.open(Path::new("/clone/units.redb")).unwrap();
    let published = Published {
        stores: &stores,
        kept: Some(std::sync::Arc::clone(&shared)),
    };
    let (first, second) = (Path::new("/first"), Path::new("/second"));

    put_pass_took(&stores, first, "own", b"12").unwrap();
    put_pass_took(&published, first, "shared", b"34").unwrap();

    assert_eq!(held_took(&published, second, "shared"), Some(34));
    assert_eq!(held_took(&published, second, "own"), None);
    assert_eq!(held_took(&stores, second, "shared"), None);
    assert_eq!(held_took(&stores, first, "own"), Some(12));
}

#[cfg(test)]
#[test]
fn a_reds_marker_sits_beside_its_pass_under_the_same_key() {
    let marker = Path::new("/j/abc123");
    assert_eq!(red_marker(marker), PathBuf::from("/j/abc123.red"));
}

/// Under the run state: each case this run passed, by [`expect_name`], with
/// the tree the run started on and its argv past the binary ([`note_ran`]).
const RAN: &str = "ran";

/// Under the run state: the environment digest the run's selection keyed on.
const RUN_ENV: &str = "env";

/// Note that the case `test` of `program` passed over the run's tree, so a
/// seed sealing that tree can key its pass ([`seed_passes`]). An economy: a
/// note that cannot be written costs the next head a rerun.
fn note_ran(
    files: &dyn crate::fsio::files::Files,
    package_dir: &Path,
    state: &Path,
    program: &str,
    test: &[String],
    took: u64,
) {
    let (Some(name), Ok(over)) = (
        super::cover::test_name(test),
        files.source_text_at(state.join(RUN)),
    ) else {
        return;
    };
    let binary = super::cover::binary_id(program, package_dir);
    if binary.is_empty() {
        return;
    }
    let args = test.get(1..).unwrap_or_default().join("\x1f");
    let _ = files.create_dir_all_at(state.join(RAN));
    let _ = files.replace_at(
        state.join(RAN).join(expect_name(name, &binary)),
        format!("{over}\n{args}\n{took}"),
    );
}

/// After a seed sealed reach over the checkout at `root`: key a dependency
/// pass for every case the store now holds whose last journaled run passed it
/// over this same tree, so the next head selects it at once rather than
/// re-running it to earn the pass (CLOUD-2842). How many it keyed.
///
/// THE PASS IS THE RUN'S, NEVER THE SEED'S: the seed's reach run is the probed
/// build, and only a pass of the suite as the step builds it is reused. It is
/// keyed as the run itself would have keyed it ([`case_key`] over
/// [`expected`], under the run's own environment digest), and only where the
/// tree the run passed it over is the tree the seed's record was sealed on.
///
/// # Errors
///
/// The tree cannot be read or a pass cannot be written.
pub fn seed_passes(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    tree: &crate::git::WorktreeRoot,
) -> Result<usize> {
    let root = tree.path();
    let stores = &publishing(cache.cwd(), stores);
    let resources = schema::resource_ids(cache.files(), &cache.env(), tree)?;
    seed_passes_in(
        cache.files(),
        stores,
        &step_states(cache.files(), &cache.env(), root),
        &resources,
        &|env: &str| held_census(cache, stores, root, &resources, env),
        &mut cache.stderr(),
    )
}

/// [`seed_passes`] over the run states `states` and the tree's content ids
/// `resources`, each state's held cases judged by `census` under the run's
/// environment. THE CHECKOUT AS DATA (CLOUD-2904): what is keyed is decided
/// over the states and the store, however they were found.
///
/// # Errors
///
/// The store cannot be read or a pass cannot be written.
pub fn seed_passes_in(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    states: &[PathBuf],
    resources: &std::collections::BTreeMap<String, String>,
    census: &dyn Fn(&str) -> Result<(HeldCases, Census)>,
    say: &mut dyn std::io::Write,
) -> Result<usize> {
    let mut keyed = 0;
    for state in states {
        keyed += seed_step_passes(files, stores, state, resources, census, say)?;
    }
    Ok(keyed)
}

/// [`seed_passes`] over one step's run state `state`, the tree's content ids
/// `resources`: how many passes it keyed, a zero said to `say` with what
/// emptied it.
///
/// # Errors
///
/// The store cannot be read or a pass cannot be written.
fn seed_step_passes(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    resources: &std::collections::BTreeMap<String, String>,
    census: &dyn Fn(&str) -> Result<(HeldCases, Census)>,
    say: &mut dyn std::io::Write,
) -> Result<usize> {
    // A ZERO NAMES WHAT EMPTIED IT (CLOUD-2959): F3's seed keyed 0 with no
    // word of whether the run left no environment, the reach store held no
    // case, or no case's note was written over this tree.
    let Ok(env) = files.source_text_at(state.join(RUN_ENV)) else {
        let _ = writeln!(
            say,
            "batten note seed keyed 0: no run environment at {}",
            state.join(RUN_ENV).display()
        );
        return Ok(0);
    };
    let tree = schema::tree_ids_digest(resources);
    let (held, census) = census(env.trim())?;
    let keyed = key_ran_passes(files, stores, state, &tree, &held)?;
    if keyed == 0 {
        let noted = held
            .keys()
            .filter(|(name, binary)| {
                files.is_file(&state.join(RAN).join(expect_name(name, binary)))
            })
            .count();
        let _ = write!(
            say,
            "batten note reach seed keyed 0: {} case(s) held, {noted} with a ran note; its {}",
            held.len(),
            census.line()
        );
    }
    Ok(keyed)
}

/// [`seed_passes`]' keying over the run state `state`: a pass for each case of
/// `held` whose [`RAN`] note was written over `tree`. How many it keyed.
///
/// # Errors
///
/// A pass cannot be written.
fn key_ran_passes(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    state: &Path,
    tree: &str,
    held: &std::collections::BTreeMap<(String, String), String>,
) -> Result<usize> {
    let mut keyed = 0;
    for ((name, binary), expected) in held {
        let Ok(ran) = files.source_text_at(state.join(RAN).join(expect_name(name, binary))) else {
            continue;
        };
        let mut lines = ran.splitn(3, '\n');
        // The argv line is the run's, and a dependency key names its case
        // whole ([`case_key`]), so only its presence is read.
        let (Some(over), Some(_argv)) = (lines.next(), lines.next()) else {
            continue;
        };
        // A NOTE WITH NO TIME keys a pass of unknown duration, which is run.
        let took = lines.next().and_then(|took| took_of(took.as_bytes()));
        if over != tree {
            continue;
        }
        put_pass_took(
            stores,
            state,
            &case_key(Key::Dep(expected), &[]),
            took.map_or_else(String::new, |took| took.to_string())
                .as_bytes(),
        )?;
        keyed += 1;
    }
    Ok(keyed)
}

/// The dependency key of the case `test` of `program`, where the run selected
/// it ([`EXPECT`]); `None` keeps it on the build key.
fn dependency_key(
    files: &dyn crate::fsio::files::Files,
    package_dir: &Path,
    state: &Path,
    program: &str,
    test: &[String],
) -> Option<String> {
    let name = super::cover::test_name(test)?;
    let binary = super::cover::binary_id(program, package_dir);
    if binary.is_empty() {
        return None;
    }
    let expected = files
        .source_text_at(state.join(EXPECT).join(expect_name(name, &binary)))
        .ok()
        .filter(|held| !held.is_empty())?;
    Some(case_key(Key::Dep(&expected), test))
}

/// Run one case: its exit code, and whether the case itself said it (an
/// exit, never a signal or a timeout).
fn spawn_case(program: &str, rest: &[String]) -> Result<(u8, bool)> {
    // THE RECORDER CHILD'S OWN PROCESS (CLOUD-2904 AU30): this runs inside
    // the child a sweep started, whose environment is the one it was handed.
    let own = batten_ambient::host::HostEnv::open();
    let ran = super::spawn_command(
        &own,
        (
            &std::env::current_dir()?,
            super::Program::Test(program),
            rest,
        ),
        case_plan(super::inherited(&own)),
        super::runner_bound(&own),
        (super::Said::Streamed, None),
    )?;
    Ok(match ran.outcome {
        super::Outcome::Passed => (0, true),
        super::Outcome::Failed(Some(code)) => (u8::try_from(code).unwrap_or(101), true),
        super::Outcome::Failed(None) | super::Outcome::TimedOut => (101, false),
    })
}

/// What [`spawn_case`] does to the environment, over the `inherited` names:
/// every name [`super::case_scrubbed`] takes removed, as no case is a stage.
fn case_plan(inherited: Vec<String>) -> super::EnvPlan {
    super::env_plan(&[], (super::case_scrubbed, inherited))
}

/// What a case's pass is keyed on besides its argv.
#[derive(Debug, Clone, Copy)]
pub enum Key<'a> {
    /// Its test target ([`case_target`]), in a journal keyed on the run's
    /// inputs ([`run_key`]).
    Target(&'a str),
    /// The dependency half the run selected it with ([`expected`]).
    Dep(&'a str),
}

/// A case's journal key: its target or its dependency half, and its whole
/// argv but the binary's path.
#[must_use]
pub fn case_key(key: Key<'_>, test: &[String]) -> String {
    let mut hasher = blake3::Hasher::new();
    match key {
        Key::Target(target) => hasher.update(b"target\x1e").update(target.as_bytes()),
        // A DEPENDENCY KEY IS THE CASE'S WHOLE NAME (CLOUD-2904, promise 1):
        // its expected half already names the case and its binary, so the
        // argv nextest passes is not hashed, and a pass read from nextest's
        // report keys as the wrapper's does.
        Key::Dep(expected) => {
            hasher.update(b"dep\x1e").update(expected.as_bytes());
            return hasher.finalize().to_hex().to_string();
        }
    };
    for arg in test.iter().skip(1) {
        hasher.update(b"\x1f");
        hasher.update(arg.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// The test target the binary at `program` builds, as nextest runs it from
/// `package_dir`: its binary id ([`super::cover::binary_id`]) and its file
/// name, whose cargo metadata suffix moves with the package, target, profile
/// and features; and, where the run is over an archive, `digest`, the
/// binary's `artifact_digest` (CLOUD-2995). That digest ignores debug
/// sections and the build id, so a relink of an unchanged tree keeps it
/// (CLOUD-2784's guarantee), while a binary whose code moved misses.
///
/// # Errors
///
/// `program` names no file.
pub fn case_target(program: &str, package_dir: &Path, digest: Option<&str>) -> Result<String> {
    let file = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("no test binary in {program}"))?;
    let id = super::cover::binary_id(program, package_dir);
    Ok(match digest {
        Some(digest) => format!("{id}\x1f{file}\x1f{digest}"),
        None => format!("{id}\x1f{file}"),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    /// A JOURNAL'S OWN REPORT IS UNDER THE RUN'S STATE DIRECTORY (27 Dec,
    /// CLOUD-2904 AU30), whatever the process's state root says.
    ///
    /// Fails by: `owned_report` resolving the process's state directory.
    #[test]
    fn a_journals_report_is_under_the_runs_state_directory() {
        let scratch = crate::scratch::scratch("resume-owned-report");
        let repo = scratch.join("repo");
        crate::gitwrite::init_on_main(&repo).unwrap();
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", scratch.join("run").display().to_string());
        let report = super::owned_report(&run, &repo);
        assert!(
            std::path::Path::new(&report).starts_with(scratch.join("run")),
            "the report is under the run's state directory: {report}"
        );
    }

    /// Fails by: a run that holds a case, over a repository whose nextest
    /// config has no `[profile]` of its own, writing a config nextest cannot
    /// parse — the held filter's profile made inline, then extended by the
    /// appended report and wrapper stanzas (CLOUD-2904, promise 2: every
    /// rerun that held a case exited 96).
    #[test]
    fn a_held_run_over_a_profileless_config_writes_one_that_parses() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let root = cache.scratch("resume-held-profileless");
        let skip = [(String::from("tests::held"), String::from("fix"))];
        let text = super::config_text(
            &cache,
            &root,
            std::path::Path::new("/bin/wrapper"),
            std::path::Path::new("/tmp/journal"),
            (&skip, &[]),
        )
        .expect("a config is written");
        let parsed: toml::Table = text.parse().expect("the written config parses");
        let default = parsed["profile"][&super::journal_profile(&cache)]
            .as_table()
            .expect("the profile is a table");
        assert_eq!(
            (
                default.contains_key("default-filter"),
                default.contains_key("junit"),
                parsed["profile"]["default"]
                    .as_table()
                    .is_some_and(|table| table.contains_key("scripts")),
            ),
            (true, true, true),
            "{text}"
        );
    }

    /// Fails by: a held case — its pass already receipted under its
    /// dependency key — started by nextest and answered by the wrapper rather
    /// than filtered out of the run (CLOUD-2904, promise 2); or a run with
    /// nothing held given a filter at all, or the profile's own filter dropped.
    #[test]
    fn a_held_case_is_filtered_out_of_the_run_never_started() {
        let skip = [(String::from("a::b(c)"), String::from("batten::it"))];
        let bare: toml_edit::DocumentMut = "".parse().unwrap();
        assert_eq!(super::held_filter(&bare, "default", &[]), None);
        assert_eq!(
            super::held_filter(&bare, "default", &skip).as_deref(),
            Some(r"(all()) - ((binary_id(=batten::it) & test(=a::b(c\))))")
        );
        let own: toml_edit::DocumentMut = "[profile.default]\ndefault-filter = \"kind(test)\"\n"
            .parse()
            .unwrap();
        assert_eq!(
            super::held_filter(&own, "ci", &skip).as_deref(),
            Some(r"(kind(test)) - ((binary_id(=batten::it) & test(=a::b(c\))))")
        );
    }

    /// Fails by: a crash rerun starting a case whose pass is already
    /// receipted (CLOUD-2904, promise 2), counted: of three expected cases
    /// with two receipted, two are held, one runs, and the hits tally two.
    #[test]
    fn a_crash_rerun_starts_only_the_unreceipted_cases() {
        let dir = crate::scratch::scratch("crash-rerun");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = Dir(dir);
        let expected: super::HeldCases = [("a", "k1"), ("b", "k2"), ("c", "k3")]
            .into_iter()
            .map(|(name, key)| ((name.to_owned(), String::from("bin")), key.to_owned()))
            .collect();
        let pass = |key: &str| super::case_key(super::Key::Dep(key), &[]);
        super::put_pass_took(
            &batten_facts::unit_store::OnDisk,
            state.path(),
            &pass("k1"),
            b"10",
        )
        .unwrap();
        super::put_pass_took(
            &batten_facts::unit_store::OnDisk,
            state.path(),
            &pass("k3"),
            b"10",
        )
        .unwrap();
        let held = super::receipted(
            &batten_fsio::disk::Disk,
            &batten_facts::unit_store::OnDisk,
            state.path(),
            &expected,
        )
        .unwrap();
        let run = expected.len() - held.len();
        let hits = std::fs::read_dir(state.path().join(super::HIT))
            .unwrap()
            .count();
        assert_eq!((held.len(), run, hits), (2, 1, 2), "held, run, hits");
        let _ = std::fs::remove_dir_all(state.path());
    }

    /// Fails by: a run without an archive keying its cases on every Rust
    /// file, so a comment edit that relinks a byte-identical binary reran all
    /// of them (CLOUD-2904, promise 4: 0 of 12,847 reused), counted: of two
    /// binaries relinked after a comment, the identical one keeps its digest,
    /// the changed one moves, and each is digested into one cache entry.
    #[test]
    fn a_relinked_identical_binary_keeps_its_digest() {
        let dir = crate::scratch::scratch("built-digest");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = Dir(dir);
        let (same, changed) = (state.path().join("same"), state.path().join("changed"));
        std::fs::write(&same, b"\x7fELF same code").unwrap();
        std::fs::write(&changed, b"\x7fELF old code").unwrap();
        let digest = |path: &std::path::Path| {
            super::built_digest(
                &batten_fsio::disk::Disk,
                state.path(),
                path.to_str().unwrap(),
            )
            .unwrap()
        };
        let before = (digest(&same), digest(&changed));
        std::fs::write(&same, b"\x7fELF same code").unwrap();
        std::fs::write(&changed, b"\x7fELF new code").unwrap();
        relinked(&same);
        relinked(&changed);
        let after = (digest(&same), digest(&changed));
        let cached = std::fs::read_dir(state.path().join(super::DIGESTS))
            .unwrap()
            .count();
        assert_eq!(
            (before.0 == after.0, before.1 == after.1, cached),
            (true, false, 2),
            "identical kept, changed moved, one cache entry per binary"
        );
        // AN EMPTY CACHED DIGEST IS NONE: emptied under its stamp, the cache
        // entry is derived again, never read back as the binary's digest.
        let entry = std::fs::read_dir(state.path().join(super::DIGESTS))
            .unwrap()
            .flatten()
            .find(|entry| {
                crate::fsio::stream::source_text(entry.path())
                    .unwrap()
                    .ends_with(&after.0)
            })
            .unwrap()
            .path();
        let stamped = crate::fsio::stream::source_text(&entry).unwrap();
        std::fs::write(&entry, stamped.strip_suffix(&after.0).unwrap()).unwrap();
        assert_eq!(
            digest(&same),
            after.0,
            "an empty cached digest is derived again"
        );
        let _ = std::fs::remove_dir_all(state.path());
    }

    /// Stamp `path` with a fixed mtime no write in a test makes, as a relink
    /// moves it: deterministic, never a wait on the clock.
    fn relinked(path: &std::path::Path) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
            .unwrap();
    }

    /// Fails by: a bare case's pass left only to the run's report, so a lap
    /// killed partway leaves none and its rerun runs every case it passed
    /// (CLOUD-2904, promise 2); a coloured or counted line not read; a pass
    /// left for a case with no expectation, or under another key than the
    /// wrapper's. Counted: of four lines, the three passes are parsed, and of
    /// those the one expected case leaves one pending pass, under its key; a
    /// padded counter, `( 3/30)`, still reads as a pass.
    #[test]
    fn a_bare_pass_is_left_pending_as_its_line_prints() {
        use batten_fsio::files::{Files as _, FilesAt as _};
        let (files, dir) = (batten_fsio::memory::Memory::new(), Path::new("/state"));
        let expect = dir.join(super::EXPECT);
        files.create_dir_all(&expect).unwrap();
        files
            .replace_at(expect.join(super::expect_name("u1", "units::u")), "k-u1")
            .unwrap();
        // Of four lines, three passes: coloured and counted, bare, padded.
        let text = concat!(
            "        \x1b[32;1mPASS\x1b[0m [   0.004s] (1/30) \x1b[35munits::u\x1b[0m \x1b[34mu1\x1b[0m\n",
            "        PASS [   0.002s] units::u u2\n",
            "        PASS [   0.003s] ( 3/30) units::u u3\n",
            "        FAIL [   0.001s] units::u u3\n",
        );
        let parsed: Vec<_> = text.lines().filter_map(super::pass_of_line).collect();
        let left = super::pending_from_lines(&files, dir, text);
        let key = super::case_key(super::Key::Dep("k-u1"), &[]);
        assert_eq!(
            (
                parsed,
                left,
                files
                    .source_text_at(dir.join(super::PENDING).join(key))
                    .ok(),
                files
                    .list(&dir.join(super::PENDING))
                    .map_or(0, |names| names.len()),
            ),
            (
                vec![
                    (String::from("units::u"), String::from("u1"), 4000),
                    (String::from("units::u"), String::from("u2"), 2000),
                    (String::from("units::u"), String::from("u3"), 3000),
                ],
                1,
                Some(String::from("4000")),
                1,
            ),
            "two passes parsed; the expected one left pending under the wrapper's key"
        );
    }

    /// Fails by: a split pass line's head kept for the whole process, so a
    /// second journaled run's chunk completes the first run's line and the
    /// pass is left pending in the wrong run's state (CLOUD-2904 AU24).
    /// Counted: run A reads the head of a pass line, run B a chunk that would
    /// complete it, then A its own end: A holds one pending pass, B none.
    #[test]
    fn two_journaled_runs_each_promote_into_their_own_state() {
        let dir = crate::scratch::scratch("two-runs");
        let _ = std::fs::remove_dir_all(&dir);
        let runs = ["a", "b"].map(|run| {
            let state = dir.join(run);
            std::fs::create_dir_all(state.join(super::EXPECT)).unwrap();
            std::fs::write(
                state
                    .join(super::EXPECT)
                    .join(super::expect_name("u1", "units::u")),
                "k-u1",
            )
            .unwrap();
            super::Promoter::new(
                &crate::run_cache::ParseCache::off(),
                std::sync::Arc::new(batten_facts::unit_store::OnDisk),
                &dir,
                &state,
            )
        });
        let [a, b] = &runs;
        let read = [
            a.pending_from_output(b"        PASS [   0.004s] uni"),
            b.pending_from_output(b"ts::u u1\n"),
            a.pending_from_output(b"ts::u u1\n"),
        ];
        let pending = |run: &str| {
            std::fs::read_dir(dir.join(run).join(super::PENDING)).map_or(0, Iterator::count)
        };
        assert_eq!(
            (read, pending("a"), pending("b")),
            ([0, 0, 1], 1, 0),
            "each run completes only its own split line"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fails by: an expected case started under the wrapper, so a case with no
    /// receipt pays a wrapper process (CLOUD-2904, promise 1); or a case with
    /// no expectation left unwrapped, so its pass is never kept. Counted: of a
    /// run expecting two cases, the wrapper's filter leaves out exactly those
    /// two, and with none expected it wraps every case.
    #[test]
    fn an_expected_case_runs_with_no_wrapper() {
        let expected = [
            (String::from("a"), String::from("bin")),
            (String::from("b"), String::from("bin")),
        ];
        let doc = toml_edit::DocumentMut::new();
        let filter = super::held_filter(&doc, "default", &expected).unwrap();
        assert_eq!(
            (
                filter.matches("binary_id(=bin)").count(),
                super::held_filter(&doc, "default", &[]),
            ),
            (2, None),
            "two expected cases unwrapped by name; none expected wraps all"
        );
    }

    /// Fails by: a passed expected case read from the report left with no
    /// pending pass, a failed or skipped one given one, or one the run did not
    /// expect keyed at all (CLOUD-2904, promise 1). Counted: of four reported
    /// cases, one passed and expected, one failed, one skipped, one passed but
    /// unexpected, one pass is left pending, under the case's dependency key.
    /// Fails by: an expected case that failed with no wrapper (promise 1)
    /// leaving no red, so the next run reruns what it could replay (CLOUD-2904,
    /// operator ruling 8 Dec); the red keyed off its dependency key, or its
    /// code lost; or a red kept for a case the run did not expect.
    #[test]
    fn a_reported_red_is_kept_under_its_dependency_key() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let dir = memory.scratch("report-red");
        let expect = dir.join(super::EXPECT);
        memory.create_dir_all_at(&expect).unwrap();
        memory
            .write_at(expect.join(super::expect_name("bad", "bin")), "k-bad")
            .unwrap();
        let xml = concat!(
            "<testsuites><testsuite>",
            "<testcase name=\"bad\" classname=\"bin\" time=\"0.003\">",
            "<failure type=\"test failure with exit code 7\"/></testcase>",
            "<testcase name=\"free\" classname=\"bin\" time=\"0.001\"><failure/></testcase>",
            "</testsuite></testsuites>"
        );
        let key = |name: &str| super::case_key(super::Key::Dep(name), &[]);
        assert_eq!(
            (
                super::reds_from_xml(&*memory, &dir, xml),
                super::dep_red(&*memory, &dir, &key("k-bad")),
                super::dep_red(&*memory, &dir, &key("k-free")),
            ),
            (1, Some((7, 3000)), None),
            "the expected red is kept with its code and time; the unexpected one is not"
        );
    }

    #[test]
    fn a_reported_pass_is_left_pending_under_its_key() {
        let dir = crate::scratch::scratch("report-pending");
        let _ = std::fs::remove_dir_all(&dir);
        let expect = dir.join(super::EXPECT);
        std::fs::create_dir_all(&expect).unwrap();
        for name in ["ok", "bad", "skip"] {
            std::fs::write(
                expect.join(super::expect_name(name, "bin")),
                format!("k-{name}"),
            )
            .unwrap();
        }
        let xml = concat!(
            "<testsuites><testsuite>",
            "<testcase name=\"ok\" classname=\"bin\" time=\"0.002\"/>",
            "<testcase name=\"bad\" classname=\"bin\" time=\"0.001\"><failure/></testcase>",
            "<testcase name=\"skip\" classname=\"bin\" time=\"0\"><skipped/></testcase>",
            "<testcase name=\"free\" classname=\"bin\" time=\"0.001\"/>",
            "</testsuite></testsuites>"
        );
        let recorded = super::pending_from_xml(&batten_fsio::disk::Disk, &dir, xml);
        let pending: Vec<String> = std::fs::read_dir(dir.join(super::PENDING))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        let ok_key = super::case_key(super::Key::Dep("k-ok"), &[]);
        let took =
            crate::fsio::stream::source_text(dir.join(super::PENDING).join(&ok_key)).unwrap();
        assert_eq!(
            (recorded, pending, took),
            (1, vec![ok_key.clone()], String::from("2000")),
            "one pass pending, under the expected case's key, with its time"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One sealed record of case `name` in binary `fix`, recorded at `tested`.
    fn sealed(name: &str, tested: &str) -> super::schema::Sealed {
        super::schema::Sealed {
            case: (name.to_owned(), String::from("fix")),
            ran: Default::default(),
            format: String::from("f"),
            tested: tested.to_owned(),
            parts: String::new(),
        }
    }

    /// The census decision over `records` and today's digests `now`, under
    /// `relabelled`: the census, the cases held and the keyed moved count.
    fn judged_over(
        records: &[super::schema::Sealed],
        now: &[(&str, Option<&str>)],
        relabelled: bool,
    ) -> (super::Census, Vec<String>, usize) {
        let now = now
            .iter()
            .map(|(name, digest)| {
                (
                    ((*name).to_owned(), String::from("fix")),
                    digest.map(str::to_owned),
                )
            })
            .collect();
        let records: Vec<&super::schema::Sealed> = records.iter().collect();
        let mut census = super::Census::default();
        let mut held = super::HeldCases::new();
        let moved = super::judge_sealed(
            &records,
            &now,
            (
                relabelled,
                "build",
                &std::collections::BTreeMap::default(),
                "env",
            ),
            &mut census,
            &mut held,
        );
        (
            census,
            held.keys().map(|(name, _)| name.clone()).collect(),
            moved,
        )
    }

    /// Fails by: a record whose digest stands counted moved or left unkeyed,
    /// or a moved one not counted (CLOUD-2904, the census decision in
    /// isolation): of three records, one stands, one moved, one unread; the
    /// unread one alone goes unkeyed.
    #[test]
    fn the_census_holds_what_stands_and_counts_what_moved() {
        let (census, keyed, moved) = judged_over(
            &[sealed("a", "1"), sealed("b", "2"), sealed("c", "3")],
            &[("a", Some("1")), ("b", Some("9")), ("c", None)],
            false,
        );
        assert_eq!(
            (census.moved, census.unread, census.version, moved, keyed),
            (2, 1, 0, 1, vec![String::from("a"), String::from("b")]),
            "moved b and c, c unread, b keyed again, a held"
        );
    }

    /// Fails by: a record moved under another digest version counted as moved
    /// code (CLOUD-2904): relabelled, the move is a version.
    #[test]
    fn a_relabelled_move_is_a_version_never_moved_code() {
        let (census, _, moved) = judged_over(&[sealed("a", "1")], &[("a", Some("2"))], true);
        assert_eq!((census.version, census.moved, moved), (1, 0, 1));
    }

    /// Fails by: a held case keyed apart from its digest, build or
    /// environment, so its pass is read under the wrong key (CLOUD-2904).
    #[test]
    fn a_held_key_is_the_dependency_half_of_its_digest() {
        let records = [sealed("a", "1")];
        let records: Vec<&super::schema::Sealed> = records.iter().collect();
        let now = [(("a".to_owned(), "fix".to_owned()), Some("1".to_owned()))].into();
        let mut held = super::HeldCases::new();
        super::judge_sealed(
            &records,
            &now,
            (
                false,
                "build",
                &std::collections::BTreeMap::default(),
                "env",
            ),
            &mut super::Census::default(),
            &mut held,
        );
        assert_eq!(
            held.values().next().map(String::as_str),
            Some(
                super::expected("a", "fix", "1", &super::format_build("build", ""), "env").as_str()
            )
        );
    }

    /// Fails by: a command that does not build as the sweep did read as swept
    /// (CLOUD-2904, `Census.unswept`): its census says unswept and holds none.
    #[test]
    fn a_command_built_unlike_the_sweep_is_unswept() {
        let dir = crate::scratch::scratch("select-unswept");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let census = super::select(
            (
                &crate::run_cache::ParseCache::off(),
                &batten_facts::unit_store::OnDisk,
            ),
            &dir,
            &dir.join("state"),
            &std::collections::BTreeMap::default(),
            &["cargo", "nextest", "run", "--release"].map(String::from),
            &[],
        )
        .unwrap();
        assert_eq!((census.unswept, census.held), (true, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A scratch directory, by path.
    struct Dir(std::path::PathBuf);

    impl Dir {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    /// Fails by: a lap worktree and the owner checkout, which share one run
    /// state, writing one `start`, so a run in the owner's checkout moved the
    /// key a lap's run compared against (CLOUD-3037).
    #[test]
    fn each_worktree_compares_against_its_own_start() {
        let state = std::path::Path::new("/state/test-run");
        let owner = std::env::temp_dir().join("batten-start-owner");
        let lap = std::env::temp_dir().join("batten-start-lap");
        let (a, b) = (
            super::start_file(state, &owner),
            super::start_file(state, &lap),
        );
        assert_ne!(a, b);
        assert_eq!(
            a,
            super::start_file(state, &owner),
            "stable for one worktree"
        );
        assert!(a.starts_with(state));
    }

    /// Fails by: a process outside every reach and sweep run read as nested,
    /// so no passing run ever seeds the next head's selection; or one inside
    /// a run read as free to seed under it (CLOUD-2789).
    #[test]
    fn only_a_run_or_seed_variable_makes_a_process_nested() {
        assert!(!super::nested(|_| None), "no variable set is not nested");
        for set in [
            super::SEED_ENV,
            super::schema::REACH,
            super::schema::RECORD,
            super::schema::ACTIVE,
        ] {
            assert!(
                super::nested(|name| (name == set).then(|| "1".into())),
                "{set} alone makes the process nested"
            );
        }
    }

    use super::*;

    /// Fails by: an empty `CI` read as a CI run, or a set one read as none,
    /// so a local seed is skipped or a CI seed spends metered minutes
    /// (CLOUD-2789).
    #[test]
    fn only_a_nonempty_ci_names_a_ci_run() {
        assert!(ci_named(Some(std::ffi::OsStr::new("true"))));
        assert!(!ci_named(Some(std::ffi::OsStr::new(""))));
        assert!(!ci_named(None));
    }

    /// Fails by: a red run owing no seed (the seed gated on the step passing),
    /// a failing case owed a seed or keyed a pass, a case the selection held
    /// owed again, or a passed case left out (CLOUD-2961).
    #[test]
    fn the_seed_runs_for_the_passed_cases_of_a_red_run() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-red-seed");
        cache.files().create_dir_all_at(state.join(RAN)).unwrap();
        cache.files().create_dir_all_at(state.join(EXPECT)).unwrap();
        // N = 4: `a`, `b` and `h` passed, `f` failed and left no note; the
        // selection held `h` only.
        for name in ["a", "b", "h"] {
            cache
                .files()
                .write_at(
                    state.join(RAN).join(expect_name(name, "bin")),
                    format!("tree-1\n--exact\x1f{name}"),
                )
                .unwrap();
        }
        cache
            .files()
            .write_at(state.join(EXPECT).join(expect_name("h", "bin")), "dep-h")
            .unwrap();
        let want: std::collections::BTreeSet<String> =
            ["a", "b"].map(|name| expect_name(name, "bin")).into();
        assert_eq!(owed(cache.files(), &state), want);
        let sealed: std::collections::BTreeMap<(String, String), String> = ["a", "b", "h", "f"]
            .into_iter()
            .map(|name| ((name.to_owned(), "bin".to_owned()), format!("dep-{name}")))
            .collect();
        assert_eq!(
            key_ran_passes(cache.files(), &cache, &state, "tree-1", &sealed).unwrap(),
            3
        );
        let failing = vec![String::new(), "--exact".to_owned(), "f".to_owned()];
        assert!(
            !has_pass(&cache, &state, &case_key(Key::Dep("dep-f"), &failing)),
            "the failing case has no record"
        );
    }

    /// Fails by: a path written, added or removed under a run not named, an
    /// unmoved path named, or a moved key leaving the step's exit to its cases
    /// (CLOUD-2961).
    #[test]
    fn a_run_whose_key_moved_names_the_paths_and_fails() {
        let ids = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(path, id)| ((*path).to_owned(), (*id).to_owned()))
                .collect()
        };
        let start = id_lines(&ids(&[("a.rs", "1"), ("gone.txt", "1"), ("same.txt", "1")]));
        let paths = moved(
            &start,
            &ids(&[("a.rs", "2"), ("same.txt", "1"), ("x.snap.new", "1")]),
        );
        assert_eq!(paths, ["a.rs", "gone.txt", "x.snap.new"]);
        let mut err = Vec::new();
        assert_eq!(
            key_moved("test:cargo", &paths, &mut err),
            Some(crate::ExitCode::Violation)
        );
        let said = String::from_utf8(err).unwrap();
        assert!(
            said.contains("x.snap.new") && said.contains("gone.txt"),
            "{said}"
        );
        assert_eq!(key_moved("test:cargo", &[], &mut Vec::new()), None);
    }

    /// Fails by: the closing line missing, a count read from the wrong
    /// directory, or the two counts swapped (CLOUD-2961).
    #[test]
    fn the_closing_line_counts_held_and_ran() {
        let memory = batten_fsio::memory::Memory::new();
        let state = memory.scratch("test-run-closing");
        for (dir, n) in [(HIT, 3), (SPAWNED, 2)] {
            memory.create_dir_all_at(state.join(dir)).unwrap();
            for i in 0..n {
                memory
                    .write_at(state.join(dir).join(i.to_string()), "")
                    .unwrap();
            }
        }
        let (held, ran) = counts(&memory, &state);
        assert_eq!(
            closing_line("test:cargo", held, ran),
            "test:cargo held 3 ran 2"
        );
    }

    /// Fails by: a named profile read as `default`, so a journaled run looks
    /// for its report under a profile it never ran; or an empty one kept.
    #[test]
    fn a_journal_profile_is_the_named_one_or_default() {
        assert_eq!(profile_or_default(Some(String::from("ci"))), "ci");
        assert_eq!(profile_or_default(Some(String::new())), "default");
        assert_eq!(profile_or_default(None), "default");
    }

    /// Fails by: a set `NEXTEST_PROFILE` ignored for `default`. Only a run
    /// under another profile (the `mutants` one) can tell the two apart.
    #[test]
    fn the_journal_profile_is_the_running_profile() {
        let cache = crate::run_cache::ParseCache::off();
        let running = batten_ambient::host::var("NEXTEST_PROFILE").unwrap_or_default();
        let want = if running.is_empty() {
            "default"
        } else {
            running.as_str()
        };
        assert_eq!(journal_profile(&cache), want);
    }

    /// A journaled run's profile is the RUN'S (CLOUD-2904 AU30): a
    /// `NEXTEST_PROFILE` stated only on the run's environment names it, and a
    /// run stating it unset journals under `default`, whatever the process
    /// runs under. Fails by: the profile read from the process's environment,
    /// where neither run's statement is set.
    #[test]
    fn the_journal_profile_is_read_from_the_runs_environment() {
        let profile = |env: batten_ambient::host::HostEnv| {
            journal_profile(&crate::run_cache::ParseCache::off().with_host_env(env))
        };
        let named =
            batten_ambient::host::HostEnv::default().set("NEXTEST_PROFILE", "au30-on-the-run");
        assert_eq!(profile(named), "au30-on-the-run");
        let unset = batten_ambient::host::HostEnv::default().unset("NEXTEST_PROFILE");
        assert_eq!(profile(unset), "default");
    }

    /// Fails by: a declared report name dropped, or an empty one taken as the
    /// name rather than falling back to the built-in `junit.xml`.
    #[test]
    fn a_report_name_is_the_default_profiles_non_empty_path() {
        let cache = crate::run_cache::ParseCache::off();
        let doc = |text: &str| text.parse::<toml_edit::DocumentMut>().unwrap_or_default();
        assert_eq!(
            report_name(&cache, &doc("[profile.default.junit]\npath = \"r.xml\"\n")).as_deref(),
            Some("r.xml")
        );
        assert_eq!(
            report_name(&cache, &doc("[profile.default.junit]\npath = \"\"\n")),
            None
        );
    }

    /// Fails by: the last run's report left in place, so a run that writes
    /// none is read as the last run's verdicts.
    #[test]
    fn clearing_the_report_removes_the_last_runs_file() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let root = cache.scratch("test-run-clear-report");
        let config = root.join(".config");
        cache.files().create_dir_all_at(&config).unwrap_or_default();
        cache
            .files()
            .write_at(
                config.join("nextest.toml"),
                "[store]\ndir = \"out\"\n\n[profile.default.junit]\npath = \"r.xml\"\n",
            )
            .unwrap_or_default();
        let report = root.join("out").join(journal_profile(&cache)).join("r.xml");
        cache
            .files()
            .create_dir_all_at(report.parent().unwrap_or(&root))
            .unwrap_or_default();
        cache
            .files()
            .write_at(&report, "<testsuites/>")
            .unwrap_or_default();
        assert!(
            cache.files().exists(&report),
            "the premise: a last run's report"
        );
        clear_report(&cache, &root);
        assert!(!cache.files().exists(&report));
    }

    #[cfg(test)]
    /// Fails by: two cases sharing a key (one's pass skipping the other), or
    /// a key that holds across another target (a stale pass reused).
    #[test]
    fn a_case_key_moves_with_its_target_and_its_argv() {
        let argv = |name: &str| {
            ["bin", "--exact", name, "--nocapture"]
                .map(String::from)
                .to_vec()
        };
        let one = case_key(Key::Target("b1"), &argv("a"));
        assert_eq!(one, case_key(Key::Target("b1"), &argv("a")));
        assert_ne!(one, case_key(Key::Target("b1"), &argv("b")), "another case");
        assert_ne!(
            one,
            case_key(Key::Target("b2"), &argv("a")),
            "another target"
        );
        assert_ne!(
            one,
            case_key(Key::Dep("b1"), &argv("a")),
            "a dependency key is never a target key"
        );
        assert_eq!(
            case_key(
                Key::Target("b1"),
                &[
                    "elsewhere/bin".to_owned(),
                    "--exact".to_owned(),
                    "a".to_owned(),
                    "--nocapture".to_owned()
                ]
            ),
            one,
            "the binary's path is its target's business, not the key's"
        );
    }

    /// Fails by: a non-nextest command journaled (its argv rewritten), or a
    /// nextest run left whole.
    /// Fails by: the config named past `--` (handed to every test binary as a
    /// filter, so nextest never reads it), or not named at all.
    #[test]
    fn a_pinned_wrapper_outlives_a_rebuild_of_its_source() -> Result<()> {
        // Fails by: the config naming the build directory's binary, which a
        // concurrent build replaces mid-run (#1276: 597 cases exited 70).
        let dir = crate::scratch::scratch("pin-wrapper");
        std::fs::create_dir_all(&dir)?;
        let exe = dir.join("batten");
        std::fs::write(&exe, "the build the run started with")?;
        let state = dir.join("state");
        std::fs::create_dir_all(&state)?;
        let pinned = pinned_wrapper(&batten_fsio::disk::Disk, &state, &exe, &exe)?;
        assert!(pinned.starts_with(&state));
        // Cargo writes a new file and renames it over the old one.
        let fresh = dir.join("batten.new");
        std::fs::write(&fresh, "a rebuild")?;
        std::fs::rename(&fresh, &exe)?;
        assert_eq!(
            crate::fsio::stream::source_text(&pinned)?,
            "the build the run started with"
        );
        // A second run pins afresh, over the first run's.
        assert_eq!(
            crate::fsio::stream::source_text(pinned_wrapper(
                &batten_fsio::disk::Disk,
                &state,
                &exe,
                &exe
            )?)?,
            "a rebuild"
        );
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// A run pinned after a build already replaced its binary pins the image
    /// it is running, not the path that now names a deleted file (CLOUD-2886).
    ///
    /// Fails by: the copy made from `exe`, which no longer exists, so the
    /// wrapper cannot be pinned and every case of the run is lost.
    #[test]
    fn a_wrapper_pinned_after_a_rebuild_is_the_running_image() -> Result<()> {
        let cache = crate::run_cache::ParseCache::in_memory();
        let dir = cache.scratch("pin-wrapper-deleted");
        let image = dir.join("image");
        cache
            .files()
            .write_at(&image, "the build this run is running")?;
        let state = dir.join("state");
        cache.files().create_dir_all_at(&state)?;
        let gone = dir.join("batten (deleted)");
        let pinned = pinned_wrapper(cache.files(), &state, &gone, &image)?;
        assert_eq!(
            cache.files().source_text_at(pinned)?,
            "the build this run is running"
        );
        Ok(())
    }

    /// The running image is the kernel's own name for it on Linux, which reads
    /// the bytes this process runs (CLOUD-2886).
    ///
    /// Fails by: `current_exe()` answered there, the name a concurrent build
    /// turns into `… (deleted)`.
    #[test]
    fn the_running_image_is_the_kernels_name_for_it() -> Result<()> {
        let image = super::super::running_image()?;
        if cfg!(target_os = "linux") {
            assert_eq!(image, Path::new("/proc/self/exe"));
        }
        // THE SAME FILE, BY ITS CANONICAL PATH (CLOUD-2904): reading the test
        // binary's bytes twice to compare them was 624 ms of a release run,
        // and a path both resolve to compiles and holds on every target.
        assert_eq!(
            std::fs::canonicalize(&image)?,
            std::fs::canonicalize(std::env::current_exe()?)?
        );
        Ok(())
    }

    /// Fails by: every failure to retire the last run's wrapper read as "there
    /// was none", so a wrapper path that cannot be removed is reported as a
    /// failure to pin rather than to retire.
    #[test]
    fn a_wrapper_that_will_not_retire_is_named_as_such() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let dir = cache.scratch("pin-wrapper-unretired");
        let exe = dir.join("batten");
        cache.files().write_at(&exe, "the build").unwrap();
        let state = dir.join("state");
        cache
            .files()
            .create_dir_all_at(state.join("wrapper"))
            .unwrap();
        let err = pinned_wrapper(cache.files(), &state, &exe, &exe).unwrap_err();
        assert!(
            format!("{err:#}").contains("retire the last run's wrapper"),
            "{err:#}"
        );
    }

    /// Fails by: the report name a profile already declares read as absent,
    /// so its `JUnit` report is looked for under the default name.
    #[test]
    fn the_declared_junit_report_name_is_read() {
        let cache = crate::run_cache::ParseCache::off();
        let doc: toml_edit::DocumentMut = "[profile.default.junit]\npath = \"own.xml\"\n"
            .parse()
            .unwrap();
        assert_eq!(report_name(&cache, &doc).as_deref(), Some("own.xml"));
        let empty: toml_edit::DocumentMut =
            "[profile.default.junit]\npath = \"\"\n".parse().unwrap();
        assert_eq!(report_name(&cache, &empty), None);
    }

    #[test]
    fn the_config_goes_ahead_of_the_test_binaries_arguments() {
        let argv = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            with_config(&argv(&["cargo", "nextest", "run", "--workspace"]), "c"),
            argv(&[
                "cargo",
                "nextest",
                "run",
                "--workspace",
                "--config-file",
                "c"
            ])
        );
        assert_eq!(
            with_config(&argv(&["cargo", "nextest", "run", "--", "--ignored"]), "c"),
            argv(&[
                "cargo",
                "nextest",
                "run",
                "--config-file",
                "c",
                "--",
                "--ignored"
            ])
        );
    }

    /// Fails by: a rebuilt binary over an unchanged tree missing its pass (a
    /// key over the binary's bytes, which a relink moves), or the wrapper
    /// running a case its journal holds.
    ///
    /// The binary is not executable, so a wrapper that ran it would fail.
    #[test]
    fn a_rebuilt_binary_over_an_unchanged_tree_keeps_its_pass() {
        let base = crate::scratch::scratch("test-run-rebuilt");
        let journal = base.join(BIN).join("journal");
        std::fs::create_dir_all(&journal).unwrap();
        let bin = base.join("fix-0123456789abcdef");
        std::fs::write(&bin, "one build").unwrap();
        let program = bin.to_string_lossy().into_owned();
        let test = [program.as_str(), "--exact", "tests::a", "--nocapture"].map(String::from);
        // KEYED ON THE BINARY'S DIGEST (CLOUD-2904, promise 4): a relink whose
        // loaded bytes stand keeps the pass; the digest proves the code held.
        let digest = crate::artifact::artifact_digest(&batten_fsio::disk::Disk, &bin).unwrap();
        let target =
            case_target(&program, &std::env::current_dir().unwrap(), Some(&digest)).unwrap();
        // A SEALED PASS CARRIES ITS DURATION (CLOUD-2904): `case` runs a seal
        // with no time again rather than read it as fast, so an empty marker
        // here made the wrapper run the unexecutable binary.
        std::fs::write(journal.join(case_key(Key::Target(&target), &test)), "1000").unwrap();
        std::fs::write(&bin, "one build").unwrap();
        relinked(&bin);
        let mut args = vec![journal.to_string_lossy().into_owned()];
        args.extend(test.iter().cloned());
        assert_eq!(
            case(
                &batten_fsio::disk::Disk,
                &batten_facts::unit_store::OnDisk,
                &args
            )
            .unwrap(),
            0,
            "the pass holds across an identical relink"
        );
        assert_ne!(
            target,
            case_target(
                &base.join("fix-fedcba9876543210").to_string_lossy(),
                &std::env::current_dir().unwrap(),
                None
            )
            .unwrap(),
            "another profile or feature set builds another target"
        );
    }

    /// Fails by: a binary's digest left out of its case's target (a rebuilt
    /// binary whose code moved keeping the old pass), or a case reading
    /// another binary's digest from the run's [`super::ARTIFACT`] file.
    #[test]
    fn a_case_target_carries_its_binarys_digest() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let base = memory.scratch("test-run-digest");
        let here = std::env::current_dir().unwrap();
        let program = base
            .join("fix-0123456789abcdef")
            .to_string_lossy()
            .into_owned();
        let plain = case_target(&program, &here, None).unwrap();
        let one = case_target(&program, &here, Some("aa")).unwrap();
        let two = case_target(&program, &here, Some("bb")).unwrap();
        assert_ne!(one, plain, "a digest moves the target");
        assert_ne!(one, two, "another digest is another target");
        let digests = std::collections::BTreeMap::from([
            ("fix-0123456789abcdef".to_owned(), "aa".to_owned()),
            ("other-fedcba9876543210".to_owned(), "bb".to_owned()),
        ]);
        memory
            .write_at(base.join(super::ARTIFACT), super::artifact_lines(&digests))
            .unwrap();
        assert_eq!(
            super::archived_digest(&*memory, &base, "/elsewhere/fix-0123456789abcdef").as_deref(),
            Some("aa"),
            "looked up by file name, wherever the archive extracted it"
        );
        assert_eq!(
            super::archived_digest(&*memory, &base, "/x/absent-00"),
            None
        );
    }

    /// Fails by: a `.rs` edit that leaves the run's journal key standing (a
    /// pass of the old code read back), a non-Rust content id moving it (the
    /// non-Rust half is `resource_digest`'s), or an unchanged tree moving it.
    #[test]
    fn a_rust_edit_moves_the_run_key_and_nothing_else_of_the_tree_does() {
        let ids = |lib: &str, notes: &str| -> std::collections::BTreeMap<String, String> {
            [("src/lib.rs", lib), ("notes.txt", notes)]
                .map(|(path, id)| (path.to_owned(), id.to_owned()))
                .into()
        };
        let held = run_key("n", &ids("1", "1"), "b", "f");
        assert_eq!(held, run_key("n", &ids("1", "1"), "b", "f"));
        assert_ne!(held, run_key("n", &ids("2", "1"), "b", "f"), "a .rs edit");
        assert_eq!(held, run_key("n", &ids("1", "2"), "b", "f"));
        for moved in [
            run_key("n2", &ids("1", "1"), "b", "f"),
            run_key("n", &ids("1", "1"), "b2", "f"),
            run_key("n", &ids("1", "1"), "b", "f2"),
        ] {
            assert_ne!(held, moved);
        }
    }

    /// ONE BINARY'S EDIT MOVES NO OTHER BINARY'S JOURNAL (CLOUD-2995): a run's
    /// journal is keyed without its Rust files, so an edit to `tests/other.rs`
    /// reruns only the cases of the binary whose digest moved
    /// ([`a_case_target_carries_its_binarys_digest`]).
    ///
    /// IN PROCESS (CLOUD-2904): the case built two binaries of a toy crate,
    /// edited one and ran the journaled step again, 1.7 s.
    ///
    /// Fails by: a Rust edit moving the journal, so every binary's cases
    /// rerun.
    #[test]
    fn a_rust_edit_moves_no_archived_runs_journal() {
        let ids = |other: &str| -> std::collections::BTreeMap<String, String> {
            [
                ("tests/other.rs", other),
                ("tests/counted.rs", "1"),
                ("notes.txt", "1"),
            ]
            .map(|(path, id)| (path.to_owned(), id.to_owned()))
            .into()
        };
        assert_eq!(
            run_key("n", &rustless(&ids("1")), "b", "f"),
            run_key("n", &rustless(&ids("2")), "b", "f"),
            "an edit to one binary"
        );
        assert_ne!(
            run_key("n", &ids("1"), "b", "f"),
            run_key("n", &ids("2"), "b", "f"),
            "anti-vacuity: the same edit moves a key over the Rust files"
        );
    }

    /// Fails by: a pass promoted after the tree moved under its run (a pass of
    /// a binary built from neither tree kept), one dropped over a tree that
    /// stood, or a pending pass outliving its run either way.
    #[test]
    fn a_pending_pass_is_promoted_only_over_a_tree_that_stood() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-promote");
        for (stood, kept) in [(false, false), (true, true)] {
            cache
                .files()
                .create_dir_all_at(state.join(PENDING))
                .unwrap();
            cache
                .files()
                .write_at(state.join(PENDING).join("k"), "")
                .unwrap();
            let promoted = promote_pending(cache.files(), &cache, &state, stood).unwrap();
            assert_eq!((promoted == 1, has_pass(&cache, &state, "k")), (kept, kept));
            assert!(
                !cache.files().exists(&state.join(PENDING)),
                "pending outlives its run"
            );
        }
    }

    /// Fails by: a pass still being written (its temp, not yet renamed) taken
    /// as a pass, which removed it under its writer and lost the case's pass.
    #[test]
    fn a_pass_still_being_written_is_left_to_its_writer() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-promote-in-flight");
        cache
            .files()
            .create_dir_all_at(state.join(PENDING))
            .unwrap();
        for name in ["k", ".late.7.7.7.tmp"] {
            cache
                .files()
                .write_at(state.join(PENDING).join(name), "1")
                .unwrap();
        }
        let mut taken = Vec::new();
        let promoted = promote_written(cache.files(), &cache, &state, |path| {
            taken.push(path.to_path_buf());
            Ok(())
        })
        .unwrap();
        assert_eq!((promoted, taken), (1, vec![state.join(PENDING).join("k")]));
        assert!(
            has_pass(&cache, &state, "k"),
            "the written pass is in the store"
        );
    }

    /// CLOUD-2970 part 2: a run killed before its clean end left its
    /// dependency passes in [`PENDING`]; the next run's [`select`] keeps them
    /// when the tree the killed run started on is the tree now, and drops
    /// them when it moved, so a kill costs only the cases still running.
    ///
    /// Fails by: [`select`] wiping [`PENDING`] unread (every finished pass
    /// of a killed run lost), or promoting it over a tree that moved.
    #[test]
    fn a_killed_nextest_run_keeps_its_dependency_passes() {
        let ids = |lib: &str| -> std::collections::BTreeMap<String, String> {
            [(String::from("src/lib.rs"), lib.to_owned())].into()
        };
        for (now, kept) in [("1", true), ("2", false)] {
            let state = crate::scratch::scratch("test-run-killed-pending");
            std::fs::write(state.join(RUN), schema::tree_ids_digest(&ids("1"))).unwrap();
            std::fs::create_dir_all(state.join(PENDING)).unwrap();
            std::fs::write(state.join(PENDING).join("k"), "").unwrap();
            select(
                (
                    &crate::run_cache::ParseCache::off(),
                    &batten_facts::unit_store::OnDisk,
                ),
                &state,
                &state,
                &ids(now),
                &[],
                &[],
            )
            .unwrap();
            assert_eq!(
                has_pass(&batten_facts::unit_store::OnDisk, &state, "k"),
                kept,
                "tree {now}"
            );
            assert!(
                !state.join(PENDING).join("k").exists(),
                "a killed run's pass is pending again"
            );
        }
    }

    /// Fails by: a passing case's note never written (`note_ran` emptied), so
    /// a seed over the run's tree keys nothing; or written under another name,
    /// tree or argv than [`key_ran_passes`] reads back (CLOUD-2789).
    #[test]
    fn a_passing_case_notes_the_tree_its_run_started_on() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-note-ran");
        cache.files().write_at(state.join(RUN), "tree-1").unwrap();
        let program = "/t/deps/batten-0123";
        let binary = super::super::cover::binary_id(program, &std::env::current_dir().unwrap());
        assert!(
            !binary.is_empty(),
            "the premise: a case runs in its package's directory, which names a binary"
        );
        let test: Vec<String> = [program, "--exact", "a"].map(str::to_owned).to_vec();
        note_ran(
            cache.files(),
            &std::env::current_dir().unwrap(),
            &state,
            program,
            &test,
            7,
        );
        assert_eq!(
            cache
                .files()
                .source_text_at(state.join(RAN).join(expect_name("a", &binary)))
                .unwrap(),
            "tree-1\n--exact\x1fa\n7"
        );
    }

    /// Fails by: a case keyed whose run passed it over another tree, one whose
    /// run left no note keyed, or the count of keyed passes misreported.
    #[test]
    fn a_seed_keys_and_counts_each_pass_its_tree_ran() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-seed-keys");
        cache.files().create_dir_all_at(state.join(RAN)).unwrap();
        // `a` ran over this tree, `b` too with no argv, `c` over another, and
        // `d` left no note.
        let held: std::collections::BTreeMap<(String, String), String> = ["a", "b", "c", "d"]
            .into_iter()
            .map(|name| ((name.to_owned(), "bin".to_owned()), format!("dep-{name}")))
            .collect();
        for (name, over, args) in [
            ("a", "tree-1", "--exact\x1fa"),
            ("b", "tree-1", ""),
            ("c", "tree-0", "--exact\x1fc"),
        ] {
            cache
                .files()
                .write_at(
                    state.join(RAN).join(expect_name(name, "bin")),
                    format!("{over}\n{args}"),
                )
                .unwrap();
        }
        assert_eq!(
            key_ran_passes(cache.files(), &cache, &state, "tree-1", &held).unwrap(),
            2
        );
        let keyed = |name: &str, test: &[&str]| {
            let test: Vec<String> = test.iter().map(|word| (*word).to_owned()).collect();
            let dep = format!("dep-{name}");
            has_pass(&cache, &state, &case_key(Key::Dep(&dep), &test))
        };
        assert!(keyed("a", &["", "--exact", "a"]));
        assert!(keyed("b", &[""]));
        assert!(!keyed("c", &["", "--exact", "c"]), "another tree");
        let held = pass_store(&cache, &state, false)
            .and_then(|units| units.scan(batten_facts::unit_store::TEST_CASE).ok())
            .unwrap_or_default();
        assert_eq!(held.len(), 2);
    }

    /// RETENTION IS ONE RULE, NEVER AN AGE (CLOUD-2979): a pass is a row,
    /// held however long nothing reads it, and the `pass/` directory is gone.
    #[test]
    fn a_pass_is_a_row_and_no_age_collects_it() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-pass-row");
        assert!(!has_pass(&cache, &state, "k"));
        put_pass(&cache, &state, "k").unwrap();
        assert!(has_pass(&cache, &state, "k"));
        assert!(!cache.files().exists(&state.join(PASS)), "no file per pass");
    }

    /// Fails by: an unknown tree read as one that stood, or two different
    /// trees read as the same.
    #[test]
    fn only_the_same_known_tree_stood() {
        assert!(stood(Some("t"), Some("t")));
        assert!(!stood(Some("t"), Some("u")));
        assert!(!stood(Some("t"), None));
        assert!(!stood(None, None), "two unknowns are not one tree");
    }

    /// Fails by: an earlier layout's journal kept beside the live one, or one
    /// of this layout's own directories, or a file, removed.
    #[test]
    fn an_earlier_layouts_journal_is_retired() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-legacy");
        for name in ["0123abcd", BIN, EXPECT, PASS, PENDING] {
            cache.files().create_dir_all_at(state.join(name)).unwrap();
        }
        cache.files().write_at(state.join("loose"), "").unwrap();
        retire_legacy(cache.files(), &state).unwrap();
        assert!(
            !cache.files().exists(&state.join("0123abcd")),
            "the legacy journal goes"
        );
        for name in [BIN, EXPECT, PASS, PENDING, "loose"] {
            assert!(cache.files().exists(&state.join(name)), "{name} stays");
        }
    }

    /// Fails by: two flag sets digesting alike (a build under other flags
    /// selecting on this one's record), or one set digesting two ways.
    #[test]
    fn the_flags_digest_is_the_flags() {
        let flags = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let held = flags_digest(&flags(&[("RUSTFLAGS", "-Cx")]));
        assert_eq!(held, flags_digest(&flags(&[("RUSTFLAGS", "-Cx")])));
        assert_ne!(held, flags_digest(&flags(&[("RUSTFLAGS", "-Cy")])));
        assert_ne!(held, flags_digest(&flags(&[])));
    }

    /// A CASE'S BUILD KEY IS WHAT EVERY BUILD SHARES (CLOUD-3044, lap 21):
    /// the root manifest and the configs move it; the lockfile and a member's
    /// manifest do not, since each reaches only its own package's cases
    /// through [`unprobed_folds`].
    ///
    /// Fails by: `Cargo.lock` or a member manifest folded back in, so one
    /// lockfile bump re-keys every case of the workspace.
    #[test]
    fn a_case_build_key_moves_with_the_workspace_and_not_with_one_package() {
        // IN PROCESS (CLOUD-2904): the compiler's `-vV` is a fixed answer, so
        // the decision under test never spawns `rustc`.
        let rustc = b"rustc 0.0.0 (fixture)\nhost: fixture\n".as_slice();
        let ids = |manifest: &str, lock: &str, member: &str, cargo: &str| {
            [
                ("Cargo.toml", manifest),
                ("Cargo.lock", lock),
                ("crates/a/Cargo.toml", member),
                (".cargo/config.toml", cargo),
            ]
            .map(|(path, id)| (path.to_owned(), id.to_owned()))
            .into()
        };
        let held = case_build_digest_with(&ids("1", "1", "1", "1"), rustc);
        assert_eq!(
            held,
            case_build_digest_with(&ids("1", "2", "1", "1"), rustc)
        );
        assert_eq!(
            held,
            case_build_digest_with(&ids("1", "1", "2", "1"), rustc)
        );
        assert_ne!(
            held,
            case_build_digest_with(&ids("2", "1", "1", "1"), rustc)
        );
        assert_ne!(
            held,
            case_build_digest_with(&ids("1", "1", "1", "2"), rustc)
        );
    }

    /// Fails by: a cargo config, the nextest config or a file a build script
    /// includes by `#[path]` left out of the build's key, an unrelated file
    /// moving it, or the compiler's own release left out.
    #[test]
    fn the_build_key_reads_its_configs_and_what_a_build_script_includes() {
        let root = crate::scratch::scratch("test-run-build-key");
        std::fs::create_dir_all(root.join("crates/a")).unwrap();
        std::fs::write(
            root.join("crates/a/build.rs"),
            "#[path = \"src/markers.rs\"]\nmod markers;\n",
        )
        .unwrap();
        let ids = |cargo: &str, nextest: &str, included: &str, other: &str| {
            [
                ("crates/a/build.rs", "b"),
                (".cargo/config.toml", cargo),
                (".config/nextest.toml", nextest),
                ("crates/a/src/markers.rs", included),
                ("notes.txt", other),
            ]
            .map(|(path, id)| (path.to_owned(), id.to_owned()))
            .into()
        };
        // THE COMPILER'S ANSWER AS DATA ([`build_digest_with`]): each key asked
        // `rustc -vV` again, six spawns for one compiler. It is asked once,
        // below, for the release line the key reads.
        let key = |resources| {
            build_digest_with(&batten_fsio::disk::Disk, &root, &resources, b"rustc 1.0.0")
        };
        let held = key(ids("1", "1", "1", "1"));
        assert_eq!(held, key(ids("1", "1", "1", "2")));
        for moved in [
            ids("2", "1", "1", "1"),
            ids("1", "2", "1", "1"),
            ids("1", "1", "2", "1"),
        ] {
            assert_ne!(held, key(moved));
        }
        assert_ne!(
            held,
            build_digest_with(
                &batten_fsio::disk::Disk,
                &root,
                &ids("1", "1", "1", "1"),
                b"rustc 2.0.0"
            ),
            "another compiler release moves the key"
        );
        let release =
            compiler_version(&crate::run_cache::ParseCache::off(), &root).expect("rustc answers");
        assert!(
            String::from_utf8_lossy(&release).starts_with("rustc "),
            "the key reads the compiler's own release"
        );
    }

    /// Fails by: a run that picks its own features, profile or target selecting
    /// on a record of another build, or a plain run selecting nothing.
    #[test]
    fn only_a_run_built_as_the_sweep_built_selects() {
        let argv = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        assert!(builds_as_swept(&argv(&[
            "cargo",
            "nextest",
            "run",
            "--workspace"
        ])));
        assert!(builds_as_swept(&argv(&[
            "cargo",
            "nextest",
            "run",
            "--",
            "--features"
        ])));
        for flag in [
            "--features=x",
            "-F",
            "-Fx",
            "--all-features",
            "--release",
            "--target",
        ] {
            assert!(
                !builds_as_swept(&argv(&["cargo", "nextest", "run", flag])),
                "{flag}"
            );
        }
    }

    /// Fails by: an undeclared variable moving the key (every shell's noise
    /// rerunning the suite), a declared name or pattern not moving it, an
    /// excluded per-run variable moving it, or the fallback reading anything
    /// but the list the journal read before a step could declare one.
    #[test]
    fn a_declared_pattern_keys_and_an_undeclared_name_does_not() {
        let vars = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v)))
                .collect::<Vec<_>>()
                .into_iter()
        };
        let owned = |words: &[&str]| -> Vec<String> {
            words.iter().map(|word| (*word).to_owned()).collect()
        };
        let declared = env_ask(&owned(&[
            "--exclude",
            "APP_PID",
            "--",
            "DATABASE_URL",
            "APP_*",
        ]))
        .unwrap();
        let digest = |pairs: &[(&str, &str)]| env_digest(vars(pairs), &declared);
        let base = digest(&[("DATABASE_URL", "a"), ("TERM", "x")]);
        assert_eq!(base, digest(&[("DATABASE_URL", "a"), ("TERM", "y")]));
        assert_eq!(base, digest(&[("DATABASE_URL", "a"), ("APP_PID", "9")]));
        assert_ne!(base, digest(&[("DATABASE_URL", "b"), ("TERM", "x")]));
        assert_ne!(base, digest(&[("DATABASE_URL", "a"), ("APP_MODE", "1")]));
        assert_eq!(
            base,
            digest(&[("DATABASE_URL", "a"), ("PATH", "/bin")]),
            "PATH is undeclared here"
        );
        // THE FALLBACK LIST, BYTE FOR BYTE, where nothing is declared; neither
        // `PATH` (CLOUD-2973) nor the engine's own `BATTEN_*` (CLOUD-2959) is on
        // it, so a lap's task pid never moves a case's key.
        let fallback = DeclaredEnv::fallback();
        let today = env_digest(
            vars(&[
                ("PATH", "/bin"),
                ("BATTEN_TASK_PID", "1"),
                ("CARGO_X", "1"),
                ("TERM", "a"),
            ]),
            &fallback,
        );
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"CARGO_X=1\x1e");
        assert_eq!(today, hasher.finalize().to_hex().to_string());
        for refused in ["lower", "A-B", "1X", "*"] {
            assert_eq!(env_ask(&owned(&["--", refused])), None, "{refused}");
        }
        assert_eq!(
            env_ask(&owned(&["--exclude", "B*", "--", "A"])),
            None,
            "no * in an exclusion"
        );
        assert_eq!(
            env_ask(&owned(&["--exclude", "B", "--"])),
            None,
            "an exclusion alone keys nothing"
        );
        assert_eq!(env_ask(&owned(&["A"])), None, "the `--` is mandatory");
        assert_eq!(
            env_ask(&owned(&["--exclude", "--", "A"])),
            None,
            "an `--exclude` with no name before the `--` is no declaration"
        );
    }

    /// Fails by: a row's `step env` entry not found among its other tools, a
    /// row without one read as declaring something (so the journal never falls
    /// back to [`DEFAULT_ENV`]), or a malformed entry read as a declaration.
    #[test]
    fn the_declaration_is_the_rows_step_env_tool_line() {
        let line = |words: &[&str]| -> Vec<String> {
            ENV.iter()
                .chain(words)
                .map(|word| (*word).to_owned())
                .collect()
        };
        let version = vec![String::from("rustc"), String::from("--version")];
        let tools = vec![
            version.clone(),
            line(&["--exclude", "CI_PID", "--", "CI*", "HOME"]),
        ];
        assert_eq!(
            declared_env(&tools),
            Some(DeclaredEnv {
                env: vec![String::from("CI*"), String::from("HOME")],
                exclude: vec![String::from("CI_PID")],
            })
        );
        assert_eq!(declared_env(std::slice::from_ref(&version)), None);
        assert_eq!(declared_env(&[version, line(&["--", "lower"])]), None);
    }

    /// Fails by: the journal keyed on a row that is not the journaled one
    /// (the first other row's declaration read in its place).
    #[test]
    fn the_journal_reads_only_the_journaled_rows_declaration() {
        let root = crate::scratch::scratch("test-run-journal-env");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(
            root.join(crate::config_model::CONFIG_FILE),
            "version = 1\n\n\
             [[step]]\nid = \"plain\"\ninputs = [\".\"]\n\
             tools = [[\"batten\", \"step\", \"env\", \"--\", \"PLAIN_X\"]]\n\n\
             [[step]]\nid = \"journaled\"\ninputs = [\".\"]\n\
             tools = [[\"batten\", \"step\", \"env\", \"--\", \"JOURNAL_Y\"]]\n\
             journal = \"nextest\"\n",
        )
        .unwrap();
        assert_eq!(
            journal_env(&crate::run_cache::ParseCache::off(), &root).env,
            [String::from("JOURNAL_Y")]
        );
    }

    /// Fails by: the fallback a root with no journaled row reads keying
    /// `PATH`, whose first entry differs per container (CLOUD-2973), so every
    /// new container misses every journaled pass.
    #[test]
    fn a_journal_with_no_declaring_row_does_not_key_path() {
        let root = crate::scratch::scratch("test-run-journal-env-fallback");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(
            root.join(crate::config_model::CONFIG_FILE),
            "version = 1\n\n[[step]]\nid = \"plain\"\ninputs = [\".\"]\n",
        )
        .unwrap();
        let declared = journal_env(&crate::run_cache::ParseCache::off(), &root);
        assert_eq!(declared, DeclaredEnv::fallback());
        assert!(!declared.keys("PATH"));
        assert!(declared.keys("CARGO_HOME"));
    }

    /// Fails by: `CARGO_*` or `RUST*` sweeping in the job count, which re-runs
    /// every unit when only the core count moved (conformance C11), or an
    /// exact declaration of it no longer keying it.
    #[test]
    fn a_wildcard_never_keys_the_job_count_and_a_name_still_does() {
        let fallback = DeclaredEnv::fallback();
        for name in JOB_COUNT {
            assert!(!fallback.keys(name), "{name} keyed by a wildcard");
        }
        assert!(fallback.keys("CARGO_PROFILE_DEV_OPT_LEVEL"));
        let named = DeclaredEnv {
            env: vec![String::from("CARGO_BUILD_JOBS")],
            exclude: Vec::new(),
        };
        assert!(named.keys("CARGO_BUILD_JOBS"));
    }

    /// Fails by: a `BATTEN_*` pattern keying the lap's plumbing — the
    /// `BATTEN_LAND_STORE` path keyed every case per container and moved all
    /// 9,303 expected keys of lap `7449f54` (10 Dec) — or an exact name losing
    /// its key.
    #[test]
    fn a_pattern_never_keys_plumbing_and_a_name_still_does() {
        let pattern = DeclaredEnv {
            env: ["BATTEN_*", "HOME", "XDG_*", "CARGO_*"]
                .map(String::from)
                .to_vec(),
            exclude: Vec::new(),
        };
        for name in crate::step::LAP_PLUMBING {
            assert!(!pattern.keys(name), "{name} keyed by a pattern");
        }
        assert!(!pattern.keys(batten_facts::unit_store::LAP_STORE_ENV));
        assert!(
            !pattern.keys("XDG_DATA_HOME"),
            "a passed-through location keyed"
        );
        assert!(
            pattern.keys("BATTEN_ENVIRONMENT"),
            "a real input lost its key"
        );
        assert!(pattern.keys("HOME"), "an exact name lost its key");
        let named = DeclaredEnv {
            env: vec![batten_facts::unit_store::LAP_STORE_ENV.to_owned()],
            exclude: Vec::new(),
        };
        assert!(named.keys(batten_facts::unit_store::LAP_STORE_ENV));
    }

    /// Fails by: a set `$CARGO_TARGET_DIR` ignored, or an empty one taken as
    /// the target.
    #[test]
    fn the_default_store_is_under_a_non_empty_target_dir() {
        let root = Path::new("/r");
        assert_eq!(
            default_store(root, Some("elsewhere".into())),
            Path::new("/r/elsewhere/nextest")
        );
        assert_eq!(
            default_store(root, Some(std::ffi::OsString::new())),
            Path::new("/r/target/nextest")
        );
        assert_eq!(default_store(root, None), Path::new("/r/target/nextest"));
    }

    /// Fails by: the census keying a sealed record without the build outputs
    /// its format recorded, so a case including one keys on the whole tree.
    #[test]
    fn a_formats_build_outputs_are_keyed_as_the_sweep_keyed_them() {
        let built = String::from("\u{2}built:crates/app");
        let format = schema::Format {
            built: [(built.clone(), String::from("out"))].into(),
            ..schema::Format::default()
        };
        let index = [(String::from("src/lib.rs"), String::from("1"))].into();
        let keyed = keyed_resources(&index, &format);
        assert_eq!(keyed.get(&built).map(String::as_str), Some("out"));
        assert_eq!(keyed.get("src/lib.rs").map(String::as_str), Some("1"));
    }

    /// Fails by: an edit to a package the sweep never probed left out of the
    /// key (a case that ran its code skipped), or an edit to a probed
    /// package's source or to an unprobed package's own tests moving it.
    #[test]
    fn an_unprobed_packages_source_moves_every_key() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("test-run-unprobed");
        for (path, text) in [
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            ("crates/app/Cargo.toml", "[package]\nname = \"app\"\n"),
            ("crates/helper/Cargo.toml", "[package]\nname = \"helper\"\n"),
        ] {
            memory
                .create_dir_all_at(root.join(path).parent().unwrap())
                .unwrap();
            memory.write_at(root.join(path), text).unwrap();
        }
        let format = schema::Format {
            probed: [String::from("crates/app/src/lib.rs")].into(),
            ..schema::Format::default()
        };
        let ids = |app: &str, helper: &str, helper_test: &str| {
            [
                ("Cargo.toml", "w"),
                ("crates/app/Cargo.toml", "a"),
                ("crates/helper/Cargo.toml", "h"),
                ("crates/app/src/lib.rs", app),
                ("crates/helper/src/lib.rs", helper),
                ("crates/helper/tests/it.rs", helper_test),
            ]
            .map(|(path, id)| (path.to_owned(), id.to_owned()))
            .into()
        };
        let held = unprobed_packages_digest(&memory, &root, &ids("1", "1", "1"), &format);
        assert_ne!(
            held,
            unprobed_packages_digest(&memory, &root, &ids("1", "2", "1"), &format)
        );
        assert_eq!(
            held,
            unprobed_packages_digest(&memory, &root, &ids("2", "1", "1"), &format)
        );
        assert_eq!(
            held,
            unprobed_packages_digest(&memory, &root, &ids("1", "1", "2"), &format)
        );
        let mut data = ids("1", "1", "1");
        data.insert(
            String::from("crates/helper/src/table.txt"),
            String::from("1"),
        );
        let data_held = unprobed_packages_digest(&memory, &root, &data, &format);
        data.insert(
            String::from("crates/helper/src/table.txt"),
            String::from("2"),
        );
        assert_ne!(
            data_held,
            unprobed_packages_digest(&memory, &root, &data, &format),
            "a non-Rust file an unprobed package includes"
        );
    }

    /// The key a sweep takes package `a`'s cases under, over `files` written
    /// fresh: its workspace-wide half and `a`'s fold.
    fn package_a_key(files: &[(&str, String)]) -> (String, String) {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("resume-manifest-key");
        let mut ids = std::collections::BTreeMap::new();
        for (path, text) in files {
            memory
                .create_dir_all_at(root.join(path).parent().unwrap())
                .unwrap();
            memory.write_at(root.join(path), text).unwrap();
            ids.insert((*path).to_owned(), crate::tools::digest(text.as_bytes()));
        }
        let format = schema::Format::default();
        (
            toolchain_digest(&memory, &root, &ids, b"rustc 1"),
            unprobed_folds(&memory, &root, &ids, &format)
                .remove("a")
                .unwrap_or_default(),
        )
    }

    /// A workspace of `a` (using `x`) and `b` (using `y`) at `version`, with
    /// `x` and `y` locked at the versions given.
    fn workspace_at(version: &str, x: &str, y: &str) -> Vec<(&'static str, String)> {
        vec![
            (
                "Cargo.toml",
                format!(
                    "[workspace]\nmembers = [\"crates/a\", \"crates/b\"]\n\
                     [workspace.package]\nversion = \"{version}\"\nedition = \"2024\"\n\
                     [workspace.dependencies]\nx = \"1\"\ny = \"1\"\n"
                ),
            ),
            (
                "crates/a/Cargo.toml",
                format!(
                    "[package]\nname = \"a\"\nversion = \"{version}\"\n\
                     [dependencies]\nx = {{ workspace = true }}\n"
                ),
            ),
            (
                "crates/b/Cargo.toml",
                format!(
                    "[package]\nname = \"b\"\nversion = \"{version}\"\n\
                     [dependencies]\ny = {{ workspace = true }}\n"
                ),
            ),
            (
                "Cargo.lock",
                format!(
                    "version = 4\n\n\
                     [[package]]\nname = \"a\"\nversion = \"{version}\"\ndependencies = [\"x\"]\n\n\
                     [[package]]\nname = \"b\"\nversion = \"{version}\"\ndependencies = [\"y\"]\n\n\
                     [[package]]\nname = \"x\"\nversion = \"{x}\"\n\
                     source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
                     checksum = \"x{x}\"\n\n\
                     [[package]]\nname = \"y\"\nversion = \"{y}\"\n\
                     source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
                     checksum = \"y{y}\"\n"
                ),
            ),
            ("crates/a/src/lib.rs", String::from("pub fn a() {}\n")),
            ("crates/b/src/lib.rs", String::from("pub fn b() {}\n")),
        ]
    }

    /// Fails by: a release's version bump, or a lock entry no crate of the
    /// case's reaches, moving the key a record is carried under, so every
    /// record re-runs on a moving branch (CLOUD-2959: 5,419 dependency-changed).
    #[test]
    fn a_version_bump_or_an_unrelated_lock_entry_keeps_a_package_key() {
        let held = package_a_key(&workspace_at("0.1.0", "1.0.0", "1.0.0"));
        assert_eq!(
            held,
            package_a_key(&workspace_at("0.2.0", "1.0.0", "1.0.0"))
        );
        assert_eq!(
            held,
            package_a_key(&workspace_at("0.1.0", "1.0.0", "1.1.0"))
        );
    }

    /// Fails by: a dependency the case's crate builds against moving with the
    /// key unmoved, so a record is carried across a build it never saw.
    #[test]
    fn a_dependency_the_package_uses_moves_its_key() {
        let held = package_a_key(&workspace_at("0.1.0", "1.0.0", "1.0.0"));
        assert_ne!(
            held.1,
            package_a_key(&workspace_at("0.1.0", "1.1.0", "1.0.0")).1
        );
        let mut edition = workspace_at("0.1.0", "1.0.0", "1.0.0");
        edition[0].1 = edition[0].1.replace("2024", "2021");
        assert_ne!(held.0, package_a_key(&edition).0, "a workspace edition");
    }

    /// The key read over the sweep's own snapshot ([`super::cover::pristine`])
    /// still sees an unprobed package: the snapshot carries the manifests
    /// that say which directory is a package.
    ///
    /// Fails by: a snapshot of Rust sources alone, under which no manifest is
    /// found, the digest is a constant, and an edit to a helper crate a case
    /// links moves no key (CLOUD-2904).
    #[test]
    fn the_snapshot_keys_an_unprobed_package_as_the_checkout_does() {
        let dir = crate::scratch::scratch("test-run-unprobed-snapshot");
        let repo = dir.join("repo");
        let files = [
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            ("crates/app/Cargo.toml", "[package]\nname = \"app\"\n"),
            ("crates/app/src/lib.rs", "pub fn a() {}\n"),
            ("crates/helper/Cargo.toml", "[package]\nname = \"helper\"\n"),
            ("crates/helper/src/lib.rs", "pub fn h() -> u8 { 1 }\n"),
        ];
        for (path, text) in files {
            std::fs::create_dir_all(repo.join(path).parent().unwrap()).unwrap();
            std::fs::write(repo.join(path), text).unwrap();
        }
        crate::gitwrite::commit_paths(&repo, &files.map(|(path, _)| path.to_owned()), "fixture")
            .unwrap();
        let format = schema::Format {
            probed: [String::from("crates/app/src/lib.rs")].into(),
            ..schema::Format::default()
        };
        let keyed = || {
            let snapshot = dir.join("pristine");
            super::super::cover::pristine(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default().sealed(),
                &repo,
                &snapshot,
            )
            .unwrap();
            let ids = schema::resource_ids(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &crate::git::WorktreeRoot::at(&repo).unwrap(),
            )
            .unwrap();
            unprobed_packages_digest(&batten_fsio::disk::Disk, &snapshot, &ids, &format)
        };
        let held = keyed();
        std::fs::write(
            repo.join("crates/helper/src/lib.rs"),
            "pub fn h() -> u8 { 2 }\n",
        )
        .unwrap();
        assert_ne!(held, keyed(), "the helper's edit moves the key");
    }

    /// C6 (CLOUD-2904, stage audit): an unprobed package's edit moves the
    /// fold of a package depending on it, and no other's.
    ///
    /// Fails by: one global unprobed digest, so a crate no case reaches
    /// re-keyed every case and cleared every reach record.
    #[test]
    fn an_unprobed_package_moves_only_its_dependents_fold() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("test-run-unprobed-folds");
        for (path, text) in [
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            ("crates/app/Cargo.toml", "[package]\nname = \"app\"\n"),
            (
                "crates/user/Cargo.toml",
                "[package]\nname = \"user\"\n[dev-dependencies]\nhelper = { path = \"../helper\" }\n",
            ),
            ("crates/helper/Cargo.toml", "[package]\nname = \"helper\"\n"),
        ] {
            memory
                .create_dir_all_at(root.join(path).parent().unwrap())
                .unwrap();
            memory.write_at(root.join(path), text).unwrap();
        }
        let format = schema::Format {
            probed: [
                String::from("crates/app/src/lib.rs"),
                String::from("crates/user/src/lib.rs"),
            ]
            .into(),
            ..schema::Format::default()
        };
        let ids = |helper: &str| -> std::collections::BTreeMap<String, String> {
            [
                ("Cargo.toml", "w"),
                ("crates/app/Cargo.toml", "a"),
                ("crates/user/Cargo.toml", "u"),
                ("crates/helper/Cargo.toml", "h"),
                ("crates/app/src/lib.rs", "1"),
                ("crates/user/src/lib.rs", "1"),
                ("crates/helper/src/lib.rs", helper),
            ]
            .map(|(path, id)| (path.to_owned(), id.to_owned()))
            .into()
        };
        let held = unprobed_folds(&memory, &root, &ids("1"), &format);
        let moved = unprobed_folds(&memory, &root, &ids("2"), &format);
        assert_eq!(held["app"], moved["app"], "a package not depending on it");
        assert_ne!(held["user"], moved["user"], "a package depending on it");
        assert_ne!(
            held[EVERY_UNPROBED], moved[EVERY_UNPROBED],
            "every unprobed"
        );
    }

    /// Fails by: a stale input state's journal kept (the store grows a run per
    /// head), or the live one removed (every pass lost).
    #[test]
    fn only_the_live_input_states_journal_is_kept() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let state = cache.scratch("test-run-prune");
        for name in ["live", "stale"] {
            cache.files().create_dir_all_at(state.join(name)).unwrap();
        }
        cache
            .files()
            .write_at(state.join("nextest.toml"), "")
            .unwrap();
        prune_others(cache.files(), &state, &state.join("live")).unwrap();
        assert!(cache.files().is_dir(&state.join("live")));
        assert!(!cache.files().exists(&state.join("stale")));
        assert!(
            cache.files().is_file(&state.join("nextest.toml")),
            "a file is not a journal"
        );
    }

    /// Fails by: the committed nextest row's declared environment replaced by
    /// nothing, so a journaled case is keyed on no variable at all.
    ///
    /// OVER THE TREE (CLOUD-2904): it reads this checkout's whole committed
    /// `batten.toml`, 31 ms on the release build, so it runs in the
    /// `tree-gates` step, never in the trophy.
    #[test]
    #[ignore = "over the tree: run by the tree-gates step"]
    fn this_checkouts_journal_env_is_its_nextest_rows_declaration_over_the_tree() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let declared = journal_env(&crate::run_cache::ParseCache::off(), &root);
        assert_ne!(declared, DeclaredEnv::default());
        assert!(!declared.env.is_empty(), "{declared:?}");
    }

    /// Fails by: `lap_live` answering `false` under a held land singleton, so
    /// a run during a lap seeds beside it; or `lap_ended` answering `None`
    /// for an owed seed, so the seed a lap deferred is never started
    /// (CLOUD-2789). The singleton stays held throughout, so the owed seed is
    /// deferred again rather than spawned from the test binary.
    #[test]
    fn a_held_lap_owes_the_seed_and_its_end_answers_for_it() {
        let scratch = crate::scratch::scratch("resume-lap-live");
        crate::testing::contain_state(&scratch.join("state"));
        let root = scratch.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        crate::gitwrite::init_on_main(&root).unwrap();
        let git_dir =
            crate::git::git_dir(&batten_ambient::host::HostEnv::default(), &root).unwrap();
        assert!(
            !lap_live(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root
            ),
            "anti-vacuity: no lap holds the singleton"
        );
        assert_eq!(
            lap_ended(&crate::run_cache::ParseCache::off(), &root),
            None,
            "nothing was owed"
        );
        let pid = std::process::id().to_string();
        assert_eq!(
            batten_base::task::singleton_acquire(
                &batten_fsio::disk::Disk,
                &batten_ambient::clock::Clock::default(),
                &git_dir,
                LAND_TASK,
                &pid,
                std::time::Duration::ZERO
            ),
            batten_base::task::Claim::Taken
        );
        assert!(
            lap_live(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root
            ),
            "a held land singleton is a live lap"
        );
        let owed = crate::state::repo_state_dir(&root)
            .unwrap()
            .join("test-run")
            .join(SEED_PENDING);
        assert!(owed.is_file(), "a live lap leaves the seed owed");
        let ended = lap_ended(&crate::run_cache::ParseCache::off(), &root);
        assert!(
            matches!(ended, Some(Seeded::NotOnCi | Seeded::Deferred)),
            "{ended:?}"
        );
        batten_base::task::singleton_release(&batten_fsio::disk::Disk, &git_dir, LAND_TASK);
    }

    /// A JOURNALED STEP'S RUN STATE LIVES UNDER THE RUN'S STATE ROOT (26 Dec,
    /// ring MR1, CLOUD-2904): the data home is the one the run's own
    /// environment states, never the process's.
    ///
    /// Fails by: `run_root` reading the state root, or the checkout, from the
    /// process slot instead of the environment it is handed — the step's run
    /// state then lands under the process's data home.
    #[test]
    fn a_steps_run_state_is_placed_under_the_runs_state_root() {
        let root = crate::scratch::scratch("resume-run-state-root");
        crate::gitwrite::init_on_main(&root).unwrap_or_else(|err| panic!("{err}"));
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let state = step_state(&run, &root, "test").unwrap_or_else(|err| panic!("{err}"));
        assert!(
            state.starts_with("/run/data"),
            "the step's run state is under the run's data home: {}",
            state.display()
        );
    }

    /// A PASSING RUN'S SEED IS OWED TO THE LAP, AND NONE ON CI (CLOUD-2842):
    /// a run that passed a case its selection did not hold owes a seed; with
    /// a lap holding the land singleton it waits, owed, and none starts; on CI
    /// none is owed at all.
    ///
    /// IN PROCESS (CLOUD-2904): the two cases ran a journaled step over a toy
    /// crate, ~1 s each; the decision is [`seed_with`] over the step's notes.
    ///
    /// Fails by: a seed started beside a live lap, none left owed, or one owed
    /// or started on CI.
    #[test]
    fn a_passing_runs_seed_waits_for_the_lap_and_none_runs_on_ci() {
        let scratch = crate::fixture_root::fixture_root("resume-seed-gated");
        crate::testing::contain_state(&scratch.join("state"));
        let root = scratch.join("repo");
        // A `.git` HOLDING `HEAD` IS WHAT EVERY READ HERE TAKES
        // (`git_dir_off_files`): no repository is opened, so none is made.
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let git_dir =
            crate::git::git_dir(&batten_ambient::host::HostEnv::default(), &root).unwrap();
        let state = steps_state(
            &run_root(&batten_ambient::host::HostEnv::default(), &root).unwrap(),
            "suite",
        );
        std::fs::create_dir_all(state.join(RAN)).unwrap();
        std::fs::write(
            state
                .join(RAN)
                .join(expect_name("tests::uses_alpha", "fix")),
            "tree\n--exact\x1ftests::uses_alpha",
        )
        .unwrap();
        let owed = crate::state::repo_state_dir(&root)
            .unwrap()
            .join("test-run")
            .join(SEED_PENDING);
        let none = |_: &str| None;
        assert_eq!(
            seed_with(&crate::run_cache::ParseCache::off(), &root, |name: &str| {
                (name == "CI").then(|| "1".into())
            }),
            Seeded::NotOnCi
        );
        assert!(!owed.exists(), "no seed is owed on CI");
        let pid = std::process::id().to_string();
        assert_eq!(
            batten_base::task::singleton_acquire(
                &batten_fsio::disk::Disk,
                &batten_ambient::clock::Clock::default(),
                &git_dir,
                LAND_TASK,
                &pid,
                std::time::Duration::ZERO
            ),
            batten_base::task::Claim::Taken
        );
        assert_eq!(
            seed_with(&crate::run_cache::ParseCache::off(), &root, none),
            Seeded::Deferred
        );
        assert!(owed.is_file(), "the seed is owed to the lap's end");
        assert!(
            batten_base::task::singleton_holder(&batten_fsio::disk::Disk, &git_dir, SEED_TASK)
                .is_none(),
            "no seed runs beside a lap"
        );
        batten_base::task::singleton_release(&batten_fsio::disk::Disk, &git_dir, LAND_TASK);
    }

    /// A JOURNALED CASE NEVER SEES ITS SUPERVISOR'S COUNTERS (#1276, 10 Dec):
    /// the command a journaled step runs a case with removes the inherited
    /// `BATTEN_TASK_PID` and `BATTEN_STEP`, and leaves the rest.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a journaled step over a toy crate
    /// whose case recorded what it saw, 1.3 s; the built command is the
    /// decision.
    ///
    /// Fails by: a case started with either variable, so whatever it runs
    /// counts toward the lap, or a variable it did not inherit touched.
    #[test]
    fn a_cases_command_drops_its_supervisors_counters() {
        let inherited = [crate::step::TASK_PID, crate::lap_counts::STEP, "PATH"]
            .map(String::from)
            .to_vec();
        let plan = case_plan(inherited);
        assert_eq!(
            plan.removed,
            [crate::step::TASK_PID, crate::lap_counts::STEP],
            "the counters removed, `PATH` kept"
        );
        assert!(plan.set.is_empty(), "nothing set");
    }

    /// An ELF object of `text` as its code, `debug` as its debug info and
    /// `id` as its build id.
    fn elf_of(text: &[u8], debug: &[u8], id: &[u8]) -> Vec<u8> {
        use object::write::{Object, StandardSection};
        use object::{Architecture, BinaryFormat, Endianness, SectionKind};
        let mut built = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let code = built.section_id(StandardSection::Text);
        built.append_section_data(code, text, 1);
        let info = built.add_section(Vec::new(), b".debug_info".to_vec(), SectionKind::Debug);
        built.append_section_data(info, debug, 1);
        let note = built.add_section(
            Vec::new(),
            b".note.gnu.build-id".to_vec(),
            SectionKind::Note,
        );
        built.append_section_data(note, id, 1);
        built.write().unwrap()
    }

    /// AN EDIT THAT REACHES NO CODE KEEPS THE DIGEST (CLOUD-2784): a comment
    /// moves a binary's debug info and build id, never its loaded sections.
    ///
    /// IN PROCESS (CLOUD-2904): the case built a toy crate, edited a comment
    /// and built it again, 2.2 s; the digest over the two objects is the
    /// decision.
    ///
    /// Fails by: debug info or the build id read into the digest, so a
    /// comment reruns every case; or the code left out, so an edit to it
    /// keeps a stale pass; or a file that is not ELF digested as one.
    #[test]
    fn only_the_loaded_sections_move_the_digest() {
        let held = crate::artifact::loaded_digest(&elf_of(b"code", b"debug one", b"id-1"));
        assert_eq!(
            held,
            crate::artifact::loaded_digest(&elf_of(b"code", b"debug two", b"id-2")),
            "a comment's rebuild"
        );
        assert_ne!(
            held,
            crate::artifact::loaded_digest(&elf_of(b"other code", b"debug one", b"id-1")),
            "a code edit"
        );
        assert_ne!(
            crate::artifact::loaded_digest(b"not elf"),
            crate::artifact::loaded_digest(b"not elf either"),
            "a file that is not ELF is digested whole"
        );
    }

    /// CI CONFIRMS INDEPENDENTLY, AND THE BYPASS IS NOT CI (CLOUD-2850):
    /// under `CI` no journal answers a step, so every case runs every time;
    /// the receipt bypass switches off the receipt alone and keeps it.
    ///
    /// IN PROCESS (CLOUD-2904): two cases ran a journaled step twice over a
    /// toy crate, ~1.2 s each; the gate is the decision.
    ///
    /// Fails by: a journal set up under `CI`, so a passed case is answered
    /// from it there; or the bypass read as CI, so a fixture's passed case
    /// runs again; or an empty `CI` read as a runner.
    #[test]
    fn under_ci_no_journal_answers_and_the_bypass_is_not_ci() {
        let from = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(set, _)| *set == name)
                    .map(|(_, value)| std::ffi::OsString::from(value))
            }
        };
        assert!(crate::step::under_ci_in(from(&[("CI", "true")])));
        assert!(
            !crate::step::under_ci_in(from(&[("CI", "")])),
            "an empty CI is none"
        );
        assert!(
            !crate::step::under_ci_in(from(&[(crate::step::BYPASS, "1")])),
            "the bypass keeps the journal"
        );
        let mut said = Vec::new();
        let command = [String::from("cargo")];
        assert!(
            crate::step::journal_for(
                &crate::run_cache::ParseCache::off()
                    .with_host_env(batten_ambient::host::HostEnv::default().set("CI", "true")),
                std::path::Path::new("."),
                "suite",
                &command,
                None,
                &mut said
            )
            .is_none()
        );
        assert_eq!(
            String::from_utf8(said).unwrap(),
            "batten note journal unavailable for suite: CI is set\n"
        );
    }

    /// THE CENSUS DUMP HOLDS EACH RECORD'S LINE, RUN AFTER RUN (#1276,
    /// 10 Dec): each census appends its lines, whole, to the file
    /// [`CENSUS_DUMP`] names, so a drop names its component after the fact.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a journaled step over a toy crate
    /// with the dump asked for, 1.2 s; which part moved is the census's own
    /// ([`super::judge_sealed`], the `step_journal` `key_*` cases).
    ///
    /// Fails by: a dump that replaces the last run's lines, or that drops or
    /// glues a line.
    #[test]
    fn the_census_dump_appends_each_runs_lines() {
        let dump = crate::fixture_root::fixture_root("resume-census-dump").join("census.tsv");
        let lines = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        append_dump(
            &batten_fsio::disk::Disk,
            &dump,
            &lines(&["moved\tread\ttests::b\tfix", "held\t-\ttests::a\tfix"]),
        );
        append_dump(
            &batten_fsio::disk::Disk,
            &dump,
            &lines(&["held\t-\ttests::c\tfix"]),
        );
        let expected =
            "moved\tread\ttests::b\tfix\nheld\t-\ttests::a\tfix\nheld\t-\ttests::c\tfix\n";
        let held = std::fs::File::open(&dump).unwrap();
        assert_eq!(
            held.metadata().unwrap().len(),
            expected.len() as u64,
            "each row ends its line"
        );
        assert_eq!(
            std::io::BufRead::lines(std::io::BufReader::new(held))
                .map(|line| line.unwrap() + "\n")
                .collect::<String>(),
            expected
        );
    }

    /// A FAILURE OFF THE CHANGE IS A FLAKY SUSPECT (CLOUD-2253): a failed case
    /// whose reach still holds on this tree ran nothing that moved; one whose
    /// reach moved is the change's to answer for.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a failing journaled step over a
    /// toy crate, edited a function and ran it again, 1.9 s; which cases are
    /// held is [`held_cases`]' (the `step_journal` `key_*` cases), and the label
    /// is this.
    ///
    /// Fails by: a held failure unlabelled, a moved one labelled (a real
    /// regression dismissed as flaky), or the count of failures wrong.
    #[test]
    fn a_failure_off_the_change_is_a_flaky_suspect() {
        let report = concat!(
            "<testsuites><testsuite name=\"fix\">",
            "<testcase name=\"tests::uses_alpha\" classname=\"fix\"><failure/></testcase>",
            "<testcase name=\"tests::uses_beta\" classname=\"fix\"/>",
            "</testsuite></testsuites>",
        );
        let alpha = (String::from("tests::uses_alpha"), String::from("fix"));
        let held: HeldCases = [(alpha.clone(), String::from("alpha-dep"))].into();
        assert_eq!(
            flaky_suspects_in(report, &held),
            Some((vec![alpha], 1)),
            "held: nothing it ran moved"
        );
        assert_eq!(
            flaky_suspects_in(report, &HeldCases::default()),
            Some((Vec::new(), 1)),
            "moved: the change's to answer for"
        );
    }

    /// A RED REPLAYS AS RED AT THE SAME BINARY (operator ruling, 8 Dec): a
    /// case whose binary and argv failed before answers that code without
    /// running.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a failing journaled step twice
    /// over a toy crate, 1.9 s. The binary here is not executable, so a
    /// wrapper that ran it would fail otherwise.
    ///
    /// Fails by: the case run again where the same binary failed it, or the
    /// replay answered green.
    #[test]
    fn a_red_replays_red_at_the_same_binary() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let stores = batten_facts::unit_store::InMemory::over(memory.clone());
        let base = memory.scratch("test-run-red-replay");
        let journal = base.join(BIN).join("journal");
        memory.create_dir_all_at(&journal).unwrap();
        let bin = base.join("fix-0123456789abcdef");
        memory.write_at(&bin, "one build").unwrap();
        let program = bin.to_string_lossy().into_owned();
        let test = [program.as_str(), "--exact", "tests::a"].map(String::from);
        let digest = crate::artifact::artifact_digest(&*memory, &bin).unwrap();
        let target =
            case_target(&program, &std::env::current_dir().unwrap(), Some(&digest)).unwrap();
        let marker = journal.join(case_key(Key::Target(&target), &test));
        memory.write_at(red_marker(&marker), "101\n1000").unwrap();
        let mut args = vec![journal.to_string_lossy().into_owned()];
        args.extend(test.iter().cloned());
        assert_eq!(
            case(&*memory, &stores, &args).unwrap(),
            101,
            "replayed red, not run"
        );
    }

    /// A FAILING SUITE NAMES ITS CASES AND A FOCUSED COMMAND, AND SAYS IT
    /// AGAIN FROM ITS RECEIPT: one pointer line naming exactly the failing
    /// cases and the step's own argv filtered to them, kept in the failure
    /// receipt and said again when the failure is answered from it.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a failing journaled step twice
    /// over a toy crate and the focused command once, 1.4 s. That the filter
    /// selects the case alone is nextest's filterset (`binary_id`, `test(=)`).
    ///
    /// Fails by: the line naming a passing case or none, a filter past the
    /// argv's `--` or not exact, or a receipt-answered failure losing it.
    #[test]
    fn a_failing_suite_names_its_cases_and_a_focused_command() {
        let failed = [(String::from("tests::uses_alpha"), String::from("fix"))];
        let command = ["cargo", "nextest", "run", "--", "--nocapture"].map(String::from);
        let line = crate::step::cases_said(&failed, &command).unwrap();
        assert_eq!(
            line,
            "failed 1 case(s): fix tests::uses_alpha; confirm a fix with: \
             cargo nextest run -E '(binary_id(fix) & test(=tests::uses_alpha))'"
        );
        assert_eq!(
            crate::step::cases_said(&[], &command),
            None,
            "no case, no line"
        );
        let failure = crate::step::Failure {
            code: 100,
            log: None,
            cases: Some(line.clone()),
        };
        let (read, _) = crate::step::failure_of(
            &crate::step::failure_body("1ms key", &failure, false),
            "key",
        )
        .unwrap();
        let mut said = Vec::new();
        crate::step::say_failure("suite", &read, &mut said);
        assert!(
            String::from_utf8(said)
                .unwrap()
                .lines()
                .any(|said| said == format!("step run: suite {line}")),
            "answered from its receipt, the line again"
        );
    }

    /// EACH PASSED CASE RUNS ONCE PER BINARY, AND A RED REPLAYS (CLOUD-2850,
    /// operator ruling 8 Dec): the wrapper runs a case its journal holds no
    /// answer for, keeps a pass or its own red under the binary's target, and
    /// answers either again without running.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a journaled step three times over
    /// a toy crate, 2.0 s. Here each case runs through a counter ([`case_with`]);
    /// that a moved non-Rust input moves the journal is [`run_key`]'s
    /// (`a_rust_edit_moves_the_run_key_and_nothing_else_of_the_tree_does`).
    ///
    /// Fails by: a passed case run again (the journal unread or unwritten), a
    /// red run again or answered green, or a failure kept as a pass.
    #[test]
    fn each_passed_case_runs_once_and_a_red_replays() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let stores = batten_facts::unit_store::InMemory::over(memory.clone());
        let base = memory.scratch("test-run-once");
        let journal = base.join(BIN).join("journal");
        memory.create_dir_all_at(&journal).unwrap();
        let ran = std::cell::Cell::new(0);
        // EACH CASE "RUNS" THROUGH A COUNTER: the binary's name says its exit.
        let counted = |program: &str, _: &[String]| {
            ran.set(ran.get() + 1);
            Ok((u8::from(program.ends_with("fail-00")), true))
        };
        let run = |name: &str| {
            let bin = base.join(name);
            memory.write_at(&bin, name).unwrap();
            let mut args = vec![journal.to_string_lossy().into_owned()];
            args.extend([bin.to_string_lossy().as_ref(), "--exact", "tests::a"].map(String::from));
            (
                case_with(
                    &*memory,
                    &stores,
                    &std::env::current_dir().unwrap(),
                    &args,
                    &counted,
                )
                .unwrap(),
                ran.get(),
            )
        };
        assert_eq!(run("pass-00"), (0, 1), "a first run runs it");
        assert_eq!(run("pass-00"), (0, 1), "a pass runs once");
        assert_eq!(run("fail-00"), (1, 2), "a failure runs");
        assert_eq!(run("fail-00"), (1, 2), "and replays its red");
    }

    /// A SUITE ROW'S `env` PREFIX IS KEPT, NEVER A REASON NOT TO ARCHIVE
    /// (CLOUD-2904): both real suite rows begin `env NAME=value …`. Every
    /// nextest run archives, sharded or not (`archive_suite` reads no shard),
    /// and runs over the archive: what
    /// `step_journal::an_unsharded_run_runs_the_archived_binaries` asserted by
    /// running one over a toy crate, 1.3 s.
    ///
    /// Fails by: a nextest row not archived, its run not over the archive, or
    /// a run that is not nextest archived.
    #[test]
    fn an_env_prefixed_nextest_row_archives_and_runs_over_its_archive() {
        let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        let command =
            words("env INSTA_UPDATE=no NEXTEST_PROFILE=narrow cargo nextest run -p x --test it");
        let archive = std::path::Path::new("/s/suite.tar.zst");
        assert_eq!(
            crate::step::archive_argv(&command, archive),
            Some(words(
                "env INSTA_UPDATE=no NEXTEST_PROFILE=narrow cargo nextest archive \
                 --archive-file /s/suite.tar.zst -p x --test it"
            ))
        );
        assert_eq!(
            crate::step::archive_run_argv(&command, archive, None),
            words(
                "env INSTA_UPDATE=no NEXTEST_PROFILE=narrow cargo nextest run \
                 --archive-file /s/suite.tar.zst"
            )
        );
        assert_eq!(
            crate::step::archive_argv(&words("env A=1 cargo test --workspace"), archive),
            None,
            "only a nextest run archives"
        );
    }

    #[test]
    fn only_a_stage_of_the_lap_seeds_inline() {
        assert!(
            seeds_inline(Some("42"), Some("42")),
            "the stage of the lap holding this store seeds in its own time"
        );
        assert!(
            !seeds_inline(Some("42"), Some("7")),
            "a case under a lap, seeding a store another holds, does not"
        );
        assert!(
            !seeds_inline(Some("42"), None),
            "a case under a lap, seeding a store no land holds, does not"
        );
        assert!(
            !seeds_inline(None, Some("42")),
            "outside any lap it does not"
        );
        assert!(!seeds_inline(None, None), "nor with no lap at all");
    }
}
