//! The paired latency measurement, and the predicate that decides whether to
//! take it (CLOUD-172, CLOUD-697, CLOUD-875).
//!
//! # Why both arms in one run
//!
//! The pair is DECIDED on instruction counts and REPORTS wall time (CLOUD-2975).
//! Each arm is counted with the host's cachegrind (`valgrind` on PATH,
//! installed from the distribution, as CI installs `strace`): measured on one
//! shared container, a path's wall p50 ratio moved from 1.107x to 1.426x between
//! two runs of the same code, while its instruction count spread under 0.001%.
//! A shared runner's absolute wall clock is exactly the number CLOUD-172 warns
//! "both hides real regressions and invents fake ones", and pairing alone did
//! not divide that out. Both arms are still built and measured in one run on one
//! host, so a base counted elsewhere can never stand in for this one.
//!
//! # The skip is a correctness argument, not an economy
//!
//! `verify` is the inner loop of every landing lap, and `mem:workflow/agent-fanout`
//! measures that shortening `verify` buys more parallelism than adding sessions —
//! two release builds per lap would be a throughput tax on the whole fleet. But
//! the reason it is safe to skip is not the cost: **a commit that cannot change
//! what gets INVOKED cannot have made the invocation slower.**
//!
//! So the predicate is only as sound as its reading of "what gets invoked", and
//! that reading has been wrong twice, the same way both times.
//!
//! - **CLOUD-697.** `wired` joined the pair and the skip still described the
//!   binary alone, so a commit touching only the launcher changed the measured
//!   cost and skipped the gate it needed.
//! - **CLOUD-875, this module's own reason.** Four arms (`noop`, `check`, `hook`,
//!   `passthrough`) run in a pinned one-rule fixture, so crate source and the
//!   manifests bound them. **`wired` does not** — it adjudicates against the
//!   repository's own committed config, which is the whole of its distinction
//!   from `hook`. That config was not in the set, and neither was any path a
//!   `policy` row registers. Measured on the branch that landed CLOUD-843's first
//!   migration: toggling one row moved `wired` from 5.8 ms to 9.3 ms, and
//!   `perf-gate` refused it at 1.462x against a 1.30x threshold — but only
//!   because that branch happened to carry an unrelated test-fixture edit. Strip
//!   that one incidental file and a 60% regression on the mediated call ships
//!   with the gate reporting "nothing measured". Wave 1 lands ~80 changes whose
//!   terminal shape is exactly a config row plus a module and no crate source.
//!
//! Both fixes have the same form, and it is the one this module exists to make
//! cheap: **the set is DERIVED, never restated.** A registered module's path is a
//! fact the config already holds, so the predicate asks the config. A shell skip
//! could not, which is why the predicate is here.
//!
//! # Why this is Rust rather than a task
//!
//! Its predecessor was `mise-tasks/perf-pair.sh`, retired under CLOUD-1059:
//! that campaign refuses maintaining an authored shell rule in place, and its one
//! route is to port the predicate and delete the file. The measurement moved with
//! it rather than staying behind in a task-manifest body, because bash relocated
//! into the manifest is the same bash under a filename the rule does not watch.
//!
//! # The effect class, and the contract the caller still reads
//!
//! `Cost::Effect` on `Surface::VerifyOnly`: it builds two release binaries,
//! materialises a detached worktree and spawns a benchmark runner, and none of
//! that may EVER be reachable from the mediated call. The skip predicate itself
//! is pure and is exposed separately, so the decision stays exercisable without a
//! build — the same split `perf`/`perf-assert` keeps, and what lets CLOUD-875's
//! cases be asserted at all.
//!
//! `mise-tasks/perf-gate.sh` composes this with `perf-compare` and is itself
//! frozen, so its reading is a contract rather than a convention: **a skip prints
//! one human line, no `arm=` record, and exits 0**; a could-not-look exits
//! non-zero and explains itself on stderr. `perf-gate` distinguishes the two by
//! looking for `^arm=`, never by a second exit code.

use crate::capture::Streamed as _;
use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use crate::hook::HarnessExt as _;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::config_model::{Event, Harness};
use crate::error::UsageError;
use crate::fsio::stream::same_bytes;
use crate::hook::WiringFile;

/// The base a comparison is taken against, and the run counts.
///
/// Environment rather than flags, because the caller that sets them is CI and
/// the spelling it already exports is `BENCH_*`. A second spelling here would be
/// a second authority over what the workflow says.
const BASE_REF_VAR: &str = crate::exec::LAP_BASE;
const RUNS_VAR: &str = "BENCH_RUNS";
const WARMUP_VAR: &str = "BENCH_WARMUP";
const OUT_DIR_VAR: &str = "BENCH_OUT_DIR";

/// The sample size, **measured against this comparison's own null** (CLOUD-1803).
///
/// [`REGRESSION_RATIO`] records the 2026-08-11 null — 100 runs after 10 warmups,
/// the identical binary as both arms, spreading 0.966 to 1.102 — and closes with
/// "Re-measure with `perf pair --null`". Re-measured 2026-09-12 on a busier
/// container at those same 100/10 defaults, that spread is **0.45 to 1.88**:
///
/// | path | ratio, identical binaries |
/// | -- | -- |
/// | `check` | **1.88** |
/// | `noop` | **0.45** |
/// | `posttool` | 1.12 |
/// | `passthrough` | 1.08 |
/// | `wired` | 1.05 |
/// | `hook` | 1.00 |
///
/// A control at 1.88 is refused by a 1.30 threshold, so the gate was deciding
/// about the machine. Measured again at **300 runs after 30 warmups**, same
/// container, same binary: 0.95 to 1.145 — back inside the band the original
/// experiment produced, and clear of the threshold.
///
/// **So the constant moved and the threshold did not.** The differencing premise
/// in this module's header — both arms on one machine within seconds, so the
/// noise divides out — holds for a machine under steady load and fails when a
/// preemption burst lands inside one arm's window and not the other's. A larger
/// sample is what makes a burst a smaller fraction of each window; it is the
/// remedy that adds no machinery, and interleaving the arms, re-measuring on a
/// failure, and self-calibrating the threshold per run were each considered and
/// are each a way of working around a sample that simply needs to be bigger.
///
/// Raising [`REGRESSION_RATIO`] instead was rejected outright: it would have to
/// clear 1.88, which is above the 1.462 real regression CLOUD-875 measured and
/// caught, trading a false positive for a false negative.
///
/// The cost is three times the runs, paid only by a commit that touches crate
/// source, a manifest or the lockfile — [`Decision`] skips clean otherwise.
const DEFAULT_RUNS: &str = "300";
/// Warmups, moved with [`DEFAULT_RUNS`] and measured in the same pair of nulls.
const DEFAULT_WARMUP: &str = "30";
const DEFAULT_OUT_DIR: &str = "target/perf";

/// What a diff has to touch for the measurement to be worth taking.
///
/// The BINARY's inputs are a property of the crate and belong to the core: crate
/// source, either manifest layer, and the lockfile that pins what they build
/// against. A path outside that set cannot change a byte of the artifact.
const BINARY_PREFIXES: &[&str] = &["crates/"];
const BINARY_PATHS: &[&str] = &["Cargo.toml", "Cargo.lock"];

/// The decision, and what it was decided over.
///
/// It carries the consulted set rather than only the verdict, because the skip
/// message has to be able to name it. The predecessor's line claimed "neither the
/// binary nor its wiring changed" while having consulted neither the config nor
/// the modules — a sentence wider than its evidence, which is how the next
/// surface added outside the set stays silent instead of visible (CLOUD-875 §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// Whether the pair should be measured.
    pub measure: bool,
    /// Every path or path prefix the predicate consulted, sorted.
    pub consulted: Vec<String>,
    /// The consulted entries this diff touched, sorted. Empty exactly when
    /// `measure` is false.
    pub touched: Vec<String>,
}

impl Selection {
    /// The skip line, naming the set it consulted.
    ///
    /// Pointer-only (non-negotiable rule 4): the entries are path prefixes the
    /// predicate holds, never a line of anybody's diff.
    #[must_use]
    pub fn skip_message(&self, base: &str, head: &str) -> String {
        format!(
            "perf-pair: nothing between {} and {} touched the {} path(s) that can change what gets invoked ({}). Nothing measured.",
            short(base),
            short(head),
            self.consulted.len(),
            self.consulted.join(", ")
        )
    }
}

fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

/// Decide whether a diff can have changed what gets invoked.
///
/// Pure over its inputs — no spawn, no clock, no build — which is what keeps the
/// decision exercisable without paying for the measurement it gates.
#[must_use]
pub fn select(changed: &BTreeSet<String>, wiring: &[String], registered: &[String]) -> Selection {
    let mut consulted: BTreeSet<String> = BTreeSet::new();
    for prefix in BINARY_PREFIXES {
        consulted.insert((*prefix).to_owned());
    }
    for path in BINARY_PATHS {
        consulted.insert((*path).to_owned());
    }
    for path in wiring.iter().chain(registered) {
        consulted.insert(path.trim_end_matches('/').to_owned());
    }

    // A consulted entry matches a changed path when it IS that path or is a
    // directory prefix of it. Prefix rather than equality because both halves
    // need it — `crates/` is a tree, and a `bundle` root is a directory whose
    // contents are what the module is compiled from.
    let touched: Vec<String> = consulted
        .iter()
        .filter(|entry| changed.iter().any(|path| matches(entry, path)))
        .cloned()
        .collect();

    Selection {
        measure: !touched.is_empty(),
        consulted: consulted.into_iter().collect(),
        touched,
    }
}

/// Whether a consulted entry covers a changed path.
fn matches(entry: &str, path: &str) -> bool {
    if path == entry {
        return true;
    }
    // The separator is what keeps `crates` from matching `crates-vendored/x`: a
    // prefix test without it widens the predicate silently, which is the failure
    // mode this whole module is about.
    let prefix = if entry.ends_with('/') {
        entry.to_owned()
    } else {
        format!("{entry}/")
    };
    path.starts_with(&prefix)
}

/// Every path the loaded config registers as policy — CLOUD-875's derived half.
///
/// Both spellings CLOUD-833 admits: a row's `module`, and a row's `bundle` root.
/// A bundle is returned as its ROOT rather than as its contents, because
/// [`matches`] treats an entry as a directory prefix — so a file added under it
/// tomorrow is covered by the entry written today, which is what deriving buys
/// over listing.
///
/// A `preset` row registers nothing here, on purpose: a vendored preset is
/// compiled into the binary, so a change to one is already a change to `crates/`.
/// Including it would be a second, weaker spelling of a path already covered.
#[must_use]
pub fn registered_paths(rules: &[crate::config_model::Rule]) -> Vec<String> {
    let mut paths: BTreeSet<String> = BTreeSet::new();
    for rule in rules {
        if let Some(module) = rule.module.as_ref() {
            paths.insert(module.clone());
        }
        if let Some(bundle) = rule.bundle.as_ref() {
            paths.insert(bundle.trim_end_matches('/').to_owned());
        }
    }
    paths.into_iter().collect()
}

/// The paths whose change alters what the WIRED arm invokes.
///
/// A harness fact, not a consumer one, which is why it can be read from the core
/// at all: [`Harness::wiring`] already carries each host's settings file, for the
/// reason `TranscriptConfig` states one layer over — *which* file a host writes
/// is a property of the harness, never of any one repository, so non-negotiable
/// rule 1 holds. Deriving it here rather than spelling a path is also what makes
/// the set correct for a repository wired to a different host.
#[must_use]
pub fn wiring_paths() -> Vec<String> {
    let mut paths: BTreeSet<String> = BTreeSet::new();
    for harness in Harness::ALL {
        let Some(wiring) = harness.wiring() else {
            continue;
        };
        match wiring.file {
            WiringFile::Key { path, .. } | WiringFile::Whole(path) => {
                paths.insert(path.to_owned());
                // The directory beside the settings file: a host that routes
                // through a launcher script keeps it there, and CLOUD-697 is the
                // measured instance of a commit touching only that and skipping
                // the gate it needed.
                if let Some((dir, _)) = path.rsplit_once('/') {
                    paths.insert(dir.to_owned());
                }
            }
        }
    }
    paths.into_iter().collect()
}

// ---------------------------------------------------------------------------
// The measurement.
// ---------------------------------------------------------------------------

/// One arm of the plan: its id, the envelope it is handed, and the two commands.
///
/// Named rather than left as a tuple because the shape is read at both ends —
/// the plan below and the loop that runs it — and a four-element tuple is where
/// an argument order silently swaps.
type Arm = (&'static str, Option<PathBuf>, Vec<String>, Vec<String>);

/// One arm's measured record for one path.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub arm: &'static str,
    pub path: String,
    pub p50: f64,
    pub p95: f64,
    pub mean: f64,
    pub runs: usize,
    /// Cachegrind's instruction count for this arm (CLOUD-2975), the number a
    /// pair is decided on. `None` where nothing was counted — a single-arm
    /// measurement, the sweep, or a pair arm whose counted run did not exit 0.
    pub ir: Option<u64>,
}

impl std::fmt::Display for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Same units, same rounding and same field order as `perf`, plus the
        // `arm=` field that makes a record half of a pair.
        //
        // STILL A CONTRACT, AND ITS READER IS NO LONGER FROZEN (CLOUD-1163 unit
        // 10). This used to be read by two shell programs — `perf-compare` parsed
        // the fields and `perf-gate` grepped `^arm=` — and both are retired onto
        // `compare` and `gate` below. The shape is kept because `perf compare`
        // still takes records on STDIN, which is what lets every verdict be
        // exercised without a build; what is gone is the second implementation of
        // the reader that could disagree with this writer.
        write!(
            f,
            "arm={} path={} p50={} p95={} mean={} runs={}",
            self.arm,
            self.path,
            round2(self.p50),
            round2(self.p95),
            round2(self.mean),
            self.runs
        )?;
        // After `runs=`, and only where there is a count: a record with no
        // `ir=` key reads back as uncounted (CLOUD-2975).
        if let Some(ir) = self.ir {
            write!(f, " ir={ir}")?;
        }
        Ok(())
    }
}

impl Record {
    /// The record line WITHOUT the `arm=` field, which is `perf`'s own shape.
    ///
    /// **The reader is `record tool perf-p95 --pick path=p95`, and it is a contract.** An
    /// absolute measurement has one arm, so an `arm=` field on it would name a
    /// distinction that does not exist — and `perf-assert` budgets by `path`.
    /// Same units, same rounding and the same field order as the paired form, so
    /// a reader of either sees one convention.
    #[must_use]
    pub fn measurement(&self) -> String {
        format!(
            "path={} p50={} p95={} mean={} runs={}",
            self.path,
            round2(self.p50),
            round2(self.p95),
            round2(self.mean),
            self.runs
        )
    }
}

fn round2(ms: f64) -> f64 {
    (ms * 100.0).round() / 100.0
}

/// What the caller asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Measure HEAD against ITSELF: two copies of one binary, whose ratio is by
    /// construction 1.0 plus pure noise. That is how `perf-compare`'s threshold
    /// was derived, and the flag exists so the noise floor stays something anyone
    /// can re-measure rather than a number in a comment.
    pub null: bool,
}

/// What a run produced: records, or the reason there are none.
#[derive(Debug)]
pub enum Outcome {
    /// The pair was measured.
    Measured(Vec<Record>),
    /// The measurement was not worth taking, and this says what was consulted.
    /// **Exit 0**, and no `arm=` line — `perf-gate` reads exactly that.
    Skipped(String),
}

/// Run the paired measurement, or explain why it was not worth taking.
///
/// # Errors
///
/// Every failure here is a property of the CHECKOUT rather than a verdict about
/// the branch — an unresolvable base, a build that failed, a missing instrument,
/// a worktree that cannot be created — and each is an error rather than an empty
/// measurement. A gate that answers "regression" because its own setup broke is
/// worse than one that says it could not look.
pub fn pair(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    options: Options,
) -> Result<Outcome> {
    // ABSOLUTE FROM HERE DOWN, and it is a correctness requirement rather than
    // hygiene: every arm is invoked from the pinned fixture directory, so a
    // relative root makes each binary path resolve against the fixture and not
    // against the checkout. Measured on this port's first end-to-end run —
    // hyperfine answered "Failed to run command './target/release/batten
    // --help': No such file or directory", which the gate correctly reported as
    // a could-not-look rather than as a verdict.
    let repo = &cache
        .files()
        .canonicalize(repo)
        .with_context(|| format!("perf-pair: could not resolve {}", repo.display()))?;

    let head_sha = crate::git::head_commit(&cache.env(), repo)?;
    // `$BATTEN_LAP_BASE`, else the declared trunk — never `origin/main` by name
    // (CLOUD-2188). SET BUT EMPTY IS UNSET (CLOUD-2973): the task runner's
    // environment leaves it empty where no engine could compute the lap's base.
    // No trunk is could-not-look, which this gate already answers for every
    // setup failure rather than measuring against the wrong base.
    // SET ONLY, NEVER COMPUTED: `step::env_var` falls back to a lap base
    // computed from the process's working directory, which is not `repo`.
    let set = cache
        .published_var(BASE_REF_VAR)
        .or_else(|| cache.env().var(BASE_REF_VAR));
    let base_ref = match set {
        Some(named) if !named.trim().is_empty() => named,
        _ => trunk(cache, repo, "perf-pair")?.tracking,
    };

    let base_sha = if options.null {
        head_sha.clone()
    } else {
        base_commit(cache, repo, &base_ref)?
    };

    if !options.null {
        // A branch that has not committed anything yet IS its merge base, so
        // there is nothing to have regressed and the two arms would be the same
        // bytes. Its own answer rather than a case of the skip, because the diff
        // is empty for a different reason — nothing was authored, not "nothing
        // that matters".
        if base_sha == head_sha {
            return Ok(Outcome::Skipped(format!(
                "perf-pair: HEAD is its own merge base ({}) — no change to compare. Nothing measured.",
                short(&head_sha)
            )));
        }

        let changed = changed_between(cache, repo, &base_sha)?;
        let config = crate::config::load(cache, &repo.join("batten.toml"))
            .context("perf-pair: the committed config is what the wired arm adjudicates against, so a config that will not load is a could-not-look rather than a skip")?;
        let mut registered = registered_paths(config.rules());
        // The authority itself, beside the modules it registers. `wired`'s whole
        // distinction from `hook` is that it reads this file.
        registered.push(String::from("batten.toml"));
        let selection = select(&changed, &wiring_paths(), &registered);
        if !selection.measure {
            return Ok(Outcome::Skipped(
                selection.skip_message(&base_sha, &head_sha),
            ));
        }
    }

    measure(cache, cache.stores(), repo, options, &base_sha)
}

/// The base to build the comparison arm from, or a could-not-look naming the
/// remedy.
///
/// Through `gix` rather than a spawned `git`, and that is a REQUIREMENT rather
/// than a preference: `ancestry-decides-nothing` refuses a reachability verb in a
/// spawned argv, because that is the surface a merged-ness answer would hide in.
/// Selecting which commit to build is range selection, which `git::merge_base`
/// documents and which the library call keeps structural.
fn base_commit(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    base_ref: &str,
) -> Result<String> {
    let found = crate::git::merge_base(&cache.env(), repo, base_ref)?;
    found.ok_or_else(|| {
        anyhow::anyhow!(
            "perf-pair: no common history between HEAD and {base_ref} — fetch it first (`git fetch origin main`). No measurement."
        )
    })
}

/// What this branch changed against the base.
///
/// [`crate::git::base_delta`] rather than a spawned diff, and the difference is
/// not only which library runs it: the delta is taken against the WORKING TREE,
/// which is what `cargo build` is about to compile. The predecessor compared
/// `base..HEAD`, so an uncommitted change could move the measured cost while the
/// skip looked only at what was committed.
fn changed_between(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    base: &str,
) -> Result<BTreeSet<String>> {
    let delta = crate::git::base_delta(&cache.env(), repo, base, &[String::from("**")], false)?.ok_or_else(|| {
        anyhow::anyhow!(
            "perf-pair: could not diff the base against this tree, so the skip could not be decided. No measurement."
        )
    })?;
    Ok(delta
        .added
        .into_iter()
        .chain(delta.edited)
        .chain(delta.deleted)
        .collect())
}

/// The declared trunk, or the could-not-look naming why there is none.
fn trunk(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    verb: &str,
) -> Result<crate::worktree::Trunk> {
    crate::worktree::declared_trunk(cache, repo)?
        .ok_or_else(|| UsageError::raise(format!("{verb}: {}", crate::worktree::NO_TRUNK)))
}

fn env_or(cache: &crate::run_cache::ParseCache, var: &str, fallback: &str) -> String {
    cache.env().var(var).unwrap_or_else(|| fallback.to_owned())
}

/// Whether a program resolves on PATH.
fn which(cache: &crate::run_cache::ParseCache, program: &str) -> Option<PathBuf> {
    let path = cache.env().var("PATH").map(std::ffi::OsString::from)?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| cache.files().is_file(candidate))
}

/// The programs this module runs, CLOSED (CLOUD-1924): `run` took a free string,
/// so its reason — which named the builds and the benchmark — also covered a
/// `git init` it never mentioned. That one is in-process now, and what is left
/// is exactly what the reason says.
#[derive(Clone, Copy)]
enum Tool {
    /// A release build of one arm; there is no in-process compiler.
    Cargo,
    /// The benchmark runner, whose wall statistics are reported.
    Hyperfine,
    /// The instruction counter whose count a pair is decided on (CLOUD-2975):
    /// the host's `valgrind`, running cachegrind.
    Valgrind,
}

/// Run a program to completion in `dir`, returning its exit status.
///
/// `stdin` is the file the program reads, as hyperfine's `--input` is; `None`
/// inherits. The instruction counter's own output is discarded: the measured
/// binary's stdout would otherwise land in `perf pair`'s record stream.
fn run(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    tool: Tool,
    args: &[String],
    env: &[(String, String)],
    stdin: Option<&Path>,
) -> Result<std::process::ExitStatus> {
    let program = match tool {
        Tool::Cargo => "cargo",
        Tool::Hyperfine => "hyperfine",
        Tool::Valgrind => "valgrind",
    };
    let mut command = batten_ambient::process::declared_in(&cache.env(), program);
    command.args(args).current_dir(dir);
    for (key, value) in env {
        command.env(key, value);
    }
    if let Some(stdin) = stdin {
        let file = std::fs::File::open(stdin)
            .with_context(|| format!("perf: could not open {}", stdin.display()))?;
        command.stdin(file);
    }
    if matches!(tool, Tool::Valgrind) {
        command
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
    }
    command
        .status()
        .with_context(|| format!("perf: could not run {program}"))
}

/// The directory this module owns under the checkout, which is NOT the same
/// thing as [`out_dir`].
///
/// The distinction is the whole of CLOUD-1331, and it is a LIFETIME rather than a
/// layout preference. Everything under [`out_dir`] belongs to one run and is
/// deleted at the start of the next; the keyed base build below is a fact about a
/// COMMIT and outlives every run that reads it.
#[must_use]
pub fn perf_dir(cache: &crate::run_cache::ParseCache, repo: &Path) -> PathBuf {
    repo.join(env_or(cache, OUT_DIR_VAR, DEFAULT_OUT_DIR))
}

/// The base arm's target directory, NAMED FOR THE COMMIT IT IS A BUILD OF.
///
/// # Why it is keyed, and why it is not under [`out_dir`]
///
/// The base binary is a pure function of the merge-base SHA, the pinned
/// toolchain and `[profile.release]`, so rebuilding it per run buys nothing:
/// pull requests that share a merge base were each compiling the identical
/// binary from nothing — 13.5 minutes of the `perf` job's 13.7 (CLOUD-1331,
/// measured over runs 33586699312 and 33584118886). The key only pays while the
/// merge base holds still, and it does not hold for hours: measured 2026-09-26,
/// `main` moved several times an hour, so a miss is the common case and
/// [`seed_base_target_dir`] is what keeps a miss warm (CLOUD-1891).
///
/// It used to live at `out.join("base-target")`, and that placement made the
/// build **unreusable by construction** rather than merely unreused: [`out_dir`]
/// `remove_dir_all`s the whole `pair/` directory at the start of every run, so
/// anything a CI cache had restored there was deleted microseconds before the
/// base build ran. The bytes WERE in the cache on both measured runs — the
/// consumer's cargo cache carries the whole target directory, this module's
/// subtree included, and its post-job cleaner walked the pair tree. So the key
/// alone would not have been enough; moving out of the wipe is the other half.
///
/// **The SHA is in the path, and that IS the refusal.** A directory built from
/// another base does not answer to this name, so a stale arm cannot be measured
/// as this one — the discriminator is structural rather than a check somebody has
/// to remember to write. A consumer's CI carries the directory between runs under
/// a cache key naming the same SHA, so the two authorities over "which base" are
/// one string computed one way — and the merge base it keys on is
/// [`base_commit`]'s, never a forge's notion of a base branch tip, which is a
/// different commit and would key a directory this function never writes.
///
/// The separate target directory itself is unchanged and still carries the
/// reason `measure` gives for it — sharing the main one would have the two builds
/// evict each other's artifacts and race the target-dir lock under `verify`.
///
/// # The key is the crates' CONTENT, not the merge-base sha (CLOUD-1891)
///
/// `main` moves several times an hour and almost never touches only one thing,
/// but most moves leave `crates/`, `Cargo.toml` and `Cargo.lock` as they were at
/// the previous base. A sha key rebuilt the base arm on every one of those
/// moves; [`base_key`] names the three trees the binary is built FROM, so an
/// unchanged set is the same directory and costs no build at all. The
/// refusal the paragraph above describes is unchanged — the name is still a
/// fact about what the directory was built from, and a closer one.
#[must_use]
pub fn base_target_dir(perf_dir: &Path, key: &str) -> PathBuf {
    perf_dir.join(format!("base-{key}"))
}

/// The ONE target directory both arms of the pair compile in, one after the
/// other (CLOUD-1891): the dependency closure is built once and shared, and
/// only the `batten` crate differs between the arms.
#[must_use]
pub fn arms_target_dir(perf_dir: &Path) -> PathBuf {
    perf_dir.join("arms")
}

/// Copy the binary the last build into `shared` left to `dest`, before the next
/// build overwrites it. A build that exits 0 without one is could-not-look.
fn take_arm(
    files: &dyn crate::fsio::files::Files,
    shared: &Path,
    dest: &Path,
    what: &str,
) -> Result<()> {
    let built = shared.join(PAIR_PROFILE_DIR).join("batten");
    if !files.is_file(&built) {
        bail!(
            "perf-pair: the {what} build left no binary at {} — nothing to measure. No measurement.",
            built.display()
        );
    }
    if let Some(parent) = dest.parent() {
        files
            .create_dir_all_at(parent)
            .with_context(|| format!("perf-pair: could not create {}", parent.display()))?;
    }
    files.copy(&built, dest).with_context(|| {
        format!(
            "perf-pair: could not keep the {what} arm at {}",
            dest.display()
        )
    })?;
    Ok(())
}

/// Whether identical arms mean a build handed back the wrong binary.
///
/// ONLY WHEN THE BASE WAS BUILT IN THIS RUN (CLOUD-2107). CLOUD-2060's mechanism
/// is two builds into the shared directory in one run, the second inheriting the
/// first's `batten` units through cargo's mtime fingerprint. A base answered from
/// the cache — CLOUD-2097's kept head, or an earlier lap's build for the same key
/// — lent nothing to this run's head build, and a head that is byte-identical to
/// it is a change that did not touch the binary: measured on CLOUD-2106's
/// test-only lap, which this guard refused before any measurement.
///
/// AND ONLY WHEN THE HEAD WAS NOT BUILT CLEAN (CLOUD-2399). [`build`] drops
/// `batten`'s units whenever the shared directory switches arm, which is
/// CLOUD-2060's own repair: a head built after that clean cannot have inherited
/// the base's units, so identical bytes are a change that did not reach codegen.
/// Measured on a doc-comment-only change, which this guard refused at `verify`.
fn arms_suspect(null: bool, head_could_inherit: bool, identical: bool) -> bool {
    !null && head_could_inherit && identical
}

/// Whether two release arms' loaded-section digests are equal, so no change
/// reaches the binary (CLOUD-2784).
fn identical_arms(base_digest: &str, head_digest: &str) -> bool {
    base_digest == head_digest
}

/// What `pair` does with its arms once built (CLOUD-2784 Q2).
#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// The guard calls the build suspect: the bail stands.
    Bail,
    /// The loaded sections are identical: nothing to measure.
    Skip,
    /// Measure both arms.
    Measure,
}

/// The guard first, then the null run, then the identical-arms skip.
fn skip_decision(null: bool, suspect: bool, identical_arms: bool) -> Decision {
    if suspect {
        Decision::Bail
    } else if null || !identical_arms {
        Decision::Measure
    } else {
        Decision::Skip
    }
}

/// Whether the head arm could hold the base arm's `batten` units: the base was
/// built into the shared directory in this run, and the head build did not drop
/// them first (CLOUD-2107, CLOUD-2399).
fn head_could_inherit(base_built_now: bool, head_cleaned: bool) -> bool {
    base_built_now && !head_cleaned
}

/// The binary [`base_target_dir`] holds once the base arm has been built.
#[must_use]
pub fn base_binary(perf_dir: &Path, key: &str) -> PathBuf {
    base_target_dir(perf_dir, key)
        .join(PAIR_PROFILE_DIR)
        .join("batten")
}

/// The cargo profile BOTH arms of the pair are built under (CLOUD-1891).
///
/// `dev`, THE ONE THE LAP BUILDS (CLOUD-2907): the lap proves and CI verifies,
/// so the lap's pair compares base and head on the build every other lap step
/// uses, with no fat-LTO pass per arm. The release-profile measurement is CI's,
/// where a release build exists anyway. The ratio is taken under one profile on
/// both sides, as before.
pub const PAIR_PROFILE: &str = "dev";

/// The directory cargo writes [`PAIR_PROFILE`]'s artifacts to: `dev` is the one
/// profile whose directory is not its name.
pub const PAIR_PROFILE_DIR: &str = "debug";

/// The base arm's key: the three tree ids the binary is built from, hashed.
///
/// Pure over the three ids so it is testable without a repository; the empty
/// string stands for a path absent at that revision, which still yields a key.
#[must_use]
pub fn crate_key(crates: &str, manifest: &str, lock: &str) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(format!("{crates}\n{manifest}\n{lock}\n").as_bytes());
    digest.iter().take(10).fold(String::new(), |mut hex, byte| {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// [`crate_key`] over `base_sha`'s own trees.
///
/// # Errors
///
/// A repository that cannot be opened.
pub fn base_key(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    base_sha: &str,
) -> Result<String> {
    let id = |path: &str| -> Result<String> {
        Ok(
            crate::git::resolve_ref(&cache.env(), repo, &format!("{base_sha}:{path}"))?
                .unwrap_or_default(),
        )
    };
    Ok(crate_key(
        &id("crates")?,
        &id("Cargo.toml")?,
        &id("Cargo.lock")?,
    ))
}

/// The trees the `batten` BINARY is compiled from at `rev`: the `src`,
/// `build.rs` and manifest of `batten` and of every workspace crate in its
/// path-dependency closure, in sorted crate order, then the workspace manifest
/// and the lockfile.
///
/// NARROWER THAN [`base_key`] ON PURPOSE. That key names a cache entry, so it
/// takes all of `crates/`; this one answers whether two builds COULD differ, and
/// a crate's `tests` cannot change a byte of the binary. Every non-test
/// `include_str!` in the crate reads under `src/`.
///
/// THE CLOSURE, NOT `crates/batten` ALONE (CLOUD-2789): after the crate split
/// most of the binary compiles from `batten-base`, `batten-core` and the rest,
/// and a key blind to them reads a change there as "same sources", which
/// disarms the wrong-binary guard [`sources_differ`] feeds. A crate that depends
/// ON `batten` (`batten-codemods`) is outside the closure and stays out.
///
/// # Errors
///
/// A repository that cannot be opened, or a manifest at `rev` that is not TOML.
pub fn binary_source_key(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    rev: &str,
) -> Result<String> {
    let id = |path: &str| -> Result<String> {
        Ok(
            crate::git::resolve_ref(&cache.env(), repo, &format!("{rev}:{path}"))?
                .unwrap_or_default(),
        )
    };
    let mut sources = Vec::new();
    let mut manifests = Vec::new();
    for name in binary_crates(cache, repo, rev)? {
        sources.push(format!("{name} {}", id(&format!("crates/{name}/src"))?));
        sources.push(format!(
            "{name} {}",
            id(&format!("crates/{name}/build.rs"))?
        ));
        manifests.push(format!(
            "{name} {}",
            id(&format!("crates/{name}/Cargo.toml"))?
        ));
    }
    manifests.push(id("Cargo.toml")?);
    Ok(crate_key(
        &sources.join("\n"),
        &manifests.join("\n"),
        &id("Cargo.lock")?,
    ))
}

/// The `crates/<dir>` names `batten` is built from at `rev`: itself and every
/// workspace crate its manifests reach by a `path = "../<dir>"` dependency,
/// transitively, sorted. Build and target-specific dependency tables count;
/// `dev-dependencies` do not, since they never link into the binary.
///
/// # Errors
///
/// A crate of the closure whose manifest is absent at `rev`, or a `rev` that
/// does not resolve: the closure is then UNKNOWN, and the caller's `.ok()`
/// reads unknown as "differs", which keeps the wrong-binary guard armed.
fn binary_crates(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    rev: &str,
) -> Result<BTreeSet<String>> {
    let mut seen = BTreeSet::new();
    let mut queue = vec![String::from("batten")];
    while let Some(name) = queue.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let path = format!("crates/{name}/Cargo.toml");
        let manifest = match crate::git::read_at(&cache.env(), repo, rev, &path)? {
            crate::git::BaseBlob::Found { text, .. } => text,
            crate::git::BaseBlob::RefUnreachable { .. } => bail!("{rev} does not resolve"),
            crate::git::BaseBlob::AbsentAtRef { .. } => bail!("{path} is absent at {rev}"),
        };
        let table: toml::Table = manifest
            .parse()
            .with_context(|| format!("crates/{name}/Cargo.toml at {rev} is not TOML"))?;
        queue.extend(path_dependencies(&table));
    }
    Ok(seen)
}

/// The sibling directory each workspace path dependency in `manifest` names:
/// `[dependencies]`, `[build-dependencies]` and their `[target.*]` forms.
fn path_dependencies(manifest: &toml::Table) -> Vec<String> {
    let mut tables: Vec<&toml::Table> = Vec::new();
    for key in ["dependencies", "build-dependencies"] {
        tables.extend(manifest.get(key).and_then(toml::Value::as_table));
    }
    for target in manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::values)
        .filter_map(toml::Value::as_table)
    {
        for key in ["dependencies", "build-dependencies"] {
            tables.extend(target.get(key).and_then(toml::Value::as_table));
        }
    }
    tables
        .into_iter()
        .flat_map(toml::Table::values)
        .filter_map(|spec| spec.get("path").and_then(toml::Value::as_str))
        .filter_map(|path| path.strip_prefix("../"))
        .filter(|dir| !dir.is_empty() && !dir.contains('/'))
        .map(str::to_owned)
        .collect()
}

/// Whether two arms' binary sources differ, so identical bytes are a
/// contradiction rather than the expected build (CLOUD-2164).
///
/// An unknown side is "differs": the guard it feeds stays armed when it cannot
/// look. Measured on #1134: a test-and-config-only change built its head from
/// the base's very sources after `build` had dropped the shared units, got the
/// base's bytes, and the guard refused it as a wrong binary.
fn sources_differ(base: Option<&str>, head: Option<&str>) -> bool {
    match (base, head) {
        (Some(base), Some(head)) => base != head,
        _ => true,
    }
}

/// Whether the base arm can be measured without spawning cargo at all.
///
/// A FILE rather than a path that exists: a build killed mid-link — and this gate
/// is killed routinely — or a cache entry saved from one leaves the directory
/// behind with no binary in it, and reading that as "built" would hand hyperfine
/// a path it cannot execute and report the could-not-look as a measurement.
#[must_use]
pub fn base_arm_is_built(
    files: &dyn crate::fsio::files::Files,
    perf_dir: &Path,
    key: &str,
) -> bool {
    // BUILT FOR THIS KEY, NOT MERELY PRESENT (CLOUD-2068). A warm-start seed
    // renames a sibling's directory to this key with that sibling's binary still
    // in it, and a binary's presence said nothing about which base it was built
    // from. Measured: the binary under a new key was the previous `main`'s and
    // refused `main`'s own config. The marker is written only by a build for this
    // key, so a seeded directory — or one left by a build before this check
    // existed — is rebuilt rather than trusted.
    files.is_file(&base_binary(perf_dir, key)) && marked_for(files, perf_dir, key)
}

/// File a head arm's binary as the base arm for `key`, the head's own tree key
/// (CLOUD-2097).
///
/// **The head a lap measures is very often the next lap's base.** A branch that
/// lands by fast-forward makes its head `main` exactly, so the base key of the
/// next pair over that `main` is this head's key — and before this, that next
/// pair rebuilt the very binary this lap had just built and thrown away. Measured
/// on the 2026-10-03 lap after #1080 landed: the base arm was #1080's head,
/// rebuilt for 2m19s.
///
/// The `built-for` marker is written last, so a copy killed midway is a binary
/// [`base_arm_is_built`] still refuses. Every OTHER `base-*` directory except
/// `keep` is removed, so the cache holds the live base and this head and never
/// grows past two release binaries.
///
/// The caller owns the one precondition this cannot check: `head_bin` must be
/// the build of exactly the tree `key` names, which means a clean checkout.
///
/// # Errors
///
/// A directory that cannot be created, or a copy or marker write that fails.
pub fn keep_as_base(
    files: &dyn crate::fsio::files::Files,
    perf_dir: &Path,
    key: &str,
    head_bin: &Path,
    keep: &str,
) -> Result<()> {
    if let Ok(entries) = files.read_dir_at(perf_dir) {
        for entry in entries.filter_map(std::result::Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stale = name.starts_with("base-")
                && name != format!("base-{key}")
                && name != format!("base-{keep}");
            if stale {
                let _ = files.remove_dir_all_at(entry.path());
            }
        }
    }
    let dest = base_binary(perf_dir, key);
    if let Some(parent) = dest.parent() {
        files
            .create_dir_all_at(parent)
            .with_context(|| format!("perf-pair: could not create {}", parent.display()))?;
    }
    files
        .copy(head_bin, &dest)
        .with_context(|| format!("perf-pair: could not keep the head as {}", dest.display()))?;
    files
        .replace_at(built_for(perf_dir, key), key)
        .context("perf-pair: could not record which tree the kept head was built from")
}

/// Whether the `built-for` marker names `key`.
fn marked_for(files: &dyn crate::fsio::files::Files, perf_dir: &Path, key: &str) -> bool {
    files.holds_at(built_for(perf_dir, key), key.as_bytes())
}

/// The marker a base build writes beside its binary, naming the key it was
/// built for.
#[must_use]
pub fn built_for(perf_dir: &Path, key: &str) -> PathBuf {
    base_target_dir(perf_dir, key).join("built-for")
}

/// Warm-start a missing base target directory from the newest sibling base build.
///
/// # Why the key alone did not buy reuse
///
/// [`base_target_dir`]'s key assumed consecutive pull requests share a merge
/// base for hours. Measured 2026-09-25/26 that is false: `main` advanced several
/// times an hour, release commits included, so the key missed on almost every lap
/// and each miss was a COLD release build into an empty directory — 3m46s of a
/// 38-minute `verify` (CLOUD-1891).
///
/// # Why a rename is safe
///
/// The key is still in the path, so a stale arm still cannot answer to this
/// name: the directory is renamed BEFORE the build, and the build runs against
/// this base's own tree. What carries over is only what cargo's fingerprints judge
/// unchanged — dependencies, almost always — so correctness rests on cargo, not
/// on the key. A RENAME, never a copy: the superseded key is dead once `main`
/// has moved past it, and a copy would double the heaviest directory under
/// `target/`.
///
/// No sibling, or this key already present, does nothing and the build runs as
/// before.
///
/// # Errors
///
/// A failed rename. An unreadable `perf_dir` is treated as having no siblings.
pub fn seed_base_target_dir(
    files: &dyn crate::fsio::files::Files,
    perf_dir: &Path,
    key: &str,
) -> Result<()> {
    let target = base_target_dir(perf_dir, key);
    if files.exists(&target) {
        return Ok(());
    }
    let Ok(entries) = files.read_dir_at(perf_dir) else {
        return Ok(());
    };
    let newest = entries
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("base-"))
        .filter_map(|entry| Some((files.modified(&entry.path())?, entry.path())))
        .max_by_key(|(modified, _)| *modified);
    if let Some((_, previous)) = newest {
        files.rename(&previous, &target).with_context(|| {
            format!(
                "perf-pair: could not warm-start {} from {}",
                target.display(),
                previous.display()
            )
        })?;
        // The previous base's binary rides along and is not this key's build:
        // `base_arm_is_built` refuses it by its `built-for` marker (CLOUD-2068).
    }
    Ok(())
}

/// [`PAIR_PROFILE`]'s definition, carried on the command line rather than read
/// from the tree being built.
///
/// The base arm builds the MERGE BASE's tree, whose `Cargo.toml` may define the
/// profile differently or (for `perf-arm`, measured) not at all: "profile
/// `perf-arm` is not defined", so the gate could not measure. `--config`
/// defines it for either tree, and on a tree that already declares it these
/// values win, so both arms build under identical settings by construction.
/// Keep in step with `[profile.dev]` in `Cargo.toml`.
const PAIR_PROFILE_CONFIG: [&str; 7] = [
    "profile.dev.debug=\"line-tables-only\"",
    "profile.dev.split-debuginfo=\"unpacked\"",
    "profile.dev.package.redb.debug-assertions=false",
    "profile.dev.package.\"*\".debug=0",
    "profile.dev.package.\"*\".opt-level=2",
    "profile.dev.package.regorus.opt-level=3",
    "profile.dev.package.regorus.debug-assertions=false",
];

/// The cargo arguments [`build`] runs under `profile`, in `dir`.
///
/// **`--manifest-path` CONFINES THE BUILD TO `dir` (CLOUD-2025).** Without it cargo
/// discovers a manifest by walking UP from the working directory, so a repository
/// with no `Cargo.toml` of its own, nested inside another workspace, built that
/// ENCLOSING workspace and measured a tree it was never asked about. Every test
/// fixture is nested so, under `target/tmp`: `pointer_only`'s `perf measure` arm
/// built this checkout's release binary into the real `target/release` — 634
/// CPU-seconds of `rustc` inside one case on a lap whose prune had evicted it. A
/// missing manifest now fails the build here, which is `build`'s could-not-look.
fn build_args(profile: &str, dir: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["build", "--profile", profile, "-p", "batten"]
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    args.push(String::from("--manifest-path"));
    args.push(dir.join("Cargo.toml").to_string_lossy().into_owned());
    if profile == PAIR_PROFILE {
        for setting in PAIR_PROFILE_CONFIG {
            args.push(String::from("--config"));
            args.push(setting.to_owned());
        }
    }
    args
}

/// The out directory this run owns, emptied first so a previous run's records
/// can never be read as this one's.
fn out_dir(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<PathBuf> {
    let dir = perf_dir(cache, repo).join("pair");
    if cache.files().exists(&dir) {
        cache
            .files()
            .remove_dir_all_at(&dir)
            .with_context(|| format!("perf-pair: could not clear {}", dir.display()))?;
    }
    cache
        .files()
        .create_dir_all_at(&dir)
        .with_context(|| format!("perf-pair: could not create {}", dir.display()))?;
    cache
        .files()
        .canonicalize(&dir)
        .with_context(|| format!("perf-pair: could not resolve {}", dir.display()))
}

/// Build `-p batten` under `profile` in `dir`, with an optional target directory.
///
/// `release` for the published figure, [`PAIR_PROFILE`] for both arms of the
/// pair — never mixed within one pair, which is what keeps its ratio fair.
///
/// NOT `--quiet`, and the flag's removal is CLOUD-1331's measurement half rather
/// than a taste. The row's acceptance is a `Compiling` line count per arm read
/// from the job log, and `--quiet` suppresses every one of them — so the count
/// answered `0` on a run that compiled the whole closure twice and would answer
/// `0` again after the fix, which is a reading that cannot tell the two apart.
/// Cargo's progress goes to stderr, so nothing changes for `perf-gate.sh`, which
/// redirects this command's STDOUT to a file and greps `^arm=`.
///
/// Returns whether it dropped the other arm's `batten` units first, which is
/// what lets [`arms_suspect`] tell a clean head from an inherited one.
fn build(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    target_dir: Option<&Path>,
    what: &str,
    profile: &str,
) -> Result<bool> {
    let args = build_args(profile, dir);
    let mut env: Vec<(String, String)> = target_dir.map_or_default(|dir| {
        vec![(
            String::from("CARGO_TARGET_DIR"),
            dir.to_string_lossy().into_owned(),
        )]
    });
    // NO LINT WRAPPER ON THE BASE (#1276): it is built under the lap tree's
    // `.cargo/config.toml`, whose `clippy-driver` fails `main`'s own
    // `expect(clippy::…)`. Only the base: HEAD keeps the one wrapper every
    // other build of it uses (CLOUD-2907).
    if what == "base" {
        env.push((String::from("RUSTC_WORKSPACE_WRAPPER"), String::new()));
    }
    // THE SHARED DIR HOLDS ONE `batten` UNIT FOR BOTH ARMS (CLOUD-2060). The two
    // trees are the same package at the same relative paths, so cargo gives
    // their units one identity, and its mtime fingerprint then reads the arm
    // built SECOND as already fresh whenever its sources are older than the
    // first arm's output. Measured: the head build finished in 0.45s and the
    // "head" binary was the base binary byte for byte. So switching arms drops
    // the workspace's own units first; the dependency closure CLOUD-1891 shares
    // is left alone.
    //
    // EVERY MEMBER, NOT `batten` ALONE (CLOUD-2253 C14). The same identity holds
    // for each workspace crate `batten` links, so a head arm whose diff touched
    // one of them linked the base arm's unit for it
    // (`switching_arms_drops_every_members_units`).
    let marker = target_dir.map(|dir| dir.join(LAST_ARM));
    let mut cleaned = false;
    if let Some(marker) = &marker {
        let last = cache.files().source_text_at(marker).ok();
        // ONLY THE BASE ARM IS FOREIGN HERE (CLOUD-2907): mutants build in their
        // own build dir (`mutate::suite_env`), so the shared target holds HEAD's
        // workspace units and, between arms, the base's.
        if switches_arm(last.as_deref(), what) {
            let clean = clean_args(cache.files(), profile, dir);
            if !run(cache, dir, Tool::Cargo, &clean, &env, None)?.success() {
                bail!(
                    "perf-pair: could not drop the other arm's `batten` units before the {what} build. No measurement."
                );
            }
            cleaned = true;
        }
    }
    if !run(cache, dir, Tool::Cargo, &args, &env, None)?.success() {
        bail!(
            "perf-pair: the {what} release build failed, so there is nothing to compare. No measurement."
        );
    }
    if let Some(marker) = &marker {
        cache
            .files()
            .replace_at(marker, what)
            .with_context(|| format!("perf-pair: could not record the {what} build"))?;
    }
    Ok(cleaned)
}

/// The file in a shared target dir naming the arm last built into it.
const LAST_ARM: &str = "perf-last-arm";

/// The `cargo clean` that drops every workspace member's units under
/// `profile`, for the arm about to be built in `dir` (CLOUD-2253 C14).
///
/// THE MEMBERS ARE THE ARM'S OWN, read from its `Cargo.lock`'s path-sourced
/// entries, so a crate the other arm lacks is still named and every name
/// resolves in the workspace cargo is asked about. `batten` is named whatever
/// the lock says, so a tree whose lock will not read cleans no less than
/// before. Confined by `--manifest-path`, for [`build_args`]'s reason.
fn clean_args(files: &dyn crate::fsio::files::Files, profile: &str, dir: &Path) -> Vec<String> {
    let lock = files
        .source_text_at(dir.join("Cargo.lock"))
        .unwrap_or_default();
    let mut members = crate::release_state::workspace_packages(&lock);
    if !members.iter().any(|member| member == "batten") {
        members.push(String::from("batten"));
    }
    let mut args = vec![String::from("clean")];
    for member in members {
        args.push(String::from("-p"));
        args.push(member);
    }
    args.extend([
        String::from("--profile"),
        profile.to_owned(),
        String::from("--manifest-path"),
        dir.join("Cargo.toml").to_string_lossy().into_owned(),
    ]);
    // THE PROFILE THE BUILD DEFINES, DEFINED FOR THE CLEAN TOO: an arm whose
    // tree lacks the profile knows it only from these settings, and cargo
    // refuses to clean a profile it cannot name.
    if profile == PAIR_PROFILE {
        for setting in PAIR_PROFILE_CONFIG {
            args.push(String::from("--config"));
            args.push(setting.to_owned());
        }
    }
    args
}

/// Whether building `what` follows a build of the OTHER arm (or of nothing
/// recorded), so the shared `batten` units must be dropped first.
fn switches_arm(last: Option<&str>, what: &str) -> bool {
    last != Some(what)
}

/// The row carrying `id`, anywhere in a `spec` document's subcommand tree.
///
/// Recursive because the surface is a tree and the mediation row's DEPTH is not
/// this module's business: it is top-level today and a rename that nested it
/// would still leave the id intact, which is the property being relied on.
fn surface_row<'a>(
    node: &'a batten_facts::json::Value,
    id: &str,
) -> Option<&'a batten_facts::json::Value> {
    if node.get("id").and_then(batten_facts::json::Value::as_str) == Some(id) {
        return Some(node);
    }
    node.get("subcommands")
        .and_then(batten_facts::json::Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|child| surface_row(child, id))
}

/// The mediation verb THIS binary declares, read from its own `spec` document.
///
/// **The two arms of a pair are two different builds, so the spelling is not
/// shared and must not be assumed** (CLOUD-1192). `hook_argv` used to write
/// `"hook"` for both, which is fine until a head renames the verb: the base
/// binary then has no `adjudicate`, or the head no `hook`, clap exits `1`,
/// hyperfine aborts on its first warmup, and `perf-gate` answers could-not-look
/// — produced by the gate's own setup, on exactly the class of change it exists
/// to judge. `arms`' own doc records the identical failure arriving through a
/// config key; this is it arriving through the argv.
///
/// The row is found by its STABLE `id` rather than by its path, which is the
/// whole point of the id existing: a rename moves the spelling and leaves the
/// identity, so this keeps answering across the boundary a rename creates.
/// [`crate::surface::MEDIATION_ID`] is that id, and it is read from the surface
/// rather than restated — the fourth unlinked literal for this spelling is what
/// CLOUD-1191 removed three of.
fn mediation_verb(env: &batten_ambient::host::HostEnv, bin: &Path) -> Result<String> {
    let mut command = batten_ambient::process::command_in(
        env,
        &batten_ambient::process::Program::Engine(std::path::PathBuf::from(bin)),
    );
    let output = command
        .args(["spec", "--format", "json"])
        .streamed_output()
        .with_context(|| format!("perf-pair: could not ask {} for its surface", bin.display()))?;
    if !output.status.success() {
        bail!(
            "perf-pair: {} could not report its surface, so the mediation verb is unknown. No measurement.",
            bin.display()
        );
    }
    let document: batten_facts::json::Value = batten_facts::json::from_slice(&output.stdout)
        .with_context(|| format!("perf-pair: {} emitted no surface document.", bin.display()))?;

    // ABSENT IS AN ERROR, NEVER A DEFAULT. Falling back to a literal here would
    // reintroduce the assumption this function exists to remove, and would do it
    // silently — the one shape a measurement must never take.
    surface_row(&document, crate::surface::MEDIATION_ID)
        .and_then(|row| row.get("path"))
        .and_then(batten_facts::json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "perf-pair: {} declares no `{}` row, so the mediated arms cannot be spelled. No measurement.",
                bin.display(),
                crate::surface::MEDIATION_ID
            )
        })
}

/// The command this tree's harness settings file actually invokes, with this
/// arm's tree and binary substituted in.
///
/// WHICH file that is comes from [`Harness::wiring`] rather than being spelled
/// here, and non-negotiable rule 1 is the reason as much as correctness is: a
/// path named in this module would be a second authority over one the harness
/// table already owns, and `no_artifact_name_reaches_the_core` computes exactly
/// that.
///
/// DERIVED PER TREE rather than hardcoded, and that is what makes the arm survive
/// a change to the wiring itself. CLOUD-824 was exactly that: the head tree
/// invokes the binary directly while the base tree still routed through a
/// launcher script, so a hardcoded launcher path could not measure the pair at
/// all — and did not, which is how it was found.
fn wired_command(
    files: &dyn crate::fsio::files::Files,
    tree: &Path,
    bin: &Path,
) -> Result<Invocation> {
    let harness = Harness::ClaudeCode;
    let Some(wiring) = harness.wiring() else {
        bail!(
            "perf-pair: this harness registers no wiring file, so the wired pair cannot be measured. No measurement."
        );
    };
    let (path, key) = match wiring.file {
        WiringFile::Key { path, key } => (path, Some(key)),
        WiringFile::Whole(path) => (path, None),
    };
    let settings = tree.join(path);
    let text = files.source_text_at(&settings).with_context(|| {
        format!(
            "perf-pair: {} wires no settings the wired pair can read. No measurement.",
            settings.display()
        )
    })?;
    let parsed: batten_facts::json::Value = batten_facts::json::from_str(&text)
        .with_context(|| format!("perf-pair: {} did not parse.", settings.display()))?;
    let hooks = key.map_or(Some(&parsed), |key| parsed.get(key));
    let spelling = wiring
        .spellings
        .iter()
        .find(|(event, _)| *event == Event::PreTool)
        .map_or("PreToolUse", |(_, name)| *name);

    let command = hooks
        .and_then(|hooks| hooks.get(spelling))
        .and_then(batten_facts::json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| group.get("hooks").and_then(batten_facts::json::Value::as_array))
        .flatten()
        .filter_map(|entry| entry.get("command").and_then(batten_facts::json::Value::as_str))
        .find(|command| command.contains("batten"))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "perf-pair: {} wires no {spelling} command reaching batten, so the wired pair cannot be measured. No measurement.",
                tree.display()
            )
        })?;

    // The settings file spells the project dir as a variable the harness expands,
    // and WHICH variable is the host's fact rather than this function's
    // (CLOUD-1624). Spelled as a literal, the replace was a no-op on every host
    // but one and the measured arm ran against an unexpanded path — a wrong
    // number, silently, which is worse here than no number at all.
    //
    // SO AN UNSURVEYED HOST REFUSES rather than measuring. `None` is
    // could-not-look, and a measurement taken through a guess would be exactly
    // the confident wrong answer the declaration declines to make.
    let tree_text = tree.to_string_lossy().into_owned();
    let bin_text = bin.to_string_lossy().into_owned();
    let project_dir_var = wiring.project_dir_var.ok_or_else(|| {
        anyhow::anyhow!(
            "perf-pair: this host's project-directory variable has not been surveyed, so the \
             wired command cannot be expanded and the pair cannot be measured. No measurement."
        )
    })?;
    let command = command.replace(&format!("${project_dir_var}"), &tree_text);

    // A wiring that names the BINARY rather than a path resolves on PATH, and
    // measuring whatever PATH happens to hold would compare two arms against one
    // binary. Each arm is pinned to the build made for it.
    let mut argv: Vec<String> = command.split_whitespace().map(ToOwned::to_owned).collect();
    if argv.first().is_some_and(|first| first == "batten") {
        argv[0].clone_from(&bin_text);
    }

    // `env -C` IS LOAD-BEARING, and it is what replaced the launcher's `cd`.
    // `wired`'s whole distinction from `hook` is that it adjudicates against the
    // REPOSITORY's own config, and since CLOUD-824 the binary resolves that from
    // its cwd. A head arm left in the fixture repo would measure a smaller policy
    // and read as a speedup.
    Ok(Invocation {
        dir: Some(tree.to_path_buf()),
        env: vec![
            (project_dir_var.to_owned(), tree_text),
            (String::from("BATTEN_BIN"), bin_text),
        ],
        argv,
    })
}

/// One arm's invocation: its own directory, its own variables, and its argv
/// (CLOUD-2975). Hyperfine runs argv under `--shell=none`, so it gets
/// [`Invocation::rendered`], an `env [-C<dir>] K=V … argv` prefix that appears
/// only where the arm has a directory or variables of its own; the instruction
/// counter sets both on its `Command` and runs the binary itself, so the count
/// is batten's and not `env`'s.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Invocation {
    dir: Option<PathBuf>,
    env: Vec<(String, String)>,
    argv: Vec<String>,
}

impl Invocation {
    /// The argv hyperfine runs: exactly the prefixed form the pair always ran.
    fn rendered(&self) -> Vec<String> {
        if self.dir.is_none() && self.env.is_empty() {
            return self.argv.clone();
        }
        let mut out = vec![String::from("env")];
        if let Some(dir) = &self.dir {
            out.push(format!("-C{}", dir.to_string_lossy()));
        }
        out.extend(
            self.env
                .iter()
                .map(|(name, value)| format!("{name}={value}")),
        );
        out.extend(self.argv.iter().cloned());
        out
    }

    /// The inverse of [`Invocation::rendered`], for the arms the plan carries
    /// as argv: an `env` prefix is read back into a directory and variables.
    fn from_rendered(argv: &[String]) -> Invocation {
        let plain = Invocation {
            dir: None,
            env: Vec::new(),
            argv: argv.to_vec(),
        };
        if argv.first().map(String::as_str) != Some("env") {
            return plain;
        }
        let mut dir = None;
        let mut env = Vec::new();
        let mut rest = argv.iter().skip(1).peekable();
        while let Some(word) = rest.peek() {
            if let Some(cwd) = word.strip_prefix("-C") {
                dir = Some(PathBuf::from(cwd));
            } else if let Some((name, value)) = word.split_once('=')
                && !name.is_empty()
                && !name.starts_with('-')
            {
                env.push((name.to_owned(), value.to_owned()));
            } else {
                break;
            }
            rest.next();
        }
        let rest: Vec<String> = rest.cloned().collect();
        if rest.is_empty() {
            return plain;
        }
        Invocation {
            dir,
            env,
            argv: rest,
        }
    }
}

/// Valgrind's argv for one counted run: cachegrind, no cache simulation, the
/// count written to `out`, then the arm's own argv with the binary first — no
/// `env`, no `--trace-children`.
fn cachegrind_argv(out: &Path, invocation: &Invocation) -> Vec<String> {
    let mut argv = vec![
        String::from("--tool=cachegrind"),
        String::from("--cache-sim=no"),
        format!("--cachegrind-out-file={}", out.to_string_lossy()),
    ];
    argv.extend(invocation.argv.iter().cloned());
    argv
}

/// The counted run's environment: bench's shared state, then the arm's own,
/// the arm's value replacing a shared one of the same name so two arms keep
/// separate state.
fn cachegrind_env(shared: &[(String, String)], invocation: &Invocation) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = shared
        .iter()
        .filter(|(name, _)| !invocation.env.iter().any(|(own, _)| own == name))
        .cloned()
        .collect();
    env.extend(invocation.env.iter().cloned());
    env
}

/// The total instruction count on a cachegrind file's `summary:` line.
#[cfg(test)]
fn summary_count(text: &str) -> Option<u64> {
    text.lines().find_map(summary_of)
}

/// The count one cachegrind `summary:` line holds, else `None`.
fn summary_of(line: &str) -> Option<u64> {
    line.strip_prefix("summary:")?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
}

/// An arm's count stands only for a run that exited 0 with a parsed summary:
/// a crash, a signal (`code() == None`) or any non-zero exit has no count.
fn counted(code: Option<i32>, ir: Option<u64>) -> Option<u64> {
    if code == Some(0) { ir } else { None }
}

/// One arm as `count` counts it: the path, the arm's label, its stdin, its own
/// invocation, and the posttool capture store emptied before each run.
#[derive(Clone, Copy)]
struct CountedArm<'a> {
    id: &'a str,
    label: &'a str,
    input: Option<&'a Path>,
    invocation: &'a Invocation,
    store: Option<&'a Path>,
}

/// Count one arm's instructions: one unmeasured warm-up, then one cachegrind
/// run, each with the arm's stdin and, for `posttool`, its capture store
/// emptied first as hyperfine's `--prepare` empties it.
///
/// # Errors
///
/// The counter cannot be run, or the counted program is not the arm's binary.
fn count(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    out: &Path,
    arm: &CountedArm<'_>,
    state: &[(String, String)],
) -> Result<Option<u64>> {
    let CountedArm {
        id,
        label,
        input,
        invocation,
        store,
    } = *arm;
    let file = out.join(format!("{id}.{label}.cg"));
    let warm = out.join(format!("{id}.{label}.warm.cg"));
    let env = cachegrind_env(state, invocation);
    let at = invocation.dir.as_deref().unwrap_or(dir);
    let stdin = input.unwrap_or_else(|| Path::new("/dev/null"));
    let mut status = None;
    for target in [&warm, &file] {
        if let Some(store) = store {
            match cache.files().remove_dir_all_at(store) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                    return Err(err).with_context(|| {
                        format!("perf-pair: could not empty {}", store.display())
                    });
                }
                _ => {}
            }
        }
        let _ = cache.files().remove_file_at(target);
        status = Some(run(
            cache,
            at,
            Tool::Valgrind,
            &cachegrind_argv(target, invocation),
            &env,
            Some(stdin),
        )?);
    }
    let Some(status) = status else {
        return Ok(None);
    };
    let Ok(mut lines) = cache.files().open(&file).map(crate::fsio::stream::lines_of) else {
        return Ok(None);
    };
    let Some(cmd) = lines.find_map(|line| Some(line.ok()?.strip_prefix("cmd:")?.to_owned())) else {
        return Ok(None);
    };
    let cmd = cmd.as_str();
    if !counts_the_binary(cmd, invocation) {
        bail!(
            "perf-pair: the {id} {label} count is of `{}`, not the arm's binary. No measurement.",
            cmd.trim()
        );
    }
    // ONE PASS (S1): cachegrind writes `summary:` after `cmd:`, so the stream
    // that found the command reads on to the count.
    let ir = lines.find_map(|line| summary_of(&line.ok()?));
    Ok(counted(status.code(), ir))
}

/// Whether a cachegrind `cmd:` line names the arm's own binary first.
fn counts_the_binary(cmd: &str, invocation: &Invocation) -> bool {
    invocation.argv.first().is_some_and(|binary| {
        !binary.is_empty() && cmd.split_whitespace().next() == Some(binary.as_str())
    })
}

/// File `head_bin` as the next lap's base under HEAD's tree key when the
/// checkout is `clean` and no base is built for that key yet (CLOUD-2097).
/// Returns whether it was kept.
///
/// A DIRTY TREE IS NEVER KEPT: its binary is not the build of HEAD's trees, so
/// filing it under HEAD's key would hand a later lap a base built from sources
/// no commit holds.
///
/// # Errors
///
/// HEAD's or the base's key cannot be read, or the binary cannot be filed.
pub fn keep_head_as_base(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    base_sha: &str,
    head_bin: &Path,
    clean: bool,
) -> Result<bool> {
    if !clean {
        return Ok(false);
    }
    let perf = perf_dir(cache, repo);
    let head_key = base_key(cache, repo, "HEAD")?;
    if base_arm_is_built(cache.files(), &perf, &head_key) {
        return Ok(false);
    }
    keep_as_base(
        cache.files(),
        &perf,
        &head_key,
        head_bin,
        &base_key(cache, repo, base_sha)?,
    )?;
    Ok(true)
}

/// Take the measurement.
fn measure(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    repo: &Path,
    options: Options,
    base_sha: &str,
) -> Result<Outcome> {
    // THE INSTRUMENT IS REQUIRED HERE, NOT AT THE TOP, and the ordering is the
    // predicate's own logic rather than tidiness: a lap that is going to SKIP
    // needs no benchmark runner, so demanding one before the skip is decided
    // turns "nothing to measure" — a pass — into "could not look".
    //
    // Measured on CI: the `windows` job installs no hyperfine, so the top-of-
    // function check made `a_skip_exits_zero_and_prints_no_record` fail there and
    // pass everywhere else. The predecessor shell task checked in the same wrong
    // order and got away with it because nothing exercised the skip on a host
    // without the tool.
    {
        let tool = "hyperfine";
        if which(cache, tool).is_none() {
            bail!(
                "perf-pair: {tool} is not installed — run `mise install`; it is pinned in the manifest."
            );
        }
    }
    // THE INSTRUMENT THE PAIR IS DECIDED ON (CLOUD-2975), the host's own: there
    // is no wall-time fallback, because wall time is what a shared container
    // cannot hold still.
    if which(cache, "valgrind").is_none() {
        bail!(
            "perf-pair: valgrind is not on PATH, so no instruction count can be taken. No measurement."
        );
    }

    let out = out_dir(cache, repo)?;
    // THE SHARED TARGET, BOTH ARMS (CLOUD-2907): every dependency unit the lap's
    // other builds compiled is reused, and only the workspace crates differ
    // between the arms, which `build` drops on every switch (`LAST_ARM`). Safe
    // because the lap runs its `perf` group alone, after every other build
    // group, so no head build races the base arm here.
    let shared = repo.join(
        cache
            .env()
            .var("CARGO_TARGET_DIR")
            .filter(|dir| !dir.is_empty())
            .unwrap_or_else(|| "target".to_owned()),
    );

    let mut base_built_now = false;
    let (base_bin, base_tree) = if options.null {
        // The null experiment: the same bytes as both arms. COPIED rather than
        // aliased so hyperfine sees two distinct commands and cannot
        // short-circuit anything, and so the two arms differ in exactly nothing.
        (out.join("batten-null"), repo.to_path_buf())
    } else {
        // MATERIALISED, NOT A WORKTREE, and that retires a measured defect rather
        // than guarding it. `git worktree add` leaves an ADMIN ENTRY under the git
        // dir, and this gate is killed routinely — `land` races it against
        // `main-watch` and kills the loser, and the harness kills a foreground
        // command at ~2 minutes. Either left the entry behind with its directory
        // gone, after which `git worktree add` refused that path forever and every
        // later `verify` in the clone failed at "could not create a worktree",
        // having measured nothing (2026-08-14). The predecessor answered with a
        // prune-before-add recovery; writing the tree out instead means there is
        // no admin entry to leak, so a killed run leaves a stale directory this
        // function's own `remove_dir_all` clears on the next run.
        let base_tree = out.join("base-tree");
        crate::git::materialize_rev(&cache.env(), repo, base_sha, &base_tree)?;
        // Its own target dir: sharing the main one would make the two builds
        // evict each other's artifacts on every lap, and would race the
        // target-dir lock against whatever else `verify` is running.
        //
        // KEYED AND OUTSIDE `out`, which is CLOUD-1331 — see `base_target_dir`
        // for why both halves are load-bearing. The tree is still materialised on
        // the reuse path: `wired_command` reads the BASE tree's own settings file
        // to derive that arm's invocation, so skipping it would measure the head
        // wiring against the base binary.
        let perf = perf_dir(cache, repo);
        let key = base_key(cache, repo, base_sha)?;
        let base_bin = base_binary(&perf, &key);
        // Unguarded: a built arm has its target directory, and the seed does
        // nothing where that directory exists.
        seed_base_target_dir(cache.files(), &perf, &key)?;
        if !base_arm_is_built(cache.files(), &perf, &key) {
            base_built_now = true;
            build(cache, &base_tree, Some(&shared), "base", PAIR_PROFILE)?;
            // A cargo that exits 0 without leaving the binary is could-not-look,
            // never a measurement: hyperfine would report the missing path as a
            // failed command and `perf-compare` would read the gap as a verdict.
            take_arm(cache.files(), &shared, &base_bin, "base")?;
            cache
                .files()
                .replace_at(built_for(&perf, &key), &key)
                .context("perf-pair: could not record which base the arm was built for")?;
        }
        (base_bin, base_tree)
    };

    // AFTER the base, INTO THE SAME DIRECTORY (CLOUD-1891). The arms differ in
    // the `batten` crate alone; two target directories compiled the whole
    // dependency closure twice, and the doubled footprint is what pushed the
    // lap-close prune into dropping both as regrowable cache — so every next
    // lap rebuilt both cold. Sequential builds share one lock and one set of
    // dependency artifacts; each binary is copied out before the next build
    // overwrites it.
    let head_bin = out.join("batten-head");
    let head_cleaned = build(cache, repo, Some(&shared), "head", PAIR_PROFILE)?;
    take_arm(cache.files(), &shared, &head_bin, "head")?;
    // THE HEAD IS THE NEXT LAP'S BASE once it lands (CLOUD-2097), so a clean
    // checkout files this binary under its own tree key. Best-effort: a failure
    // here costs a later lap one base build, never this lap's verdict. A dirty
    // tree is skipped, because then the binary is not the build of HEAD's trees.
    // Read once: both the kept base and the sources check below ask it, and
    // nothing between them writes the tree.
    let clean = crate::git::uncommitted(&cache.env(), repo).is_ok_and(|changed| changed == 0);
    if !options.null {
        let _ = keep_head_as_base(cache, repo, base_sha, &head_bin, clean);
    }
    // THE GUARD THE MEASURED DEFECT LACKED (CLOUD-2060): a pair whose arms are
    // the same bytes measures nothing, and its ratio of ~1 reads as a pass. The
    // null experiment copies one arm on purpose, after this. Identical bytes from
    // identical binary sources are the expected build, never a contradiction
    // (CLOUD-2164); a dirty tree's sources are not HEAD's, so it stays armed.
    let base_sources = binary_source_key(cache, repo, base_sha).ok();
    let head_sources = clean
        .then(|| binary_source_key(cache, repo, "HEAD").ok())
        .flatten();
    let suspect = arms_suspect(
        options.null,
        head_could_inherit(base_built_now, head_cleaned),
        same_bytes(&base_bin, &head_bin)
            && sources_differ(base_sources.as_deref(), head_sources.as_deref()),
    );
    // A null run never skips: its base arm gets head's bytes only from the copy
    // below, so the digests are not asked (CLOUD-2784).
    let identical = !options.null
        && !suspect
        && match (
            crate::artifact::artifact_digest(cache.files(), &base_bin),
            crate::artifact::artifact_digest(cache.files(), &head_bin),
        ) {
            (Ok(base), Ok(head)) => identical_arms(&base, &head),
            _ => false,
        };
    match skip_decision(options.null, suspect, identical) {
        Decision::Bail => bail!(
            "perf-pair: the head arm is byte-identical to the base arm, so a build handed back the wrong binary. No measurement."
        ),
        Decision::Skip => {
            return Ok(Outcome::Skipped(
                "perf-pair: the head arm's loaded sections are byte-identical to the base arm's, so no change reaches the binary. Nothing measured.".to_owned(),
            ));
        }
        Decision::Measure => {}
    }
    if options.null {
        cache
            .files()
            .copy(&head_bin, &base_bin)
            .context("perf-pair: could not copy the null arm")?;
    }

    arms(cache, stores, repo, &out, &base_bin, &head_bin, &base_tree).map(Outcome::Measured)
}

/// Every arm, measured in the pinned fixture.
///
/// EVERY ARM RUNS IN THE FIXTURE REPO, never in this checkout, and that is a
/// correctness requirement rather than tidiness. The two arms are different
/// binaries: the base one predates whatever this branch changed, so a config key
/// added by HEAD is a key the BASE binary rejects at load. Measured: with the
/// arms run from the repo root, a head that added `[worktree]` to the committed
/// config made the base binary exit 1 on "unknown field", hyperfine abort on its
/// first warmup, and the whole gate answer could-not-look — produced by the
/// gate's own setup, on exactly the class of change it exists to judge.
/// The fixture every arm runs against, staged once.
///
/// **FIXTURES ARE REUSED, NOT INVENTED.** The check path materialises
/// `tests/fixtures/repos/forbid-clean` and the hook paths feed
/// `tests/fixtures/hooks/*` — the same bytes the Rust suite already pins against
/// drift. A second corpus maintained only for the benchmark would drift from the
/// one the tests assert on, and the published number would then describe an
/// input nothing else uses.
fn stage(
    files: &dyn crate::fsio::files::Files,
    repo: &Path,
    out: &Path,
) -> Result<(PathBuf, PathBuf)> {
    let fixture = repo.join("crates/batten/tests/fixtures/repos/forbid-clean");
    let hooks = repo.join("crates/batten/tests/fixtures/hooks");
    let check_repo = out.join("check-repo");
    files
        .create_dir_all_at(&check_repo)
        .context("perf: could not stage the fixture")?;
    for (from, to) in [("batten.toml.in", "batten.toml"), ("lib.rs.in", "lib.rs")] {
        files
            .copy(&fixture.join(from), &check_repo.join(to))
            .with_context(|| format!("perf: could not stage {to}"))?;
    }
    // ITS OWN REPOSITORY (5 Dec): staged under `target/perf`, a bare directory
    // resolved the checkout around it, so `check` read that clone's `.git`, its
    // branch's claim and lap receipts and its `batten.toml`, and the arm priced
    // the host's state: 1.5x instructions on #1276, base and head reading
    // different amounts of a store that grows over a branch.
    crate::gitwrite::init_on_main(&check_repo)?;
    Ok((check_repo, hooks))
}

/// The `session-start` arm's fixture (CLOUD-2840): a git repository declaring
/// one session-start row, so the hook does its real work there — spools the
/// payload, names the session and advises the dispatch, spawning nothing — and
/// the arm prices that, not an early return. `check-repo` is a repository too
/// (see [`stage`]), but declares no session-start row.
fn stage_session(files: &dyn crate::fsio::files::Files, out: &Path) -> Result<PathBuf> {
    let session = out.join("session-repo");
    files
        .create_dir_all_at(&session)
        .context("perf: could not stage the session fixture")?;
    files.replace_at(
        session.join("batten.toml"),
        "version = 1\n\n[[hook.handler]]\nid = \"perf\"\non = \"session-start\"\nrun = [\"true\"]\ntimeout_ms = 1000\n",
    )
    .context("perf: could not stage the session fixture's config")?;
    crate::gitwrite::init_on_main(&session)?;
    Ok(session)
}

/// The Rust source the commit fixture changes: a TYPICAL one, because the
/// formatter and the cfg-gated-test step now cost what the staged file costs.
///
/// Chosen by measurement, not convenience (CLOUD-2789): over the 1,353 `.rs`
/// touches of the 200 commits before 2026-11-23 (`git log -200 --numstat`), the
/// median touched file is 1,168 lines, and that file is this one (p25 453, p75
/// 2,850). `lib.rs`, the fixture's first choice, is 33,775 lines and 55 of the
/// 1,353 touches: the worst case, which [`COMMIT_WORST`] records beside it.
const COMMIT_SOURCE: &str = "crates/batten/src/hookcost.rs";

/// The largest `.rs` file in the tree, which `cargo-fmt-worst` formats so the
/// worst case a commit can pay is RECORDED rather than hidden behind the median.
/// It carries no `perf-assert` budget: rustfmt alone is 311 ms on it, and a
/// budget is a ceiling on the typical commit, not a description of this one.
const COMMIT_WORST: &str = "crates/batten/src/lib.rs";

/// The unbound TOML the commit fixture stages beside `batten.toml`, CHOSEN FROM
/// THE TREE, never named: the largest tracked root-level `.toml` that is neither
/// Batten's own config (`batten.*`, schema-bound and linted at landing) nor the
/// Cargo manifest. Which TOML a consumer edits most is a fact about their
/// repository (non-negotiable rule 1); the largest is the one whose commit-time
/// `taplo` costs most, so the arm prices the expensive commit, not a toy file.
///
/// # Errors
///
/// A checkout whose index cannot be read, or that tracks no such file.
fn commit_toml(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<String> {
    let mut best: Option<(u64, String)> = None;
    for path in crate::git::tracked_paths(&cache.env(), repo)? {
        let own = path.starts_with("batten.") || path == "Cargo.toml";
        let toml = Path::new(&path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"));
        if path.contains('/') || !toml || own {
            continue;
        }
        let Ok(meta) = cache.files().meta(&repo.join(&path)) else {
            continue;
        };
        if best.as_ref().is_none_or(|(size, _)| meta.len > *size) {
            best = Some((meta.len, path));
        }
    }
    best.map(|(_, path)| path).ok_or_else(|| {
        anyhow::anyhow!(
            "perf: the commit fixture needs a tracked root-level TOML other than `batten.*` \
             and `Cargo.toml` in {}, and there is none",
            repo.display()
        )
    })
}

/// The trunk ref the commit fixture's branch-relative steps judge against, which
/// [`stage_commit`] refuses to stage without.
const TRUNK_REF: &str = "refs/remotes/origin/main";

/// Where git leaves the message `commit-msg` is handed, relative to the clone.
const COMMIT_MESSAGE: &str = ".git/COMMIT_EDITMSG";

/// The fixture's own committer. Left to the host, the identity is whatever the
/// machine configures, and the attribution step refuses a denied one, so the
/// arm would measure a refusal on one machine and an admission on another.
const COMMIT_EMAIL: &str = "perf@example.invalid";

/// The fixture every commit-time hook arm runs against, staged once
/// (CLOUD-2789): a shared clone of `repo` carrying one staged one-line change
/// to a Rust source and to `batten.toml` — the commit that fires every default
/// `pre-commit` step — and a conventional message for `commit-msg`.
///
/// **A CLONE OF THE CHECKOUT, NOT A ONE-RULE FIXTURE**, because a hook step
/// runs against the repository being committed to: its whole config, its whole
/// workspace for `cargo fmt`, its whole index. A smaller tree would price a
/// commit nobody makes. In-process, as `git clone --shared` (objects borrowed
/// through alternates), because this module spawns no `git`.
fn stage_commit(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    out: &Path,
    toml: &str,
) -> Result<PathBuf> {
    // THE TRUNK REF IS A PRECONDITION, refused here rather than discovered by
    // hyperfine (CLOUD-2789). `cfg-gated-test-pinned`, timed here until it moved
    // to `slow` (CLOUD-2852) and still profiled in this fixture by
    // `mise run profile`, judges the branch against
    // `origin/main`, which the clone carries only where the checkout resolves it;
    // without it the step denies "diff read absent", exits 2 on the first warmup,
    // and hyperfine aborts the whole run naming the arm, not the missing ref.
    // Measured: a session that had not fetched `main` lost a 30-run baseline so.
    if crate::git::resolve_ref(&cache.env(), repo, TRUNK_REF)?.is_none() {
        anyhow::bail!(
            "perf: the commit fixture needs `{TRUNK_REF}` in {}, and it does not resolve; \
             run `git fetch origin main` first",
            repo.display()
        );
    }
    let commit = out.join("commit-repo");
    crate::gitwrite::clone_shared(&cache.env(), repo, &commit)
        .context("perf: could not clone the commit fixture")?;
    let line = [
        (COMMIT_SOURCE, "// perf: one staged line\n"),
        ("batten.toml", "# perf: one staged line\n"),
        // An unbound TOML ([`commit_toml`]), so the commit-time `taplo` step
        // (which skips the schema-bound ones) has a subject.
        (toml, "# perf: one staged line\n"),
    ];
    for (path, added) in line {
        let at = commit.join(path);
        let mut body = cache
            .files()
            .source_text_at(&at)
            .with_context(|| format!("perf: the commit fixture has no {path}"))?;
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        body.push_str(added);
        cache
            .files()
            .replace_at(&at, body)
            .with_context(|| format!("perf: could not edit {path}"))?;
    }
    crate::gitwrite::stage_paths(
        &cache.env(),
        &commit,
        &line.map(|(path, _)| path.to_owned()),
    )
    .context("perf: could not stage the commit fixture's change")?;
    let config = commit.join(".git/config");
    let mut text = cache.files().source_text_at(&config).unwrap_or_default();
    text.push_str("[user]\n\tname = perf\n\temail = ");
    text.push_str(COMMIT_EMAIL);
    text.push('\n');
    cache
        .files()
        .replace_at(&config, text)
        .context("perf: could not set the fixture identity")?;
    cache
        .files()
        .replace_at(
            commit.join(COMMIT_MESSAGE),
            "fix(perf): one staged line\n\nThe commit every commit-time hook arm judges.\n",
        )
        .context("perf: could not write the commit message")?;
    Ok(commit)
}

/// The default commit-time hk steps a `.rs`, `batten.toml` and unbound-TOML commit fires
/// (CLOUD-2789), each as hk runs it, with `batten` the binary under measurement.
///
/// **READ OFF `hk run pre-commit --plan`, NOT GUESSED**: on that commit the plan
/// includes exactly `cargo-fmt`, `taplo`, `taplo-format` and
/// `merge-conflict-markers`; `commit-msg` runs both of its steps on every
/// commit. `config-lint-pinned` and `cfg-gated-test-pinned` were in it until
/// they measured 29x and 5x the ceiling and moved to `slow` (CLOUD-2852).
/// `taplo`'s two are hk builtins whose argv is `taplo lint {{files}}` /
/// `taplo format --check --diff {{files}}` under `RUST_LOG=warn`. A commit hook
/// is a batten hook and answers to the same 100 ms ceiling, which `perf-assert`
/// holds each of these to.
///
/// `cargo-fmt-worst` is no step: it is `cargo-fmt` over [`COMMIT_WORST`], so the
/// cost of the commit that stages the largest file is on the record, unbudgeted.
///
/// Public so the case pinning each arm to the step the consumer's hook calls
/// reads that hook config from `tests/`, never from the core (rule 1).
#[must_use]
pub fn commit_arms(bin: &str, toml: &str) -> Vec<(&'static str, Vec<String>)> {
    let batten = |args: &[&str]| {
        std::iter::once(bin.to_owned())
            .chain(args.iter().map(|word| (*word).to_owned()))
            .collect::<Vec<_>>()
    };
    vec![
        // THE ROW THE HOOK CALLS, WITH ITS STAGED FILE (CLOUD-2974): the hook
        // runs `batten step run cargo-fmt -- {{files}}`, so the arm pays the
        // row's runner as a commit does, over the median and the largest file.
        (
            "cargo-fmt",
            batten(&["step", "run", "cargo-fmt", "--", COMMIT_SOURCE]),
        ),
        (
            "cargo-fmt-worst",
            batten(&["step", "run", "cargo-fmt", "--", COMMIT_WORST]),
        ),
        // Both taplo steps skip the schema-bound `batten.toml` at the commit
        // (`taplo-schema` and `taplo-format-schema` run it in `slow`,
        // CLOUD-2852), so their staged set is the unbound TOML.
        ("taplo", batten(&["step", "run", "taplo", "--", toml])),
        (
            "taplo-format",
            batten(&["step", "run", "taplo-format", "--", toml]),
        ),
        // THE COMMAND THE HOOK RUNS, never the one it replaced (CLOUD-2974): the
        // hook calls the row, and the row's runner (key, receipt, watcher,
        // carry) is what a commit waits on. Timing `batten enforce` here let a
        // 5.5 s runner through under an 837 ms arm.
        (
            "merge-conflict-markers",
            // With the staged file, as the hook passes `{{files}}`.
            batten(&["step", "run", "merge-conflict-markers", "--", COMMIT_SOURCE]),
        ),
        (
            "conventional-commit",
            batten(&["commit", "check", "--message", COMMIT_MESSAGE]),
        ),
        (
            "commit-attribution",
            batten(&["attribution", "check", "--message", COMMIT_MESSAGE]),
        ),
    ]
}

/// The data directory mise reads its installs from before [`bench`] relocates
/// the data home: `MISE_DATA_DIR`, else the XDG (or Windows) data home's
/// `mise`, else `~/.local/share/mise`.
fn mise_data_dir(cache: &crate::run_cache::ParseCache) -> Option<String> {
    if let Some(dir) = cache
        .env()
        .var("MISE_DATA_DIR")
        .map(std::ffi::OsString::from)
    {
        return Some(dir.to_string_lossy().into_owned());
    }
    let home = ["XDG_DATA_HOME", "LOCALAPPDATA"]
        .into_iter()
        .find_map(|name| cache.env().var(name))
        .map(PathBuf::from)
        .or_else(|| {
            cache
                .env()
                .var("HOME")
                .map(std::ffi::OsString::from)
                .map(|home| PathBuf::from(home).join(".local/share"))
        })?;
    Some(home.join("mise").to_string_lossy().into_owned())
}

/// One argv as the single command line hyperfine splits back into words under
/// `--shell=none`: a word carrying whitespace or a quote is single-quoted, so
/// `--rule 'test cover missing'` reaches the binary as two words, not four.
/// Every other word is passed as it was, so an arm with no such word renders
/// the line it always did.
fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|word| {
            if !word.is_empty()
                && !word
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '\'' | '"'))
            {
                word.clone()
            } else {
                format!("'{}'", word.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The release binary [`invocation`] measures, built at `repo`'s head.
fn release_head(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<PathBuf> {
    // WHY A RELEASE BUILD: the published figure is about the binary users
    // install. A debug build's startup is dominated by unoptimised code and is
    // not the number being defended, so measuring one would publish a claim
    // about an artifact that ships nowhere.
    build(cache, repo, None, "head", "release")?;
    // THE SAME NAMER THE BUILD OBEYED (CLOUD-2376). `build(repo, None, …)`
    // publishes no target directory, so the cargo child inherits this
    // process's `CARGO_TARGET_DIR` — and a literal here would read where cargo
    // was not told to write, which is the pairing that issue closed between
    // the engine's own install and lookup.
    let head_bin = crate::engine::release_build(cache, repo);
    if !cache.files().is_file(&head_bin) {
        bail!(
            "perf: {} is missing after a successful build — refusing to measure something else.",
            head_bin.display()
        );
    }
    Ok(head_bin)
}

/// One absolute measurement per invocation path (CLOUD-207), ported off
/// `mise-tasks/perf.sh` under CLOUD-1753.
///
/// # This MEASURES; it does not decide
///
/// The verdict is `perf-assert`'s, over the `perf-p95` tool record this feeds
/// through `record tool`. A measurement needs a quiet machine, a release build
/// and a couple of minutes; a decision needs none of those, so keeping them
/// apart is what lets the decision run on every commit while the measurement
/// runs where it can be trusted.
///
/// # THE SEVEN PATHS, and why each is here
///
/// `noop` is the floor — process start, clap tree, render, no config and no git
/// — so a regression there is a regression in every path at once. `check` adds
/// config load, trust resolution and a tree walk. `hook` is the path that runs
/// per mediated call. `passthrough` is the call no rule selects, which under
/// match-all is the COMMON case and must cost what looking costs and nothing
/// more. `posttool` prices the per-call capture write. `stop` is the end of
/// turn, which a turn cannot close until it returns. `wired` is what the
/// settings file actually invokes, launcher and all.
///
/// # THE COMMIT-TIME STEPS, one arm each
///
/// A commit hook is a batten hook (CLOUD-2789): every default `pre-commit` and
/// `commit-msg` step a Rust-plus-config commit fires is an arm, run as hk runs
/// it in [`stage_commit`]'s clone — see [`commit_arms`] for the list and where
/// it was read from.
///
/// # Errors
///
/// A build that fails, a missing fixture, a binary that will not answer, or an
/// arm that will not run. **A failed arm writes no records at all** — a number
/// computed from a broken run is a misleading measurement rather than a missing
/// one.
pub fn invocation(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<Vec<Record>> {
    let files = cache.files();
    let repo = &files
        .canonicalize(repo)
        .with_context(|| format!("perf: could not resolve {}", repo.display()))?;
    let head_bin = release_head(cache, repo)?;

    let out = perf_dir(cache, repo);
    let _ = files.remove_dir_all_at(&out);
    let made = files.create_dir_all_at(&out);
    made.context("perf: could not create the output directory")?;
    let (check_repo, hooks) = stage(files, repo, &out)?;
    let toml = commit_toml(cache, repo)?;
    let commit_repo = stage_commit(cache, repo, &out, &toml)?;
    let state = out.join("state");
    let state_text = state.to_string_lossy().into_owned();

    let head = head_bin.to_string_lossy().into_owned();
    let verb = mediation_verb(&cache.env(), &head_bin)?;
    let hook_argv = || {
        vec![
            head.clone(),
            verb.clone(),
            String::from("--harness"),
            String::from("claude-code"),
        ]
    };

    // DERIVED FROM THE SETTINGS FILE BY NAME, never hardcoded and never by
    // position. The measurement must not describe a wiring the repository no
    // longer has, and under match-all the file carries more than one command —
    // a positional read would publish a latency figure for a command nobody
    // waits on, which is the failure this path exists to prevent.
    let wired = wired_command(cache.files(), repo, &head_bin)?.rendered();

    let session_repo = stage_session(cache.files(), &out)?;
    let mut plan: Vec<(&str, Option<PathBuf>, Vec<String>, &Path)> = vec![
        (
            "noop",
            None,
            vec![head.clone(), String::from("--help")],
            repo.as_path(),
        ),
        (
            "check",
            None,
            vec![head.clone(), String::from("check")],
            check_repo.as_path(),
        ),
        (
            "hook",
            Some(hooks.join("claude-code.json")),
            hook_argv(),
            repo.as_path(),
        ),
        (
            "passthrough",
            Some(hooks.join("claude-code-passthrough.json")),
            hook_argv(),
            repo.as_path(),
        ),
        (
            "posttool",
            Some(hooks.join("claude-code-posttool.json")),
            hook_argv(),
            repo.as_path(),
        ),
        // THE END OF TURN (CLOUD-1480), in the staged fixture: the drain each
        // Stop detaches records the tree it runs in, so the fixture keeps the
        // drains of a hundred iterations from competing with the measurement.
        (
            "stop",
            Some(hooks.join("claude-code-stop.json")),
            hook_argv(),
            check_repo.as_path(),
        ),
        (
            "wired",
            Some(hooks.join("claude-code.json")),
            wired,
            repo.as_path(),
        ),
        // THE SESSION'S FIRST MOMENT (CLOUD-2840): the hook advises the setup
        // dispatch and returns, so the first response waits on this and no more.
        (
            "session-start",
            Some(hooks.join("claude-code-session-start.json")),
            hook_argv(),
            session_repo.as_path(),
        ),
        // A LAP AT EVERY RATCHET (CLOUD-3123): `land corpus` untriggered reads
        // its probes and the committed ratchets and starts no process.
        (
            "lap-corpus-clear",
            None,
            vec![head.clone(), String::from("land"), String::from("corpus")],
            repo.as_path(),
        ),
    ];
    // THE COMMIT-TIME HOOK STEPS (CLOUD-2789), in the commit fixture, each with
    // no stdin: hk hands a step its files on the command line.
    plan.extend(
        commit_arms(&head, &toml)
            .into_iter()
            .map(|(id, cmd)| (id, None, cmd, commit_repo.as_path())),
    );

    let mut records = Vec::new();
    for (id, input, cmd, dir) in plan {
        records.push(measure_arm(
            cache,
            dir,
            &out,
            id,
            input.as_deref(),
            &cmd,
            &state_text,
        )?);
    }
    Ok(records)
}

/// The ref the invocation-cost series lives on.
///
/// **Its own ref, not `refs/notes/commits`.** The default notes ref is what
/// `git notes` writes with no argument and what a contributor is most likely to
/// have local edits on, and a series is not a comment.
const NOTES_REF: &str = "perf";

/// The branch a measurement is allowed to describe.
const TRUNK_VAR: &str = "BENCH_TRUNK";

/// What produced the numbers, stamped into every record.
const METRIC_VAR: &str = "BENCH_METRIC";

/// Which runner produced them.
const RUNNER_VAR: &str = "BENCH_RUNNER";

/// Whether a measurement may be recorded from this checkout.
///
/// # TRUNK ONLY, and this is a refusal rather than a convention
///
/// A branch's numbers are not the trunk's: a branch may be mid-rebase, carrying
/// unlanded work, or built from a different base entirely, and a series mixing
/// the two cannot be read at all — the reader has no way to tell a step change
/// from a branch switch.
///
/// # Errors
///
/// A checkout whose branch cannot be resolved, or with no trunk to compare it to.
pub fn on_trunk(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<Option<String>> {
    // `$BENCH_TRUNK`, else the declared trunk's short name (CLOUD-2188).
    let trunk = match cache.env().var(TRUNK_VAR) {
        Some(named) => named,
        None => trunk(cache, repo, "perf record")?.short,
    };
    let branch = crate::git::current_branch(&cache.env(), repo)?;
    Ok(match branch {
        Some(ref name) if *name == trunk => None,
        Some(name) => Some(name),
        None => Some(String::from("a detached HEAD")),
    })
}

/// Append one measurement to the trunk's series (CLOUD-172), ported off
/// `mise-tasks/perf-record.sh` under CLOUD-1753.
///
/// # THE LABEL IS LOAD-BEARING
///
/// The trunk series records wall clock, while the pair gate decides on
/// instruction counts (CLOUD-2975). The two are different instruments, so the
/// record must say which one it carries: a later reader comparing a wall-clock
/// series against an instruction-count one would read the instrument change as
/// a regression.
///
/// # Errors
///
/// Records that are not records, or a note that will not land.
pub fn record_series(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    records: &str,
) -> Result<String> {
    // ONLY RECORDS. A stray line would enter the series as a datum nothing can
    // parse, and the series is read by machine as well as by eye.
    let body: Vec<&str> = records
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    if body.is_empty() {
        bail!(
            "perf record: stdin is empty — redirect `batten perf measure` to a file and read it \
             back. Nothing written."
        );
    }
    if let Some(stray) = body.iter().find(|line| !line.starts_with("path=")) {
        bail!(
            "perf record: stdin carries a line that is not a record ({stray}), so the series would \
             take a datum nothing can parse. Nothing written."
        );
    }

    let commit = crate::git::head_commit(&cache.env(), repo)?;
    let metric = env_or(cache, METRIC_VAR, "wall-clock");
    let runner = cache
        .env()
        .var(RUNNER_VAR)
        .unwrap_or_else(|| String::from("unknown-runner"));
    let note = format!("metric={metric} runner={runner}\n{}", body.join("\n"));

    crate::git::append_note(&cache.env(), repo, NOTES_REF, &commit, &note)?;

    // A POINTER, NEVER THE PAYLOAD (rule 4): the ref and the commit, so a reader
    // knows where to look. The numbers are in the note.
    Ok(format!(
        "perf record: appended a {metric} measurement to refs/notes/{NOTES_REF} for {}",
        short(&commit)
    ))
}

fn arms(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    repo: &Path,
    out: &Path,
    base_bin: &Path,
    head_bin: &Path,
    base_tree: &Path,
) -> Result<Vec<Record>> {
    let (check_repo, hooks) = stage(cache.files(), repo, out)?;

    // A HERMETIC STATE ROOT, mandatory rather than tidy: the post-tool arm
    // writes, and this task runs the BASE and HEAD binaries against one tree, so
    // a shared ambient root would leave the store in a state that depends on
    // which arm ran first — making the ratio a fact about ordering.
    let state = out.join("state");
    let state_text = state.to_string_lossy().into_owned();

    let base = base_bin.to_string_lossy().into_owned();
    let head = head_bin.to_string_lossy().into_owned();
    // ONE VERB PER BINARY, asked of that binary. `--harness` is deliberately
    // still a literal: CLOUD-1192's §2 puts the flag out of scope, and it is the
    // verb position alone that the imperative grammar moves.
    let base_verb = mediation_verb(&cache.env(), base_bin)?;
    let head_verb = mediation_verb(&cache.env(), head_bin)?;
    let hook_argv = |bin: &str, verb: &str| {
        vec![
            bin.to_owned(),
            verb.to_owned(),
            String::from("--harness"),
            String::from("claude-code"),
        ]
    };

    let wired_base = wired_command(cache.files(), base_tree, base_bin)?.rendered();
    let wired_head = wired_command(cache.files(), repo, head_bin)?.rendered();

    let plan: Vec<Arm> = vec![
        (
            "noop",
            None,
            vec![base.clone(), String::from("--help")],
            vec![head.clone(), String::from("--help")],
        ),
        (
            "check",
            None,
            vec![base.clone(), String::from("check")],
            vec![head.clone(), String::from("check")],
        ),
        (
            "hook",
            Some(hooks.join("claude-code.json")),
            hook_argv(&base, &base_verb),
            hook_argv(&head, &head_verb),
        ),
        // The pass-through arm (CLOUD-777): under match-all the engine is handed
        // every tool call, so the case a regression would hurt most is the one no
        // rule selects — and `perf-assert` budgets it.
        (
            "passthrough",
            Some(hooks.join("claude-code-passthrough.json")),
            hook_argv(&base, &base_verb),
            hook_argv(&head, &head_verb),
        ),
        // The POST-TOOL path (CLOUD-919): the arm that prices the per-call
        // capture write, and the one where the two binaries genuinely differ in
        // what they do rather than only in how fast.
        (
            "posttool",
            Some(hooks.join("claude-code-posttool.json")),
            hook_argv(&base, &base_verb),
            hook_argv(&head, &head_verb),
        ),
        // THE END OF TURN (CLOUD-1480): a turn cannot close until this returns.
        (
            "stop",
            Some(hooks.join("claude-code-stop.json")),
            hook_argv(&base, &base_verb),
            hook_argv(&head, &head_verb),
        ),
        // THE WIRED PATH (CLOUD-697): what the settings file actually invokes —
        // the number an agent waits on, and CLOUD-875's whole subject.
        (
            "wired",
            Some(hooks.join("claude-code.json")),
            wired_base,
            wired_head,
        ),
    ];

    // ONE PATH IS ONE UNIT (CLOUD-2784): a path whose two binaries and id
    // match a stored pair is not measured again, and a gate killed after some
    // paths keeps theirs, so the next run measures the rest.
    let binaries = crate::artifact::artifact_digest(cache.files(), base_bin)
        .ok()
        .zip(crate::artifact::artifact_digest(cache.files(), head_bin).ok());
    let mut records = Vec::new();
    for (id, input, base_cmd, head_cmd) in plan {
        records.extend(measured(stores, repo, binaries.as_ref(), id, || {
            hyperfine(
                cache,
                (&check_repo, out),
                id,
                input.as_deref(),
                &base_cmd,
                &head_cmd,
                &state_text,
            )
        })?);
    }
    // THE SESSION'S FIRST MOMENT (CLOUD-2840), in its own repository fixture:
    // the base binary runs every declared row inline there, the head starts
    // the setup task, and the pair is that difference.
    let session_repo = stage_session(cache.files(), out)?;
    records.extend(hyperfine(
        cache,
        (&session_repo, out),
        "session-start",
        Some(&hooks.join("claude-code-session-start.json")),
        &hook_argv(&base, &base_verb),
        &hook_argv(&head, &head_verb),
        &state_text,
    )?);
    Ok(records)
}

/// `run`'s records for path `id`, or the stored pair where the two binaries
/// (`binaries`: base digest, head digest) and `id` match one (CLOUD-2784).
/// Each measured pair is stored as it completes. With no digests, or no store,
/// every path is measured.
fn measured(
    stores: &dyn batten_facts::unit_store::Stores,
    repo: &Path,
    binaries: Option<&(String, String)>,
    id: &str,
    measure: impl FnOnce() -> Result<Vec<Record>>,
) -> Result<Vec<Record>> {
    let table = batten_facts::unit_store::PERF;
    let key = binaries.map(|(base, head)| {
        crate::tools::digest(format!("perf1\n{base}\n{head}\n{id}").as_bytes())
    });
    let units = key
        .as_ref()
        .and_then(|_| crate::record::open_units(stores, repo));
    if let (Some(units), Some(key)) = (&units, &key)
        && let Ok(Some(bytes)) = units.get(table, key.as_bytes())
        && let Some(records) = decode_records(&bytes)
    {
        return Ok(records);
    }
    let records = measure()?;
    if let (Some(units), Some(key)) = (&units, &key) {
        let _ = units.put(
            table,
            key.as_bytes(),
            encode_records(&records).as_bytes(),
            "-",
        );
    }
    Ok(records)
}

/// A pair's records as tab-separated lines: arm, path, p50, p95, mean, runs,
/// and the instruction count or `-`.
fn encode_records(records: &[Record]) -> String {
    use std::fmt::Write as _;
    records.iter().fold(String::new(), |mut text, record| {
        let _ = writeln!(
            text,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            record.arm,
            record.path,
            record.p50,
            record.p95,
            record.mean,
            record.runs,
            record
                .ir
                .map_or_else(|| String::from("-"), |ir| ir.to_string())
        );
        text
    })
}

/// [`encode_records`] read back; `None` on any line that will not parse, so a
/// torn row is measured again rather than read wrong.
fn decode_records(bytes: &[u8]) -> Option<Vec<Record>> {
    std::str::from_utf8(bytes)
        .ok()?
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let [arm, path, p50, p95, mean, runs, ir] = fields.as_slice() else {
                return None;
            };
            Some(Record {
                arm: match *arm {
                    "base" => "base",
                    "head" => "head",
                    _ => return None,
                },
                path: (*path).to_owned(),
                p50: p50.parse().ok()?,
                p95: p95.parse().ok()?,
                mean: mean.parse().ok()?,
                runs: runs.parse().ok()?,
                ir: if *ir == "-" {
                    None
                } else {
                    Some(ir.parse().ok()?)
                },
            })
        })
        .collect()
}

/// One hyperfine invocation carrying BOTH commands, so the two arms are measured
/// back to back rather than in separate runs.
///
/// `results[0]` is base and `results[1]` is head, in the order they are passed.
/// Failures are NOT ignored: hyperfine aborts on a non-zero exit unless `-i` is
/// passed, and every path exits 0 on its fixture — so ignoring failures would buy
/// nothing and would publish a binary that had started failing outright as a fast
/// number rather than a broken one.
fn hyperfine(
    cache: &crate::run_cache::ParseCache,
    (dir, out): (&Path, &Path),
    id: &'static str,
    input: Option<&Path>,
    base_cmd: &[String],
    head_cmd: &[String],
    state: &str,
) -> Result<Vec<Record>> {
    bench(
        cache,
        (dir, out),
        id,
        input,
        &[("base", base_cmd.to_vec()), ("head", head_cmd.to_vec())],
        state,
        true,
    )
}

/// One arm, measured the way a pair's arms are.
///
/// **The single-arm caller exists so there is not a second invocation.** `perf`
/// publishes an absolute figure and `perf pair` publishes a ratio, but both want
/// the same warmup, the same run count, the same `--shell=none` argv handling and
/// the same percentile reduction. Arity is the only difference, so arity is the
/// parameter.
fn measure_arm(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    out: &Path,
    id: &str,
    input: Option<&Path>,
    cmd: &[String],
    state: &str,
) -> Result<Record> {
    let mut records = bench(
        cache,
        (dir, out),
        id,
        input,
        &[("head", cmd.to_vec())],
        state,
        false,
    )?;
    records
        .pop()
        .ok_or_else(|| anyhow::anyhow!("perf: the {id} arm produced no record."))
}

/// `hyperfine` over N labelled commands, in one invocation.
///
/// One invocation rather than one per arm, because arms measured back to back in
/// a single process share a machine state that separate runs do not — which for
/// a ratio is the whole point, and for an absolute figure costs nothing.
/// The pair's fixed hyperfine arguments: warmup and runs (each overridable
/// by its variable), argv run directly (`--shell=none`), the JSON export to
/// `json`, no progress style, and `input` as every run's stdin when named.
fn hyperfine_args(
    cache: &crate::run_cache::ParseCache,
    json: &Path,
    input: Option<&Path>,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        String::from("--warmup"),
        env_or(cache, WARMUP_VAR, DEFAULT_WARMUP),
        String::from("--runs"),
        env_or(cache, RUNS_VAR, DEFAULT_RUNS),
        String::from("--shell=none"),
        String::from("--export-json"),
        json.to_string_lossy().into_owned(),
        String::from("--style"),
        String::from("none"),
    ];
    if let Some(input) = input {
        args.push(String::from("--input"));
        args.push(input.to_string_lossy().into_owned());
    }
    args
}

fn bench(
    cache: &crate::run_cache::ParseCache,
    (dir, out): (&Path, &Path),
    id: &str,
    input: Option<&Path>,
    arms: &[(&'static str, Vec<String>)],
    state: &str,
    count: bool,
) -> Result<Vec<Record>> {
    let json = out.join(format!("{id}.json"));
    let mut args = hyperfine_args(cache, &json, input);

    let single = arms.len() == 1;
    let mut arm_env: Vec<(String, String)> = Vec::new();
    let mut arm_stores: Vec<PathBuf> = Vec::new();
    let arms: Vec<(&'static str, Vec<String>)> = if id == "posttool" {
        // ONE STATE ROOT PER ARM, AND EMPTY BEFORE EVERY RUN. This is the only
        // arm whose binaries WRITE, and both would otherwise share the store: the
        // head arm's capture would then be a blob the base arm's run already
        // created, and the log both arms read would carry the other's rows. Two
        // order-dependencies at once, and neither divides out of a ratio — which
        // is the one thing `perf-compare` reads.
        let roots: Vec<String> = arms
            .iter()
            .map(|(label, _)| format!("{state}-{label}"))
            .collect();
        // THE CAPTURE STORE, NOT THE WHOLE ROOT (CLOUD-2315). Emptying the root
        // also emptied the compiled-policy cache beside the store, so every run
        // recompiled and synced all of this repository's modules — measured at
        // 182 ms of a ~250 ms reading, a cost an agent pays once per checkout and
        // the arm was publishing as the cost of every PostToolUse call. The store
        // is the only state the two arms could leak into each other through, so
        // it is the only thing emptied; warmup compiles the cache once per arm.
        let stores = roots
            .iter()
            .map(|root| {
                crate::state::repo_state_dir_under(Path::new(root), dir)
                    .map(|state_dir| state_dir.join("captures").to_string_lossy().into_owned())
            })
            .collect::<Result<Vec<String>>>()?;
        arm_stores.extend(stores.iter().map(PathBuf::from));
        args.push(String::from("--prepare"));
        args.push(format!("rm -rf {}", stores.join(" ")));
        if single {
            // ONE ARM, ITS ROOT IN THE MEASURING PROCESS'S ENVIRONMENT rather
            // than an `env` exec the hook call never pays: see [`unprefixed`].
            arm_env.extend(roots.first().map_or_else(Vec::new, |root| state_env(root)));
            arms.to_vec()
        } else {
            arms.iter()
                .zip(&roots)
                .map(|((label, cmd), root)| (*label, state_prefixed(root, cmd).rendered()))
                .collect()
        }
    } else {
        arms.to_vec()
    };
    let arms: Vec<(&'static str, Vec<String>)> = if single {
        arms.into_iter()
            .map(|(label, cmd)| {
                let (env, cmd) = unprefixed(dir, cmd);
                arm_env.extend(env);
                (label, cmd)
            })
            .collect()
    } else {
        arms
    };

    for (_, cmd) in &arms {
        args.push(command_line(cmd));
    }

    let mut env = vec![
        (String::from("XDG_DATA_HOME"), state.to_owned()),
        (String::from("APPDATA"), state.to_owned()),
        (String::from("LOCALAPPDATA"), state.to_owned()),
    ];
    // MISE'S INSTALLS STAY WHERE THEY ARE (CLOUD-2789). mise keeps them under
    // the data home relocated above, so a commit arm running `mise run` would
    // find none and install the whole toolchain into the scratch root inside its
    // first timed run — measured: it began downloading every pinned tool.
    if let Some(data) = mise_data_dir(cache) {
        env.push((String::from("MISE_DATA_DIR"), data));
    }
    let shared = env.clone();
    // After the defaults, so a single arm's own root wins over them.
    env.extend(arm_env);
    if !run(cache, dir, Tool::Hyperfine, &args, &env, None)?.success() {
        bail!("perf-pair: measuring the {id} pair failed. No measurement.");
    }

    let text = cache
        .files()
        .source_text_at(&json)
        .with_context(|| format!("perf-pair: could not read the {id} pair. No measurement."))?;
    let parsed: batten_facts::json::Value = batten_facts::json::from_str(&text)
        .with_context(|| format!("perf-pair: the {id} pair did not parse. No measurement."))?;
    let results = parsed
        .get("results")
        .and_then(batten_facts::json::Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("perf-pair: the {id} pair carried no results."))?;

    arms.iter()
        .enumerate()
        .map(|(index, (label, cmd))| {
            let result = results.get(index).ok_or_else(|| {
                anyhow::anyhow!("perf: the {id} measurement is missing its {label} arm.")
            })?;
            let mut measured = record(label, id, result)?;
            if count {
                // THE NUMBER THE PAIR IS DECIDED ON (CLOUD-2975), taken after
                // the wall run so the two never share the machine.
                let invocation = Invocation::from_rendered(cmd);
                let arm = CountedArm {
                    id,
                    label,
                    input,
                    invocation: &invocation,
                    store: arm_stores.get(index).map(PathBuf::as_path),
                };
                measured.ir = self::count(cache, dir, out, &arm, &shared)?;
            }
            Ok(measured)
        })
        .collect()
}

/// `env VAR=… <argv>`, which is how a per-arm environment is supplied at all:
/// `--shell=none` runs argv directly, so it can only come from a prefix. The
/// extra exec is identical on both arms and divides out of the ratio.
fn state_prefixed(state: &str, argv: &[String]) -> Invocation {
    Invocation {
        dir: None,
        env: state_env(state),
        argv: argv.to_vec(),
    }
}

/// The environment that points an arm's state at `state`.
fn state_env(state: &str) -> Vec<(String, String)> {
    // THE ISOLATION IS `arm::Isolation`'s, and stating it there is what makes it
    // behaviour rather than setup (CLOUD-1714): every state-writing name is set
    // together, so a caller cannot point one at a scratch root and leave the
    // rest ambient. This is the benchmarking tool's view of that one
    // declaration, as a prefix or as its own process environment.
    crate::arm::Isolation::at(state)
        .env()
        .into_iter()
        // The benchmarking arms deliberately keep the ambient home: they
        // measure a repository checkout, and relocating `HOME` would move the
        // toolchain out from under the binary being measured. The other three
        // are what carry per-arm state.
        .filter(|(name, _)| name != "HOME")
        .collect()
}

/// A single arm's `env` prefix as the measuring process's own environment, and
/// the argv after it (2026-11-16, the owner's answer in `.batten/asked.jsonl`).
///
/// AN ABSOLUTE ARM MEASURES WHAT A HOOK CALL COSTS, and no hook call pays an
/// `env` exec: the settings file invokes the binary itself. Measured on the
/// runner, the prefix added ~2.5 ms to `posttool` and `wired` over the arms that
/// run the binary directly, ~0.3 ms locally. A pair keeps the prefix, where it is
/// paid by both arms and divides out of the ratio.
///
/// `-C<dir>` is dropped only where it names the directory the arm already runs
/// in; any other prefix is left as it is, measured as before.
fn unprefixed(dir: &Path, argv: Vec<String>) -> (Vec<(String, String)>, Vec<String>) {
    if argv.first().map(String::as_str) != Some("env") {
        return (Vec::new(), argv);
    }
    let here = dir.to_string_lossy();
    let mut env = Vec::new();
    let mut rest = argv.iter().skip(1).peekable();
    while let Some(word) = rest.peek() {
        if let Some(cwd) = word.strip_prefix("-C") {
            if cwd != here {
                return (Vec::new(), argv);
            }
        } else if let Some((name, value)) = word.split_once('=')
            && !name.is_empty()
            && !name.starts_with('-')
        {
            env.push((name.to_owned(), value.to_owned()));
        } else {
            break;
        }
        rest.next();
    }
    let rest: Vec<String> = rest.cloned().collect();
    if rest.is_empty() {
        return (Vec::new(), argv);
    }
    (env, rest)
}

/// One arm's record, with `perf`'s own percentile convention.
///
/// Reads hyperfine 2's export (schema version 2, CLOUD-2980): one entry per run
/// under `measurements`, each metric an object whose `value` is in seconds for a
/// time, and hyperfine's own mean under `summary.time_wall_clock`. The 1.x keys
/// `times` and `mean` no longer exist, so a 1.x export is reported as carrying no
/// times rather than read under a shape it does not have.
fn record(arm: &'static str, id: &str, result: &batten_facts::json::Value) -> Result<Record> {
    let times: Vec<f64> = result
        .get("measurements")
        .and_then(batten_facts::json::Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("perf-pair: the {id} {arm} arm carried no times."))?
        .iter()
        .filter_map(|run| {
            run.pointer("/time_wall_clock/value")
                .and_then(batten_facts::json::Value::as_f64)
        })
        .collect();
    if times.is_empty() {
        bail!("perf-pair: the {id} {arm} arm carried no times.");
    }
    let mean = result
        .pointer("/summary/time_wall_clock/mean")
        .and_then(batten_facts::json::Value::as_f64)
        .ok_or_else(|| anyhow::anyhow!("perf-pair: the {id} {arm} arm carried no mean."))?;
    summarise(arm, id, &times, Some(mean))
}

/// A set of SECOND-valued samples reduced to one [`Record`], in milliseconds.
///
/// Extracted from [`record`] rather than re-derived beside it, because the
/// percentile convention is the thing two readings must share: `perf-compare`
/// decides on `p50`, so a second measurement rounding or indexing differently
/// would produce records that look comparable and are not. `mean` is optional
/// only because hyperfine reports its own and an in-process arm has none to
/// quote — the fallback is the arithmetic mean of the same samples.
fn summarise(
    arm: &'static str,
    id: &str,
    // A SLICE since CLOUD-1714: `arm::percentile` takes the series by value
    // because it sorts it, so both readings clone and this signature consumed
    // nothing. Borrowing says that.
    times: &[f64],
    reported_mean: Option<f64>,
) -> Result<Record> {
    if times.is_empty() {
        bail!("perf: the {id} {arm} arm carried no times.");
    }
    let n = times.len();

    // THE PERCENTILE REDUCTION IS `arm`'s, and this is one of the four copies
    // CLOUD-1714 collapsed into it. `arm::percentile` sorts the series itself,
    // so the shape where an unsorted series reaches a quantile is not
    // representable here any more.
    let (Some(p50), Some(p95)) = (
        crate::arm::percentile(times.to_vec(), 50, 100, f64::total_cmp),
        crate::arm::percentile(times.to_vec(), 95, 100, f64::total_cmp),
    ) else {
        bail!("perf: the {id} {arm} arm carried no times.");
    };

    #[expect(
        clippy::cast_precision_loss,
        reason = "a sample count is a small integer and this is a divisor, not a measurement"
    )]
    let mean = reported_mean.unwrap_or_else(|| times.iter().sum::<f64>() / n as f64);

    Ok(Record {
        arm,
        path: id.to_owned(),
        p50: p50 * 1000.0,
        p95: p95 * 1000.0,
        mean: mean * 1000.0,
        runs: n,
        ir: None,
    })
}

// ---------------------------------------------------------------------------
// The acquisition sweep (CLOUD-935), ported out of `bench/acquisition/sweep.py`
// under CLOUD-1229.
// --- the verdict over a pair, and the composition (CLOUD-1163 unit 10) -------
//
// Ported off `mise-tasks/perf-compare.sh` and `mise-tasks/perf-gate.sh`, which are
// deleted in the same delta. It lives beside `pair` for the reason the sweep does
// below: the record shape is a CONTRACT, and a reader in another module is a
// second spelling of it that can disagree with the writer.
//
// THE COMPOSITION STOPS BEING A PIPELINE, WHICH RETIRES THE DEFECT `perf-gate.sh`
// SPENT ITS HEADER GUARDING AGAINST. That program redirected through a temporary
// file and greppped `^arm=`, because `perf-pair | perf-compare` would hand the
// pipeline the GATE's exit status alone — so a measurement that failed outright
// arrived as empty stdin and was reported as could-not-look, the right code for
// the wrong reason. In process there is no pipeline, no temporary file and no
// grep: `gate` holds `Outcome` as a value and matches on it, so a skip and a
// failed measurement are different variants rather than two readings of one
// stream.

/// The ratio a path may reach before it is a regression.
///
/// **Measured, not chosen** (2026-08-11, a 4-core `x86_64` container): the identical
/// binary as both arms, 100 runs each after 10 warmups, ten repeats across three
/// paths — 30 ratios of a comparison that by construction measures nothing. They
/// spread 0.966 to 1.102. So a 10% swing is what this experiment produces when
/// NOTHING changed, and a threshold near 1.10 would be a coin flip.
///
/// 1.30 clears that measured maximum with room for a busier runner. The asymmetry
/// is deliberate: a false failure costs a confused author and, repeated, gets the
/// gate switched off, while a regression small enough to slip under 1.30 is caught
/// by the trunk series instead. Re-measure with `perf pair --null`.
const REGRESSION_RATIO: f64 = 1.30;

/// The measured null maximum of the INSTRUCTION ratio (CLOUD-2975): 40
/// alternating identical-binary pairs over 8 paths, plus the same-arm spread
/// runs, on `bcd545c83`, 2 Dec 2026. The worst was 1.000890 (`wired`, the same
/// binary twice with ASLR off), rounded up to the next 0.001. Re-derived
/// through this module's own `perf pair --null` and `count`, five runs and 40
/// pairs, all counted: worst 1.0006204 (`wired`), under the same 1.001. It replaces the
/// wall-time n=30 null that spread 0.966 to 1.102. **Reported, never compared
/// against** — it is in the refusal so a reader can see the threshold is clear
/// of the noise. Re-measure with `perf pair --null`.
const NOISE_FLOOR: f64 = 1.001;

/// The environment override on the threshold, kept from the shell so the floor
/// stays re-measurable without an edit.
const REGRESSION_RATIO_VAR: &str = "BENCH_REGRESSION_RATIO";

/// One parsed `arm=` record. Separate from [`Record`] because a record READ is a
/// different object from a record WRITTEN: the writer knows its arm as a
/// `&'static str` and this cannot.
#[derive(Debug, Clone, PartialEq)]
struct Paired {
    arm: String,
    path: String,
    p50: f64,
    /// The arm's instruction count (CLOUD-2975): `None` for `ir=none` or a
    /// record with no `ir=` key, which is an arm whose counted run did not exit 0.
    ir: Option<u64>,
}

/// What the comparison decided.
#[derive(Debug, Default, PartialEq)]
pub struct Comparison {
    /// Paths past their limit, rendered as the refusal's pointer lines.
    pub regressed: Vec<String>,
    /// The threshold actually applied, for the summary line.
    pub threshold: f64,
    /// Every compared path's wall p50 ratio, and every path whose base arm had
    /// no instruction count: printed on stderr, deciding nothing (CLOUD-2975).
    pub reported: Vec<String>,
}

impl Comparison {
    /// The one-line summary. Every path is judged at the one threshold: no
    /// dated exemption raises a path's bar (CLOUD-2973).
    #[must_use]
    pub fn summary(&self) -> String {
        let threshold = self.threshold;
        format!("perf-compare: every measured path is within {threshold}x of the merge base")
    }
}

/// `perf compare`'s one clean-run line — the only thing this verb writes to the
/// data channel, and only on the arm where nothing regressed. Every other
/// reading it produces (reported, regressed) goes to stderr beside the
/// refusals, which is why the trait sees one line rather than three.
///
/// The verb declares no `-J` (`surface.rs`), and that is unchanged here:
/// CLOUD-371 unifies which types may reach `out`, never which verbs offer a
/// data document.
///
/// Forwards to [`Comparison::summary`] rather than restating it.
impl crate::output::Line for Comparison {
    fn line(&self) -> String {
        Comparison::summary(self)
    }
}

fn parse_field<'a>(words: &[&'a str], key: &str) -> Option<&'a str> {
    words
        .iter()
        .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
}

/// Read the paired records, refusing anything that is not one.
///
/// # Errors
///
/// Empty input, or a non-blank line that is not a record. **Noise in a stream that
/// carries verdict input is could-not-look, never a pass** — a reader that skipped
/// what it did not understand would compare whatever happened to parse.
fn parse_pairs(input: &str) -> Result<Vec<Paired>> {
    if input.trim().is_empty() {
        return Err(UsageError::raise(
            "perf-compare: stdin is empty — redirect `mise run perf-pair` to a file and read \
             it back. No verdict."
                .to_owned(),
        ));
    }
    let mut records = Vec::new();
    let mut malformed = Vec::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let number = index + 1;
        if !line.starts_with("arm=") {
            malformed.push(number);
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let arm = parse_field(&words, "arm").unwrap_or_default();
        let path = parse_field(&words, "path").unwrap_or_default();
        let p50 = parse_field(&words, "p50").unwrap_or_default();
        // `ir=` is plain decimal `u64` or `none`; an absent key reads as `none`,
        // anything else is a malformed line (CLOUD-2975).
        let ir = match parse_field(&words, "ir") {
            None | Some("none") => Ok(None),
            Some(raw) => raw.parse::<u64>().map(Some).map_err(|_| ()),
        };
        // `p50 == "0"` is refused with the same words the shell used: a zero
        // denominator is not a measurement, and dividing by it would produce an
        // infinity that reads as a catastrophic regression.
        let value = p50.parse::<f64>();
        let ok = matches!(arm, "base" | "head")
            && !path.is_empty()
            && p50 != "0"
            && value.as_ref().is_ok_and(|parsed| parsed.is_finite());
        match (ok, value, ir) {
            (true, Ok(p50), Ok(ir)) => records.push(Paired {
                arm: arm.to_owned(),
                path: path.to_owned(),
                p50,
                ir,
            }),
            _ => malformed.push(number),
        }
    }
    if !malformed.is_empty() {
        let pointers = malformed
            .iter()
            .map(|number| {
                format!(
                    "  stdin:{number}: not an `arm=<base|head> path=<id> p50=… p95=… mean=… \
                     runs=… [ir=<n|none>]` record"
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        return Err(UsageError::raise(format!(
            "perf-compare: stdin carries lines that are not paired records, so no comparison \
             is possible:\n{pointers}"
        )));
    }
    Ok(records)
}

/// Decide the ratios.
///
/// **Instructions, not wall time (CLOUD-2975).** A shared container moved one
/// path's wall p50 from 1.107x to 1.426x between two runs of the same code, past
/// the threshold either way; cachegrind's instruction count spread under 0.001%
/// on the same host. So the ratio decided is `head.ir / base.ir`, and the wall
/// p50 ratio is printed for every compared path and decides nothing.
///
/// A head with no count is could-not-look. A base with no count beside a counted
/// head is `base uncountable`: reported, never refused, because every base
/// commit before the `use-libc-auxv` fix crashes under valgrind on `wired`.
///
/// # Errors
///
/// Anything that means no comparison happened: unreadable input, no `head` arm, or
/// a head path the base never measured. **An unpaired path is could-not-look,
/// never a pass** — it means the base build failed to measure that path, and
/// reporting green over a comparison that did not happen is the partial-coverage
/// false green this repository keeps re-meeting.
pub fn compare(cache: &crate::run_cache::ParseCache, input: &str) -> Result<Comparison> {
    let records = parse_pairs(input)?;
    let threshold = threshold_from(cache.env().var(REGRESSION_RATIO_VAR).as_deref());

    let heads: Vec<&Paired> = records.iter().filter(|row| row.arm == "head").collect();
    if heads.is_empty() {
        return Err(UsageError::raise(
            "perf-compare: no `head` measurements on stdin — the driver produced no arm to \
             judge. No verdict."
                .to_owned(),
        ));
    }

    let mut decided = Comparison {
        threshold,
        ..Comparison::default()
    };
    for head in heads {
        let Some(base) = records
            .iter()
            .find(|row| row.arm == "base" && row.path == head.path)
        else {
            return Err(UsageError::raise(format!(
                "perf-compare: path '{}' was measured on head but not on base, so it was \
                 never compared. No verdict.",
                head.path
            )));
        };
        let wall = round3(head.p50 / base.p50);
        decided.reported.push(format!(
            "perf-compare: wall {} p50 {}ms -> {}ms ({wall}x), reported, not gated",
            head.path,
            round2(base.p50),
            round2(head.p50)
        ));
        let Some(head_ir) = head.ir else {
            return Err(UsageError::raise(format!(
                "perf-compare: path '{}' has no instruction count on head, so it was never \
                 compared. No verdict.",
                head.path
            )));
        };
        let Some(base_ir) = base.ir else {
            decided
                .reported
                .push(format!("perf-compare: {} base uncountable", head.path));
            continue;
        };
        let ratio = ir_ratio(head_ir, base_ir);
        if ratio > threshold {
            decided.regressed.push(format!(
                "  {}: base ir={base_ir} -> head ir={head_ir} ({ratio}x); wall p50 {}ms -> {}ms",
                head.path,
                round2(base.p50),
                round2(head.p50)
            ));
        }
    }
    Ok(decided)
}

/// The threshold [`compare`] applies: the override where it is a positive
/// finite ratio, else [`REGRESSION_RATIO`].
///
/// Split from its environment read for [`parse_ns`]'s reason: a case that had
/// to export the variable would be asserting over process-global state.
fn threshold_from(raw: Option<&str>) -> f64 {
    raw.and_then(|raw| raw.parse::<f64>().ok())
        .filter(|parsed| parsed.is_finite() && *parsed > 0.0)
        .unwrap_or(REGRESSION_RATIO)
}

/// The refusal's own opening line, which names the threshold AND the measured
/// noise floor so a reader can see the one is clear of the other.
#[must_use]
pub fn regression_header(threshold: f64) -> String {
    format!(
        "perf-compare: an invocation path is measurably slower than the merge base \
         (threshold {threshold}x, measured noise floor {NOISE_FLOOR}x):"
    )
}

/// What `gate` composed: the pair, then the verdict over it.
#[derive(Debug)]
pub enum Gate {
    /// Nothing to compare — the binary cannot have changed on this branch.
    Skipped(String),
    /// The pair was measured and judged.
    Judged(Comparison),
}

/// `perf pair` and `perf compare`, composed — the one name `verify` and CI call.
///
/// # Errors
///
/// Whatever [`pair`] or [`compare`] could not do. Every one is a property of the
/// CHECKOUT rather than a verdict about the branch, and the caller maps it to a
/// could-not-look rather than to a regression.
pub fn gate(cache: &crate::run_cache::ParseCache, repo: &Path, options: Options) -> Result<Gate> {
    match pair(cache, repo, options)? {
        // A SKIP IS A PASS, NOT AN EMPTY MEASUREMENT. `pair` has already
        // established that the binary cannot have changed, and handing an empty
        // stream to `compare` would turn a sound skip into a could-not-look —
        // which is exactly what the shell's `grep '^arm='` was there to prevent.
        Outcome::Skipped(reason) => Ok(Gate::Skipped(reason)),
        Outcome::Measured(records) => {
            let rendered = records
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            Ok(Gate::Judged(compare(cache, &rendered)?))
        }
    }
}

// ---------------------------------------------------------------------------
//
// WHY IT LIVES HERE RATHER THAN IN ITS OWN MODULE, and it is the same argument
// `policy/spawn-adapters.rego` already writes down for `perf`: this is a harness
// whose whole subject is what an EXTERNAL process costs, so the spawns are the
// thing rather than an implementation of it. That table places `perf` and is a
// protected path; a sibling module would be an unplaced spawning module and
// `spawn place missing` would refuse it. Sharing the module is also what stops a
// second percentile convention, a second record shape and a second hyperfine
// invocation from existing — `perf-compare`'s reading is a contract, and two
// spellings of it can disagree.
//
// WHY IT IS NOT A SCRIPT ANY MORE. The predecessor was 327 lines of Python driven
// by a one-line task body, and its own header explained that the shape was forced:
// this consumer's retirement ratchet refuses ADDING an authored shell rule, so the
// measurement went to the one language that ratchet does not watch. A second
// author read that header and added a third instance for the identical stated
// reason (CLOUD-1208). A ratchet's subject is authored shell because that is what
// it was built to retire; that is a statement about its reach, never a licence for
// what sits beside it (CLOUD-1229). So the growth path closes here, and the
// unpinned interpreter goes with it — the toolchain pin never declared one, so
// every such helper ran under whatever the host happened to have.

/// The sweep's own knobs, in `perf`'s `BENCH_*` spelling so a caller who already
/// knows how to turn that task down does not learn a second vocabulary.
const NS_VAR: &str = "BENCH_NS";
const NULL_PAIRS_VAR: &str = "BENCH_NULL_PAIRS";
const BIN_VAR: &str = "BENCH_BIN";

/// The conventional build path, which only a test still spells: the sweep reads
/// `engine::release_build` (CLOUD-2376), and the case below writes its scratch
/// build here, inside the scratch repository by construction.
#[cfg(test)]
const DEFAULT_BIN: &str = "target/release/batten";

/// The sweep, and its FIRST entry is the ratio base.
///
/// ONE, NOT ZERO, and that correction is the difference between measuring
/// acquisition and measuring "does this tree have a policy row at all". A zero
/// arm carries no rule, so the step from it to any other arm bundles the fixed
/// cost of registering a bundle, compiling a module and evaluating it in with the
/// reads — measured, that step alone read 1.367 at N=16, which would have been
/// published as a per-document cost it is mostly not. Basing the ratios on a tree
/// that already has exactly one rule and one document holds every fixed term
/// constant, so the only thing differing between arms is how many paths that one
/// row declares.
///
/// 256 is chosen to be past the point where a per-document term, if there is one,
/// has to be visible above a ~5 ms process start: at 256 even a 10 µs read is
/// 2.5 ms. `BENCH_NS=0,…` still works and gives the no-policy reference, which is
/// a different question and is not what the verdict is read off.
const DEFAULT_NS: &str = "1,16,64,256";

/// How many identical pairs the null is taken over. Five rather than one, because
/// a single ratio is a point and the sweep has to be read against a WIDTH.
const DEFAULT_NULL_PAIRS: &str = "5";

/// One module, whose body reads whatever was declared. Iterating `documents`
/// rather than naming a path keeps the module identical across every arm, so the
/// only thing differing between arms is the row's declaration.
const SWEEP_MODULE: &str = "package batten.acquisition\n\
     \n\
     import rego.v1\n\
     \n\
     rules contains \"acquisition-bench\"\n\
     \n\
     violation contains {\n\
     \t\"rule\": \"acquisition-bench\",\n\
     \t\"verdict\": \"acquisition bench probe\",\n\
     \t\"subjects\": [{\"path\": path}],\n\
     } if {\n\
     \tsome path, doc in input.tree.documents\n\
     \tdoc.stray\n\
     }\n";

/// The verdict row the module's token needs, because `[[verdict]]` runs in both
/// directions: a raised token no row declares fails the load, and a declared row
/// nothing raises fails it too.
const SWEEP_AUTHORITY_HEAD: &str = r#"version = 1

[[verdict]]
id = "acquisition bench probe"
gloss = "the bench fixture declared a document carrying the sentinel key"
class = """
A generated fixture for CLOUD-935's acquisition sweep. It is never raised: the
documents carry no sentinel, so the run is clean and the number is about reading
rather than about rendering findings.
"""

[[verdict.route]]
id = "regenerate the fixture"
kind = "document"
target = "batten.toml"
"#;

/// One sweep's reading: the arms, the ratios taken over them, the null spread
/// they must be read against, and the per-document term that is the number the
/// verdict is actually about.
///
/// Rendering lives here rather than at the dispatch, so §6 byte-stability has one
/// author. The arm lines are [`Record`]'s own shape, unchanged: a second record
/// spelling is what `perf-compare`'s frozen reading exists to make unwritable.
#[derive(Debug)]
pub struct Sweep {
    arms: Vec<Record>,
    ratios: Vec<(String, f64)>,
    nulls: Vec<f64>,
    per_document: Option<(f64, usize)>,
}

/// `head / base` rounded half up to three places, in integers so no count is
/// cast to a float; a ratio past `u32::MAX` thousandths saturates, which is a
/// regression at any threshold.
fn ir_ratio(head: u64, base: u64) -> f64 {
    let base = u128::from(base.max(1));
    let thousandths = (u128::from(head) * 1000 + base / 2) / base;
    f64::from(u32::try_from(thousandths).unwrap_or(u32::MAX)) / 1000.0
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

impl std::fmt::Display for Sweep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for record in &self.arms {
            writeln!(f, "{record}")?;
        }
        for (label, value) in &self.ratios {
            writeln!(f, "ratio={label} value={:.3}", round3(*value))?;
        }
        for (pair, value) in self.nulls.iter().enumerate() {
            writeln!(f, "ratio=null{pair} value={:.3}", round3(*value))?;
        }
        if !self.nulls.is_empty() {
            let low = self.nulls.iter().copied().fold(f64::INFINITY, f64::min);
            let high = self.nulls.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            writeln!(
                f,
                "null-spread low={:.3} high={:.3} pairs={}",
                round3(low),
                round3(high),
                self.nulls.len()
            )?;
        }
        // THE PER-DOCUMENT TERM, which is the number the verdict is actually
        // about. Reported rather than left to a reader with a calculator, and
        // taken across the widest span in the sweep because that is where the
        // fixed terms matter least. Microseconds, since milliseconds would round
        // it to nothing.
        if let Some((per_document, span)) = self.per_document {
            writeln!(f, "per-document us={per_document:.2} over={span} documents")?;
        }
        Ok(())
    }
}

/// Measure tree-surface acquisition cost as the declared-document count scales.
///
/// # The experiment, and the confound it is built to avoid
///
/// ONE rule, ONE bundle, ONE module — and the row's `documents` array is what
/// grows. A row PER document would have made every step of the sweep add a module
/// compile and an evaluation beside each read, so the curve would price four
/// things and get reported as one. Holding everything but the declared path count
/// fixed is what leaves acquisition as the only term that moves.
/// `crates/batten/tests/it/document_read_count.rs::one_row_declaring_n_paths_acquires_n_documents`
/// pins that the engine really does acquire once per declared path under exactly
/// this shape, because a sweep over a variable the engine ignores would still
/// draw a tidy curve.
///
/// # The null is not optional
///
/// Two IDENTICAL trees at the largest N, measured as a separate pair. Its ratio
/// is 1.0 plus pure noise by construction, which is what makes the spread a
/// measured quantity rather than a number in a comment — exactly how
/// `perf pair --null` derived the 0.966–1.102 spread `perf-compare`'s 1.30
/// threshold clears. A sweep number inside the null spread has measured "no
/// effect", and that is a result rather than a failure to deliver.
///
/// # Errors
///
/// Every failure here is a property of the CHECKOUT rather than a verdict about
/// acquisition — a missing instrument, a binary nobody built, a fixture that
/// would not initialise — and each is an error rather than an empty measurement,
/// for [`pair`]'s reason.
pub fn acquire(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<Sweep> {
    // ABSOLUTE FROM HERE DOWN, for `pair`'s measured reason: every arm runs
    // hyperfine with the FIXTURE tree as its working directory, so a relative
    // binary path resolves against the fixture and hyperfine dies before it times
    // anything.
    let repo = &cache
        .files()
        .canonicalize(repo)
        .with_context(|| format!("perf-acquire: could not resolve {}", repo.display()))?;

    let binary = release_binary(cache, repo)?;

    let ns = declared_ns(cache)?;
    let out = acquire_out_dir(cache, repo)?;
    let null_pairs: usize = env_or(cache, NULL_PAIRS_VAR, DEFAULT_NULL_PAIRS)
        .parse()
        .with_context(|| format!("perf-acquire: {NULL_PAIRS_VAR} is not a count"))?;

    // THE SWEEP, measured back to back on one machine so the noise the ratios
    // divide out is the same noise.
    let mut arms = Vec::new();
    let mut p50s = Vec::new();
    for n in &ns {
        let tree = out.join(format!("tree-{n}"));
        sweep_fixture(cache.files(), &tree, *n)?;
        let record = measure_one(
            cache,
            "acquire",
            &format!("acquire-{n}"),
            &tree,
            &out,
            &binary,
        )?;
        p50s.push(record.p50);
        arms.push(record);
    }

    // THE NULL, AND IT IS A SPREAD RATHER THAN A NUMBER. Two identical trees at
    // the largest N, built separately so each comparison is between two arms
    // rather than an arm against itself — repeated, because ONE null ratio says
    // nothing about how wide the noise is and a sweep ratio can only be read
    // against a width.
    let largest = ns.iter().copied().max().unwrap_or_default();
    let mut nulls = Vec::new();
    for pair in 0..null_pairs {
        let mut sides = Vec::new();
        for side in ["a", "b"] {
            let id = format!("null{pair}-{side}");
            let tree = out.join(&id);
            sweep_fixture(cache.files(), &tree, largest)?;
            let record = measure_one(cache, "null", &id, &tree, &out, &binary)?;
            sides.push(record.p50);
            arms.push(record);
        }
        nulls.push(null_ratio(pair, sides[0], sides[1])?);
    }

    let (ratios, per_document) = sweep_terms(&ns, &p50s, largest)?;
    Ok(Sweep {
        arms,
        ratios,
        nulls,
        per_document,
    })
}

/// One null pair's ratio, its second side over its first.
///
/// Split from [`acquire`] so the arithmetic is exercisable without the
/// benchmark runner the readings come from, which the `windows` job lacks.
///
/// # Errors
///
/// A first side that measured zero, over which no ratio can be taken.
fn null_ratio(pair: usize, first: f64, second: f64) -> Result<f64> {
    if first <= 0.0 {
        bail!("perf-acquire: null pair {pair} measured zero, so no ratio can be taken.");
    }
    Ok(second / first)
}

/// [`Sweep::ratios`] and [`Sweep::per_document`], as [`sweep_terms`] derives
/// them.
type SweepTerms = (Vec<(String, f64)>, Option<(f64, usize)>);

/// The sweep's ratios against its FIRST point, and the per-document term
/// across its widest span (`None` where the sweep spans no documents).
///
/// Split from [`acquire`] for [`null_ratio`]'s reason.
///
/// # Errors
///
/// A base arm that measured zero, over which no ratio can be taken.
fn sweep_terms(ns: &[usize], p50s: &[f64], largest: usize) -> Result<SweepTerms> {
    let base = *p50s.first().unwrap_or(&0.0);
    if base <= 0.0 {
        bail!("perf-acquire: the base arm measured zero, so no ratio can be taken.");
    }
    let ratios = ns
        .iter()
        .zip(p50s)
        .skip(1)
        .map(|(n, p50)| (format!("acquire-{n}/acquire-{}", ns[0]), p50 / base))
        .collect();

    let span = largest.saturating_sub(ns[0]);
    let per_document = (span > 0).then(|| {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a declared-document count is a small integer and this is a divisor, not a measurement"
        )]
        let width = span as f64;
        ((p50s[p50s.len() - 1] - base) * 1000.0 / width, span)
    });
    Ok((ratios, per_document))
}

// ---------------------------------------------------------------------------
// The config-load reading (CLOUD-1291).
// ---------------------------------------------------------------------------
//
// WHY IT LIVES HERE, and it is the acquisition sweep's argument one measurement
// over: `Record` is a CONTRACT with two frozen callers (`perf-compare` parses it,
// `perf-gate` greps `^arm=`), and the percentile convention behind `p50` is the
// thing two readings have to share before their numbers can be put side by side.
// A bench with its own struct and its own idea of a median produces records that
// look comparable and are not.
//
// WHAT MAKES THIS ARM DIFFERENT from every other one in this module: it spawns
// NOTHING. There is no hyperfine, no binary to build, no fixture tree. The
// subject is one function call in this process, which is also why CLOUD-1291
// forbids pricing it through a CLI verb — measured, `batten config show` is
// insensitive to config size, so the verb's 29 ms of startup swallows the answer.

/// The default sample count. Large enough that a sub-millisecond call is not
/// being timed against the clock's own resolution, small enough that the whole
/// reading is seconds.
const DEFAULT_LOAD_SAMPLES: &str = "200";

/// The environment override for it.
const LOAD_SAMPLES_VAR: &str = "BENCH_LOAD_SAMPLES";

/// Price [`crate::config::load`] over one committed authority.
///
/// # The experiment
///
/// Three arms over the same file, back to back in one process so the noise the
/// ratios divide out is the same noise:
///
/// * `load` — the whole of what the harness calls: read plus parse plus every
///   `validate` pass.
/// * `parse` — the same text already in memory, so the difference between the two
///   is the READ rather than a guess about it.
/// * `load-null` — `load` again. Its ratio against the first is 1.0 plus pure
///   noise by construction, which is what makes the spread a measured quantity
///   rather than a number in a comment.
///
/// # Reading it
///
/// The arm records are per-call milliseconds, so the `mean` on the `load` arm IS
/// the per-call cost the row asks for. Multiply by the harness's call count to
/// get the suite delta, and read that against the null spread: a saving inside it
/// has measured no effect, and recording that is the row's sanctioned outcome.
///
/// # Errors
///
/// A file that cannot be read or does not parse — properties of the checkout
/// rather than verdicts about the cost — and a sample count that is zero or
/// unparseable. Never an empty measurement reported as a reading.
pub fn config_load(cache: &crate::run_cache::ParseCache, path: &Path) -> Result<Sweep> {
    let samples: usize = env_or(cache, LOAD_SAMPLES_VAR, DEFAULT_LOAD_SAMPLES)
        .parse()
        .with_context(|| format!("perf-config-load: {LOAD_SAMPLES_VAR} is not a count"))?;
    if samples == 0 {
        bail!("perf-config-load: {LOAD_SAMPLES_VAR} declared no samples. Nothing measured.");
    }

    let source = path.display().to_string();
    // Read once, up front, for two reasons: it is the `parse` arm's input, and a
    // missing or unparseable file is a could-not-look that must be reported
    // BEFORE any timing rather than as a zero.
    let text = cache
        .files()
        .source_text_at(path)
        .with_context(|| format!("perf-config-load: could not read {source}"))?;
    crate::config::parse(cache, &text, &source)
        .with_context(|| format!("perf-config-load: {source} does not parse"))?;

    let bytes = text.len();

    // WARMUP, discarded. The first call pays page faults on a 354 KB file and
    // whatever the allocator has to grow, and including that in a per-call figure
    // reports a one-off as a recurring cost.
    for _ in 0..samples.min(16) {
        crate::config::load(cache, path)?;
    }

    let time = |mut body: Box<dyn FnMut() -> Result<()>>| -> Result<Vec<f64>> {
        let mut times = Vec::with_capacity(samples);
        for _ in 0..samples {
            let started = cache.clock().mark();
            body()?;
            times.push(started.elapsed().as_secs_f64());
        }
        Ok(times)
    };

    let load_arm = summarise(
        "load",
        &format!("config-load-{bytes}b"),
        &time(Box::new(|| crate::config::load(cache, path).map(|_| ())))?,
        None,
    )?;
    let parse_arm = summarise(
        "parse",
        &format!("config-parse-{bytes}b"),
        &time(Box::new(|| {
            crate::config::parse(cache, &text, &source).map(|_| ())
        }))?,
        None,
    )?;
    let null_arm = summarise(
        "null",
        &format!("config-load-null-{bytes}b"),
        &time(Box::new(|| crate::config::load(cache, path).map(|_| ())))?,
        None,
    )?;

    if load_arm.p50 <= 0.0 {
        bail!("perf-config-load: the load arm measured zero, so no ratio can be taken.");
    }
    let ratios = vec![("parse/load".to_owned(), parse_arm.p50 / load_arm.p50)];
    let nulls = vec![null_arm.p50 / load_arm.p50];

    Ok(Sweep {
        arms: vec![load_arm, parse_arm, null_arm],
        ratios,
        nulls,
        // There is no swept variable here — one file, one size — so the
        // per-document term has nothing to be about. Reporting a zero would read
        // as a measured slope rather than as an absent one.
        per_document: None,
    })
}

/// The declared sweep points, in order, with the first as the ratio base.
///
/// Split from its environment read so the parse stays exercisable without one,
/// which is [`select`]'s split one concern over: a case that had to export
/// `BENCH_NS` would be asserting over process-global state that every other case
/// in the file shares.
fn parse_ns(declared: &str) -> Result<Vec<usize>> {
    let ns: Vec<usize> = declared
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            entry
                .parse::<usize>()
                .with_context(|| format!("perf-acquire: {NS_VAR} carries a non-count `{entry}`"))
        })
        .collect::<Result<_>>()?;
    if ns.is_empty() {
        bail!("perf-acquire: {NS_VAR} declared no sweep points. Nothing measured.");
    }
    Ok(ns)
}

/// [`parse_ns`] over what the environment declares.
fn declared_ns(cache: &crate::run_cache::ParseCache) -> Result<Vec<usize>> {
    parse_ns(&env_or(cache, NS_VAR, DEFAULT_NS))
}

/// The out directory this sweep owns, emptied first so a previous run's fixtures
/// and JSON can never be read as this one's.
fn acquire_out_dir(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<PathBuf> {
    let dir = repo
        .join(env_or(cache, OUT_DIR_VAR, DEFAULT_OUT_DIR))
        .join("acquire");
    if cache.files().exists(&dir) {
        cache
            .files()
            .remove_dir_all_at(&dir)
            .with_context(|| format!("perf-acquire: could not clear {}", dir.display()))?;
    }
    cache
        .files()
        .create_dir_all_at(&dir)
        .with_context(|| format!("perf-acquire: could not create {}", dir.display()))?;
    cache
        .files()
        .canonicalize(&dir)
        .with_context(|| format!("perf-acquire: could not resolve {}", dir.display()))
}

/// The release binary the sweep times, once both of its preconditions hold.
///
/// THE BINARY FIRST, THE INSTRUMENT SECOND: a missing build is this checkout's
/// own fact and answers the same on every host, where a missing hyperfine is
/// the host's (the `windows` job installs none).
fn release_binary(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<PathBuf> {
    // THE SAME NAMER `invocation` OBEYS (CLOUD-2376), and the last place in the
    // crate that did not. `acquire` does not build — it tells the operator to
    // run `mise run build:release`, and that build honours `CARGO_TARGET_DIR`
    // while a literal `target/release/batten` does not. Under a redirected
    // target dir this bailed "is missing" against a checkout whose binary had
    // just been written somewhere else: the exact drift this issue closed
    // between `install_source` and the follow's own lookup. An operator-supplied
    // override still wins, and stays repo-relative as it always was.
    release_binary_in(
        cache,
        repo,
        cache
            .env()
            .var(BIN_VAR)
            .map(std::ffi::OsString::from)
            .as_deref(),
        cache
            .env()
            .var("CARGO_TARGET_DIR")
            .map(std::ffi::OsString::from)
            .as_deref(),
    )
}

/// [`release_binary`] over the two variables it reads, named outright.
///
/// PURE OVER ITS INPUTS (8 Dec): the lap's `mise` env sets an absolute
/// `CARGO_TARGET_DIR` (the consumer's task env), and joined onto a scratch repository that
/// names the checkout's real build, so a case asking "is a missing build
/// refused" measured the real one and failed every `test:cargo`.
fn release_binary_in(
    cache: &crate::run_cache::ParseCache,
    repo: &Path,
    named: Option<&std::ffi::OsStr>,
    target: Option<&std::ffi::OsStr>,
) -> Result<PathBuf> {
    release_binary_at(
        cache,
        named.map_or_else(
            || crate::engine::release_build_in(repo, target),
            |named| repo.join(named),
        ),
    )
}

/// [`release_binary`] over the path it resolved, so a case can name its own
/// scratch path rather than whatever `BENCH_BIN` points at.
fn release_binary_at(cache: &crate::run_cache::ParseCache, binary: PathBuf) -> Result<PathBuf> {
    if !cache.files().is_file(&binary) {
        bail!(
            "perf-acquire: {} is missing — run `mise run build:release`. Nothing measured.",
            binary.display()
        );
    }
    if which(cache, "hyperfine").is_none() {
        bail!(
            "perf-acquire: hyperfine is not installed — run `mise install`; it is pinned in the manifest. Nothing measured."
        );
    }
    Ok(binary)
}

/// A repository with one policy row declaring `n` distinct documents.
///
/// **Public for [`select`]'s reason, which is the same reason one axis over**: the
/// measurement needs a benchmark runner and the `windows` job installs none, so a
/// case that ran the sweep would pass on two hosts and fail on the third. What
/// can be asserted everywhere is that the fixture this times is one the ENGINE
/// accepts — a generated authority that fails to load, or a module that refuses,
/// makes every arm time a broken tree and still draws a tidy curve. Exposing the
/// builder is what lets `tests/it/acquisition_sweep.rs` put the compiled binary
/// over one of these trees without a second spelling of the fixture.
///
/// # Errors
///
/// Any write that fails, or a `git init` that does — a fixture that did not
/// materialise is a could-not-look, never an arm measured over whatever was
/// there.
pub fn sweep_fixture(files: &dyn crate::fsio::files::Files, root: &Path, n: usize) -> Result<()> {
    if files.exists(root) {
        files
            .remove_dir_all_at(root)
            .with_context(|| format!("perf-acquire: could not clear {}", root.display()))?;
    }
    let bundle = root.join("policy-acquisition");
    files
        .create_dir_all_at(&bundle)
        .with_context(|| format!("perf-acquire: could not create {}", bundle.display()))?;
    files
        .replace_at(bundle.join("gate.rego"), SWEEP_MODULE)
        .context("perf-acquire: could not write the sweep module")?;

    let paths: Vec<String> = (0..n).map(|index| format!("config{index}.toml")).collect();
    for path in &paths {
        // Small and uniform. The cost being priced is the fixed per-document term
        // — open, read, parse, cache — rather than a per-byte one, and a large
        // file would measure the parser instead. Said out loud so the fixture does
        // not grow by accretion.
        files
            .replace_at(root.join(path), "quiet = true\n")
            .with_context(|| format!("perf-acquire: could not write {path}"))?;
    }

    // THE FLOOR ARM CARRIES NO ROW AND NO VERDICT, which is what makes it the
    // floor: config load, trust resolution and the walk, and not one acquisition.
    // A row declaring zero documents would still compile a module and put that
    // cost into every baseline the ratios are taken against. The verdict row goes
    // with it, and that is the REGISTRY's requirement rather than a choice: with
    // no rule there is no module, so the token is unraised and a floor arm
    // carrying the row would not load at all.
    let authority = if n == 0 {
        String::from("version = 1\n")
    } else {
        let declared = paths
            .iter()
            .map(|path| format!("\"{path}\""))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{SWEEP_AUTHORITY_HEAD}\n[[rule]]\nid = \"acquisition-bench\"\nkind = \"policy\"\n\
             scope = \"tree\"\nbundle = \"policy-acquisition/\"\ndocuments = [{declared}]\n\
             severity = \"deny\"\n"
        )
    };
    files
        .replace_at(root.join("batten.toml"), authority)
        .context("perf-acquire: could not write the fixture authority")?;

    // A repository so the walk is a repository walk, matching every other fixture
    // in this tree. IN-PROCESS through `gix` rather than a spawned `git init`
    // (CLOUD-1924), and `HEAD` is pinned to `main` here rather than left to
    // `init.defaultBranch`, so a contributor's own git settings cannot change
    // what is measured (CLOUD-282).
    crate::gitwrite::init_on_main(root)
        .context("perf-acquire: could not initialise the fixture. Nothing measured.")?;
    Ok(())
}

/// One hyperfine run of `batten check` in `tree`, as a record.
///
/// NO `-i`. Every arm's fixture is clean, so a non-zero exit means the binary
/// started failing rather than that the measurement is awkward — and a broken
/// path is still perfectly timeable, which is how it would otherwise be published
/// as a fast number.
fn measure_one(
    cache: &crate::run_cache::ParseCache,
    arm: &'static str,
    id: &str,
    tree: &Path,
    out: &Path,
    binary: &Path,
) -> Result<Record> {
    // THROUGH `bench`, WHICH IS WHY THERE IS ONE HYPERFINE INVOCATION. This
    // function used to build its own argv — the same warmup, run count,
    // `--shell=none` and export flags, spelled a second time — which is exactly
    // what this module's header says sharing exists to prevent. The two could
    // drift on any of those, and the records would look comparable while being
    // measured differently.
    //
    // The arm's own label is kept rather than `bench`'s default, because a
    // sweep's records are read by arm name.
    let mut records = bench(
        cache,
        (tree, out),
        id,
        None,
        &[(arm, vec![format!("{} check", binary.display())])],
        "",
        false,
    )?;
    records
        .pop()
        .ok_or_else(|| anyhow::anyhow!("perf-acquire: measuring arm {id} produced no record."))
}

// ---------------------------------------------------------------------------
// What a refusal costs the context it is emitted into (CLOUD-1606).
// ---------------------------------------------------------------------------
//
// WHAT THIS PRICES, AND IN WHOSE CURRENCY. Every other arm in this module
// measures WALL CLOCK: how long an invocation takes. This one measures what an
// invocation LEAVES BEHIND — the characters a refusal puts into the agent's
// active context, which stay there and shorten the run before compaction. That
// is a different axis with a different unit, which is why it carries its own
// `BENCH_METRIC` stamp (`refusal-render-characters`) rather than joining the
// `wall-clock` series: a reader plotting one stamp would otherwise put a
// character count beside a millisecond and read the gap as a step change.
//
// IT SPAWNS NOTHING, for `config_load`'s reason one measurement over: the
// subject is `hook::deny_text`, one pure function call in this process. There is
// no clock here at all, so there is no noise to divide out and no null arm to
// divide it with — the rendering is DETERMINISTIC, and the whole reading is
// which bytes come out.
//
// NOTHING HERE IS A RENDERER. `hook::deny_text`, `refusal::Refusal::line` and
// `verdict::render_line` remain the authorities; this module supplies the
// strategy/residency PROJECTION onto the `first_sighting` input they already
// take, and a table of what came back. A benchmark that re-implemented the
// rendering would measure itself.

/// How a strategy proposes to deliver a refusal across repeated firings.
///
/// [`Strategy::Current`] is not a proposal but a description: it is what this
/// binary does today, and it is in the table so the two proposals are priced
/// against the shipped behaviour rather than against each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strategy {
    /// Full detail on a first sighting, the compact line on a repeat — today.
    Current,
    /// Full detail on every firing, which is the control this exists to price.
    FullEveryTime,
    /// Full detail once, compact thereafter — the same shape as `Current`,
    /// declared separately so the table proves they project alike rather than
    /// assuming it.
    FirstFullThenCompact,
}

impl Strategy {
    /// Every strategy, in declaration order, so a caller cannot enumerate a
    /// subset and report it as the matrix.
    pub const ALL: &'static [Self] = &[
        Self::Current,
        Self::FullEveryTime,
        Self::FirstFullThenCompact,
    ];

    /// The name the report carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Current => "Current",
            Self::FullEveryTime => "FullEveryTime",
            Self::FirstFullThenCompact => "FirstFullThenCompact",
        }
    }

    /// Whether an already-resident class is delivered compactly under this
    /// strategy — the one bit [`first_sighting`] reads.
    ///
    /// WRITTEN AS A NEGATED `matches!` RATHER THAN A THREE-ARM MATCH, and the
    /// spelling is load-bearing twice over. Two of the three strategies agree
    /// today, so a per-strategy match has two identical arms and needs a
    /// `clippy::match_same_arms` escape — which `spawn-widening` refuses, on the
    /// ground that the answer to that refusal is a better shape rather than an
    /// annotation. This is that shape: one line, no escape, and the whole
    /// strategy axis in a form a reader checks at a glance.
    ///
    /// It is also the line the declared mutation rewrites. Replacing it with
    /// `matches!(self, Self::FirstFullThenCompact)` flips `Current`'s warm
    /// firing to a first sighting and leaves the other two alone, which is
    /// exactly the row CLOUD-1606 §7 declares.
    #[must_use]
    pub const fn warm_is_a_repeat(self) -> bool {
        !matches!(self, Self::FullEveryTime)
    }
}

/// Whether the class is already resident in the context being rendered into.
///
/// **A BENCHMARK INPUT, NEVER AN INFERRED FACT.** Nothing in this repository
/// detects residency: there is no sightings store, no compaction signal and no
/// harness lifecycle epoch, and `DecisionRecord.config_epoch` is a configuration
/// hash rather than a session one. A successor that wants to deliver on
/// residency must name its own explicit authority for it; this type is the
/// declared input to a measurement and carries no claim that anything observes
/// it (CLOUD-1606 §Scope).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Residency {
    /// The class has not been seen in this context.
    Cold,
    /// The class is already resident.
    Warm,
}

impl Residency {
    /// Both inputs, in declaration order.
    pub const ALL: &'static [Self] = &[Self::Cold, Self::Warm];

    /// The name the report carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cold => "Cold",
            Self::Warm => "Warm",
        }
    }
}

/// Project a strategy and an explicit residency onto the renderer's own input.
///
/// This is the whole of what CLOUD-1606 adds to the rendering path: one table,
/// mapping the two declared axes onto the `first_sighting: bool` that
/// [`crate::hook::deny_text`] has always taken. Every relationship the tier
/// asserts is a property of this function plus the renderer, and four of the
/// five are properties of this function ALONE — both cold arms and the two
/// compact warm arms project to identical inputs, so their equalities hold for
/// any renderer whatsoever. They are controls that the projection is wired as
/// declared, which is exactly why the mutation below is worth having: without
/// it, a table that collapsed every arm to one value would satisfy four of the
/// five and report a matrix it never measured.
///
/// **THE MARKERS SIT AT MODULE LEVEL AND REWRITE A LINE ELSEWHERE, and both
/// halves are mechanism rather than preference.** A declaration is read from the
/// line's first bytes, so an indented one resolves no suite and the sweep
/// reports `no-suite` — could-not-look, not a pass. Inside an `impl` block
/// rustfmt indents every comment it finds, so a marker there is correct exactly
/// until the next `mise run fmt`; measured twice here, the second time after the
/// formatter silently undid the first fix. The rewrite therefore anchors on
/// `Strategy::warm_is_a_repeat`'s one line rather than on this function's, which
/// also keeps the script free of the `|` the row itself is split on — a script
/// carrying `||` reads as eight fields where three are wanted.
#[must_use]
pub const fn first_sighting(strategy: Strategy, residency: Residency) -> bool {
    // A cold firing is a first sighting under every strategy; a warm one is a
    // first sighting exactly when the strategy does not treat it as a repeat.
    matches!(residency, Residency::Cold) || !strategy.warm_is_a_repeat()
}

/// The classes measured, and why there are two of them.
///
/// One per ROUTE KIND, because a first sighting appends only `command` routes
/// (`verdict::command_routes` filters on the kind) and 144 of 201 declared
/// classes carry none — so a matrix measured on a command-route class alone
/// would price the renderer's best case and report it as the behaviour.
///
/// * `branch write unsafe` — a consumer row in `batten.toml`, two command routes.
/// * `tool run loose` — vendored, one `document` route (`rules/scanning.md`) and
///   no command route, raised by the `no-tool-substitution` rule.
///
/// The rule id beside each is the one whose refusal names that class, so the
/// rendered line is the line a caller actually receives.
pub const MEASURED_CLASSES: &[(&str, &str)] = &[
    ("branch write unsafe", "leased-push"),
    ("tool run loose", "no-tool-substitution"),
];

/// One rendered arm: what was asked for, and what it cost to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderRecord {
    pub strategy: Strategy,
    pub residency: Residency,
    /// The declared class token. With the declared ceiling it identifies the
    /// baseline: those are the two inputs the rendering reads.
    pub class: String,
    /// The `first_sighting` the projection handed the renderer.
    pub first_sighting: bool,
    /// Emitted characters.
    pub characters: usize,
    /// [`crate::token_estimate::estimate_tokens`] over the same bytes — the estimator
    /// `policy-budget` already gates instruction files with, rather than a new
    /// bytes-over-four approximation wearing a precise-looking unit.
    pub tokens: usize,
    /// The rendered line itself, so the tier can compare it to the pointer arm
    /// rather than to a length. No renderer takes a ceiling (CLOUD-2075), so this
    /// is the whole arm.
    pub line: String,
}

/// Render every strategy × residency × class arm through the shipped path.
///
/// The registry is the caller's, so the committed authority is what gets
/// measured: a bench that vendored its own registry would price a class nobody
/// is ever refused under.
///
/// # Errors
///
/// A class this repository does not declare. That is a property of the
/// configuration rather than a verdict about the cost, and reporting a
/// zero-length rendering for an absent class would be a measurement of nothing.
pub fn refusal_render(
    registry: &[crate::config_model::DeclaredVerdict],
) -> Result<Vec<RenderRecord>> {
    let mut records = Vec::new();
    for (class, rule) in MEASURED_CLASSES {
        let refusal = crate::refusal::Refusal::from_class(
            *rule,
            registry,
            class,
            &[],
            crate::refusal::Fix::None,
        );
        if refusal.verdict().is_none() {
            bail!(
                "perf-refusal-render: the registry declares no class {class:?}. \
                 Nothing rendered, so nothing is measured."
            );
        }
        for strategy in Strategy::ALL {
            for residency in Residency::ALL {
                let first = first_sighting(*strategy, *residency);
                let arm = if first {
                    crate::refusal::Arm::Full
                } else {
                    crate::refusal::Arm::Pointer
                };
                let line = refusal.render_finding(arm);
                records.push(RenderRecord {
                    strategy: *strategy,
                    residency: *residency,
                    class: (*class).to_owned(),
                    first_sighting: first,
                    characters: line.chars().count(),
                    tokens: crate::token_estimate::estimate_tokens(&line),
                    line,
                });
            }
        }
    }
    Ok(records)
}

/// Emit a pipe table in the column-aligned form the repository's Markdown
/// formatter produces.
///
/// **THIS IS NOT DECORATION, IT IS WHAT KEEPS ONE FILE UNDER ONE AUTHORITY.**
/// prettier owns every tracked `.md`, including this generated one, and it pads
/// pipe tables — so a generator emitting unpadded rows would leave a tree the
/// fixer rewrites, and the drift check would then fail against the file the
/// fixer just produced. That is the two-authorities-over-one-file fight
/// `lint:deno` excludes generator-owned artifacts from; here the generator
/// simply emits what the formatter would leave, so both agree and neither has to
/// yield.
fn markdown_table(rows: &[Vec<String>]) -> String {
    let columns = rows.first().map_or(0, Vec::len);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                // A delimiter of three is prettier's floor, so a column narrower
                // than `---` is padded to it rather than to its own header.
                .chain(std::iter::once(3))
                .max()
                .unwrap_or(3)
        })
        .collect();

    let line = |cells: &[String], out: &mut String| {
        out.push_str("| ");
        out.push_str(&cells.join(" | "));
        out.push_str(" |\n");
    };
    let padded = |row: &[String]| -> Vec<String> {
        row.iter()
            .zip(&widths)
            .map(|(cell, width)| format!("{cell:<width$}"))
            .collect()
    };

    let mut out = String::new();
    if let Some(header) = rows.first() {
        line(&padded(header), &mut out);
        let rule: Vec<String> = widths.iter().map(|width| "-".repeat(*width)).collect();
        line(&rule, &mut out);
    }
    for row in rows.iter().skip(1) {
        line(&padded(row), &mut out);
    }
    out
}

/// The report's prose header: what it is, what the two axes mean, and which
/// declared inputs the numbers below were taken under.
///
/// Split out of [`refusal_render_report`] because the two halves are read by
/// different people — this one is the reader's orientation, the other is the
/// measurement — and because one function carrying both exceeds the line budget
/// the workspace lints hold every function to.
fn refusal_render_preamble() -> String {
    let mut out = String::new();
    out.push_str("# What a refusal costs the context it lands in\n\n");
    out.push_str(
        "Generated by `mise run refusal-render-bench`. A REPORT, never a gate: no task in \
         `verify` or the hk gate reads it, and it exits 0 whatever the numbers say.\n\n",
    );
    out.push_str(
        "**NO CRATE VERSION AND NO COMMIT SHA**, and the second absence is the first one's \
         argument applied twice. CLOUD-1606 asked for the version as the baseline's identity; a \
         version in the body is not byte-stable under RELEASE, because release-plz bumps it in a \
         commit that changes no rendering — so the tier's drift check would redden every release \
         and the report would have to be regenerated to say a number nobody measured against. \
         What identifies this baseline is what the rendering actually reads: the declared classes \
         below and the ceiling named next.\n\n",
    );
    out.push_str(
        "`Cold` and `Warm` are benchmark INPUTS, not observations. Nothing in this repository \
         detects residency — there is no sightings store, no compaction signal and no harness \
         epoch — so a successor that wants to act on residency must name its own explicit \
         authority for it.\n\n",
    );
    out.push_str(
        "Characters are what is emitted. The token column is `budget::estimate_tokens`, the \
         estimator `policy-budget` already holds instruction files to, rather than a new \
         approximation minted for this table.\n\n",
    );
    out
}

/// Whether any measured class has nothing for a residency protocol to withhold.
///
/// **THE SAME LESSON AS THE CEILING NOTE, one paragraph over.** This text used to
/// explain why both margins were ZERO, as a standing fact about the renderer.
/// CLOUD-1637 made both margins real and the explanation became a description of
/// a tree that no longer exists, so the paragraph is chosen by what was measured.
fn refusal_render_margin_note(records: &[RenderRecord]) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let flat: Vec<&str> = MEASURED_CLASSES
        .iter()
        .filter(|(class, _)| {
            let arm = |strategy, residency| {
                records.iter().find(|record| {
                    record.class == *class
                        && record.strategy == strategy
                        && record.residency == residency
                })
            };
            match (
                arm(Strategy::FullEveryTime, Residency::Warm),
                arm(Strategy::Current, Residency::Warm),
            ) {
                (Some(full), Some(compact)) => full.characters == compact.characters,
                _ => false,
            }
        })
        .map(|(class, _)| *class)
        .collect();
    if flat.is_empty() {
        out.push_str(
            "**Every class here pays a real margin**, so a residency protocol has something to \
             withhold on each of them: a first sighting carries the class's own explanation and \
             a repeat carries the bare line. That was not true of every renderer this benchmark \
             has measured — a first sighting used to append `command` routes ONLY, which left a \
             document-route class rendering the identical line cold and warm — so the margin is \
             a property of the renderer under measurement rather than of the strategy table.\n\n",
        );
    } else {
        let _ = writeln!(
            out,
            "**A zero in the emitted column is a measurement, not a gap in the table**, and \
             {} of the measured classes reach it: {}. A class whose first sighting renders \
             exactly what its repeat renders has nothing for a residency protocol to withhold.\n",
            flat.len(),
            flat.join(", ")
        );
    }

    out
}

/// The answer the benchmark exists to produce: retain the shipped behaviour, or
/// replace it — and what a successor would have to own to do better.
///
/// **DERIVED WHERE IT CAN BE, which is the whole of why it is here rather than in
/// prose somebody maintains.** CLOUD-1606's last acceptance clause asks the final
/// result to record this, and a verdict written by hand beside a generated table
/// is exactly the pairing that went stale twice on this branch already — the
/// ceiling paragraph and the zero-margin paragraph both survived the measurement
/// that falsified them. The retain/replace call reads off the records, so it
/// cannot outlive them.
fn refusal_render_verdict(records: &[RenderRecord]) -> String {
    use std::fmt::Write as _;

    let arm = |class: &str, strategy: Strategy, residency: Residency| {
        records.iter().find(|record| {
            record.class == class && record.strategy == strategy && record.residency == residency
        })
    };
    // The shipped behaviour is worth keeping exactly while no measured strategy
    // emits less on a repeat than it does. `FirstFullThenCompact` ties by
    // construction and `FullEveryTime` is the control.
    let beaten: Vec<&str> = MEASURED_CLASSES
        .iter()
        .filter(|(class, _)| {
            let current = arm(class, Strategy::Current, Residency::Warm);
            Strategy::ALL.iter().any(|strategy| {
                match (current, arm(class, *strategy, Residency::Warm)) {
                    (Some(current), Some(other)) => other.characters < current.characters,
                    _ => false,
                }
            })
        })
        .map(|(class, _)| *class)
        .collect();

    let mut out = String::new();
    out.push_str("## The verdict\n\n");
    if beaten.is_empty() {
        out.push_str(
            "**RETAIN the first-sighting/repeat split.** No measured strategy emits less on a \
             repeat than the shipped one: `FirstFullThenCompact` is byte-identical to `Current` \
             on every arm, and `FullEveryTime` — the control — is the one that costs more. The \
             split is already the cheapest of the three on the firing that recurs.\n\n",
        );
    } else {
        let _ = writeln!(
            out,
            "**REPLACE the first-sighting/repeat split for {}**: a measured strategy emits less \
             on a repeat than the shipped one does there.\n",
            beaten.join(", ")
        );
    }

    out.push_str(
        "**What a successor would have to own.** Everything above is a saving per REPEAT, and \
         `Cold`/`Warm` are inputs here: nothing in this repository detects residency, so no \
         behaviour can currently act on the difference. A successor must name an explicit epoch \
         authority of its own — `DecisionRecord.config_epoch` is a configuration hash, not a \
         session one — and it inherits the split CLOUD-1386 draws: the declared ceiling bounds \
         the line read on EVERY firing, deliberately not the once-per-session sighting, so the \
         headroom a residency protocol could spend is on the sighting side alone. CLOUD-417 owns \
         session-level repetition; CLOUD-1117 owns whether any of it improves completion, which \
         this benchmark does not claim.\n\n",
    );
    out
}

/// Render the committed report from a set of records.
///
/// **THE BYTES ARE THE CONTRACT.** The tier re-renders this in-process and
/// compares it to the committed file, which is what stops the report going stale
/// without anything reddening — so this function, not the example that calls it,
/// is where the report's shape lives.
///
/// No commit SHA appears: a file recording the SHA of the commit that contains
/// it is byte-stable under no commit — and the crate version is absent for the
/// same reason one release later: release-plz bumps it in a commit that renders
/// nothing differently, so a version in the body would redden the drift check on
/// every release. The baseline is the declared class ids, which are what the
/// rendering reads; no renderer takes a ceiling (CLOUD-2075).
#[must_use]
pub fn refusal_render_report(records: &[RenderRecord]) -> String {
    use std::fmt::Write as _;

    let mut out = refusal_render_preamble();
    out.push_str(
        "**Nothing is shed.** No renderer takes a ceiling: `[refusal]`'s keys are measured \
         by the corpus case and report an over-ceiling line rather than truncating one, so \
         every figure below is the whole arm.\n\n",
    );

    for (class, rule) in MEASURED_CLASSES {
        let _ = writeln!(out, "## `{class}` (rule `{rule}`)\n");
        let mut rows = vec![vec![
            "strategy".to_owned(),
            "residency".to_owned(),
            "first sighting".to_owned(),
            "emitted characters".to_owned(),
            "emitted tokens".to_owned(),
        ]];
        for record in records.iter().filter(|record| record.class == *class) {
            rows.push(vec![
                format!("`{}`", record.strategy.as_str()),
                format!("`{}`", record.residency.as_str()),
                record.first_sighting.to_string(),
                record.characters.to_string(),
                record.tokens.to_string(),
            ]);
        }
        out.push_str(&markdown_table(&rows));
        out.push('\n');
    }

    out.push_str("## The margin\n\n");
    for (class, _) in MEASURED_CLASSES {
        let full = records.iter().find(|r| {
            r.class == *class
                && r.strategy == Strategy::FullEveryTime
                && r.residency == Residency::Warm
        });
        let compact = records.iter().find(|r| {
            r.class == *class && r.strategy == Strategy::Current && r.residency == Residency::Warm
        });
        if let (Some(full), Some(compact)) = (full, compact) {
            let _ = writeln!(
                out,
                "- **`{class}`** — a warm repeat emits {} characters ({} tokens) today against \
                 {} ({} tokens) delivered in full every time: **{} characters saved per repeat \
                 firing**.",
                compact.characters,
                compact.tokens,
                full.characters,
                full.tokens,
                full.characters.saturating_sub(compact.characters),
            );
        }
    }
    out.push('\n');

    out.push_str(&refusal_render_margin_note(records));
    out.push_str(&refusal_render_verdict(records));

    out.push_str(
        "## What is NOT priced here, and why it is not an omission\n\n\
         - **Provider-side prefill and KV-cache cost.** Those are the serving work a request \
         does; this measures logical occupancy of the agent's active context, which survives \
         caching and is what shortens a run. One number serving both would be honest about \
         neither.\n\
         - **Whether a shorter refusal produces a better outcome.** That is a paired agent trial \
         (CLOUD-1117), not a rendering measurement, and this table deliberately claims no \
         completion effect.\n\
         - **A tokenizer.** The token column is the declared estimator, named above; a \
         provider's real tokenization is not available here and inventing one would be an \
         approximation under a more precise-looking label.\n",
    );

    out
}

/// What `batten perf latency` concluded about a command's wall clock against a
/// declared budget (CLOUD-843, retiring `hook-latency-drift.yml`'s inline body).
///
/// **BOTH DIRECTIONS ARE DRIFT.** A budget that only complained about slowness
/// would let every number rot upward: the command gets faster, nobody
/// re-derives the budget, and the ceiling stops bounding anything. So a median
/// under the loose floor is reported exactly as loudly as one over the ceiling,
/// and neither says a branch is at fault — the number needs re-deriving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Latency {
    /// Inside `[budget / loose_factor, budget + slack]`.
    Within,
    /// Over `budget + slack`: the command has grown.
    Tight,
    /// Under `budget / loose_factor`: the budget has stopped bounding anything.
    Loose,
}

impl Latency {
    /// The stable token a reader greps for (§6), never a measurement.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Within => "within",
            Self::Tight => "drift-tight",
            Self::Loose => "drift-loose",
        }
    }
}

/// The median of whole-second samples, or `None` for no samples.
///
/// The LOWER median for an even count — the `(n + 1) / 2`-th smallest, which is
/// the retired body's `sed -n "$(((RUNS + 1) / 2))p"` over the sorted list.
/// Whole seconds throughout: the budget is in whole seconds, and a fractional
/// median would imply a precision the instrument does not have.
#[must_use]
pub fn median_seconds(samples: &[u64]) -> Option<u64> {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let at = sorted.len().div_ceil(2).checked_sub(1)?;
    sorted.get(at).copied()
}

/// The verdict over a median, with the retired body's integer arithmetic: the
/// ceiling is `budget + slack` and the floor `budget / loose_factor`.
#[must_use]
pub fn latency_verdict(median: u64, budget: u64, slack: u64, loose_factor: u64) -> Latency {
    if median > budget.saturating_add(slack) {
        Latency::Tight
    } else if median < budget / loose_factor.max(1) {
        Latency::Loose
    } else {
        Latency::Within
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A committed scratch repository, so the unit store has a git dir.
    fn store_repo(name: &str) -> Result<PathBuf> {
        let dir = crate::scratch::scratch(name);
        crate::testing::contain_state(&dir.join("state"));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo)?;
        std::fs::write(repo.join("a"), "a")?;
        crate::gitwrite::commit_paths(&repo, &[String::from("a")], "fixture")?;
        Ok(repo)
    }

    fn pair_of(path: &str) -> Vec<Record> {
        ["base", "head"]
            .into_iter()
            .map(|arm| Record {
                arm,
                path: path.to_owned(),
                p50: 1.5,
                p95: 2.5,
                mean: 1.75,
                runs: 10,
                ir: Some(42),
            })
            .collect()
    }

    /// A MEASURED PATH IS NOT MEASURED AGAIN AT THE SAME TWO BINARIES
    /// (CLOUD-2784), and is at a new one.
    ///
    /// Fails by: the memo never read (every path measured on every run), the
    /// key missing a binary (a rebuilt head reusing the old numbers), or a
    /// record read back different from the one stored.
    #[test]
    fn a_measured_path_is_not_measured_again_at_the_same_two_binaries() -> Result<()> {
        let repo = store_repo("perf-memo")?;
        let runs = std::cell::Cell::new(0);
        let measure = || {
            runs.set(runs.get() + 1);
            Ok(pair_of("check"))
        };
        let binaries = (String::from("base-1"), String::from("head-1"));
        let first = measured(
            &batten_facts::unit_store::OnDisk,
            &repo,
            Some(&binaries),
            "check",
            measure,
        )?;
        let again = measured(
            &batten_facts::unit_store::OnDisk,
            &repo,
            Some(&binaries),
            "check",
            measure,
        )?;
        assert_eq!(runs.get(), 1, "the second run read the stored pair");
        assert_eq!(
            encode_records(&first),
            encode_records(&again),
            "read back as stored"
        );
        let rebuilt = (String::from("base-1"), String::from("head-2"));
        measured(
            &batten_facts::unit_store::OnDisk,
            &repo,
            Some(&rebuilt),
            "check",
            measure,
        )?;
        assert_eq!(runs.get(), 2, "a new head binary is measured");
        measured(
            &batten_facts::unit_store::OnDisk,
            &repo,
            Some(&binaries),
            "stop",
            measure,
        )?;
        assert_eq!(runs.get(), 3, "another path is its own unit");
        Ok(())
    }

    /// A GATE KILLED AFTER THREE PATHS MEASURES FIVE (CLOUD-2784): each pair
    /// is stored as it completes, so a run that ends mid-gate keeps its paths.
    ///
    /// Fails by: storing the whole gate at its end, so a kill keeps nothing.
    #[test]
    fn a_gate_killed_after_three_paths_measures_five() -> Result<()> {
        let repo = store_repo("perf-killed")?;
        let binaries = (String::from("b"), String::from("h"));
        let paths = ["p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"];
        for path in paths.iter().take(3) {
            measured(
                &batten_facts::unit_store::OnDisk,
                &repo,
                Some(&binaries),
                path,
                || Ok(pair_of(path)),
            )?;
        }
        let runs = std::cell::Cell::new(0);
        for path in &paths {
            measured(
                &batten_facts::unit_store::OnDisk,
                &repo,
                Some(&binaries),
                path,
                || {
                    runs.set(runs.get() + 1);
                    Ok(pair_of(path))
                },
            )?;
        }
        assert_eq!(runs.get(), 5);
        Ok(())
    }

    #[test]
    fn identical_arms_is_true_only_for_equal_digests() {
        assert!(identical_arms("ab", "ab"));
        assert!(!identical_arms("ab", "ac"));
    }

    #[test]
    fn the_guard_is_asked_before_the_identical_arms_skip() {
        assert_eq!(skip_decision(false, true, true), Decision::Bail);
        assert_eq!(skip_decision(true, true, true), Decision::Bail);
        assert_eq!(skip_decision(true, false, true), Decision::Measure);
        assert_eq!(skip_decision(false, false, true), Decision::Skip);
        assert_eq!(skip_decision(false, false, false), Decision::Measure);
    }
    #[cfg(test)]
    /// The sweep refuses a checkout with no release build, and gets past that
    /// check for one that has it, whatever the host's instrument then says.
    ///
    /// Fails by: a binary that is there read as missing, or one that is not
    /// read as present.
    #[test]
    fn the_sweep_refuses_only_a_missing_build() -> Result<()> {
        let cache = crate::run_cache::ParseCache::off();
        let repo = crate::scratch::scratch("perf-acquire");
        let refused = release_binary_in(&cache, &repo, None, None)
            .err()
            .map_or_default(|err| err.to_string());
        assert!(refused.contains("is missing"), "{refused}");
        // Inside the scratch repository by construction: a path the runner's
        // `BENCH_BIN` named could be a real build this case must never write.
        let binary = repo.join(DEFAULT_BIN);
        assert!(
            release_binary_at(&cache, binary.clone())
                .err()
                .is_some_and(|err| err.to_string().contains("is missing")),
            "an absent build is missing"
        );
        std::fs::create_dir_all(binary.parent().unwrap_or(&repo))?;
        std::fs::write(&binary, b"a release build")?;
        let past = release_binary_at(&cache, binary.clone()).map_err(|err| err.to_string());
        assert!(
            past.as_ref().is_ok_and(|found| *found == binary)
                || past.as_ref().is_err_and(|why| !why.contains("is missing")),
            "{past:?}"
        );
        std::fs::remove_dir_all(&repo)?;
        Ok(())
    }

    /// CLOUD-2068: a seeded directory carries the dependencies, never the binary.
    #[test]
    fn a_seeded_base_dir_does_not_answer_as_built() -> Result<()> {
        let perf = std::env::temp_dir().join(format!("batten-perf-seed-{}", std::process::id()));
        let old = base_binary(&perf, "old");
        std::fs::create_dir_all(old.parent().unwrap_or(&perf))?;
        std::fs::write(&old, b"the previous base")?;
        std::fs::write(built_for(&perf, "old"), "old")?;
        assert!(base_arm_is_built(&batten_fsio::disk::Disk, &perf, "old"));
        seed_base_target_dir(&batten_fsio::disk::Disk, &perf, "new")?;
        assert!(
            base_target_dir(&perf, "new").is_dir(),
            "the seed carries the directory over"
        );
        assert!(
            !base_arm_is_built(&batten_fsio::disk::Disk, &perf, "new"),
            "a seeded directory must not answer as this base's build"
        );
        std::fs::remove_dir_all(&perf)?;
        Ok(())
    }

    /// CLOUD-2097: a head filed under its tree key answers as that tree's base,
    /// and the cache keeps only the live base and the kept head.
    #[test]
    fn a_kept_head_answers_as_the_next_base() -> Result<()> {
        let perf = std::env::temp_dir().join(format!("batten-perf-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&perf);
        std::fs::create_dir_all(&perf)?;
        let head = perf.join("batten-head");
        std::fs::write(&head, b"the head this lap built")?;
        let stale = base_target_dir(&perf, "older");
        std::fs::create_dir_all(&stale)?;
        keep_as_base(
            &batten_fsio::disk::Disk,
            &perf,
            "headkey",
            &head,
            "livebase",
        )?;
        assert!(
            base_arm_is_built(&batten_fsio::disk::Disk, &perf, "headkey"),
            "the kept head answers as the next pair's base"
        );
        assert_eq!(
            crate::fsio::stream::source_bytes(base_binary(&perf, "headkey"))?,
            crate::fsio::stream::source_bytes(&head)?
        );
        assert!(!stale.exists(), "a base neither live nor kept is removed");
        Ok(())
    }

    /// CLOUD-2060: the arm built second into the shared dir must not inherit
    /// the first arm's `batten` units, and a repeat of the same arm keeps them.
    #[test]
    fn switching_arms_drops_the_shared_units() {
        assert!(switches_arm(Some("base"), "head"));
        assert!(switches_arm(Some("head"), "base"));
        assert!(
            switches_arm(None, "head"),
            "nothing recorded is not trusted"
        );
        assert!(!switches_arm(Some("head"), "head"));
    }

    /// A two-member workspace at `dir`: a `batten` binary printing `value`
    /// through a `facts` library member, the shape of `batten` over its
    /// workspace crates.
    fn two_member_tree(dir: &Path, value: &str) -> std::io::Result<()> {
        let write = |path: &str, text: &str| -> std::io::Result<()> {
            let path = dir.join(path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, text)
        };
        write(
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n\n\
             [profile.dist]\ninherits = \"release\"\n",
        )?;
        write(
            "crates/batten/Cargo.toml",
            "[package]\nname = \"batten\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n\
             [dependencies]\nfacts = { path = \"../facts\" }\n",
        )?;
        write(
            "crates/batten/src/main.rs",
            "fn main() { println!(\"{}\", facts::VALUE); }\n",
        )?;
        write(
            "crates/facts/Cargo.toml",
            "[package]\nname = \"facts\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
        )?;
        write(
            "crates/facts/src/lib.rs",
            &format!("pub const VALUE: &str = \"{value}\";\n"),
        )?;
        // COMMITTED, as a real arm's is: the members are read from it.
        write(
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"batten\"\nversion = \"0.0.0\"\n\
             dependencies = [\n \"facts\",\n]\n\n[[package]]\nname = \"facts\"\n\
             version = \"0.0.0\"\n",
        )?;
        Ok(())
    }

    /// The clean names every member the arm's lock carries, `batten` even when
    /// the lock will not read, and is confined to the arm's own manifest.
    ///
    /// Fails by: a member dropped, `batten` dropped from an unreadable lock, or
    /// a clean that walks up into an enclosing workspace.
    #[test]
    fn the_clean_names_every_member_of_the_arm() -> Result<()> {
        let root = crate::scratch::scratch("perf-clean-args");
        two_member_tree(&root, "x")?;
        let args = clean_args(&batten_fsio::disk::Disk, PAIR_PROFILE, &root);
        let manifest = root.join("Cargo.toml").to_string_lossy().into_owned();
        assert_eq!(
            args[..9],
            [
                "clean",
                "-p",
                "batten",
                "-p",
                "facts",
                "--profile",
                PAIR_PROFILE,
                "--manifest-path",
                manifest.as_str()
            ]
        );
        assert_eq!(
            args.len(),
            9 + 2 * PAIR_PROFILE_CONFIG.len(),
            "the pair profile is defined for the clean as for the build"
        );
        let bare = crate::scratch::scratch("perf-clean-args-bare");
        let args = clean_args(&batten_fsio::disk::Disk, PAIR_PROFILE, &bare);
        assert_eq!(&args[..3], ["clean", "-p", "batten"]);
        // A LOCK THAT READS BUT NAMES NO `batten` still cleans it, after the
        // members it does name: the one input where "some member is `batten`"
        // and "some member is not" part ways (CLOUD-2789).
        let other = crate::scratch::scratch("perf-clean-args-other");
        std::fs::write(
            other.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"facts\"\nversion = \"0.0.0\"\n",
        )?;
        let args = clean_args(&batten_fsio::disk::Disk, PAIR_PROFILE, &other);
        assert_eq!(&args[..5], ["clean", "-p", "facts", "-p", "batten"]);
        Ok(())
    }

    /// THE SHARED DIR HOLDS ONE UNIT PER WORKSPACE MEMBER, NOT ONLY `batten`
    /// (CLOUD-2253 C14). The head tree is written first, so its member sources
    /// are older than the base arm's output; a switch that drops only
    /// `batten`'s units then links the head binary against the base arm's
    /// member, and the pair measures the base twice.
    ///
    /// Fails by: the switch cleaning `-p batten` alone, so the head binary
    /// prints the base arm's value.
    #[test]
    fn switching_arms_drops_every_members_units() -> Result<()> {
        if !cfg!(unix) {
            return Ok(());
        }
        let root = crate::scratch::scratch("perf-switch-members");
        let (base, head, shared) = (root.join("base"), root.join("head"), root.join("shared"));
        two_member_tree(&head, "head")?;
        two_member_tree(&base, "base")?;
        // OLDER THAN ANY OUTPUT THE BASE BUILD WRITES: back-dated rather than
        // waited for, so the case asserts the reuse and never a clock.
        for tree in [&head, &base] {
            for member in ["crates/facts/src/lib.rs", "crates/batten/src/main.rs"] {
                let file = std::fs::File::options()
                    .write(true)
                    .open(tree.join(member))?;
                file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))?;
            }
        }
        build(
            &crate::run_cache::ParseCache::off(),
            &base,
            Some(&shared),
            "base",
            PAIR_PROFILE,
        )?;
        assert!(build(
            &crate::run_cache::ParseCache::off(),
            &head,
            Some(&shared),
            "head",
            PAIR_PROFILE
        )?);
        let binary = shared.join(PAIR_PROFILE_DIR).join("batten");
        let argv = vec![binary.to_string_lossy().into_owned()];
        let printed = crate::exec::piped_argv(
            &crate::run_cache::ParseCache::off(),
            &root,
            &argv,
            "",
            crate::exec::Diagnostics::Drop,
            &[],
        )
        .map(|(_, stdout)| stdout);
        assert_eq!(
            printed.as_deref().map(str::trim),
            Some("head"),
            "the head arm links its own members"
        );
        Ok(())
    }

    /// CLOUD-2107: identical arms are a broken build only when this run built the
    /// base into the shared directory; a cached base cannot have lent its units.
    #[test]
    fn identical_arms_are_suspect_only_when_the_base_was_built_this_run() {
        let suspect = |null, base_built_now, identical, head_cleaned| {
            arms_suspect(
                null,
                head_could_inherit(base_built_now, head_cleaned),
                identical,
            )
        };
        assert!(
            suspect(false, true, true, false),
            "CLOUD-2060's own case: a head that inherited the base's units"
        );
        assert!(
            !suspect(false, false, true, false),
            "a cached base equal to the head is an unchanged binary"
        );
        assert!(!suspect(false, true, false, false));
        assert!(
            !suspect(true, true, true, false),
            "the null experiment is exempt"
        );
        assert!(
            !suspect(false, true, true, true),
            "CLOUD-2399: a head built clean after the base is a change that did not reach codegen"
        );
    }

    /// CLOUD-2060: the guard that reads two identical arms as a broken build.
    #[test]
    fn identical_arms_are_the_same_bytes() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("batten-perf-same-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let (a, b, c) = (dir.join("a"), dir.join("b"), dir.join("c"));
        std::fs::write(&a, b"base")?;
        std::fs::write(&b, b"base")?;
        std::fs::write(&c, b"head")?;
        assert!(same_bytes(&a, &b));
        assert!(!same_bytes(&a, &c));
        assert!(!same_bytes(&a, &dir.join("absent")));
        std::fs::remove_dir_all(&dir)
    }

    #[test]
    fn the_median_is_the_lower_middle_of_the_sorted_samples() {
        assert_eq!(median_seconds(&[8, 7, 9]), Some(8));
        assert_eq!(median_seconds(&[9, 7]), Some(7));
        assert_eq!(median_seconds(&[5]), Some(5));
        assert_eq!(median_seconds(&[]), None);
    }

    #[test]
    fn a_median_inside_the_slack_is_within() {
        assert_eq!(latency_verdict(15, 15, 10, 3), Latency::Within);
        assert_eq!(latency_verdict(25, 15, 10, 3), Latency::Within);
        assert_eq!(latency_verdict(26, 15, 10, 3), Latency::Tight);
    }

    #[test]
    fn a_median_under_the_loose_floor_is_drift() {
        assert_eq!(latency_verdict(5, 15, 10, 3), Latency::Within);
        assert_eq!(latency_verdict(4, 15, 10, 3), Latency::Loose);
        assert_eq!(Latency::Loose.as_str(), "drift-loose");
        assert_eq!(Latency::Tight.as_str(), "drift-tight");
    }

    /// The base arm's binary lives under the pair profile, the one the head arm
    /// is built under, and that profile is not `release`.
    ///
    /// MUTANT: reverting the base arm to `release` moves its binary to
    /// `release/batten` and this case goes red.
    #[test]
    fn both_arms_are_built_under_the_pair_profile() {
        assert_ne!(PAIR_PROFILE, "release");
        let bin = base_binary(Path::new("/p"), "k");
        assert_eq!(
            bin,
            Path::new("/p/base-k").join(PAIR_PROFILE_DIR).join("batten")
        );
    }

    /// Both arms compile in ONE directory, and the base arm kept from it survives
    /// the head build that overwrites the shared binary (CLOUD-1891).
    ///
    /// MUTANT: keeping the base arm inside the shared directory lets the head
    /// build replace it, and this case goes red.
    #[test]
    fn the_shared_arms_directory_keeps_each_arm_apart() -> Result<()> {
        let scratch = std::env::temp_dir().join(format!("batten-perf-arms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        let perf = scratch.as_path();
        let shared = arms_target_dir(perf);
        let profile_dir = shared.join(PAIR_PROFILE_DIR);
        let built = profile_dir.join("batten");
        std::fs::create_dir_all(&profile_dir)?;
        let base = base_binary(perf, "k");
        assert!(!base.starts_with(&shared));
        std::fs::write(&built, b"base")?;
        take_arm(&batten_fsio::disk::Disk, &shared, &base, "base")?;
        std::fs::write(&built, b"head")?;
        let head = perf.join("pair").join("batten-head");
        take_arm(&batten_fsio::disk::Disk, &shared, &head, "head")?;
        assert_eq!(crate::fsio::stream::source_bytes(&base)?, b"base");
        assert_eq!(crate::fsio::stream::source_bytes(&head)?, b"head");
        assert!(take_arm(&batten_fsio::disk::Disk, &perf.join("empty"), &head, "head").is_err());
        let _ = std::fs::remove_dir_all(&scratch);
        Ok(())
    }

    /// Two bases whose crate trees match share one key; any tree changing moves it.
    ///
    /// MUTANT: keying on the commit sha gives two different keys for the first
    /// pair and this case goes red.
    #[test]
    fn identical_crate_trees_share_one_base_key() {
        assert_eq!(crate_key("c", "m", "l"), crate_key("c", "m", "l"));
        assert_ne!(crate_key("c", "m", "l"), crate_key("c", "m", "l2"));
        assert_ne!(crate_key("c", "m", "l"), crate_key("c2", "m", "l"));
        assert_eq!(crate_key("c", "m", "l").len(), 20);
    }

    /// The pair profile is defined on the command line, so a merge base whose
    /// `Cargo.toml` predates it still builds; `release` carries no overrides.
    ///
    /// MUTANT: dropping the `--config` pushes leaves the base arm reading a
    /// profile its tree does not declare, and this case goes red.
    #[test]
    fn the_pair_profile_is_defined_on_the_command_line() {
        let pair = build_args(PAIR_PROFILE, Path::new("repo"));
        for setting in PAIR_PROFILE_CONFIG {
            assert!(
                pair.windows(2)
                    .any(|w| w[0] == "--config" && w[1] == setting),
                "missing --config {setting}"
            );
        }
        // THE LAP'S OWN PROFILE (CLOUD-2907): `dev`, defined in full, never a
        // profile that inherits `release`.
        assert!(!pair.iter().any(|a| a.contains("inherits")));
        assert!(
            !build_args("release", Path::new("repo"))
                .iter()
                .any(|a| a == "--config")
        );
    }

    /// A PAIR'S BASE IS FOUND UNDER THE RUN'S CEILING (26 Dec, ring P1,
    /// CLOUD-2904): the merge base a pair measures against is read from the
    /// repository the run's own environment finds, whatever the process's
    /// environment holds.
    ///
    /// Fails by: `base_commit` handing git the process slot instead of
    /// `cache.env()` — the fenced run then walks past its ceiling and measures
    /// against a base its run cannot see.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn a_pairs_base_is_found_under_the_runs_ceiling() {
        let root = crate::scratch::scratch("perf-base-ceiling");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        crate::gitwrite::commit_paths(&root, &[], "fixture").expect("a commit");
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).expect("a nested directory");
        let env = batten_ambient::host::HostEnv::default().sealed();
        let open = crate::run_cache::ParseCache::off().with_host_env(env.clone());
        let fenced = crate::run_cache::ParseCache::off().with_host_env(env.set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        ));
        assert!(
            base_commit(&open, &nested, "main").is_ok(),
            "the premise: an unfenced run finds the base"
        );
        assert!(
            base_commit(&fenced, &nested, "main").is_err(),
            "the run's own ceiling fences the repository"
        );
    }

    /// A commit touching nothing under the three built trees keeps the base key.
    ///
    /// MUTANT: `base_key` returning `base_sha` gives the two commits two keys and
    /// this case goes red.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn a_commit_outside_the_crates_keeps_the_base_key() {
        let repo = perf_scratch("base-key");
        // IN-CRATE, NO SPAWN (#1276): the fixture is commits, which `gitwrite`
        // writes; shelling out to the host's `git` was a spawn for nothing.
        let commit = |paths: &[&str], message: &str| {
            let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
            crate::gitwrite::commit_paths(&repo, &paths, message).expect("commit");
            crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &repo).expect("head")
        };
        crate::gitwrite::init_on_main(&repo).expect("init");
        std::fs::create_dir_all(repo.join("crates")).expect("mkdir");
        std::fs::write(repo.join("crates/lib.rs"), "a").expect("write");
        std::fs::write(repo.join("Cargo.toml"), "m").expect("write");
        // Each commit names its WHOLE tree: `commit_paths` writes the tree from
        // the paths it is handed, so a partial list would drop a file.
        let first = commit(&["crates/lib.rs", "Cargo.toml"], "one");
        std::fs::write(repo.join("README"), "r").expect("write");
        let second = commit(&["crates/lib.rs", "Cargo.toml", "README"], "two");
        std::fs::write(repo.join("crates/lib.rs"), "b").expect("write");
        let third = commit(&["crates/lib.rs", "Cargo.toml", "README"], "three");
        let key =
            |sha: &str| base_key(&crate::run_cache::ParseCache::off(), &repo, sha).expect("key");
        assert_eq!(key(&first), key(&second));
        assert_ne!(key(&second), key(&third));
    }

    /// CLOUD-2164: identical arms built from identical binary sources are the
    /// expected build, and an unknown side keeps the guard armed.
    #[test]
    fn identical_arms_from_identical_sources_are_not_suspect() {
        assert!(!sources_differ(Some("k"), Some("k")), "#1134's own case");
        assert!(sources_differ(Some("k"), Some("k2")));
        assert!(sources_differ(None, Some("k")));
        assert!(sources_differ(Some("k"), None));
    }

    /// CLOUD-2164: a commit under `crates/batten/tests` moves [`base_key`] and
    /// leaves [`binary_source_key`], and one under `src` moves both.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn a_test_only_commit_keeps_the_binary_source_key() {
        let repo = perf_scratch("binary-source-key");
        let commit = |paths: &[&str], message: &str| {
            let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
            crate::gitwrite::commit_paths(&repo, &paths, message).expect("commit");
            crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &repo).expect("head")
        };
        crate::gitwrite::init_on_main(&repo).expect("init");
        std::fs::create_dir_all(repo.join("crates/batten/src")).expect("mkdir");
        std::fs::create_dir_all(repo.join("crates/batten/tests")).expect("mkdir");
        std::fs::write(repo.join("crates/batten/src/lib.rs"), "a").expect("write");
        std::fs::write(repo.join("crates/batten/tests/it.rs"), "t").expect("write");
        // The manifest the closure walk starts from: without it the key is
        // unknown (CLOUD-2789), which is a different case.
        std::fs::write(
            repo.join("crates/batten/Cargo.toml"),
            "[package]\nname = \"batten\"\n",
        )
        .expect("write");
        let tree = [
            "crates/batten/Cargo.toml",
            "crates/batten/src/lib.rs",
            "crates/batten/tests/it.rs",
        ];
        let first = commit(&tree, "one");
        std::fs::write(repo.join("crates/batten/tests/it.rs"), "t2").expect("write");
        let second = commit(&tree, "two");
        std::fs::write(repo.join("crates/batten/src/lib.rs"), "b").expect("write");
        let third = commit(&tree, "three");
        let key = |sha: &str| {
            binary_source_key(&crate::run_cache::ParseCache::off(), &repo, sha).expect("key")
        };
        assert_ne!(
            base_key(&crate::run_cache::ParseCache::off(), &repo, &first).expect("key"),
            base_key(&crate::run_cache::ParseCache::off(), &repo, &second).expect("key")
        );
        assert_eq!(key(&first), key(&second));
        assert_ne!(key(&second), key(&third));
    }

    /// CLOUD-2789: after the crate split the binary is compiled from `batten`
    /// AND every workspace crate in its path-dependency closure, so a commit in
    /// one of those moves [`binary_source_key`]; a crate that depends ON
    /// `batten` (codemods) is outside the closure and leaves it.
    ///
    /// MUTANT: keying `crates/batten/src` alone keeps the second key equal to
    /// the first and the dependency case goes red.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn a_dependency_crates_commit_moves_the_binary_source_key() {
        let repo = perf_scratch("binary-source-key-deps");
        let commit = |paths: &[&str], message: &str| {
            let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
            crate::gitwrite::commit_paths(&repo, &paths, message).expect("commit");
            crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &repo).expect("head")
        };
        crate::gitwrite::init_on_main(&repo).expect("init");
        for dir in [
            "crates/batten/src",
            "crates/batten-base/src",
            "crates/batten-fsio/src",
            "crates/batten-codemods/src",
        ] {
            std::fs::create_dir_all(repo.join(dir)).expect("mkdir");
        }
        let write = |path: &str, text: &str| std::fs::write(repo.join(path), text).expect("write");
        write(
            "crates/batten/Cargo.toml",
            "[package]\nname = \"batten\"\n\n[dependencies]\n\
             batten-base = { path = \"../batten-base\" }\n",
        );
        // Reached only TRANSITIVELY, through `batten-base`.
        write(
            "crates/batten-base/Cargo.toml",
            "[package]\nname = \"batten-base\"\n\n\
             [target.'cfg(unix)'.dependencies]\n\
             batten-fsio = { path = \"../batten-fsio\" }\n",
        );
        write(
            "crates/batten-fsio/Cargo.toml",
            "[package]\nname = \"batten-fsio\"\n",
        );
        write(
            "crates/batten-codemods/Cargo.toml",
            "[package]\nname = \"batten-codemods\"\n\n[dependencies]\n\
             batten = { path = \"../batten\" }\n",
        );
        write("crates/batten/src/lib.rs", "a");
        write("crates/batten-base/src/lib.rs", "b");
        write("crates/batten-fsio/src/lib.rs", "f");
        write("crates/batten-codemods/src/lib.rs", "c");
        let tree = [
            "crates/batten/Cargo.toml",
            "crates/batten/src/lib.rs",
            "crates/batten-base/Cargo.toml",
            "crates/batten-base/src/lib.rs",
            "crates/batten-fsio/Cargo.toml",
            "crates/batten-fsio/src/lib.rs",
            "crates/batten-codemods/Cargo.toml",
            "crates/batten-codemods/src/lib.rs",
        ];
        let first = commit(&tree, "one");
        write("crates/batten-base/src/lib.rs", "b2");
        let direct = commit(&tree, "direct dependency");
        write("crates/batten-fsio/src/lib.rs", "f2");
        let transitive = commit(&tree, "transitive dependency");
        write("crates/batten-codemods/src/lib.rs", "c2");
        let dependent = commit(&tree, "dependent crate");
        let key = |sha: &str| {
            binary_source_key(&crate::run_cache::ParseCache::off(), &repo, sha).expect("key")
        };
        assert_ne!(key(&first), key(&direct), "a direct dependency's src");
        assert_ne!(
            key(&direct),
            key(&transitive),
            "a transitive dependency's src"
        );
        assert_eq!(
            key(&transitive),
            key(&dependent),
            "codemods depends on batten"
        );
        // A dependency's build script compiles into the binary as surely as
        // its `src` does.
        write("crates/batten-fsio/build.rs", "fn main() {}");
        let mut with_build: Vec<&str> = tree.to_vec();
        with_build.push("crates/batten-fsio/build.rs");
        let built = commit(&with_build, "a dependency's build script");
        assert_ne!(key(&dependent), key(&built), "a dependency's build.rs");
        // A closure crate missing at `rev` is UNKNOWN, never a quiet key: the
        // caller reads the error as "differs" and the guard stays armed.
        let without_fsio: Vec<&str> = with_build
            .iter()
            .copied()
            .filter(|path| !path.starts_with("crates/batten-fsio/"))
            .collect();
        let missing = commit(&without_fsio, "a closure crate removed");
        assert!(
            binary_source_key(&crate::run_cache::ParseCache::off(), &repo, &missing).is_err(),
            "a crate the closure names but the tree lacks keys as unknown"
        );
    }

    /// A perf dir nothing else in this process writes, keyed on pid and thread.
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn perf_scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "batten-perf-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("perf scratch");
        dir
    }

    /// A sibling base build with a marker file and a fixed modification time.
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn sibling(perf: &Path, sha: &str, age_secs: u64) {
        let dir = base_target_dir(perf, sha);
        std::fs::create_dir_all(&dir).expect("sibling");
        std::fs::write(dir.join("marker"), sha).expect("marker");
        let when = batten_ambient::clock::real::wall() - std::time::Duration::from_secs(age_secs);
        // WINDOWS OPENS A DIRECTORY ONLY WITH BACKUP SEMANTICS, and a plain
        // `File::open` of one fails there — measured red on the `windows` job,
        // green everywhere else. The flag is what `CreateFileW` requires to hand
        // back a directory handle, and write access is what setting its time needs.
        #[cfg(windows)]
        let handle = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(&dir)
        };
        #[cfg(not(windows))]
        let handle = std::fs::File::open(&dir);
        handle
            .and_then(|handle| handle.set_modified(when))
            .expect("set the sibling's mtime");
    }

    /// CLOUD-1891: the base key misses whenever `main` moves, so a miss must
    /// warm-start from the NEWEST previous base build rather than compile cold.
    ///
    /// MUTANT: seeding from the oldest sibling (`min_by_key`) moves `base-a`
    /// instead and this case goes red.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn a_missing_base_is_seeded_from_the_newest_previous_build() {
        let perf = perf_scratch("seed-newest");
        sibling(&perf, "a", 600);
        sibling(&perf, "b", 60);
        seed_base_target_dir(&batten_fsio::disk::Disk, &perf, "c").expect("seed");
        let seeded = base_target_dir(&perf, "c").join("marker");
        assert_eq!(
            crate::fsio::stream::source_text(seeded).expect("seeded"),
            "b"
        );
        assert!(
            !base_target_dir(&perf, "b").exists(),
            "a rename, not a copy"
        );
        assert!(
            base_target_dir(&perf, "a").exists(),
            "the older build is untouched"
        );
    }

    /// ANTI-VACUITY: with nothing to seed from, nothing is invented and the
    /// build runs cold exactly as before.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn with_no_previous_build_nothing_is_created() {
        let perf = perf_scratch("seed-none");
        seed_base_target_dir(&batten_fsio::disk::Disk, &perf, "c").expect("seed");
        assert!(!base_target_dir(&perf, "c").exists());
    }

    /// A key that is already present is never overwritten by a sibling.
    #[test]
    #[expect(
        clippy::expect_used,
        reason = "test-only: a failed fixture write should fail the case loudly"
    )]
    fn a_present_key_is_left_alone() {
        let perf = perf_scratch("seed-present");
        sibling(&perf, "c", 600);
        sibling(&perf, "d", 60);
        seed_base_target_dir(&batten_fsio::disk::Disk, &perf, "c").expect("seed");
        let kept = base_target_dir(&perf, "c").join("marker");
        assert_eq!(crate::fsio::stream::source_text(kept).expect("kept"), "c");
        assert!(base_target_dir(&perf, "d").exists());
    }

    fn changed(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn a_crate_change_is_measured() {
        // The control. Without it every refusal below could come from a predicate
        // that never selects anything.
        let selection = select(
            &changed(&["crates/batten/src/lib.rs"]),
            &wiring_paths(),
            &[],
        );
        assert!(selection.measure);
        assert_eq!(selection.touched, vec![String::from("crates/")]);
    }

    #[test]
    fn a_docs_only_change_is_not() {
        // The economy CLOUD-224 bought, and the half that keeps this from
        // degenerating into "always run".
        assert!(!select(&changed(&["README.md"]), &wiring_paths(), &[]).measure);
    }

    #[test]
    fn the_committed_config_is_measured() {
        // CLOUD-875's first half: `wired` adjudicates against the repository's own
        // config, so a change to it changes the measured cost.
        let registered = vec![String::from("batten.toml")];
        assert!(select(&changed(&["batten.toml"]), &wiring_paths(), &registered).measure);
    }

    #[test]
    fn a_registered_module_is_measured() {
        // CLOUD-875's second half, and the shape of every one of wave 1's ~80
        // migrations: a policy row plus its module, no crate source at all.
        let registered = vec![String::from("policy/run-shape.rego")];
        assert!(
            select(
                &changed(&["policy/run-shape.rego"]),
                &wiring_paths(),
                &registered
            )
            .measure
        );
    }

    #[test]
    fn a_file_under_a_bundle_root_is_measured() {
        // The other spelling CLOUD-833 admits. A bundle is registered by its ROOT,
        // so a file added under it tomorrow is covered by the entry written today
        // — which is what deriving buys over listing.
        let registered = vec![String::from("policy/bundle")];
        assert!(
            select(
                &changed(&["policy/bundle/inner.rego"]),
                &wiring_paths(),
                &registered
            )
            .measure
        );
    }

    #[test]
    fn a_sibling_prefix_is_not_confused_for_a_directory() {
        // `crates` must not match `crates-vendored/`. Without the separator the
        // predicate widens silently rather than visibly, which is the whole class
        // this module is about.
        assert!(!select(&changed(&["crates-vendored/x.rs"]), &wiring_paths(), &[]).measure);
    }

    #[test]
    fn the_wiring_is_derived_from_the_harness_table() {
        // CLOUD-697's half, and the reason it can live in the core at all: which
        // file a host wires is a HARNESS fact `Harness::wiring` already carries,
        // never a consumer one.
        let paths = wiring_paths();
        assert!(
            !paths.is_empty(),
            "the harness table names at least one wiring file"
        );
        // EVERY subject is taken FROM the derived set rather than typed. That is
        // what keeps the case honest for a repository wired to another host, and
        // what keeps a consumer's artifact name out of the core — the property
        // `no_artifact_name_reaches_the_core` computes, which caught the first
        // draft of this very case.
        for path in &paths {
            assert!(
                select(&changed(&[path.as_str()]), &paths, &[]).measure,
                "{path}"
            );
        }
    }

    #[test]
    fn a_launcher_beside_the_settings_file_is_measured() {
        // The measured CLOUD-697 instance: a commit touching only the launcher
        // changed what `wired` invokes and skipped the gate it needed.
        //
        // The directory is DERIVED for the same reason the case above derives its
        // subject: the launcher lives beside the settings file, and which
        // directory that is belongs to the harness table. A directory entry is
        // the one that is a proper prefix of another — no extension test, and
        // nothing typed.
        let paths = wiring_paths();
        let launchers: Vec<String> = paths
            .iter()
            .filter(|dir| {
                paths.iter().any(|other| {
                    other.as_str() != dir.as_str() && other.starts_with(&format!("{dir}/"))
                })
            })
            .map(|dir| format!("{dir}/launcher.sh"))
            .collect();
        assert!(
            !launchers.is_empty(),
            "the harness table names a directory its settings file sits in: {paths:?}"
        );
        for launcher in &launchers {
            assert!(
                select(&changed(&[launcher.as_str()]), &paths, &[]).measure,
                "{launcher}"
            );
        }
    }

    #[test]
    fn the_skip_message_names_the_set_it_consulted() {
        // CLOUD-875 §5. The predecessor claimed "neither the binary nor its wiring
        // changed" having consulted neither the config nor the modules — a
        // sentence wider than its evidence.
        let selection = select(
            &changed(&["README.md"]),
            &wiring_paths(),
            &[String::from("batten.toml")],
        );
        let message = selection.skip_message("abcdef1234", "1234abcdef");
        assert!(message.contains("batten.toml"), "{message}");
        assert!(message.contains("crates/"), "{message}");
        assert!(message.contains("Cargo.lock"), "{message}");
    }

    // --- the acquisition sweep (CLOUD-935, ported under CLOUD-1229) ----------

    #[test]
    fn the_sweep_points_are_read_in_the_order_they_were_declared() {
        // The FIRST entry is the ratio base, so order is load-bearing rather than
        // cosmetic: a parse that sorted or deduplicated would silently re-base
        // every ratio the sweep prints.
        let (Ok(swept), Ok(reversed)) = (parse_ns("1,16,64,256"), parse_ns("256, 1")) else {
            panic!("a well-formed declaration parses");
        };
        assert_eq!(swept, vec![1, 16, 64, 256]);
        assert_eq!(reversed, vec![256, 1]);
    }

    #[test]
    fn a_declaration_that_names_no_sweep_point_is_refused() {
        // COULD-NOT-LOOK RATHER THAN AN EMPTY SWEEP. An empty list would print no
        // arms, no ratios and exit 0 — a measurement that did not happen wearing
        // a clean run's clothes, which is the one shape a bench harness must not
        // produce (CLOUD-1208 measured this class twice).
        assert!(parse_ns("").is_err());
        assert!(parse_ns(",,").is_err());
        assert!(parse_ns("1,many").is_err());
    }

    /// The rendered reading, byte for byte.
    ///
    /// House-style §6 applies to a bench verb's output too, and the fields here
    /// are `Record`'s own plus three lines this harness adds. Pinning the bytes is
    /// what stops the ratio precision or the field order drifting under a reader
    /// who is diffing two runs.
    #[test]
    fn the_reading_renders_arms_then_ratios_then_the_spread_then_the_term() {
        let arm = |path: &str, p50: f64| Record {
            arm: "acquire",
            path: path.to_owned(),
            p50,
            p95: 6.0,
            mean: 5.0,
            runs: 100,
            ir: None,
        };
        let sweep = Sweep {
            arms: vec![arm("acquire-1", 4.75), arm("acquire-256", 6.12)],
            ratios: vec![(String::from("acquire-256/acquire-1"), 6.12 / 4.75)],
            nulls: vec![0.958, 1.022],
            per_document: Some((5.37, 255)),
        };
        assert_eq!(
            sweep.to_string(),
            "arm=acquire path=acquire-1 p50=4.75 p95=6 mean=5 runs=100\n\
             arm=acquire path=acquire-256 p50=6.12 p95=6 mean=5 runs=100\n\
             ratio=acquire-256/acquire-1 value=1.288\n\
             ratio=null0 value=0.958\n\
             ratio=null1 value=1.022\n\
             null-spread low=0.958 high=1.022 pairs=2\n\
             per-document us=5.37 over=255 documents\n"
        );
    }

    #[test]
    fn a_sweep_with_no_null_pairs_prints_no_spread_it_cannot_have() {
        // ANTI-VACUITY on the line above. `null-spread` over an empty set would
        // render `low=inf high=-inf`, which reads as a measured width and is the
        // opposite of one — the fold's identities leaking into a published number.
        let sweep = Sweep {
            arms: Vec::new(),
            ratios: Vec::new(),
            nulls: Vec::new(),
            per_document: None,
        };
        assert_eq!(sweep.to_string(), "");
    }

    /// Fails by: `short` answering anything but the first eight characters, or
    /// the whole of a shorter one.
    #[test]
    fn a_sha_is_shortened_to_eight_characters() {
        assert_eq!(short("abcdef1234"), "abcdef12");
        assert_eq!(short("abc"), "abc");
    }

    /// Fails by: `measurement` rendering anything but `perf`'s own record shape.
    #[test]
    fn a_measurement_is_the_record_without_its_arm() {
        let record = Record {
            arm: "head",
            path: String::from("noop"),
            p50: 1.234,
            p95: 2.0,
            mean: 1.5,
            runs: 3,
            ir: None,
        };
        assert_eq!(
            record.measurement(),
            "path=noop p50=1.23 p95=2 mean=1.5 runs=3"
        );
    }

    /// Fails by: `env_or` ignoring the variable or the fallback, or `which`
    /// answering a constant.
    #[test]
    fn the_environment_and_path_are_read_as_declared() {
        let cache = crate::run_cache::ParseCache::off();
        assert_eq!(
            env_or(&cache, "BATTEN_PERF_CASE_NEVER_SET", "fallback"),
            "fallback"
        );
        assert_eq!(
            Some(env_or(&cache, "PATH", "fallback")),
            batten_ambient::host::var("PATH")
        );
        assert_eq!(which(&cache, "batten-perf-case-no-such-program"), None);
        if cfg!(unix) {
            assert!(which(&cache, "sh").is_some_and(|found| found.is_file()));
        }
    }

    /// Fails by: `perf_dir`, `out_dir` or `acquire_out_dir` answering an empty
    /// path, or either out directory keeping a previous run's bytes.
    #[test]
    fn each_out_directory_is_under_the_checkout_and_starts_empty() -> Result<()> {
        let cache = crate::run_cache::ParseCache::off();
        let repo = perf_scratch("out-dirs");
        let perf = perf_dir(&cache, &repo);
        assert!(
            perf.starts_with(&repo) && perf != repo,
            "{}",
            perf.display()
        );
        let stale = perf.join("pair").join("stale");
        std::fs::create_dir_all(&stale)?;
        let pair = out_dir(&cache, &repo)?;
        assert_eq!(
            crate::git::canonical(&pair),
            crate::git::canonical(&perf.join("pair"))
        );
        assert!(!stale.exists(), "a previous run's records are cleared");
        let acquire = acquire_out_dir(&cache, &repo)?;
        assert!(crate::git::canonical(&acquire).starts_with(crate::git::canonical(&repo)));
        assert!(acquire.ends_with("acquire") && acquire.is_dir());
        Ok(())
    }

    /// Fails by: `declared_ns` answering a constant rather than the declaration.
    #[test]
    fn the_declared_sweep_is_the_parsed_declaration() -> Result<()> {
        let cache = crate::run_cache::ParseCache::off();
        assert_eq!(
            declared_ns(&cache)?,
            parse_ns(&env_or(&cache, NS_VAR, DEFAULT_NS))?
        );
        assert!(declared_ns(&cache)?.len() > 1);
        Ok(())
    }

    /// Keeping the head removes only the OTHER `base-*` builds: the live base
    /// and everything that is not a base build stay.
    ///
    /// Fails by: either `&&` in the stale test read as `||`, which removes the
    /// run's own `pair/` directory (and the head inside it) or the live base.
    #[test]
    fn keeping_the_head_removes_only_other_base_builds() -> Result<()> {
        let perf = perf_scratch("keep-others");
        let head = perf.join("pair").join("batten-head");
        std::fs::create_dir_all(perf.join("pair"))?;
        std::fs::write(&head, b"head")?;
        std::fs::create_dir_all(base_target_dir(&perf, "livebase"))?;
        std::fs::create_dir_all(base_target_dir(&perf, "stale"))?;
        keep_as_base(
            &batten_fsio::disk::Disk,
            &perf,
            "headkey",
            &head,
            "livebase",
        )?;
        assert!(head.is_file(), "a directory that is no base build stays");
        assert!(base_target_dir(&perf, "livebase").is_dir());
        assert!(!base_target_dir(&perf, "stale").exists());
        assert_eq!(
            crate::fsio::stream::source_bytes(base_binary(&perf, "headkey"))?,
            b"head"
        );
        Ok(())
    }

    /// Fails by: `surface_row` answering a constant, or matching every id but
    /// the one asked for.
    #[test]
    fn a_surface_row_is_found_by_id_at_any_depth() {
        let document = batten_facts::json::json!({
            "id": "root",
            "subcommands": [
                {"id": "a", "path": "x"},
                {"id": "b", "subcommands": [{"id": "deep", "path": "y"}]},
            ],
        });
        let path = |id: &str| {
            surface_row(&document, id)
                .and_then(|row| row.get("path"))
                .and_then(batten_facts::json::Value::as_str)
        };
        assert_eq!(path("deep"), Some("y"));
        assert_eq!(path("a"), Some("x"));
        assert!(surface_row(&document, "absent").is_none());
    }

    /// The mediation verb is asked of the binary, and a binary that cannot
    /// answer is refused rather than defaulted.
    ///
    /// Fails by: `mediation_verb` answering a constant, or its exit-status test
    /// inverted.
    #[test]
    fn the_mediation_verb_is_the_binarys_own() -> Result<()> {
        let dir = perf_scratch("mediation-verb");
        // On every target: a binary that cannot be run has no surface to read.
        let Err(absent) = mediation_verb(
            &batten_ambient::host::HostEnv::default(),
            &dir.join("absent"),
        ) else {
            bail!("a binary that does not exist has no surface to read");
        };
        assert!(absent.to_string().contains("could not ask"), "{absent}");
        // The stand-in binary is a shell script, which only unix runs: off unix
        // only the refusal above is asserted, and the exit-status and verb
        // mutants go unjudged there.
        if cfg!(unix) {
            use crate::engine::make_executable;
            let document = batten_facts::json::json!({
                "id": "root",
                "subcommands": [{"id": crate::surface::MEDIATION_ID, "path": "adjudicate"}],
            });
            let answers = dir.join("answers");
            std::fs::write(
                &answers,
                format!(
                    "#!/bin/sh\n[ \"$1 $2 $3\" = 'spec --format json' ] || exit 9\nprintf '%s' '{document}'\n"
                ),
            )?;
            make_executable(&answers)?;
            assert_eq!(
                mediation_verb(&batten_ambient::host::HostEnv::default(), &answers)?,
                "adjudicate"
            );
            let fails = dir.join("fails");
            std::fs::write(&fails, "#!/bin/sh\nexit 3\n")?;
            make_executable(&fails)?;
            let Err(refused) = mediation_verb(&batten_ambient::host::HostEnv::default(), &fails)
            else {
                bail!("a binary that exits non-zero has no surface to read");
            };
            assert!(
                refused.to_string().contains("could not report its surface"),
                "{refused}"
            );
        }
        Ok(())
    }

    /// THE PROBE RUNS UNDER THE RUN'S ENVIRONMENT (27 Dec, CLOUD-2904 AU30):
    /// the stand-in answers its surface only when it reads the run's value,
    /// whatever the process's scope states.
    ///
    /// Fails by: `mediation_verb` building its child from the process's scope.
    #[test]
    fn the_mediation_probe_runs_under_the_runs_environment() -> Result<()> {
        use crate::engine::make_executable;
        const PROBE: &str = "BATTEN_MEDIATION_PROBE";
        // A shell stand-in, which only unix runs; off unix there is no binary
        // to probe and the run's environment is carried by the same builder.
        if !cfg!(unix) {
            return Ok(());
        }
        let dir = perf_scratch("mediation-env");
        let document = batten_facts::json::json!({
            "id": "root",
            "subcommands": [{"id": crate::surface::MEDIATION_ID, "path": "adjudicate"}],
        });
        let answers = dir.join("answers");
        std::fs::write(
            &answers,
            format!("#!/bin/sh\n[ \"${PROBE}\" = run ] || exit 9\nprintf '%s' '{document}'\n"),
        )?;
        make_executable(&answers)?;
        let run = batten_ambient::host::HostEnv::default().set(PROBE, "run");
        let verb = mediation_verb(&run, &answers)?;
        assert_eq!(verb, "adjudicate");
        Ok(())
    }

    /// The wired arm is the settings file's batten command, pinned to the arm's
    /// own binary and tree.
    ///
    /// Fails by: `wired_command` answering a constant, the pre-tool spelling
    /// matched as any OTHER event's, or the bare-`batten` substitution applied
    /// to a first word that is not `batten`.
    #[test]
    fn the_wired_command_is_the_settings_files_own() -> Result<()> {
        // The file the harness itself registers, never a name this case spells.
        let Some(wiring) = Harness::ClaudeCode.wiring() else {
            bail!("the measured harness registers a wiring file");
        };
        let file = match wiring.file {
            WiringFile::Key { path, .. } | WiringFile::Whole(path) => path,
        };
        let settings = |tree: &Path, command: &str| -> Result<()> {
            let path = tree.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let document = batten_facts::json::json!({"hooks": {"PreToolUse": [{
                "matcher": "*",
                "hooks": [
                    {"type": "command", "command": "echo unrelated"},
                    {"type": "command", "command": command},
                ],
            }]}});
            std::fs::write(path, document.to_string())?;
            Ok(())
        };
        let bare = perf_scratch("wired-bare");
        settings(&bare, "batten hook --harness claude-code")?;
        let tree = bare.to_string_lossy().into_owned();
        assert_eq!(
            wired_command(&batten_fsio::disk::Disk, &bare, Path::new("/arm/batten"))?.rendered(),
            [
                String::from("env"),
                format!("-C{tree}"),
                format!("CLAUDE_PROJECT_DIR={tree}"),
                String::from("BATTEN_BIN=/arm/batten"),
                String::from("/arm/batten"),
                String::from("hook"),
                String::from("--harness"),
                String::from("claude-code"),
            ]
        );
        let launcher = perf_scratch("wired-launcher");
        settings(&launcher, "$CLAUDE_PROJECT_DIR/bin/batten-launch hook")?;
        let tree = launcher.to_string_lossy().into_owned();
        assert_eq!(
            wired_command(
                &batten_fsio::disk::Disk,
                &launcher,
                Path::new("/arm/batten")
            )?
            .rendered()
            .get(4..),
            Some(&[format!("{tree}/bin/batten-launch"), String::from("hook")][..])
        );
        Ok(())
    }

    /// Fails by: `stage` answering without copying the fixture.
    #[test]
    fn the_fixture_is_staged_without_its_suffix() -> Result<()> {
        let repo = perf_scratch("stage-repo");
        let out = perf_scratch("stage-out");
        let fixture = repo.join("crates/batten/tests/fixtures/repos/forbid-clean");
        std::fs::create_dir_all(&fixture)?;
        std::fs::write(fixture.join("batten.toml.in"), "authority")?;
        std::fs::write(fixture.join("lib.rs.in"), "source")?;
        let (check, hooks) = stage(&crate::fsio::disk::Disk, &repo, &out)?;
        assert_eq!(check, out.join("check-repo"));
        assert_eq!(hooks, repo.join("crates/batten/tests/fixtures/hooks"));
        assert_eq!(
            crate::fsio::stream::source_text(check.join("batten.toml"))?,
            "authority"
        );
        assert_eq!(
            crate::fsio::stream::source_text(check.join("lib.rs"))?,
            "source"
        );
        Ok(())
    }

    /// The commit fixture's TOML is read off the tree: the largest tracked
    /// root-level `.toml` that is not Batten's own config or the Cargo manifest.
    ///
    /// Fails by: a hardcoded name (picks nothing here, or the wrong one), size
    /// ignored (`small.toml` sorts first), a nested file admitted (`deep/huge.toml`
    /// is the largest), an untracked file admitted, or `batten.*`/`Cargo.toml`
    /// admitted (each is larger than the winner).
    #[test]
    fn the_commit_toml_is_the_largest_unbound_root_toml_the_tree_tracks() -> Result<()> {
        let repo = perf_scratch("commit-toml");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::create_dir_all(repo.join("deep"))?;
        let big = "# line\n".repeat(50);
        let bigger = "# line\n".repeat(100);
        let biggest = "# line\n".repeat(200);
        for (path, body) in [
            ("small.toml", "a = 1\n"),
            ("tools.toml", big.as_str()),
            ("batten.toml", bigger.as_str()),
            ("batten.example.toml", bigger.as_str()),
            ("Cargo.toml", bigger.as_str()),
            ("deep/huge.toml", biggest.as_str()),
            ("notes.txt", biggest.as_str()),
        ] {
            std::fs::write(repo.join(path), body)?;
        }
        let tracked = [
            "small.toml",
            "tools.toml",
            "batten.toml",
            "batten.example.toml",
            "Cargo.toml",
            "deep/huge.toml",
            "notes.txt",
        ]
        .map(str::to_owned);
        crate::gitwrite::commit_paths(&repo, &tracked, "base\n")?;
        std::fs::write(repo.join("untracked.toml"), &biggest)?;
        assert_eq!(
            commit_toml(&crate::run_cache::ParseCache::off(), &repo)?,
            "tools.toml"
        );
        Ok(())
    }

    /// Two candidates of one size: the first in index order is kept, so the
    /// fixture names the same file however the tie arises.
    ///
    /// Fails by: a later candidate of equal size displacing the one chosen.
    #[test]
    fn a_tie_in_size_keeps_the_first_candidate() -> Result<()> {
        let repo = perf_scratch("commit-toml-tie");
        crate::gitwrite::init_on_main(&repo)?;
        for path in ["a.toml", "b.toml"] {
            std::fs::write(repo.join(path), "a = 1\n")?;
        }
        let tracked = ["a.toml", "b.toml"].map(str::to_owned);
        crate::gitwrite::commit_paths(&repo, &tracked, "base\n")?;
        assert_eq!(
            commit_toml(&crate::run_cache::ParseCache::off(), &repo)?,
            "a.toml"
        );
        Ok(())
    }

    /// With no candidate the fixture is refused, naming what it needed.
    ///
    /// Fails by: an empty name returned, which stages nothing and prices a
    /// `taplo` over no file.
    #[test]
    fn a_tree_tracking_no_unbound_root_toml_is_refused() -> Result<()> {
        let repo = perf_scratch("commit-toml-none");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::write(repo.join("batten.toml"), "version = 1\n")?;
        crate::gitwrite::commit_paths(&repo, &[String::from("batten.toml")], "base\n")?;
        let Err(refusal) = commit_toml(&crate::run_cache::ParseCache::off(), &repo) else {
            bail!("a tree with no candidate TOML chose one");
        };
        let refusal = refusal.to_string();
        assert!(refusal.contains("root-level TOML"), "{refusal}");
        Ok(())
    }

    /// The commit fixture is a shared clone of the checkout carrying exactly one
    /// staged one-line change to a Rust source and to the config, a commit
    /// message where `commit-msg` reads it, and an identity of its own.
    ///
    /// Fails by: the clone skipped, a subject left unstaged or unchanged, a
    /// third path staged, the message absent, or the identity left to the host
    /// (whose own may be one the attribution gate refuses).
    #[test]
    fn the_commit_fixture_is_a_clone_with_one_staged_line_per_subject() -> Result<()> {
        const COMMIT_TOML: &str = "tools.toml";
        let repo = perf_scratch("commit-source");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::create_dir_all(repo.join("crates/batten/src"))?;
        std::fs::write(repo.join(COMMIT_SOURCE), "fn main() {}\n")?;
        std::fs::write(repo.join("batten.toml"), "version = 1\n")?;
        std::fs::write(repo.join(COMMIT_TOML), "[tools]\n")?;
        std::fs::write(repo.join("other.txt"), "untouched\n")?;
        crate::gitwrite::commit_paths(
            &repo,
            &[
                COMMIT_SOURCE.to_owned(),
                String::from("batten.toml"),
                COMMIT_TOML.to_owned(),
                String::from("other.txt"),
            ],
            "base\n",
        )?;
        pin_trunk(&crate::run_cache::ParseCache::off(), &repo)?;
        let out = perf_scratch("commit-out");
        let commit = stage_commit(
            &crate::run_cache::ParseCache::off(),
            &repo,
            &out,
            COMMIT_TOML,
        )?;
        assert_eq!(commit, out.join("commit-repo"));
        let staged: Vec<String> =
            crate::git::staged_paths(&batten_ambient::host::HostEnv::default().sealed(), &commit)?
                .into_iter()
                .collect();
        assert_eq!(staged, ["batten.toml", COMMIT_SOURCE, COMMIT_TOML]);
        for (path, before) in [
            (COMMIT_SOURCE, "fn main() {}\n"),
            ("batten.toml", "version = 1\n"),
            (COMMIT_TOML, "[tools]\n"),
        ] {
            let after = crate::fsio::stream::source_text(commit.join(path))?;
            let added = after.strip_prefix(before).unwrap_or_default();
            assert_eq!(added.lines().count(), 1, "{path}: {after:?}");
        }
        assert!(crate::fsio::stream::source_text(commit.join(COMMIT_MESSAGE))?.contains(':'));
        let config = crate::fsio::stream::source_text(commit.join(".git/config"))?;
        assert!(config.contains(COMMIT_EMAIL), "{config}");
        assert!(
            crate::git::resolve_ref(
                &batten_ambient::host::HostEnv::default(),
                &commit,
                TRUNK_REF
            )?
            .is_some(),
            "the clone carries the trunk ref the branch-relative steps read"
        );
        Ok(())
    }

    /// Fails by: a subject whose last line has no newline taking the staged
    /// line glued onto that last line, so the fixture's diff edits a line
    /// rather than adding one.
    #[test]
    fn a_subject_without_a_final_newline_takes_the_line_on_its_own() -> Result<()> {
        const COMMIT_TOML: &str = "tools.toml";
        let repo = perf_scratch("commit-unterminated");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::create_dir_all(repo.join("crates/batten/src"))?;
        std::fs::write(repo.join(COMMIT_SOURCE), "fn main() {}\n")?;
        std::fs::write(repo.join("batten.toml"), "version = 1\n")?;
        std::fs::write(repo.join(COMMIT_TOML), "[tools]")?;
        crate::gitwrite::commit_paths(
            &repo,
            &[
                COMMIT_SOURCE.to_owned(),
                String::from("batten.toml"),
                COMMIT_TOML.to_owned(),
            ],
            "base\n",
        )?;
        pin_trunk(&crate::run_cache::ParseCache::off(), &repo)?;
        let out = perf_scratch("commit-unterminated-out");
        let commit = stage_commit(
            &crate::run_cache::ParseCache::off(),
            &repo,
            &out,
            COMMIT_TOML,
        )?;
        assert_eq!(
            crate::fsio::stream::source_text(commit.join(COMMIT_TOML))?,
            "[tools]\n# perf: one staged line\n"
        );
        Ok(())
    }

    /// Point `origin/main` at `repo`'s `HEAD`, as a fetched checkout has it.
    fn pin_trunk(cache: &crate::run_cache::ParseCache, repo: &Path) -> Result<()> {
        let head = crate::git::resolve_ref(&cache.env(), repo, "HEAD")?
            .ok_or_else(|| anyhow::anyhow!("the fixture has a HEAD"))?;
        let at = repo.join(".git").join(TRUNK_REF);
        std::fs::create_dir_all(at.parent().unwrap_or(repo))?;
        std::fs::write(at, format!("{head}\n"))?;
        Ok(())
    }

    /// A checkout with no `origin/main` is refused at staging, naming the ref
    /// and the fetch, instead of reaching hyperfine as an arm that exits 2.
    ///
    /// Fails by: the precondition dropped (the clone is staged and the
    /// cfg-gated-test arm later denies "diff read absent"), or a refusal that
    /// does not name what to fetch.
    #[test]
    fn a_checkout_without_the_trunk_ref_is_refused_before_staging() -> Result<()> {
        let repo = perf_scratch("commit-no-trunk");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::write(repo.join("batten.toml"), "version = 1\n")?;
        crate::gitwrite::commit_paths(&repo, &[String::from("batten.toml")], "base\n")?;
        let out = perf_scratch("commit-no-trunk-out");
        let Err(refusal) = stage_commit(
            &crate::run_cache::ParseCache::off(),
            &repo,
            &out,
            "tools.toml",
        ) else {
            bail!("no origin/main, no fixture");
        };
        let refusal = refusal.to_string();
        assert!(
            refusal.contains(TRUNK_REF) && refusal.contains("git fetch origin main"),
            "{refusal}"
        );
        assert!(!out.join("commit-repo").exists(), "nothing was staged");
        Ok(())
    }

    /// hyperfine splits a command line into words itself (`--shell=none`), so a
    /// word carrying a space or a quote is quoted and every other word is not.
    ///
    /// Fails by: `--rule 'test cover missing'` reaching the binary as three
    /// words, or a quote inside a word ending its quoting.
    #[test]
    fn a_word_with_a_space_or_quote_is_quoted_for_the_runner() {
        let argv = [
            "/bin/batten",
            "check",
            "--rule",
            "test cover missing",
            "it's",
        ]
        .map(String::from);
        assert_eq!(
            command_line(&argv),
            r"/bin/batten check --rule 'test cover missing' 'it'\''s'"
        );
    }

    /// The trunk is the declared one, and only a record line enters the series.
    ///
    /// Fails by: `on_trunk` answering a constant or its branch guard inverted,
    /// `record_series` answering a constant, or either of its line filters
    /// inverted.
    #[test]
    fn a_series_is_recorded_from_the_declared_trunk_only() -> Result<()> {
        let cache = crate::run_cache::ParseCache::off();
        let repo = perf_scratch("on-trunk");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::write(
            repo.join("batten.toml"),
            "version = 1\nmust_land_on = \"origin/main\"\n",
        )?;
        crate::gitwrite::commit_paths(&repo, &[String::from("batten.toml")], "one")?;
        assert_eq!(on_trunk(&crate::run_cache::ParseCache::off(), &repo)?, None);

        let head = crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &repo)?;
        let said = record_series(&cache, &repo, "path=noop p50=1\n  \npath=check p50=2\n")?;
        assert_eq!(
            said,
            format!(
                "perf record: appended a {} measurement to refs/notes/perf for {}",
                env_or(&cache, METRIC_VAR, "wall-clock"),
                short(&head)
            )
        );
        assert!(record_series(&cache, &repo, "\n  \n").is_err());
        let Err(stray) = record_series(&cache, &repo, "path=noop\nnoise\n") else {
            bail!("a stray line must not enter the series");
        };
        assert!(stray.to_string().contains("(noise)"), "{stray}");

        std::fs::write(
            repo.join("batten.toml"),
            "version = 1\nmust_land_on = \"origin/trunk\"\n",
        )?;
        assert_eq!(
            on_trunk(&crate::run_cache::ParseCache::off(), &repo)?,
            Some(String::from("main"))
        );
        Ok(())
    }

    /// Fails by: the `summary:` prefix or the integer parse replaced.
    #[test]
    fn the_count_is_the_summary_line() {
        let text = "desc: I1 cache:\ncmd: /arm/batten hook\nevents: Ir\nsummary: 7089333\n";
        assert_eq!(summary_count(text), Some(7_089_333));
        assert_eq!(summary_count("summary: 7,089,333\n"), None);
        assert_eq!(summary_count("events: Ir\n"), None);
    }

    /// Fails by: `counted` keeping a count for a run that did not exit 0, or
    /// `compare` passing a head that has none.
    #[test]
    fn a_head_that_crashes_has_no_count_and_the_gate_exits_3() {
        let cache = crate::run_cache::ParseCache::off();
        // A signal has no exit code: `ExitStatus::code` answers `None`.
        let ok = Some(0);
        let signalled = None;
        let exit3 = Some(3);
        assert_eq!(counted(ok, Some(7)), Some(7));
        assert_eq!(counted(ok, None), None);
        assert_eq!(counted(signalled, Some(7)), None);
        assert_eq!(counted(exit3, Some(7)), None);
        let input = "arm=base path=hook p50=3 ir=7\narm=head path=hook p50=3 ir=none\n";
        assert!(compare(&cache, input).is_err());
    }

    /// Fails by: the counted argv carrying `env`, the binary moved off the
    /// first word after the out file, the arm's own variable losing a clash, or
    /// a `cmd:` naming another program accepted.
    #[test]
    fn the_counted_program_is_the_batten_binary() -> Result<()> {
        let out = Path::new("/o/posttool.head.cg");
        let posttool = state_prefixed(
            "/s-head",
            &[String::from("/arm/batten"), String::from("hook")],
        );
        let argv = cachegrind_argv(out, &posttool);
        assert_eq!(
            argv,
            [
                "--tool=cachegrind",
                "--cache-sim=no",
                "--cachegrind-out-file=/o/posttool.head.cg",
                "/arm/batten",
                "hook"
            ]
        );
        let shared = [(String::from("XDG_DATA_HOME"), String::from("/shared"))];
        let env = cachegrind_env(&shared, &posttool);
        assert_eq!(
            env.iter()
                .filter(|(name, _)| name == "XDG_DATA_HOME")
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>(),
            ["/s-head"]
        );
        let plain =
            Invocation::from_rendered(&[String::from("/arm/batten"), String::from("check")]);
        assert_eq!(cachegrind_env(&shared, &plain), shared);

        let tree = perf_scratch("counted-wired");
        let settings = tree.join(".claude");
        std::fs::create_dir_all(&settings)?;
        std::fs::write(
            settings.join("settings.json"),
            r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"batten hook --harness claude-code"}]}]}}"#,
        )?;
        let wired = wired_command(&batten_fsio::disk::Disk, &tree, Path::new("/arm/batten"))?;
        let argv = cachegrind_argv(out, &wired);
        assert_eq!(argv.get(3).map(String::as_str), Some("/arm/batten"));
        assert!(!argv.iter().any(|word| word == "env"), "{argv:?}");
        assert_eq!(Invocation::from_rendered(&wired.rendered()), wired);

        assert!(counts_the_binary(
            "/arm/batten hook --harness claude-code",
            &wired
        ));
        assert!(!counts_the_binary("env -C/t /arm/batten hook", &wired));
        Ok(())
    }

    /// Fails by: the `HOME` exclusion inverted, which keeps `HOME` alone.
    #[test]
    fn a_state_prefix_relocates_everything_but_home() {
        let argv = [String::from("bin"), String::from("x")];
        assert_eq!(
            state_prefixed("/s", &argv).rendered(),
            [
                "env",
                "APPDATA=/s",
                "LOCALAPPDATA=/s",
                "XDG_DATA_HOME=/s",
                "bin",
                "x"
            ]
        );
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    /// Fails by: the prefix kept on a single arm, a `-C` naming another
    /// directory dropped, or the argv after the prefix truncated.
    #[test]
    fn a_single_arms_env_prefix_becomes_its_environment() {
        let here = Path::new("/t");
        let (env, argv) = unprefixed(here, words("env -C/t A=/t B=/b /bin/x adjudicate --h"));
        assert_eq!(
            env,
            [
                (String::from("A"), String::from("/t")),
                (String::from("B"), String::from("/b"))
            ]
        );
        assert_eq!(argv, words("/bin/x adjudicate --h"));

        let elsewhere = words("env -C/u A=1 /bin/x");
        assert_eq!(unprefixed(here, elsewhere.clone()), (Vec::new(), elsewhere));

        let plain = words("/bin/x hook");
        assert_eq!(unprefixed(here, plain.clone()), (Vec::new(), plain));

        let bare = words("env A=1");
        assert_eq!(unprefixed(here, bare.clone()), (Vec::new(), bare));
    }

    /// Fails by: the seconds-to-milliseconds factor or the fallback mean's
    /// divisor replaced.
    #[test]
    fn samples_are_summarised_in_milliseconds() -> Result<()> {
        let summary = |p50: f64, mean: f64| Record {
            arm: "head",
            path: String::from("id"),
            p50,
            p95: p50,
            mean,
            runs: 2,
            ir: None,
        };
        assert_eq!(
            summarise("head", "id", &[0.25, 0.25], None)?,
            summary(250.0, 250.0)
        );
        assert_eq!(
            summarise("head", "id", &[0.25, 0.25], Some(0.5))?,
            summary(250.0, 500.0)
        );
        Ok(())
    }

    /// Fails by: either summary arm, or the `Line` forward, rendering anything
    /// but its exact bytes, or the refusal header losing a number.
    #[test]
    fn the_comparison_lines_render_their_exact_bytes() {
        let clean = Comparison {
            threshold: 1.3,
            ..Comparison::default()
        };
        let within = "perf-compare: every measured path is within 1.3x of the merge base";
        assert_eq!(clean.summary(), within);
        assert_eq!(crate::output::Line::line(&clean), within);
        assert_eq!(
            regression_header(1.3),
            "perf-compare: an invocation path is measurably slower than the merge base \
             (threshold 1.3x, measured noise floor 1.001x):"
        );
    }

    /// Fails by: `parse_field` answering a constant, or matching a key that is
    /// only a prefix of the word's.
    #[test]
    fn a_field_is_read_by_its_whole_key() {
        let words = ["arm=base", "pathx=wrong", "path=right"];
        assert_eq!(parse_field(&words, "path"), Some("right"));
        assert_eq!(parse_field(&words, "p50"), None);
    }

    /// Every line that is not a well-formed paired record is named by its
    /// 1-based number, and a blank one is skipped.
    ///
    /// Fails by: any clause of the record test inverted or loosened, the
    /// accepting arm deleted, the line number off by one, or the malformed
    /// refusal skipped.
    #[test]
    fn every_malformed_record_is_named_by_its_line() -> Result<()> {
        assert_eq!(
            parse_pairs("arm=base path=a p50=1.5 p95=2 ir=none\n\narm=head path=b p50=2 ir=7\n")?,
            [
                Paired {
                    arm: String::from("base"),
                    path: String::from("a"),
                    p50: 1.5,
                    ir: None,
                },
                Paired {
                    arm: String::from("head"),
                    path: String::from("b"),
                    p50: 2.0,
                    ir: Some(7),
                },
            ]
        );
        let input = "arm=base path=a p50=1.5\n\
                     \n\
                     noise\n\
                     arm=other path=a p50=1\n\
                     arm=base p50=1\n\
                     arm=base path=a p50=0\n\
                     arm=base path=a p50=inf\n\
                     arm=base path=a p50=x\n\
                     arm=base path=a p50=1 ir=1,000\n\
                     arm=head path=a p50=2\n";
        let Err(refused) = parse_pairs(input) else {
            bail!("malformed records must be refused");
        };
        let message = refused.to_string();
        let named: Vec<&str> = message
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("stdin:"))
            .filter_map(|rest| rest.split(':').next())
            .collect();
        assert_eq!(named, ["3", "4", "5", "6", "7", "8", "9"], "{message}");
        Ok(())
    }

    /// Fails by: the override's finite or positive test loosened, or the
    /// default replaced.
    #[test]
    fn only_a_positive_finite_override_moves_the_threshold() {
        let threshold = |raw: Option<&str>| threshold_from(raw).to_string();
        assert_eq!(threshold(None), "1.3");
        assert_eq!(threshold(Some("2")), "2");
        for refused in ["0", "-1", "inf", "NaN", "x"] {
            assert_eq!(threshold(Some(refused)), "1.3", "{refused}");
        }
    }

    /// Every verdict a comparison reaches, each at its boundary.
    ///
    /// Fails by: a head paired with the wrong base, the ratio's division
    /// replaced, a ceiling or a threshold compared with anything but `>`, or
    /// the applied threshold dropped from the result. No path is exempt
    /// (CLOUD-2973): `c` at 1.5x regresses beside `b`.
    #[test]
    fn a_comparison_decides_each_path_at_its_boundary() -> Result<()> {
        let cache = crate::run_cache::ParseCache::off();
        let input = "arm=base path=a p50=10 ir=10000\narm=base path=b p50=20 ir=20000\n\
                     arm=base path=c p50=10 ir=10000\n\
                     arm=base path=e p50=10 ir=10000\narm=base path=f p50=10 ir=10000\n\
                     arm=head path=a p50=13 ir=13000\narm=head path=b p50=26.2 ir=26200\n\
                     arm=head path=c p50=15 ir=15000\n\
                     arm=head path=e p50=11 ir=11000\narm=head path=f p50=13 ir=13000\n";
        let decided = compare(&cache, input)?;
        assert_eq!(
            decided,
            Comparison {
                regressed: vec![
                    String::from(
                        "  b: base ir=20000 -> head ir=26200 (1.31x); wall p50 20ms -> 26.2ms"
                    ),
                    String::from(
                        "  c: base ir=10000 -> head ir=15000 (1.5x); wall p50 10ms -> 15ms"
                    ),
                ],
                threshold: 1.3,
                reported: [
                    ("a", "10", "13", "1.3"),
                    ("b", "20", "26.2", "1.31"),
                    ("c", "10", "15", "1.5"),
                    ("e", "10", "11", "1.1"),
                    ("f", "10", "13", "1.3"),
                ]
                .iter()
                .map(|(path, base, head, ratio)| {
                    format!(
                        "perf-compare: wall {path} p50 {base}ms -> {head}ms ({ratio}x), \
                         reported, not gated"
                    )
                })
                .collect(),
            }
        );
        Ok(())
    }

    /// Fails by: `config_load`'s zero-sample or zero-reading refusal inverted,
    /// or its arms named for anything but the file they priced.
    #[test]
    fn a_config_load_reading_prices_the_file_it_was_given() -> Result<()> {
        let dir = perf_scratch("config-load");
        let path = dir.join("batten.toml");
        std::fs::write(&path, "version = 1\n")?;
        let sweep = config_load(&crate::run_cache::ParseCache::off(), &path)?;
        let paths: Vec<&str> = sweep.arms.iter().map(|arm| arm.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "config-load-12b",
                "config-parse-12b",
                "config-load-null-12b"
            ]
        );
        assert_eq!(sweep.ratios.len(), 1);
        assert_eq!(sweep.nulls.len(), 1);
        Ok(())
    }

    /// The floor arm declares no row, a swept arm declares one document per
    /// point, and the bundle it registers is what `registered_paths` derives.
    ///
    /// Fails by: `sweep_fixture` writing nothing or its floor test inverted, or
    /// `registered_paths` answering a constant.
    #[test]
    fn a_sweep_fixture_declares_one_document_per_point() -> Result<()> {
        let root = perf_scratch("sweep-fixture");
        let (floor, two) = (root.join("floor"), root.join("two"));
        sweep_fixture(&batten_fsio::disk::Disk, &floor, 0)?;
        assert_eq!(
            crate::fsio::stream::source_text(floor.join("batten.toml"))?,
            "version = 1\n"
        );
        sweep_fixture(&batten_fsio::disk::Disk, &two, 2)?;
        let authority = crate::fsio::stream::source_text(two.join("batten.toml"))?;
        assert!(
            authority.contains("documents = [\"config0.toml\", \"config1.toml\"]"),
            "{authority}"
        );
        assert_eq!(
            crate::fsio::stream::source_text(two.join("config1.toml"))?,
            "quiet = true\n"
        );
        assert!(two.join(".git").is_dir());
        let config = crate::config::parse(
            &crate::run_cache::ParseCache::off(),
            &authority,
            "batten.toml",
        )?;
        assert_eq!(registered_paths(config.rules()), ["policy-acquisition"]);
        Ok(())
    }

    /// The pair's three answers short of a measurement: HEAD as its own merge
    /// base, a change nothing consulted covers, and a crate change, which goes
    /// on to measure and — with no buildable tree here — is could-not-look.
    ///
    /// Fails by: the null test inverted, the merge-base test inverted, the
    /// selection test inverted, `changed_between` answering a constant set, or
    /// `measure` answering an empty measurement.
    #[test]
    fn a_pair_skips_exactly_what_cannot_have_changed() -> Result<()> {
        let repo = perf_scratch("pair-skips");
        crate::gitwrite::init_on_main(&repo)?;
        std::fs::write(
            repo.join("batten.toml"),
            "version = 1\nmust_land_on = \"origin/main\"\n",
        )?;
        crate::gitwrite::commit_paths(&repo, &[String::from("batten.toml")], "one")?;
        let trunk = repo.join(".git/refs/remotes/origin/main");
        std::fs::create_dir_all(trunk.parent().unwrap_or(&repo))?;
        let point_trunk_at_head = || -> Result<String> {
            let head = crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &repo)?;
            std::fs::write(&trunk, format!("{head}\n"))?;
            Ok(head)
        };
        let skipped = |outcome: Outcome| match outcome {
            Outcome::Skipped(said) => Some(said),
            Outcome::Measured(_) => None,
        };

        let base = point_trunk_at_head()?;
        let own = skipped(pair(
            &crate::run_cache::ParseCache::off(),
            &repo,
            Options::default(),
        )?);
        assert_eq!(
            own,
            Some(format!(
                "perf-pair: HEAD is its own merge base ({}) — no change to compare. Nothing \
                 measured.",
                short(&base)
            ))
        );

        std::fs::write(repo.join("README.md"), "docs")?;
        crate::gitwrite::commit_paths(&repo, &[String::from("README.md")], "docs")?;
        let docs = skipped(pair(
            &crate::run_cache::ParseCache::off(),
            &repo,
            Options::default(),
        )?)
        .unwrap_or_default();
        assert!(docs.starts_with("perf-pair: nothing between "), "{docs}");

        std::fs::create_dir_all(repo.join("crates"))?;
        std::fs::write(repo.join("crates/lib.rs"), "fn main() {}")?;
        crate::gitwrite::commit_paths(&repo, &[String::from("crates/lib.rs")], "code")?;
        assert!(
            pair(
                &crate::run_cache::ParseCache::off(),
                &repo,
                Options::default()
            )
            .is_err(),
            "a crate change is measured, and nothing here can be built"
        );
        Ok(())
    }

    /// Fails by: the null ratio's zero test inverted or its division replaced.
    #[test]
    fn a_null_ratio_is_second_over_a_nonzero_first() -> Result<()> {
        assert_eq!(null_ratio(0, 2.0, 3.0)?.to_string(), "1.5");
        let Err(zero) = null_ratio(1, 0.0, 3.0) else {
            bail!("a zero first side has no ratio");
        };
        assert!(zero.to_string().contains("null pair 1"), "{zero}");
        Ok(())
    }

    /// Every ratio is against the FIRST point, and the per-document term is
    /// the widest span's rise in microseconds per document.
    ///
    /// Fails by: the base's zero test inverted, a ratio's division replaced,
    /// the span test compared with anything but `> 0`, or any operator of the
    /// per-document term replaced.
    #[test]
    fn the_sweep_terms_are_taken_against_the_first_point() -> Result<()> {
        let (ratios, per_document) = sweep_terms(&[1, 16, 256], &[2.0, 3.0, 5.0], 256)?;
        assert_eq!(
            format!("{ratios:?} {per_document:?}"),
            format!(
                "{:?} {:?}",
                [
                    (String::from("acquire-16/acquire-1"), 1.5),
                    (String::from("acquire-256/acquire-1"), 2.5),
                ],
                Some((3000.0 / 255.0, 255_usize))
            )
        );
        let (_, flat) = sweep_terms(&[4], &[2.0], 4)?;
        assert_eq!(flat, None, "a sweep spanning no documents has no slope");
        assert!(sweep_terms(&[1], &[0.0], 1).is_err());
        Ok(())
    }

    /// Six arms per class with every value distinct where a wrong row would
    /// show: class A is flat on the warm repeat and unbeaten, class B pays a
    /// margin and is beaten by `FirstFullThenCompact`.
    fn margin_records() -> Vec<RenderRecord> {
        let a = "branch write unsafe";
        let b = "tool run loose";
        let order = [
            (Strategy::FirstFullThenCompact, Residency::Cold),
            (Strategy::FirstFullThenCompact, Residency::Warm),
            (Strategy::FullEveryTime, Residency::Cold),
            (Strategy::FullEveryTime, Residency::Warm),
            (Strategy::Current, Residency::Cold),
            (Strategy::Current, Residency::Warm),
        ];
        let mut records = Vec::new();
        for (class, characters) in [(a, [10, 60, 99, 50, 10, 50]), (b, [70, 20, 70, 80, 70, 30])] {
            for ((strategy, residency), characters) in order.into_iter().zip(characters) {
                records.push(RenderRecord {
                    strategy,
                    residency,
                    class: class.to_owned(),
                    first_sighting: first_sighting(strategy, residency),
                    characters,
                    tokens: characters / 2,
                    line: String::new(),
                });
            }
        }
        records
    }

    /// Fails by: a margin row found by the wrong class, strategy or residency,
    /// its match arm deleted, or the flat test inverted.
    #[test]
    fn the_margin_note_names_exactly_the_flat_classes() {
        assert_eq!(
            refusal_render_margin_note(&margin_records()),
            "**A zero in the emitted column is a measurement, not a gap in the table**, and 1 \
             of the measured classes reach it: branch write unsafe. A class whose first \
             sighting renders exactly what its repeat renders has nothing for a residency \
             protocol to withhold.\n\n"
        );
    }

    /// Fails by: a verdict row found by the wrong class, strategy or residency,
    /// either `&&` read as `||`, or its match arm deleted.
    #[test]
    fn the_verdict_replaces_exactly_the_beaten_classes() {
        let verdict = refusal_render_verdict(&margin_records());
        assert!(
            verdict.starts_with(
                "## The verdict\n\n**REPLACE the first-sighting/repeat split for tool run \
                 loose**: a measured strategy emits less on a repeat than the shipped one does \
                 there.\n\n"
            ),
            "{verdict}"
        );
    }

    /// Fails by: a class's table carrying another class's rows, or a margin
    /// line read off the wrong class, strategy or residency.
    #[test]
    fn the_report_reads_each_class_off_its_own_rows() {
        let report = refusal_render_report(&margin_records());
        let a_table = report
            .split("## `branch write unsafe`")
            .nth(1)
            .and_then(|rest| rest.split("## `tool run loose`").next())
            .unwrap_or_default();
        assert!(
            a_table.contains("99") && !a_table.contains("80"),
            "{a_table}"
        );
        assert!(
            report.contains(
                "- **`branch write unsafe`** — a warm repeat emits 50 characters (25 tokens) \
                 today against 50 (25 tokens) delivered in full every time: **0 characters \
                 saved per repeat firing**.\n\
                 - **`tool run loose`** — a warm repeat emits 30 characters (15 tokens) today \
                 against 80 (40 tokens) delivered in full every time: **50 characters saved \
                 per repeat firing**.\n"
            ),
            "{report}"
        );
    }

    /// Fails by: the sibling-directory filter joined with `||`, so a bare
    /// `../` (an empty name) or a nested `../a/b` is read as a workspace crate.
    #[test]
    fn a_path_dependency_names_one_sibling_directory_or_nothing() -> Result<()> {
        let manifest: toml::Table = "[dependencies]\n\
             base = { path = \"../batten-base\" }\n\
             bare = { path = \"../\" }\n\
             nested = { path = \"../a/b\" }\n"
            .parse()?;
        assert_eq!(path_dependencies(&manifest), ["batten-base"]);
        Ok(())
    }

    // What `sweep_fixture` WRITES is asserted above, in
    // `a_sweep_fixture_declares_one_document_per_point`. Whether the ENGINE
    // accepts what it writes needs the compiled binary, so those cases live in
    // `crates/batten/tests/it/acquisition_sweep.rs`; the builder is public for
    // exactly that.

    /// Fails by: the installs' directory replaced by a name mise never
    /// reads, so a commit arm installs the whole toolchain inside its first
    /// timed run (`mise_data_dir` read as `Some("xyzzy")`). The process's own
    /// environment is the input: `MISE_DATA_DIR` where set, else a `mise`
    /// directory under a data home.
    #[test]
    fn mise_s_data_directory_is_the_one_its_environment_names() {
        let cache = crate::run_cache::ParseCache::off();
        let found = mise_data_dir(&cache);
        match batten_ambient::host::var("MISE_DATA_DIR") {
            Some(dir) => assert_eq!(found, Some(dir)),
            None => assert!(
                found
                    .as_deref()
                    .is_none_or(|dir| std::path::Path::new(dir).ends_with("mise")),
                "a data home's `mise`: {found:?}"
            ),
        }
    }

    /// Fails by: `mise_data_dir` answering `None` although a data home is
    /// named, so a commit arm's relocated data home hides every install. Any
    /// of `MISE_DATA_DIR`, `XDG_DATA_HOME`, `LOCALAPPDATA` or `HOME` yields a
    /// directory, and the suite always runs with at least `HOME`.
    #[test]
    fn a_named_data_home_always_yields_mise_s_directory() {
        let cache = crate::run_cache::ParseCache::off();
        let named = ["MISE_DATA_DIR", "XDG_DATA_HOME", "LOCALAPPDATA", "HOME"]
            .into_iter()
            .any(|name| batten_ambient::host::var(name).is_some());
        assert!(named, "the suite runs with HOME set");
        let found = mise_data_dir(&cache);
        assert!(
            found.as_deref().is_some_and(|dir| !dir.is_empty()),
            "a named data home yields a directory: {found:?}"
        );
    }
}
