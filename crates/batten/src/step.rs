//! The step cache (CLOUD-424), retiring `[tasks.step-receipt]` (CLOUD-843).
//!
//! **A per-step receipt keyed by what the step actually reads.** The whole-gate
//! receipt is keyed to a SHA, so a rebase that leaves the tree byte-identical
//! re-runs every step; this keys each step on its declared inputs instead — the
//! INDEX blob ids under the step's pathspecs, the stdout of each declared tool
//! argv (a version, or the declaration of the step's own command), every `--arg`
//! in order, the declaring row itself, and, under `step run`, the command.
//!
//! NOT test-impact selection, which this repository refused and still refuses:
//! nothing infers what a change "could" affect. The claim is the one a receipt
//! already makes — same inputs, command and tools, same verdict — applied per
//! step.
//!
//! # The step table is the consumer's (non-negotiable rule 1)
//!
//! Which steps exist, what each reads and which tools it trusts are facts about a
//! repository, so they are `[[step]]` rows in its committed `batten.toml`, read
//! from the committed authority alone (`crate::resolve::committed`), and from
//! the authority of THE TREE BEING KEYED: the working directory's own
//! `batten.toml`, never the `--config-from` ref or `--config-in` directory a
//! global flag (or its `BATTEN_CONFIG_*` env form) would point the rest of the
//! run at. Those flags move where a policy is read from while the subject stays
//! put, and for this table the policy IS a claim about the subject: a row read
//! from anywhere else could declare a narrower `inputs` and key a receipt to
//! files the step never read. So the verb takes no source override at all, and
//! the retired task's `BATTEN_STEP_SPECS` and `BATTEN_STEP_TOOLS` overrides —
//! the same door — did not survive the port either. What remains is the tree's
//! own committed row, and the row itself is key material: narrowing its
//! `inputs` or `tools` is a miss, so a receipt minted under one declaration
//! never answers under another. The row's type and its load-time validator are
//! [`crate::step_table`], a leaf, so the loader that refuses a bad row never
//! reaches this module and, through it, `resolve`.
//!
//! # What a row can key, and what it cannot
//!
//! The key reads three things: index entries under pathspecs, tool stdout, and
//! arguments. A step whose verdict reads ANYTHING ELSE — the record and capture
//! stores under the git directory, a remote ref, the clock, the network — has
//! inputs no row can name, and a receipt over it would answer `hit` after that
//! state moved with no tracked change. Such a step is not a candidate for this
//! cache and must not be declared; `--arg` is the one door for a value outside
//! the tree, and only where the caller can compute the whole of it.
//!
//! ONE TOOL LINE IS THE ENGINE'S OWN, AND ANSWERED IN-PROCESS (step 17):
//! [`INPUTS_DIGEST`], the digest of the out-of-tree state `enforce --half tree`
//! reads. Spawned, it cost a `cargo run` build check and a policy load on every
//! lap, for a value this binary computes directly. A tool line rather than a
//! new row key, because the released engine reads this authority too and a
//! row it does not know would refuse the whole file; an engine without the
//! in-process answer spawns the line, and one that cannot answer it has no key
//! and runs the step.
//!
//! # Fail closed, everywhere
//!
//! A key that cannot be computed — an authority that will not load, an
//! undeclared step, a tool that will not answer, a pathspec resolving to
//! nothing, a worktree disagreeing with the index over the set, an untracked
//! file inside it — is "run the step", never "assume unchanged" and never an
//! error in the step's place. An unreadable store reads as a miss and refuses a
//! record.
//!
//! # Check and record are a pair
//!
//! `check` files the key it computed under the pending family; `record`
//! recomputes and refuses on any mismatch, so a tree that changed while the step
//! ran can never mint a receipt for bytes it never judged. **A hit leaves the
//! pending slot alone**: one slot per step, and a runner may run a step twice at
//! once, so a hit that blanked it would strand the concurrent twin's `record`.
//! A stale pending key cannot mint a false receipt — `record` recomputes.
//!
//! `run` is the pair composed so a caller writes no shell around it: check, run
//! the command on a miss through [`crate::exec::run`] (the child's code is the
//! verb's, passed through unchanged), and record the verdict. A record that
//! refuses after a run is an economy lost, never the step's verdict.
//!
//! # A failure is a verdict too (CLOUD-2253)
//!
//! A receipt written only on a pass left a failed step with no record of its
//! inputs, so a lap on a known-red tree re-ran the whole fan to say red again
//! (measured on #1276: three failures known, a held lap still ran ~35 minutes).
//! So `run` records a FAILURE receipt under exactly the key a pass would use,
//! carrying the child's code and a pointer to its stored log, and a later `run`
//! at that key answers `red` with that code without running anything. A pass
//! at the key replaces it, and [`BYPASS`] still forces a run.
//!
//! Red is reused only where the change could have caused it: a journaled run
//! whose every failing case is flaky-suspect (its sealed reach misses the
//! change, CLOUD-2786) is recorded as such and re-runs. A code past 125 is a
//! signal or a shell that could not start the command, never a verdict over
//! the inputs, and is not recorded. The failure's first line keeps the key off
//! its last field, so an engine released before this reads it as no receipt
//! and runs the step — never as a pass.
//!
//! # Local only
//!
//! Under `CI` (or `BATTEN_STEP_RECEIPT_BYPASS`) the cache is off: `check` answers
//! `miss` and `record` writes nothing, because CI's job is to confirm
//! independently.
//!
//! # Output is a pointer (non-negotiable rule 4)
//!
//! `hit`/`miss`, the step's own declared name and twelve characters of the key.
//! Never an input's bytes, never a tool's output. A miss is an answer in words
//! at exit 0 (CLOUD-498): it is not a failure, and a caller that branched on the
//! code alone would read "run the step" as a broken gate.
//!
//! **It spawns nothing of its own.** Tool argvs go through
//! `crate::exec::piped_argv` and the step's command through
//! [`crate::exec::run`] — the placed boundary — so the spawn inventory does not
//! grow by the cache.
//!
//! # What the layering table holds here, and what it does not
//!
//! `step -> rules` and `step -> hook` are forbidden as DIRECT edges: this
//! module names nothing that decides. It is not a transitive guarantee. The
//! index read goes through `crate::git::index_facts`, and `git` reaches `rules`
//! for its tree walker and glob selector, so `rules` is two hops out. What
//! crosses that hop is a file list, never a verdict: no `Finding` is minted on
//! this path and no rule is evaluated.

use crate::fsio::files::FilesAt as _;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::config_model::CONFIG_FILE;
use crate::exit::ExitCode;
use crate::mutate::schema::RunSuite;
use crate::resolve::Overrides;
use crate::run_cache::ParseCache;
use crate::step_table::Step;

/// The grouped family a passed step's receipts live in: one record per (step,
/// key), so a return to a tree the step already judged is a hit (CLOUD-2784).
pub const RECEIPTS: &str = "step-receipts";

/// The family that held ONE receipt per step before CLOUD-2784. A step's first
/// write under [`RECEIPTS`] removes its record here, so none is left unread.
const SUPERSEDED_RECEIPTS: &str = "steps";

/// A step's receipt for content key `key`, from the unit store's `step` table
/// (CLOUD-2979): one row per key the step passed or failed under, kept through
/// landing and evicted only least-recently-used per (step, branch), never by
/// count. `None` where there is none or the store will not open.
fn receipt_read(
    memo: &StepMemo,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    step: &str,
    key: &str,
) -> Option<String> {
    let units = crate::record::open_units(stores, root)?;
    let table = batten_facts::unit_store::STEP;
    let read = |row_key: &[u8]| {
        let row = units.row(table, row_key).ok()??;
        // A READ IS A USE (CLOUD-2979): the group that wrote the row is stamped
        // recent, so retention never evicts a record a lap still hits.
        let _ = units.used(&row.step, &row.branch);
        String::from_utf8(row.value).ok()
    };
    let pass = read(&crate::record::receipt_key_verdict(step, key, "pass"));
    // ANOTHER ENGINE'S FAILURE IS NOT THIS KEY'S VERDICT (CLOUD-3050), so it
    // makes no unit flaky: measured 8 Dec, the `a466fdb` engine's red beside
    // the pass the `b5c5d427` engine wrote held `engine-pin-check` red as A7.
    let fail = read(&crate::record::receipt_key_verdict(step, key, "fail"))
        .filter(|body| !red_from_another_engine(body, &crate::engine::release()));
    match (pass, fail) {
        // BOTH VERDICTS AT ONE KEY IS A FLAKY UNIT (conformance A7): the failure
        // answers as flaky-suspect, so the unit runs, and the step is held not
        // green whatever that run returns ([`StepMemo`]).
        (Some(_), Some(fail)) => {
            if let Ok(mut steps) = memo.conflicted.lock() {
                steps.insert(step.to_owned());
            }
            Some(flagged_flaky(&fail))
        }
        (Some(one), None) | (None, Some(one)) => Some(one),
        // A ROW WRITTEN BEFORE THE VERDICT JOINED THE ADDRESS still answers.
        (None, None) => read(&crate::record::receipt_key(step, key)),
    }
}

/// What one run's steps count and mark as they run, held by the run (CLOUD-2904
/// AU30): never a process slot, so two runs in one process never count each
/// other's records, base lines or flaky keys.
#[derive(Debug)]
pub struct StepMemo {
    /// The steps whose receipt read found a pass and a failure at one key (A7),
    /// BY STEP, TAKEN BY ITS OWN RUN: one flag for all held every later step
    /// of an in-process lap not green after one flaky key.
    conflicted: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// Step records written and not yet reported (CLOUD-3043's `records`).
    records: std::sync::Mutex<std::collections::BTreeSet<Vec<u8>>>,
    /// What forming the last key cost, in milliseconds; `u64::MAX` until a
    /// key is formed.
    key_millis: std::sync::atomic::AtomicU64,
    /// The steps whose base comparison has been reported, ONE LINE A STEP:
    /// one guard for all swallowed every step's line after the first (A0b).
    base_reported: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// The steps whose base comparison keyed them, so the miss that follows
    /// does not count the key again. PER STEP (17 Dec, B2, E2): one flag was
    /// set by one in-process node and taken by its parallel sibling.
    base_keyed: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// The first-parent walk from one commit of one repository, WALKED ONCE A
    /// RUN: a commit's ancestry never changes, and every step of a lap asks
    /// for the same one (635 walks of 256 commits in one 79-step lap).
    walks: std::sync::Mutex<Walks>,
}

/// First-parent walks by repository root and starting commit.
type Walks = std::collections::BTreeMap<(PathBuf, String), Vec<String>>;

impl StepMemo {
    /// A memo that has counted nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            conflicted: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            records: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            key_millis: std::sync::atomic::AtomicU64::new(u64::MAX),
            base_reported: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            base_keyed: std::sync::Mutex::new(std::collections::BTreeSet::new()),
            walks: std::sync::Mutex::new(std::collections::BTreeMap::new()),
        }
    }
}

impl Default for StepMemo {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether `step`'s reads found a flaky key since its last run took the mark.
fn conflicted(memo: &StepMemo, step: &str) -> bool {
    memo.conflicted
        .lock()
        .is_ok_and(|mut steps| steps.remove(step))
}

/// `body`, a failure receipt, with ` flaky` on its first line if absent.
fn flagged_flaky(body: &str) -> String {
    let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
    if first.ends_with(" flaky") {
        return body.to_owned();
    }
    format!("{first} flaky\n{rest}")
}

/// The verdict half of a receipt's address: `fail` for a failure body (its
/// first line carries ` exit <code>`), `pass` otherwise.
pub(crate) fn verdict_of(receipt: &str) -> &'static str {
    let first = receipt.lines().next().unwrap_or_default();
    if first.split_whitespace().any(|word| word == "exit") {
        "fail"
    } else {
        "pass"
    }
}

/// Store `receipt` as the step's receipt for `key`, at the commit checked out,
/// in one durable transaction. `None` where the store will not open or take it.
fn receipt_write(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    step: &str,
    key: &str,
    receipt: &str,
) -> Option<()> {
    let here = root;
    let units = crate::record::open_units(stores, here)?;
    let commit = crate::git::head_commit(&cache.env(), here).unwrap_or_else(|_| "-".to_owned());
    let table = batten_facts::unit_store::STEP;
    // A PASS REPLACES A FAILURE RECORDED FLAKY-SUSPECT (CLOUD-2253): every
    // failing case's reach missed the change, so the failure was never this
    // key's verdict, and leaving it beside the pass would answer the key as a
    // flaky unit (A7) forever. A failure written as a real one stays: one key
    // holding both real verdicts is the flaky unit A7 means.
    if verdict_of(receipt) == "pass" {
        let fail = crate::record::receipt_key_verdict(step, key, "fail");
        let suspect = units
            .row(table, &fail)
            .ok()
            .flatten()
            .and_then(|row| String::from_utf8(row.value).ok())
            .is_some_and(|body| {
                body.lines()
                    .next()
                    .is_some_and(|first| first.ends_with(" flaky"))
                    // NOR WAS ANOTHER ENGINE'S FAILURE (CLOUD-3050).
                    || red_from_another_engine(&body, &crate::engine::release())
            });
        if suspect {
            let _ = units.delete(table, &fail);
        }
    }
    units
        .put(
            table,
            &crate::record::receipt_key_verdict(step, key, verdict_of(receipt)),
            receipt.as_bytes(),
            &commit,
        )
        .ok()
}

/// The keyed family `check` files the key under that a `record` must match.
pub const PENDING: &str = "step-pending";

/// The variable that switches the cache off locally, so a measurement can see
/// the uncached cost.
pub const BYPASS: &str = "BATTEN_STEP_RECEIPT_BYPASS";

/// The variable a supervising task exports its registry pid in (CLOUD-425).
pub(crate) const TASK_PID: &str = batten_facts::lap_probe::TASK_PID;

/// How much of the key a line shows. A pointer, never the whole digest.
const SHOWN: usize = 12;

// The cache's mutation rows, carried from the retired task's six and widened by
// the three the composed `run` arm adds. Each breaks one clause a receipt's
// soundness rests on, and each is caught by the compiled-binary case it names.
// And the three the review added: the row as key material, the table read from
// the keyed tree alone, and no key running the step rather than skipping it.

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    /// The cache is off here (CI or the bypass).
    Off,
    /// No key could be computed, so the step runs and nothing is recorded.
    NoKey,
    /// The row takes no receipt, for the reason it gives (CLOUD-3044): the
    /// step runs and nothing is recorded.
    Unreceipted(String),
    /// A receipt covers this exact key.
    Hit(String),
    /// A key, and no receipt for it.
    Miss(String),
    /// A failure receipt covers this exact key (CLOUD-2253): not re-run.
    Red(String, Failure),
    /// A failure receipt covers this key, but every failing case was a flaky
    /// suspect: run again, like a miss.
    Suspect(String),
}

/// What a failure receipt recorded: the child's code and its pointers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// The code the failed run exited with.
    pub(crate) code: i32,
    /// The stored streams' capture handles, space-separated.
    pub(crate) log: Option<String>,
    /// The failing cases and the command that confirms a fix, as said.
    pub(crate) cases: Option<String>,
}

impl Answer {
    /// The one line a check says, in words (CLOUD-498).
    fn line(&self, step: &str) -> String {
        match self {
            Answer::Off => {
                String::from("miss — the cache is off here (CI or bypass); running the step")
            }
            Answer::NoKey => format!(
                "miss — {step}: no key (dirty, unreadable, or undeclared inputs); running the step"
            ),
            Answer::Unreceipted(why) => {
                format!("miss — {step}: unreceipted ({why}); running the step")
            }
            Answer::Hit(key) => format!(
                "hit {} — {step}: this receipt already covers these exact inputs, command and \
                 tools; not re-deriving",
                shown(key)
            ),
            Answer::Miss(key) => {
                format!(
                    "miss — {step}: no receipt for {}; running the step",
                    shown(key)
                )
            }
            Answer::Red(key, failure) => format!(
                "red {} — {step}: a failure receipt (exit {}) already covers these exact \
                 inputs, command and tools; not re-running",
                shown(key),
                failure.code
            ),
            Answer::Suspect(key) => format!(
                "miss — {step}: the failure recorded for {} is flaky-suspect; running the step",
                shown(key)
            ),
        }
    }

    /// The key a run of this answer records under, where it may record.
    fn recording(&self) -> Option<&str> {
        match self {
            Answer::Miss(key) | Answer::Suspect(key) => Some(key),
            _ => None,
        }
    }

    /// Whether the step may be answered from its receipt.
    #[cfg(test)]
    const fn is_hit(&self) -> bool {
        matches!(self, Answer::Hit(_))
    }
}

/// The first [`SHOWN`] characters of a key.
fn shown(key: &str) -> &str {
    key.get(..SHOWN).unwrap_or(key)
}

/// Whether the cache is switched off here: under a forge runner's `$CI`, or
/// [`BYPASS`]. Also the rule the mutation pass record follows
/// (`mutate::ChangePass`), so every local-only answer is off in the same place.
pub(crate) fn bypassed(cache: &crate::run_cache::ParseCache) -> bool {
    under_ci(cache) || set(cache, BYPASS)
}

/// Whether this is a forge runner's `$CI`: the half of [`bypassed`] under which
/// no journal answers either (CLOUD-2850). [`BYPASS`] switches off the receipt
/// alone and keeps the journals, which a fixture needs to drive them.
pub(crate) fn under_ci(cache: &crate::run_cache::ParseCache) -> bool {
    under_ci_in(|name| cache.env().var(name).map(std::ffi::OsString::from))
}

/// [`under_ci`], the environment read through `var`: `CI` set to something,
/// and nothing else, [`BYPASS`] least of all.
pub(crate) fn under_ci_in(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    var("CI").is_some_and(|value| !value.is_empty())
}

/// Whether `name` is set to something in the run's environment.
fn set(cache: &crate::run_cache::ParseCache, name: &str) -> bool {
    cache
        .env()
        .var(name)
        .map(std::ffi::OsString::from)
        .is_some_and(|value| !value.is_empty())
}

/// Say which step a supervising task is on (CLOUD-425). Best-effort:
/// bookkeeping never changes a verdict, and a pid nothing registered is a no-op.
fn announce(cache: &crate::run_cache::ParseCache, step: &str) {
    push_to_supervisor(cache, cache.cwd(), crate::task::Signal::Phase, step);
}

/// Say that a long step moved forward without changing which step it is
/// (CLOUD-2369's other half): the `Sig` field, which the self-stall arm reads
/// beside the phase. MEASURED ON #1276: the schema sweep judged 3,723 mutants
/// in 8,193 s inside the one `mutant:changed` step, past the 240-beat bound,
/// and the lap was cancelled as stalled while it was still advancing.
pub(crate) fn advanced(cache: &crate::run_cache::ParseCache, what: &str) {
    push_to_supervisor(cache, cache.cwd(), crate::task::Signal::Sig, what);
}

/// One push to the record of the task exported in [`TASK_PID`]. Best-effort,
/// like every bookkeeping write: no supervisor, or no repository, is a no-op.
fn push_to_supervisor(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    signal: crate::task::Signal,
    value: &str,
) {
    let Some(pid) = cache.env().var(TASK_PID).filter(|pid| !pid.is_empty()) else {
        return;
    };
    let Ok(git_dir) = crate::git::store_git_dir(&cache.env(), root) else {
        return;
    };
    crate::task::push(
        cache.files(),
        &git_dir,
        &pid,
        signal,
        value,
        cache.clock().unix_seconds(),
    );
}

/// The row the keyed tree's own committed `batten.toml` declares for `step`.
///
/// `None` for an undeclared step AND for an authority that will not load: both
/// are "no key", which runs the step (fail closed) rather than standing an error
/// in the step's verdict. No source override reaches this read — see the module
/// doc — so the default [`Overrides`] is passed deliberately, not for want of
/// the run's own.
/// The variable patterns a step's units run with: what the row declares on its
/// `batten step env` line (else [`DEFAULT_ENV`](crate::mutate::resume::DEFAULT_ENV)),
/// plus [`PASSED_UNKEYED`].
fn env_kept(row: Option<&Step>) -> Vec<String> {
    let declared = row
        .and_then(|row| crate::mutate::resume::declared_env(row.tools()))
        .unwrap_or_else(crate::mutate::resume::DeclaredEnv::fallback);
    let mut kept: Vec<String> = PASSED_UNKEYED.map(String::from).to_vec();
    kept.extend(LAP_PLUMBING.map(String::from));
    kept.extend(declared.env);
    kept
}

/// The engine's own lap plumbing, passed to every unit unkeyed: where the lap
/// is, which process runs it, and the state store it exports to. They describe
/// the lap, not a unit's input, as [`PASSED_UNKEYED`] describes the container.
///
/// DROPPED BY THE C6b SCRUB, they cost a lap 8,459 receipt pushes (8 Dec,
/// lap on `64cc5d9`; the gate is one per group): every `batten` a unit ran
/// (the per-case wrapper above all) lost `BATTEN_LAND_LAP`, judged itself
/// outside a lap, and armed its own push on every write.
pub(crate) const LAP_PLUMBING: [&str; 7] = [
    crate::land::LAP_PID,
    crate::land::LAP_STORE,
    crate::lap_tree::TREE_VAR,
    crate::record::LAP_BRANCH,
    crate::mutate::schema::TEST_TMPDIR,
    crate::lap_tree::MISE_TRUSTED,
    crate::session::STATE_REPO_ENV,
];

/// Variables every unit gets but no key holds: the process basics a program
/// needs to start, and the host's proxy, CA bundle and toolchain location.
/// Standard names, no consumer's fact (rule 1). Unkeyed on purpose: they
/// describe the container, and a key holding a proxy address would differ
/// between containers that share receipts (CLOUD-1544). A unit's result must
/// not depend on them; a variable that decides a result is declared instead.
pub(crate) const PASSED_UNKEYED: [&str; 28] = [
    "PATH",
    "HOME",
    // WHERE STATE LIVES, as `HOME` is: a unit's own `batten` (the per-case
    // wrapper) reads its store from these, and dropped by the C6b scrub it
    // wrote reach records to another store than its caller's (8 Dec).
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "TMPDIR",
    "TMP",
    "TEMP",
    "TERM",
    "SHELL",
    "LANG",
    "USER",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "GIT_SSL_CAINFO",
    "REQUESTS_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
    "RUSTUP_*",
];

fn declared(cache: &crate::run_cache::ParseCache, root: &Path, step: &str) -> Option<Step> {
    let config = crate::resolve::committed_here(cache, root).ok()?;
    config.steps().iter().find(|row| row.id == step).cloned()
}

/// `[receipt] runner_config`: the runner files a traced read of is not
/// undeclared. Empty where the config does not resolve, which lifts nothing.
fn runner_config(cache: &crate::run_cache::ParseCache, root: &Path) -> Vec<String> {
    crate::resolve::committed_here(cache, root)
        .ok()
        .and_then(|config| config.receipt().clone())
        .map_or_default(|receipt| receipt.runner_config)
}

/// The part of a row a key hashes: the three fields a row had before it could
/// schedule (CLOUD-2785), serialized exactly as the whole row then was.
#[derive(serde::Serialize)]
struct KeyRow<'a> {
    id: &'a str,
    inputs: &'a [String],
    tools: &'a [Vec<String>],
}

/// The key's `row` line: ONLY `id`, `inputs` and `tools` (CLOUD-2785), in the
/// order and spelling the whole row serialized to before it could schedule, so
/// no field added since moves a key. `None` for a schedule-only node.
fn row_line(row: &Step) -> Option<String> {
    let (Some(inputs), Some(tools)) = (&row.inputs, &row.tools) else {
        return None;
    };
    let projected = KeyRow {
        id: &row.id,
        inputs,
        tools,
    };
    Some(format!(
        "row {}",
        batten_facts::json::to_string(&projected).ok()?
    ))
}

/// Everything the key hashes, or `None` where any part cannot be read.
///
/// Each component is a line of its own and every free-form value is JSON-quoted,
/// so no tool's output can impersonate the lines that follow it.
#[cfg(test)]
fn material(
    root: &Path,
    row: &Step,
    args: &[String],
    command: Option<&[String]>,
) -> Option<String> {
    material_with(
        &crate::run_cache::ParseCache::off(),
        root,
        row,
        args,
        command,
        None,
    )
}

/// The target triple this engine was built for (`build.rs` exports cargo's
/// `TARGET`). NO PART OF ANY KEY (CLOUD-3044, C10): it scopes a step record's
/// run ([`run_digest`]) alone, because a record answers without re-reading the
/// tool lines that declare a step's host.
pub const HOST: &str = env!("BATTEN_HOST_TRIPLE");

/// The variable a debug build reads in place of [`HOST`] ([`host`]), so a
/// conformance case can stand for a container on another host (C10).
pub const HOST_OVERRIDE_ENV: &str = "BATTEN_HOST_TRIPLE_OVERRIDE";

/// The triple a record's run is scoped to: [`HOST`], or in a debug build the
/// value of [`HOST_OVERRIDE_ENV`] where it is set. A release build reads
/// nothing, as [`scheme`] reads nothing.
fn host(cache: &crate::run_cache::ParseCache) -> String {
    if cfg!(debug_assertions)
        && let Some(triple) = cache.env().var(HOST_OVERRIDE_ENV)
    {
        return triple;
    }
    HOST.to_owned()
}

/// The receipt scheme version (CLOUD-3033): the one part of every key that
/// stands for how the engine selects units, builds a record, reads a verdict
/// and judges. A LITERAL, never derived from a build: engines of one scheme
/// share every receipt, and raising it misses everything. CLOUD-3042 owns the
/// gate that refuses a judging change which leaves it alone.
///
/// 3 (A7, `bef5c42db`): a receipt's address became (key, verdict), read
/// legacy only where neither verdict row exists. At one scheme, an older
/// engine's failure at the legacy address beside a newer pass would answer a
/// hit where A7 says flaky; a new scheme keeps the two from sharing a key.
///
/// 4 (#1276, 6 Dec): eleven admitted changes to judging tests' expectations
/// (`.batten/asked.jsonl` 195–455) landed at scheme 3, and a failure receipt
/// is now replayed only by the engine that wrote it (`a5545bcb4`). Receipts
/// judged by the old rules are not reused.
///
/// 5 (#1276, 6 Dec): `main` reached 4 on its own, so the rise above no longer
/// counted against it (`version key stale` at the same eleven ledger lines).
/// Receipts now carry their reads (B15) and no key carries the host (C10).
///
/// 6 (CLOUD-2904): a key is BLAKE3 of its material, not SHA-256, 7.8M of an
/// unchanged release `step check`'s 47M instructions. Every key changes, so
/// every receipt of scheme 5 reads stale, never as another key's.
pub const SCHEME: u32 = 6;

/// The scheme every key reads: [`SCHEME`], and in a release build nothing
/// else. A DEBUG BUILD (the test engine) adds [`SCHEME_RAISE_ENV`], so a
/// conformance case (C8, C13) can show that a rise misses every key without
/// building a second engine; a release never reads the variable.
#[must_use]
pub fn scheme(cache: &crate::run_cache::ParseCache) -> u32 {
    #[cfg(debug_assertions)]
    {
        let raise = cache
            .env()
            .var(SCHEME_RAISE_ENV)
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);
        SCHEME.saturating_add(raise)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = cache;
        SCHEME
    }
}

/// The variable a debug build adds to [`SCHEME`] ([`scheme`]).
pub const SCHEME_RAISE_ENV: &str = "BATTEN_SCHEME_RAISE";

/// [`material`], with a line for each test binary in `artifacts`.
fn material_with(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Step,
    args: &[String],
    command: Option<&[String]>,
    artifacts: Option<&Artifacts>,
) -> Option<String> {
    // A SCHEDULE-ONLY NODE KEYS NOTHING (CLOUD-2785): it declares neither list.
    let (Some(inputs), Some(tools)) = (&row.inputs, &row.tools) else {
        return None;
    };
    let mut lines: Vec<String> = vec![format!(
        "step {}",
        batten_facts::json::to_string(&row.id).ok()?
    )];
    lines.push(format!("scheme {}", scheme(cache)));
    // The declaration itself: a receipt earned under one `inputs`/`tools` set
    // never answers under a narrower one.
    lines.push(row_line(row)?);
    lines.extend(args.iter().map(|arg| format!("arg {}", quoted(arg))));
    if let Some(command) = command {
        let var = |name: &str| env_var(cache, root, name);
        // THE STEP'S OWN ROWS ARE READ UNDER DEFAULT OVERRIDES (`declared`), so
        // the pin is too: one authority keys the row and launches it.
        let pinned = || {
            crate::engine::pinned_path(&cache.env(), root, &Overrides::default())
                .ok()
                .flatten()
        };
        let engine = |first: &Path| running_engine(&cache.env(), first);
        let keyed = keyed_command(command, tools, &engine, &pinned, &var);
        lines.push(format!(
            "command {}",
            batten_facts::json::to_string(&keyed).ok()?
        ));
    }
    // EACH TEST BINARY THE RUN EXECUTES (CLOUD-2995), one line per archived
    // binary by file name: a rebuilt binary misses, and a byte-identical one
    // leaves the key where it was.
    for (name, digest) in artifacts.into_iter().flatten() {
        lines.push(format!("artifact {} {digest}", quoted(name)));
    }
    // THE DECLARED ENVIRONMENT (CLOUD-2786) is a `batten step env` entry of
    // `tools`, answered in-process by `tool_said`: a row without one keys byte
    // for byte as before, and one that will not parse is no key.
    for tool in tools {
        // A BARE CONFIG LINE KEYS THE PARTS ITS LAST PASSING RUN READ
        // (CLOUD-2784), when a set is kept; every part otherwise.
        let observed = command
            .filter(|_| after(tool, &CONFIG).is_some_and(<[String]>::is_empty))
            .and_then(|command| observed_config_said(cache, root, &row.id, command));
        let (code, said) = match observed {
            Some(said) => (0, said),
            None => tool_said(cache, root, tool)?,
        };
        let said = said.trim();
        if code != 0 || said.is_empty() {
            return None;
        }
        lines.push(format!(
            "tool {} {}",
            batten_facts::json::to_string(tool).ok()?,
            quoted(said)
        ));
    }
    let facts = crate::git::index_facts(&cache.env(), root, inputs).ok()?;
    let mut entries: BTreeMap<(String, u32), String> = BTreeMap::new();
    for fact in facts.values() {
        // THE INDEX IS WHAT THE KEY HASHES, so the worktree must agree with it
        // over the set: a receipt over index bytes the run never saw is the one
        // thing this cache may not mint.
        //
        // THE CONFIG IS NEVER AN INPUT (CLOUD-2960): it reaches a key only
        // through a `batten step config` line, as the parts a row reads, so
        // its own state here neither keys nor refuses one.
        let clean = !fact
            .diverged
            .iter()
            .chain(&fact.untracked)
            .any(|path| path != CONFIG_FILE);
        if !clean {
            return None;
        }
        for entry in fact
            .entries
            .iter()
            .filter(|entry| entry.path != CONFIG_FILE && !excluded(row, &entry.path))
        {
            entries.insert(
                (entry.path.clone(), entry.stage),
                format!(
                    "{} {} {}\t{}",
                    entry.mode, entry.oid, entry.stage, entry.path
                ),
            );
        }
    }
    // A set that resolves to nothing keys nothing, and a receipt over nothing
    // would answer for every tree.
    if entries.is_empty() {
        return None;
    }
    lines.push(String::from("inputs"));
    lines.extend(entries.into_values());
    Some(lines.join("\n"))
}

/// The tool line prefix the cache answers in-process for what a step only
/// PROBES (CLOUD-2835): `batten step exists -- <pathspec>...`, by the same
/// function [`run_exists`] prints with ([`exists_said`]).
///
/// A TOOL LINE, NOT A FIELD, for `step env`'s reason (CLOUD-2786): the
/// declaration is the row's own `tools` entry, so an engine that predates it
/// still loads the row and keys nothing from the line it cannot answer, which
/// runs the step rather than dropping its row.
pub const EXISTS: [&str; 3] = ["batten", "step", "exists"];

/// The tool line a row declares UNTRACED with (CLOUD-2789): `batten step
/// untraced`, answered in-process as one fixed line, so it is key material
/// like any other, and a miss of the row runs with no tracer attached. For a
/// step whose command must itself see none: `test:traced`'s cases take their
/// traced branch only where nothing traces them, and fail under
/// `BATTEN_TEST_TRACED_REQUIRED` where something does. Its inputs are the
/// row's declaration alone, since no trace lints them.
///
/// A TOOL LINE, NOT A FIELD, for [`EXISTS`]'s reason: the released engine
/// refuses a row field it does not know (`deny_unknown_fields`), while it loads
/// this line, cannot answer it, keys nothing, and runs the step.
pub const UNTRACED: [&str; 3] = ["batten", "step", "untraced"];

/// The tool line a row opts into the at-commit index with (CLOUD-2972):
/// `batten step at-commit`, answered in-process as one fixed line. Declared only
/// where every spawned tool is pinned and the command reads nothing outside the
/// commit. A TOOL LINE, NOT A FIELD, for [`UNTRACED`]'s reason.
pub const AT_COMMIT: [&str; 3] = ["batten", "step", "at-commit"];

/// A tree clean at commit `head`, and the shard count of the run over it: the
/// state a [`run_step`] reads and writes the at-commit index under (CLOUD-2972).
struct AtCommit {
    head: String,
    shards: Option<u32>,
}

/// The [`AtCommit`] for `root`, or `None` where any change is staged, unstaged
/// or untracked, or `HEAD` will not resolve.
fn at_commit(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    shards: Option<u32>,
    step: Option<&str>,
) -> Option<AtCommit> {
    // CLEAN WHERE THE STEP READS (2026-12-05): before a run, the row's declared
    // inputs agree with the index and the index with `HEAD`, never a walk of the
    // whole working tree (2,149 statx and 826 getdents on one hit, measured).
    // After a run (`step` is `None`) the whole tree is read: a step that wrote
    // anywhere is not a function of its commit.
    let clean = match step
        .and_then(|step| declared(cache, root, step))
        .and_then(|row| row.inputs)
    {
        Some(inputs) => {
            crate::git::staged_paths(&cache.env(), root)
                .ok()?
                .is_empty()
                && crate::git::index_facts(&cache.env(), root, &inputs)
                    .ok()?
                    .values()
                    .all(|fact| fact.diverged.is_empty() && fact.untracked.is_empty())
        }
        None => {
            crate::git::status_fact(&cache.env(), root)
                .ok()?
                .uncommitted
                == 0
        }
    };
    if clean {
        let head = crate::git::head_commit(&cache.env(), root).ok()?;
        return Some(AtCommit { head, shards });
    }
    None
}

/// Whether `row` takes an at-commit entry: EVERY keyed row (both lists
/// declared), except one carrying a line that reads the lap's base or the
/// inputs digest, which are outside the commit.
///
/// NOT OPT-IN. Diff-level filtering is the cache's contract for every step,
/// and its soundness is the key's: both answer only when no declared input
/// differs. Gating it behind [`AT_COMMIT`] left 56 of 70 keyed rows matching
/// whole keys alone (measured 5 Dec). The line is still accepted and now
/// changes nothing.
fn qualifies(row: &Step) -> bool {
    let tools = row.tools();
    let line = |tool: &Vec<String>, line: &[&str]| {
        tool.iter().map(String::as_str).eq(line.iter().copied())
    };
    let excluded = tools
        .iter()
        .any(|tool| after(tool, &BASE).is_some() || line(tool, &INPUTS_DIGEST));
    row.inputs.is_some() && row.tools.is_some() && !excluded
}

/// The run a step record is for (CLOUD-3044): its arguments, shards, the argv
/// exactly as received and the host, digested. Not the commit: that is the
/// record key's second field, so one prefix read lists a step's records.
fn run_digest(
    cache: &crate::run_cache::ParseCache,
    args: &[String],
    command: &[String],
    shards: Option<u32>,
) -> String {
    let mut lines = vec![String::from("run1")];
    lines.extend(args.iter().cloned());
    lines.push(shards.map_or_else(|| String::from("-"), |shards| shards.to_string()));
    lines.push(batten_facts::json::to_string(command).unwrap_or_default());
    // THE BUILD TRIPLE STAYS IN THE RECORD'S RUN, NEVER IN A KEY (C10): a
    // record answers its commit without spawning the row's tool lines, so a
    // host-dependent step's declared `rustc -vV` is never re-read there. A
    // record from another host must not be found; a receipt from one may be.
    lines.push(host(cache));
    // THE SCHEME TOO (CLOUD-3033, conformance C8): a record at this commit
    // answers before any key is taken, so a record of another scheme must
    // never be found, or a rise misses nothing at a commit already lapped.
    lines.push(format!("scheme {}", scheme(cache)));
    crate::tools::digest(lines.join("\n").as_bytes())
}

/// A step record's key: `<step>\0<commit>\0<run>`.
fn record_key(step: &str, commit: &str, run: &str) -> Vec<u8> {
    format!("{step}\0{commit}\0{run}").into_bytes()
}

/// What a step record holds (CLOUD-3044): the commit's tree, the digest of
/// the key's non-file parts, the branch and engine it was written under, the
/// unit's content key once known, and whether the unit is still owed a run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StepRecord {
    tree: String,
    nonfile: String,
    branch: String,
    engine: String,
    key: Option<String>,
    owed: bool,
    /// The digest of the row's IN-PROCESS tool answers (`enforce_half`): read
    /// with no spawn, so a same-head answer can compare them. `-` where a
    /// record predates it or was written owed.
    inproc: String,
    /// Write order among the step's records: one more than the highest any
    /// of them held when written. The only order base 3 reads; no clock.
    seq: u64,
}

impl StepRecord {
    fn encode(&self) -> String {
        format!(
            "tree {}\nnonfile {}\nbranch {}\nengine {}\nkey {}\nowed {}\nseq {}\ninproc {}\n",
            self.tree,
            self.nonfile,
            self.branch,
            self.engine,
            self.key.as_deref().unwrap_or("-"),
            u8::from(self.owed),
            self.seq,
            self.inproc
        )
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let field = |name: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
                .map(str::to_owned)
        };
        Some(Self {
            tree: field("tree")?,
            nonfile: field("nonfile")?,
            branch: field("branch")?,
            engine: field("engine")?,
            key: field("key").filter(|key| key != "-"),
            owed: field("owed")? == "1",
            seq: field("seq").and_then(|seq| seq.parse().ok()).unwrap_or(0),
            inproc: field("inproc").unwrap_or_else(|| String::from("-")),
        })
    }
}

/// The non-file part of a key's material (CLOUD-3044): every line before the
/// `inputs` section, less the archived test binaries, which follow from the
/// files a tree comparison already reads.
fn nonfile_of(material: &str) -> String {
    let head = material.split("\ninputs\n").next().unwrap_or(material);
    let kept: Vec<&str> = head
        .lines()
        .filter(|line| !line.starts_with("artifact "))
        .collect();
    crate::tools::digest(kept.join("\n").as_bytes())
}

/// The current non-file digest for `row`'s run: the row's tools asked once.
fn current_nonfile(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Step,
    args: &[String],
    command: &[String],
) -> Option<String> {
    material_with(cache, root, row, args, Some(command), None).map(|material| nonfile_of(&material))
}

/// Write `record` for `step`'s run at `at`. Best-effort: a failed write only
/// costs a later run its base.
/// Whether a record was written: `false` for one that says what the store
/// already holds, or where no store opens.
fn record_write(
    memo: &StepMemo,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    step: &str,
    run: &str,
    at: &AtCommit,
    record: &StepRecord,
) -> bool {
    if let Some(units) = crate::record::open_units(stores, root) {
        // A RECORD THAT SAYS THE SAME IS NOT WRITTEN AGAIN (CLOUD-3044): a
        // re-run at the same head writes 0 records, and so publishes nothing.
        let same = units
            .get(
                batten_facts::unit_store::STEP_AT_COMMIT,
                &record_key(step, &at.head, run),
            )
            .ok()
            .flatten()
            .and_then(|bytes| StepRecord::decode(&bytes))
            .is_some_and(|held| {
                StepRecord { seq: 0, ..held }
                    == StepRecord {
                        seq: 0,
                        ..record.clone()
                    }
            });
        if same {
            return false;
        }
        let highest = units
            .scan_prefix(
                batten_facts::unit_store::STEP_AT_COMMIT,
                format!("{step}\0").as_bytes(),
            )
            .unwrap_or_default()
            .iter()
            .filter_map(|row| StepRecord::decode(&row.value))
            .map(|held| held.seq)
            .max()
            .unwrap_or(0);
        let record = StepRecord {
            seq: highest + 1,
            ..record.clone()
        };
        let durable = units
            .put(
                batten_facts::unit_store::STEP_AT_COMMIT,
                &record_key(step, &at.head, run),
                record.encode().as_bytes(),
                &at.head,
            )
            .is_ok();
        // ONE RECORD COUNTS ONCE (CLOUD-1544 A6b): a run writes its record
        // owed at its start and closed at its end under one key, and that is
        // one record completed, not two. COUNTED ONLY ONCE DURABLE (X15): a
        // put that failed wrote no record, so `records=` never names one.
        if durable && let Ok(mut written) = memo.records.lock() {
            written.insert(record_key(step, &at.head, run));
        }
        return durable;
    }
    false
}

/// Write a `step counters …` line to `err`, and report each counter the lap
/// sums to the lap supervising this step (CLOUD-3043).
///
/// THROUGH THE LAP'S OWN COUNTS CHANNEL ([`crate::lap_counts`]): a step's
/// stderr reaches a lap only as a capture handle, and the gate's stderr only
/// as another, so a count written to stderr alone was one no lap reader and
/// no conformance case could see. The lap's closing lines carry the sums.
pub fn counters(cache: &crate::run_cache::ParseCache, err: &mut dyn Write, line: &str) {
    use crate::lap_counts::Field;
    let _ = writeln!(err, "{line}");
    let pairs = line
        .trim()
        .strip_prefix("step counters ")
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|pair| pair.split_once('='));
    for (name, value) in pairs {
        let field = match name {
            "diffs" => Field::Diffs,
            "keys" => Field::Keys,
            "records" => Field::Records,
            "pushed" => Field::Pushed,
            _ => continue,
        };
        if let Ok(n) = value.parse::<u64>() {
            crate::lap_counts::to_supervisor(cache, None, field, n);
        }
    }
}

/// The `records` counter line for the records written since the last line,
/// which it then forgets.
///
/// DRAINED, NEVER A RUNNING TOTAL (CLOUD-1544 A6b): one process runs many
/// steps in a lap, and the lap SUMS every line. A set read without clearing
/// made each later step report every earlier step's records too: a hit wrote
/// none and still said `records=31`, and A6b counted 2 where one was written.
/// DRAINED AT EACH STEP'S START TOO (17 Dec, A6): a step stopped mid-run in
/// this process left its record undrained, where a killed process takes it
/// with it, and the next step reported it (`records=2`).
/// Forget records written but never reported: a lap starts counting from
/// nothing (17 Dec, A6). A lap stopped in this process left its last
/// step's record unreported, which a killed process takes with it, and the
/// next lap's first answer reported it as its own (`records=2`).
///
/// A LAP STARTS EVERY PER-STEP COUNT AFRESH (17 Dec, B2, E2): the base lines
/// already reported and the bases that keyed are per lap too, so a second lap
/// in this process reports each step's base again.
pub(crate) fn forget_unreported_records(memo: &StepMemo) {
    if let Ok(mut written) = memo.records.lock() {
        written.clear();
    }
    if let Ok(mut reported) = memo.base_reported.lock() {
        reported.clear();
    }
    if let Ok(mut keyed) = memo.base_keyed.lock() {
        keyed.clear();
    }
    batten_facts::unit_store::forget_uses();
}

/// `step`'s records written since its last line, which it then forgets.
///
/// ONE STEP'S OWN (17 Dec, B2, E2): an in-process graph runs its nodes in
/// parallel in one process, and a drain of the whole set took a sibling
/// step's records as this one's. A record's key starts with its step.
fn records_line(memo: &StepMemo, step: &str) -> String {
    let prefix = format!("{step}\0");
    let written = memo.records.lock().map_or(0, |mut written| {
        let mine: Vec<Vec<u8>> = written
            .iter()
            .filter(|key| key.starts_with(prefix.as_bytes()))
            .cloned()
            .collect();
        for key in &mine {
            written.remove(key);
        }
        mine.len()
    });
    format!("step counters records={written}")
}

/// The record at `at` for this run, if any.
fn record_at(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    step: &str,
    run: &str,
    at: &AtCommit,
) -> Option<StepRecord> {
    let units = crate::record::open_units(stores, root)?;
    let bytes = units
        .get(
            batten_facts::unit_store::STEP_AT_COMMIT,
            &record_key(step, &at.head, run),
        )
        .ok()??;
    StepRecord::decode(&bytes)
}

/// THE RECORD IS WRITTEN WHEN THE STEP STARTS (CLOUD-3044), owing its unit,
/// so a step killed midway leaves the fact that it was owed. A record already
/// closed at this commit is left as it is. Only off CI, for a qualifying row,
/// over a clean tree.
fn record_at_start(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    (step, args): (&str, &[String]),
    command: &[String],
    at: &AtCommit,
) {
    if bypassed(cache) || !declared(cache, root, step).as_ref().is_some_and(qualifies) {
        return;
    }
    let run = run_digest(cache, args, command, at.shards);
    if record_at(cache.stores(), root, step, &run, at).is_some_and(|held| !held.owed) {
        return;
    }
    let Ok(tree) = crate::git::tree_of(&cache.env(), root, &at.head) else {
        return;
    };
    let record = StepRecord {
        tree,
        nonfile: String::from("-"),
        branch: crate::record::origin(cache.files(), &cache.env(), root).1,
        engine: env!("CARGO_PKG_VERSION").to_owned(),
        key: None,
        owed: true,
        inproc: String::from("-"),
        seq: 0,
    };
    // HANDED TO THE DRAIN, NEVER AWAITED (conformance X6, the case author's
    // ruling of 5 Dec): the store's put wakes the drainer, which publishes
    // the record while the unit runs. The record is a hint to other
    // containers; a lap never blocks its own work on the network for it.
    // K2 (conformance X6b): a lap stopped here has found its base and written
    // no record, so the next run writes it.
    batten_ambient::stop::at(&cache.env(), "K2");
    let _ = record_write(
        cache.memo::<crate::step::StepMemo>(),
        cache.stores(),
        root,
        step,
        &run,
        at,
        &record,
    );
}

/// The key cost a receipt recorded: its `keyed <n>ms` line, or `None` for a
/// receipt written before it carried one.
fn recorded_key_millis(body: &str) -> Option<u64> {
    body.lines().find_map(|line| {
        line.strip_prefix("keyed ")?
            .strip_suffix("ms")?
            .parse()
            .ok()
    })
}

/// The receipted steps whose recorded run cost is below their recorded key
/// cost, in table order: a step whose run is cheaper than its key should
/// declare `unreceipted` (CLOUD-3044, A9b). `receipts` yields a step's stored
/// receipt bodies; a step answered by any such receipt is named once.
fn cheaper_than_keyed(steps: &[Step], receipts: impl Fn(&str) -> Vec<String>) -> Vec<&str> {
    steps
        .iter()
        .filter(|row| row.unreceipted.is_none())
        .filter(|row| {
            receipts(&row.id).iter().any(|body| {
                matches!(
                    (recorded_millis(body), recorded_key_millis(body)),
                    (Some(run), Some(key)) if run < key
                )
            })
        })
        .map(|row| row.id.as_str())
        .collect()
}

/// `batten step costs`: exit 2 naming each receipted step of the committed
/// table whose stored receipt recorded a run cheaper than its key, with the
/// remedy; 0 when none did; 3 when the table or the store cannot be read.
///
/// TWO RECORDED NUMBERS ARE COMPARED, NEVER A CLOCK THRESHOLD: what a run cost
/// and what its key cost, both as the run measured them.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_costs(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let (Ok(config), Some(units)) = (
        crate::resolve::committed_here(cache, root),
        crate::record::open_units(cache.stores(), root),
    ) else {
        writeln!(
            err,
            "step costs: the step table or the unit store cannot be read"
        )?;
        return Ok(ExitCode::Internal);
    };
    let receipts = |step: &str| {
        units
            .scan_prefix(
                batten_facts::unit_store::STEP,
                &crate::record::receipt_key(step, ""),
            )
            .map_or_default(|rows| {
                rows.into_iter()
                    .filter_map(|row| String::from_utf8(row.value).ok())
                    .filter(|body| verdict_of(body) == "pass")
                    .collect()
            })
    };
    let cheap = cheaper_than_keyed(config.steps(), receipts);
    for step in &cheap {
        writeln!(out, "cheaper {step}")?;
    }
    if cheap.is_empty() {
        writeln!(
            err,
            "step costs: no receipted step runs cheaper than its key"
        )?;
        return Ok(ExitCode::Success);
    }
    writeln!(
        err,
        "step costs: {} receipted step(s) run cheaper than their key; declare `unreceipted = \"<why>\"` on each",
        cheap.len()
    )?;
    Ok(ExitCode::Violation)
}

/// What a run settles after its receipt and before its record closes.
///
/// THE COUNT OF UNRECEIPTED STEPS IS PRINTED (CLOUD-3044, A9), once per run
/// of one: summed over a lap it is the ratchet a row's stated reason answers
/// for, and the run minted nothing. A run whose record will close passes the
/// engine's `receipt-close` stop point (conformance A0b).
fn before_close(cache: &crate::run_cache::ParseCache, answer: &Answer, err: &mut dyn Write) {
    if matches!(answer, Answer::Unreceipted(_)) {
        counters(cache, err, "step counters minted=0 unreceipted=1");
    }
    if answer.recording().is_some() {
        batten_ambient::stop::at(&cache.env(), "receipt-close");
    }
}

/// THE OWED LIST CLOSES ONCE (CLOUD-3044): the run that found its unit
/// receipted at `key` writes the record with nothing owed. Only over a tree
/// still clean at the commit the run began at.
fn record_close(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    (step, args): (&str, &[String]),
    command: &[String],
    start: &AtCommit,
    key: &str,
) {
    if bypassed(cache) {
        return;
    }
    let Some(row) = declared(cache, root, step).filter(qualifies) else {
        return;
    };
    if at_commit(cache, root, start.shards, None).is_none_or(|end| end.head != start.head) {
        return;
    }
    // A RECORD THIS HEAD ALREADY HOLDS IS NOT WRITTEN AGAIN (CLOUD-3044), and
    // is checked before the non-file digest, which spawns the row's tool lines:
    // a re-run at the same head answered from its record spawned them anyway.
    let run = run_digest(cache, args, command, start.shards);
    // ONLY A CLOSED RECORD: a miss writes an owed one at its start
    // (`before_the_build`), which this run closes.
    let held = crate::record::open_units(cache.stores(), root).is_some_and(|units| {
        units
            .get(
                batten_facts::unit_store::STEP_AT_COMMIT,
                &record_key(step, &start.head, &run),
            )
            .ok()
            .flatten()
            .and_then(|value| StepRecord::decode(&value))
            .is_some_and(|record| !record.owed && record.key.as_deref() == Some(key))
    });
    if held {
        return;
    }
    let Ok(tree) = crate::git::tree_of(&cache.env(), root, &start.head) else {
        return;
    };
    let Some(nonfile) = current_nonfile(cache, root, &row, args, command) else {
        return;
    };
    let inproc = inproc_of(cache, root, &row, command).unwrap_or_else(|| String::from("-"));
    let record = StepRecord {
        tree,
        nonfile,
        inproc,
        branch: crate::record::origin(cache.files(), &cache.env(), root).1,
        engine: env!("CARGO_PKG_VERSION").to_owned(),
        key: Some(key.to_owned()),
        owed: false,
        seq: 0,
    };
    let _ = record_write(
        cache.memo::<crate::step::StepMemo>(),
        cache.stores(),
        root,
        step,
        &run,
        start,
        &record,
    );
}

/// The answer a receipt at `key` gives: a hit, a clean red, or `None`.
fn answer_for(cache: &crate::run_cache::ParseCache, step: &str, key: &str) -> Option<Answer> {
    let body = receipt_read(
        cache.memo::<crate::step::StepMemo>(),
        cache.stores(),
        cache.cwd(),
        step,
        key,
    )?;
    if stored_key(&body).as_deref() == Some(key) && replay_ready(cache, step, Some(&body)) {
        return Some(Answer::Hit(key.to_owned()));
    }
    match failure_of(&body, key) {
        Some((failure, false)) if !red_from_another_engine(&body, &crate::engine::release()) => {
            Some(Answer::Red(key.to_owned(), failure))
        }
        _ => None,
    }
}

/// Whether a failure receipt was written by an engine other than `engine`
/// (CLOUD-3050). A PASS IS REUSED ACROSS ENGINES, A RED IS NOT: the key covers
/// the step's inputs, command and tools, never the engine judging them, so a
/// red that an engine refusal wrote — the pin moved under a running lap, and
/// a wrapped `batten` exited 1 at the mismatch — was replayed as the step's
/// verdict by the engine the pin then named. A receipt with no `engine` line
/// predates CLOUD-3033 and is read as before.
fn red_from_another_engine(body: &str, engine: &str) -> bool {
    body.lines()
        .find_map(|line| line.strip_prefix("engine "))
        .is_some_and(|wrote| wrote.trim() != engine)
}

/// Which base a run compared against (CLOUD-3044), for the counters line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffBase {
    Record,
    Target,
}

/// The closed, keyed records `step` wrote under this `run` digest, by commit;
/// `None` where the store cannot be opened or scanned.
fn closed_records(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    step: &str,
    run: &str,
) -> Option<BTreeMap<String, StepRecord>> {
    let units = crate::record::open_units(stores, root)?;
    Some(
        units
            .scan_prefix(
                batten_facts::unit_store::STEP_AT_COMMIT,
                format!("{step}\0").as_bytes(),
            )
            .ok()?
            .into_iter()
            .filter_map(|stored| {
                let key = String::from_utf8(stored.key).ok()?;
                let mut parts = key.split('\0');
                let (_, commit, of_run) = (parts.next()?, parts.next()?, parts.next()?);
                let record = StepRecord::decode(&stored.value)?;
                (of_run == run && !record.owed && record.key.is_some())
                    .then(|| (commit.to_owned(), record))
            })
            .collect(),
    )
}

/// The closed records a lap may compare against, in the order it asks them
/// (CLOUD-3044, CLOUD-2904): one on the branch's own commits, the one written
/// last under the branch's name (a rebase's base), and the nearest on the
/// target. Chosen over in-memory records, so the choice is judged without a
/// store or a repository.
#[derive(Debug, Clone, Copy)]
struct Bases<'r> {
    /// The newest record on one of the branch's own commits.
    on_branch: Option<&'r StepRecord>,
    /// The record written last under the branch's name.
    named: Option<&'r StepRecord>,
    /// The nearest record on the target's walk.
    on_target: Option<&'r StepRecord>,
}

impl<'r> Bases<'r> {
    /// `records` by commit; `branch_commits` newest first, `None` where none
    /// resolved; `branch` the lap's branch name; `target_commits` the target
    /// walk, nearest first.
    fn of(
        records: &'r BTreeMap<String, StepRecord>,
        branch_commits: Option<Vec<String>>,
        branch: &str,
        target_commits: Vec<String>,
    ) -> Self {
        let on = |commits: Vec<String>| commits.into_iter().find_map(|commit| records.get(&commit));
        Self {
            on_branch: branch_commits.and_then(on),
            named: records
                .values()
                .filter(|record| record.branch == branch)
                .max_by_key(|record| record.seq),
            on_target: on(target_commits),
        }
    }

    /// The bases asked, in order, each with the base its diff is against.
    fn in_order(self) -> impl Iterator<Item = (&'r StepRecord, DiffBase)> {
        [
            self.on_branch.map(|record| (record, DiffBase::Record)),
            self.named.map(|record| (record, DiffBase::Record)),
            self.on_target.map(|record| (record, DiffBase::Target)),
        ]
        .into_iter()
        .flatten()
    }

    /// The first base, in order, whose comparison `diff` can read: the base,
    /// its kind, and the read paths that changed since it. FAILURE WIDENS
    /// (CLOUD-3044 item 7): a base whose tree cannot be read (its commit
    /// pruned, or never fetched) moves the lookup to the next, never out of
    /// the lookup altogether.
    fn compared(
        self,
        mut diff: impl FnMut(&StepRecord) -> Option<BTreeSet<String>>,
    ) -> Option<(&'r StepRecord, DiffBase, BTreeSet<String>)> {
        self.in_order()
            .find_map(|(record, kind)| diff(record).map(|diffs| (record, kind, diffs)))
    }

    /// Which base `record`, the one the comparison used, is.
    fn answered(self, record: &StepRecord) -> crate::lap_counts::Base {
        let same =
            |found: Option<&StepRecord>| found.is_some_and(|found| std::ptr::eq(found, record));
        if same(self.on_branch) {
            crate::lap_counts::Base::Branch
        } else if same(self.named) {
            crate::lap_counts::Base::Last
        } else {
            crate::lap_counts::Base::MergeBase
        }
    }

    /// Which bases held a record (CLOUD-3123): judged against availability,
    /// never reuse share alone.
    fn held(self) -> Vec<crate::lap_counts::Base> {
        [
            (self.on_branch.is_some(), crate::lap_counts::Base::Branch),
            (self.named.is_some(), crate::lap_counts::Base::Last),
            (self.on_target.is_some(), crate::lap_counts::Base::MergeBase),
        ]
        .into_iter()
        .filter_map(|(held, base)| held.then_some(base))
        .collect()
    }
}

/// Whether a lap keys against `base` (CLOUD-3044): a read path changed since
/// it, or the key's non-file parts moved from what it recorded. Otherwise the
/// base's receipt answers and nothing runs.
fn keyed_against(diffs: &BTreeSet<String>, nonfile: &str, base: &StepRecord) -> bool {
    !diffs.is_empty() || nonfile != base.nonfile
}

/// The counters line a base comparison prints: one diff, against which kind
/// of base, and whether it keyed.
fn diff_counters(kind: DiffBase, keyed: bool) -> String {
    let label = match kind {
        DiffBase::Record => "record",
        DiffBase::Target => "target",
    };
    format!(
        "step counters diffs=1 diff_base={label} keys={}",
        usize::from(keyed)
    )
}

/// [`base_answer`] where the closed record is at this very commit.
fn answer_at_head(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Step,
    (step, args): (&str, &[String]),
    command: &[String],
    here: &StepRecord,
    err: &mut dyn Write,
) -> Option<Answer> {
    // THE SAME COMMIT COMPARES NO FILE, but compares what is read in
    // process (`enforce_half`), a baseline or an admission that moved at
    // an unchanged commit, and what the row's tools say now. A record
    // that predates either digest (`-`) answers as before.
    let moved = (here.inproc != "-"
        && inproc_of(cache, root, row, command).is_none_or(|now| now != here.inproc))
        // AND THE ROW'S TOOLS ARE ASKED AGAIN (CLOUD-3044, conformance
        // C12b): a tool reads outside the tree, so its answer can move,
        // or fail, at an unchanged commit. A record that answered without
        // asking skipped a step whose remote could not be reached; one
        // whose tools say what they said when it was written still answers.
        || (here.nonfile != "-"
            && current_nonfile(cache, root, row, args, command).is_none_or(|now| now != here.nonfile));
    base_keyed(cache.memo::<crate::step::StepMemo>(), step, moved);
    base_counters(
        cache,
        cache.memo::<crate::step::StepMemo>(),
        err,
        step,
        &format!(
            "step counters diffs=0 diff_base=record keys={}",
            usize::from(moved)
        ),
    );
    let answer = if moved {
        None
    } else {
        answer_for(cache, step, here.key.as_deref()?)
    };
    let commit = crate::lap_counts::Base::Commit;
    bases_to_supervisor(cache, step, &[commit], answer.is_some().then_some(commit));
    answer
}

/// THE BASE, then ONE COMPARISON (CLOUD-3044): the closed record at this
/// commit answers alone; else the newest closed record on a commit in
/// `target..HEAD`, else at the merge base or its nearest ancestor on the
/// target that has one. A base whose tree differs from this commit's in no
/// path the step reads, and whose non-file digest is this run's, answers with
/// its receipt and nothing runs. Anything else is `None`: the key decides.
/// Any failure widens to `None`, never to a skip.
fn base_answer(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    (step, args): (&str, &[String]),
    command: &[String],
    at: &AtCommit,
    err: &mut dyn Write,
) -> Option<Answer> {
    // As `check`: a comparison that only reads git remembers its opens.
    let _opens = crate::git::open_scope();
    let row = declared(cache, root, step).filter(qualifies)?;
    let run = run_digest(cache, args, command, at.shards);
    let records = closed_records(cache.stores(), root, step, &run)?;
    if let Some(here) = records.get(&at.head) {
        return answer_at_head(cache, root, &row, (step, args), command, here, err);
    }
    let config = crate::resolve::committed_here(cache, root).ok()?;
    let target = crate::worktree::land_target(&cache.env(), root, config.must_land_on().as_deref())
        .ok()
        .flatten();
    // THE BRANCH'S OWN COMMITS: `target..HEAD`, or with no target resolvable,
    // `HEAD`'s own first-parent ancestry.
    let branch_commits = match target.as_deref() {
        Some(target) => crate::git::commits_in_range(&cache.env(), root, target, &at.head).ok(),
        None => Some(walked_once(cache, root, at.head.clone())).filter(|walk| !walk.is_empty()),
    };
    // BASE 3, A REBASE'S BASE: the record written last under this branch's
    // name, by its write order. A rebase gives every commit a new id, so none
    // of the branch's records is on `target..HEAD`, but its last one still
    // holds the tree the branch was judged at.
    let branch = crate::record::origin(cache.files(), &cache.env(), root).1;
    let bases = Bases::of(
        &records,
        branch_commits,
        &branch,
        target_walk(cache, root, target.as_deref(), &at.head),
    );
    let held = bases.held();
    let Some(inputs) = row.inputs.clone() else {
        bases_to_supervisor(cache, step, &held, None);
        return None;
    };
    let tree = crate::git::tree_of(&cache.env(), root, &at.head).ok()?;
    // FAILURE WIDENS (CLOUD-3044 item 7): a base whose tree cannot be read
    // (its commit pruned, or never fetched) moves the lookup to the next base,
    // never out of the lookup altogether.
    let (record, kind, diffs) = bases.compared(|record| {
        crate::git::paths_changed_in(
            &cache.env(),
            root,
            &record.tree,
            &tree,
            &read_by(cache, root, record, &inputs),
        )
        .ok()
    })?;
    let nonfile = current_nonfile(cache, root, &row, args, command)?;
    let keyed = keyed_against(&diffs, &nonfile, record);
    base_keyed(cache.memo::<crate::step::StepMemo>(), step, keyed);
    base_counters(
        cache,
        cache.memo::<crate::step::StepMemo>(),
        err,
        step,
        &diff_counters(kind, keyed),
    );
    let answer = if keyed {
        None
    } else {
        answer_for(cache, step, record.key.as_deref()?)
    };
    // THE BASE THAT ANSWERED: the one whose record the comparison used.
    bases_to_supervisor(
        cache,
        step,
        &held,
        answer.is_some().then(|| bases.answered(record)),
    );
    answer
}

/// A whole-step stage's bases to the supervising lap (CLOUD-3123): which held
/// a record, and which one answered.
fn bases_to_supervisor(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    held: &[crate::lap_counts::Base],
    answered: Option<crate::lap_counts::Base>,
) {
    use crate::lap_counts::{Field, to_supervisor};
    to_supervisor(
        cache,
        Some(step),
        Field::Bases,
        crate::lap_counts::Base::mask(held),
    );
    to_supervisor(
        cache,
        Some(step),
        Field::BaseAnswer,
        answered.map_or(0, |base| crate::lap_counts::Base::mask(&[base])),
    );
}

/// The commits a target lookup tries, newest first: the target's merge base
/// with `head` and its first parents.
///
/// A SHALLOW CLONE HAS NO MERGE BASE TO WALK TO (CLOUD-3044, conformance
/// E11): `--depth 1` cuts the history below `head` and is single-branch, so
/// neither the merge base nor the target itself need resolve. The walk falls
/// back to the target's tip, then to `head`'s own ancestry, where the lapped
/// commit the branch was cut at still is: the record a full clone finds
/// through the merge base. Empty where nothing reads.
fn target_walk(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    target: Option<&str>,
    head: &str,
) -> Vec<String> {
    let start = target
        .and_then(|target| {
            crate::git::merge_base(&cache.env(), root, target)
                .ok()
                .flatten()
                .or_else(|| {
                    crate::git::resolve_ref(&cache.env(), root, target)
                        .ok()
                        .flatten()
                })
        })
        .unwrap_or_else(|| head.to_owned());
    walked_once(cache, root, start)
}

/// The first parents of the commit `start`, from the run's memo where the run
/// already walked them. A walk that read nothing is not kept.
fn walked_once(cache: &crate::run_cache::ParseCache, root: &Path, start: String) -> Vec<String> {
    let walks = &cache.memo::<crate::step::StepMemo>().walks;
    let at = (root.to_path_buf(), start);
    let held = walks.lock().ok().and_then(|held| held.get(&at).cloned());
    held.unwrap_or_else(|| {
        let walk = crate::git::first_parents(&cache.env(), root, &at.1, ANCESTOR_WINDOW)
            .unwrap_or_default();
        if let Ok(mut held) = walks.lock()
            && !walk.is_empty()
        {
            held.insert(at, walk.clone());
        }
        walk
    })
}

/// A base comparison's counters, ONCE A STEP A PROCESS: a miss is compared before
/// the build and again after it (`before_the_build`), and both are one
/// comparison of one unit, so counting each doubled `diffs` and `keys`.
fn base_counters(
    cache: &crate::run_cache::ParseCache,
    memo: &StepMemo,
    err: &mut dyn Write,
    step: &str,
    line: &str,
) {
    let first = memo
        .base_reported
        .lock()
        .map_or(true, |mut reported| reported.insert(step.to_owned()));
    if first {
        counters(cache, err, line);
    }
}

/// Mark whether `step`'s base comparison keyed it.
fn base_keyed(memo: &StepMemo, step: &str, keyed: bool) {
    if let Ok(mut held) = memo.base_keyed.lock() {
        if keyed {
            held.insert(step.to_owned());
        } else {
            held.remove(step);
        }
    }
}

/// Whether `step`'s base keyed it, forgetting the mark.
fn take_base_keyed(memo: &StepMemo, step: &str) -> bool {
    memo.base_keyed
        .lock()
        .is_ok_and(|mut held| held.remove(step))
}

/// The shared receipt store's call a step makes, INJECTED, NEVER
/// IMPORTED (CLOUD-2821): naming `land::receipts` from here put `step` back in
/// the crate's main cycle and cost `modules.lock` eight basis points of
/// propagation. The binary installs it (`install_shared_store`); with none
/// installed a miss asks no store again.
#[derive(Debug, Clone, Copy)]
pub struct SharedStore {
    /// Pull, for that run, rows the store gained since its lap pulled; the
    /// count imported.
    pub refresh: fn(&crate::run_cache::ParseCache) -> usize,
}

// PROCESS-WIDE: a function table the binary installs once at startup, the same for every run
static SHARED_STORE: std::sync::OnceLock<SharedStore> = std::sync::OnceLock::new();

/// Install the shared store's calls for this process. A second install is
/// ignored.
pub fn install_shared_store(store: SharedStore) {
    let _ = SHARED_STORE.set(store);
}

/// Whether a miss asks the shared store again before it runs: only a step a
/// lap runs, whose shard pool may have receipted the unit since the lap pulled
/// (conformance P9). A git hook's step never pays the network for it.
fn refreshes_on_miss(in_lap: bool) -> bool {
    in_lap
}

/// How far back a merge base's first-parent ancestry is searched for a record.
const ANCESTOR_WINDOW: usize = 256;

/// The tool line a row reads the config through (CLOUD-2960): `batten step
/// config [-- <part>...]`, answered in-process as one `config <part> <digest>`
/// line per part of the config's view ([`config_view`]), every part where none
/// is named. The config file is never an `inputs` entry, so this line is the
/// only way it reaches a key: a comment, the `engine` pin or a row's
/// scheduling moves none, and an edit to one part moves only the rows that
/// declare it.
///
/// A TOOL LINE, NOT A FIELD, for [`EXISTS`]'s reason.
pub const CONFIG: [&str; 3] = ["batten", "step", "config"];

/// The fields of a `[[step]]` row that only schedule it, in no part.
const SCHEDULING: [&str; 4] = crate::config::STEP_SCHEDULING;

/// What a `step config` line's words after [`CONFIG`] ask for.
#[derive(Debug, PartialEq, Eq)]
enum ConfigAsk<'a> {
    /// The named parts; every part where empty.
    Parts(&'a [String]),
    /// The file's bytes without the `engine` pin (CLOUD-2784).
    Raw,
}

/// The ask a `step config` line's words after [`CONFIG`] make: no words for
/// every part, `--` followed by names for those parts, exactly `--raw` for the
/// raw file. `None` for any other shape (`--raw` with more words included) or
/// an empty name, which keys nothing.
fn config_ask(words: &[String]) -> Option<ConfigAsk<'_>> {
    let Some((first, parts)) = words.split_first() else {
        return Some(ConfigAsk::Parts(words));
    };
    if first == "--raw" {
        return parts.is_empty().then_some(ConfigAsk::Raw);
    }
    (first == "--" && parts.iter().all(|part| !part.is_empty())).then_some(ConfigAsk::Parts(parts))
}

/// The config `text` as the key sees it (CLOUD-2960): parsed, without the
/// `engine` pin, without each `[[step]]` row's scheduling fields
/// ([`SCHEDULING`]), and without a row that declares nothing else. `None`
/// where `text` is not TOML.
#[must_use]
pub fn config_table(text: &str) -> Option<toml::Table> {
    let mut table: toml::Table = toml::from_str(text).ok()?;
    table.remove("engine");
    if let Some(toml::Value::Array(rows)) = table.get_mut("step") {
        for row in rows.iter_mut() {
            if let Some(row) = row.as_table_mut() {
                for field in SCHEDULING {
                    row.remove(field);
                }
            }
        }
        rows.retain(|row| {
            row.as_table()
                .is_none_or(|row| row.keys().any(|key| key != "id"))
        });
        if rows.is_empty() {
            table.remove("step");
        }
    }
    Some(table)
}

/// [`config_table`], remembered for the process against the text it parsed
/// (5 Dec): two digests of one push parsed the whole authority twice, 113M of
/// 626M instructions (callgrind). Equal text is compared, never hashed; a
/// byte compare of the authority is a fraction of its parse.
fn shared_config_table(text: &str) -> Option<std::sync::Arc<toml::Table>> {
    type Held = Option<(String, std::sync::Arc<toml::Table>)>;
    // PROCESS-WIDE: a pure parse keyed by the whole text it parsed; any run asking with that text is owed this table
    static HELD: std::sync::Mutex<Held> = std::sync::Mutex::new(None);
    if let Ok(held) = HELD.lock()
        && let Some((held_text, table)) = held.as_ref()
        && held_text == text
    {
        return Some(std::sync::Arc::clone(table));
    }
    let table = std::sync::Arc::new(config_table(text)?);
    if let Ok(mut held) = HELD.lock() {
        *held = Some((text.to_owned(), std::sync::Arc::clone(&table)));
    }
    Some(table)
}

/// The config `text` as a case reads it: [`crate::config::config_view`], the
/// pin and the scheduling removed in place (CLOUD-2960).
#[must_use]
pub fn config_view(text: &str) -> Option<String> {
    crate::config::config_view(text)
}

/// One value in a canonical spelling: every table's keys sorted, whatever
/// order the file or the map wrote them in.
fn canonical(value: &toml::Value) -> String {
    match value {
        toml::Value::Table(table) => {
            let mut keys: Vec<&String> = table.keys().collect();
            keys.sort();
            let body: Vec<String> = keys
                .into_iter()
                .map(|key| format!("{}:{}", quoted(key), canonical(&table[key.as_str()])))
                .collect();
            format!("{{{}}}", body.join(","))
        }
        toml::Value::Array(items) => {
            let body: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", body.join(","))
        }
        toml::Value::String(text) => quoted(text),
        other => other.to_string(),
    }
}

/// One `config "<part>" <digest>` line per part of `text`'s view, sorted, or
/// `config "<part>" none` for a named part it does not carry: every part
/// where `parts` is empty. `None` where `text` is not TOML. The digest of
/// part 2 that a caller outside the step cache keys with (CLOUD-2959).
#[must_use]
pub fn config_digest(text: &str, parts: &[String]) -> Option<String> {
    let table = shared_config_table(text)?;
    let mut names: Vec<String> = if parts.is_empty() {
        table.keys().cloned().collect()
    } else {
        parts.to_vec()
    };
    names.sort();
    names.dedup();
    let lines: Vec<String> = names
        .iter()
        .map(|name| match table.get(name) {
            Some(value) => format!("config {} {}", quoted(name), key_of(&canonical(value))),
            None => format!("config {} none", quoted(name)),
        })
        .collect();
    if lines.is_empty() {
        return Some(String::from("config none"));
    }
    Some(lines.join("\n"))
}

/// [`config_digest`] over the config committed at `root`. The worktree must
/// agree with the index over the file, as for `inputs`; `None` otherwise, or
/// where the file is absent or unreadable.
fn config_said(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    ask: &ConfigAsk<'_>,
) -> Option<String> {
    let facts = crate::git::index_facts(&cache.env(), root, &[String::from(CONFIG_FILE)]).ok()?;
    let fact = facts.values().next()?;
    if !(fact.diverged.is_empty() && fact.untracked.is_empty()) || fact.entries.is_empty() {
        return None;
    }
    let read = || files.source_text(&root.join(CONFIG_FILE)).ok();
    // THE BLOB ID NAMES THE BYTES (CLOUD-2904): the file agrees with its
    // index entry, checked above, so the entry's id is its content key, and
    // a hit reads, parses and hashes none of its bytes (13M of the release
    // check's 51M instructions were BLAKE3 over them; the parts' parse was
    // 58M of a held `step check`'s 297M).
    let oid = &fact.entries.first()?.oid;
    match ask {
        ConfigAsk::Parts(parts) => config_kept(
            &cache.env(),
            stores,
            root,
            ("config-parts/1", oid, parts),
            || config_digest(&read()?, parts),
        ),
        ConfigAsk::Raw => config_raw_said(&cache.env(), stores, root, oid, read),
    }
}

/// The `step config` line `derive` answers for the committed config whose
/// blob id is `oid`, kept under the format, that id and the `parts` asked:
/// the answer is a pure function of the bytes, so another blob is another
/// key and a stale answer never serves.
fn config_kept(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    (format, oid, parts): (&str, &str, &[String]),
    derive: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let asked = parts.join("\x1f");
    let key = batten_facts::cache::content_key(format, &[oid.as_bytes(), asked.as_bytes()]);
    let entry = crate::state::repo_state_dir_in(env, root)
        .ok()
        .map(|dir| dir.join("config-raw").join("authority"));
    if let Some(said) = entry
        .as_deref()
        .and_then(|entry| batten_facts::cache::read(stores, entry, &key))
    {
        return Some(String::from_utf8_lossy(&said).into_owned());
    }
    let said = derive()?;
    // An economy: an answer that cannot be kept is derived again next check.
    if let Some(entry) = &entry {
        batten_facts::cache::write(stores, entry, &key, said.as_bytes());
    }
    Some(said)
}

/// The `step config --raw` line's answer for the committed config whose blob
/// id is `oid`, kept under it (CLOUD-2904, promise 3): the view is a pure
/// function of the bytes, and re-deriving it re-parsed the whole authority on
/// every check, 231M of an unchanged `step check`'s 803M instructions. Another
/// blob is another key, so a stale answer never serves; the text is read only
/// on a miss.
fn config_raw_said(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    oid: &str,
    read: impl FnOnce() -> Option<String>,
) -> Option<String> {
    config_kept(env, stores, root, ("config-raw/3", oid, &[]), || {
        crate::config::config_raw(&read()?).map(|raw| format!("config raw {}", key_of(&raw)))
    })
}

/// `step config` (CLOUD-2960): print the part digests `parts` name, every part
/// where none, the step cache's answer to the tool line; exit 0. 1 for an
/// empty part name, 3 where the config is unread or disagrees with the index.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_config(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    parts: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let stores = cache.stores();
    if parts.iter().any(String::is_empty) {
        writeln!(err, "step config: a part name may not be empty")?;
        return Ok(ExitCode::Usage);
    }
    let Some(lines) = config_said(cache, stores, cache.files(), root, &ConfigAsk::Parts(parts))
    else {
        writeln!(
            err,
            "step config: the config is not committed, not TOML, or the worktree disagrees with \
             the index over it"
        )?;
        return Ok(ExitCode::Internal);
    };
    writeln!(out, "{lines}")?;
    Ok(ExitCode::Success)
}

/// Whether `row` reads the config through a [`CONFIG`] line.
fn reads_config(row: &Step) -> bool {
    row.tools()
        .iter()
        .any(|tool| after(tool, &CONFIG).is_some())
}

/// Whether `row` declares its misses untraced ([`UNTRACED`]).
fn untraced(row: &Step) -> bool {
    row.tools()
        .iter()
        .any(|tool| tool.iter().map(String::as_str).eq(UNTRACED))
}

/// The pathspecs a `step exists` line's words after [`EXISTS`] declare: every
/// word after the leading `--`, or `None` for any other shape, an empty list
/// or a pathspec this build does not read — which keys nothing.
fn exists_ask(words: &[String]) -> Option<&[String]> {
    let (first, specs) = words.split_first()?;
    (first == "--"
        && !specs.is_empty()
        && specs
            .iter()
            .all(|spec| crate::git::pathspec_is_supported(spec)))
    .then_some(specs)
}

/// The pathspecs `row` declares only probed: those of its `step exists` lines.
fn exists_specs(row: &Step) -> Vec<String> {
    row.tools()
        .iter()
        .filter_map(|tool| after(tool, &EXISTS).and_then(exists_ask))
        .flatten()
        .cloned()
        .collect()
}

/// PRESENCE, NEVER BYTES (CLOUD-2835): one `exists <path>` line per index
/// path `specs` select, without its mode or object id, so an edit to one keeps
/// the answer and adding or removing one moves it; `exists none` where they
/// select nothing. The worktree must agree over the set, as for `inputs`: a
/// diverged or untracked path under a spec is `None`, no key.
fn exists_said(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    specs: &[String],
) -> Option<String> {
    let facts = crate::git::index_facts(&cache.env(), root, specs).ok()?;
    let mut present = std::collections::BTreeSet::new();
    for fact in facts.values() {
        if !(fact.diverged.is_empty() && fact.untracked.is_empty()) {
            return None;
        }
        present.extend(
            fact.entries
                .iter()
                .map(|entry| format!("exists {}", quoted(&entry.path))),
        );
    }
    if present.is_empty() {
        return Some(String::from("exists none"));
    }
    Some(present.into_iter().collect::<Vec<_>>().join("\n"))
}

/// `step exists` (CLOUD-2835): print the presence lines `specs` select in this
/// checkout, the step cache's answer to the tool line; exit 0. 1 for no
/// pathspec or one this build does not read, 3 where the worktree disagrees
/// with the index over the set or the index cannot be read.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_exists(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    specs: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let mut words = vec![String::from("--")];
    words.extend_from_slice(specs);
    let Some(specs) = exists_ask(&words) else {
        writeln!(
            err,
            "step exists: at least one pathspec is required, and none may be empty or `:` magic"
        )?;
        return Ok(ExitCode::Usage);
    };
    let Some(lines) = exists_said(cache, root, specs) else {
        writeln!(
            err,
            "step exists: the worktree disagrees with the index over these paths, or the index \
             cannot be read"
        )?;
        return Ok(ExitCode::Internal);
    };
    writeln!(out, "{lines}")?;
    Ok(ExitCode::Success)
}

/// The tool line the cache answers in-process rather than spawning: the
/// digest `enforce --half tree --inputs-digest` prints, by the same function
/// ([`tree_inputs_digest_in`]).
pub const INPUTS_DIGEST: [&str; 5] = ["batten", "enforce", "--half", "tree", "--inputs-digest"];

/// What `tool` says run in `root`, as its exit code and stdout: answered
/// in-process for [`INPUTS_DIGEST`], a [`BASE`] line and an
/// [`ENV`](crate::mutate::resume::ENV) line (one that cannot be answered is a
/// non-zero code, so no key), spawned through the placed boundary for every
/// other line. `None` where it could not be spawned.
/// Whether `tool` is answered in this process (`tool_said`'s own arms), so
/// reading it spawns nothing.
fn in_process(tool: &[String]) -> bool {
    let heads: [&[&str]; 5] = [&BASE, &EXISTS, &CONFIG, &UNTRACED, &AT_COMMIT];
    inputs_digest(tool)
        || heads.iter().any(|head| after(tool, head).is_some())
        || after(tool, &crate::mutate::resume::ENV).is_some()
}

/// Whether `tool` asks for the tree half's inputs digest: `batten enforce
/// --half tree --inputs-digest`, its program named by any path to a binary
/// called `batten`, since a row may name the engine by its path.
fn inputs_digest(tool: &[String]) -> bool {
    tool.split_first().is_some_and(|(program, rest)| {
        Path::new(program)
            .file_name()
            .is_some_and(|name| name == "batten")
            && rest
                .iter()
                .map(String::as_str)
                .eq(INPUTS_DIGEST[1..].iter().copied())
    })
}

/// The digest of `row`'s in-process tool answers (`enforce_half`), read
/// with no spawn: `None` where one will not answer.
fn inproc_of(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Step,
    command: &[String],
) -> Option<String> {
    let mut lines = Vec::new();
    for tool in row.tools.iter().flatten().filter(|tool| in_process(tool)) {
        let observed = after(tool, &CONFIG)
            .is_some_and(<[String]>::is_empty)
            .then(|| observed_config_said(cache, root, &row.id, command))
            .flatten();
        let (code, said) = match observed {
            Some(said) => (0, said),
            None => tool_said(cache, root, tool)?,
        };
        if code != 0 {
            return None;
        }
        lines.push(format!(
            "tool {} {}",
            batten_facts::json::to_string(tool).ok()?,
            said.trim()
        ));
    }
    Some(crate::tools::digest(lines.join("\n").as_bytes()))
}

fn tool_said(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    tool: &[String],
) -> Option<(i32, String)> {
    let stores = cache.stores();
    let answered =
        |said: Option<String>| Some(said.map_or_else(|| (1, String::new()), |said| (0, said)));
    if inputs_digest(tool) {
        return answered(tree_inputs_digest_in(cache, root).ok());
    }
    if tool.iter().map(String::as_str).eq(UNTRACED) {
        return answered(Some(String::from("untraced")));
    }
    if tool.iter().map(String::as_str).eq(AT_COMMIT) {
        return answered(Some(String::from("at-commit")));
    }
    if let Some(words) = after(tool, &BASE) {
        let var = |name: &str| env_var(cache, root, name);
        return answered(base_ask(words).and_then(|ask| base_said(cache, root, &ask, &var)));
    }
    if let Some(words) = after(tool, &EXISTS) {
        return answered(exists_ask(words).and_then(|specs| exists_said(cache, root, specs)));
    }
    if let Some(words) = after(tool, &CONFIG) {
        return answered(
            config_ask(words).and_then(|ask| config_said(cache, stores, cache.files(), root, &ask)),
        );
    }
    if let Some(words) = after(tool, &crate::mutate::resume::ENV) {
        return answered(
            crate::mutate::resume::env_ask(words)
                .and_then(|declared| env_lines(&declared, cache.env().vars_os()))
                .map(|lines| lines.join("\n")),
        );
    }
    if let Some(line) = toolchain_line(cache, root, tool) {
        if let Some(said) = batten_facts::cache::read(stores, &line.entry, &line.key) {
            return Some((0, String::from_utf8_lossy(&said).into_owned()));
        }
        let said =
            crate::exec::piped_argv(cache, root, tool, "", crate::exec::Diagnostics::Drop, &[])?;
        // An economy: an answer that cannot be kept is asked again next check.
        if said.0 == 0 {
            batten_facts::cache::write(stores, &line.entry, &line.key, said.1.as_bytes());
        }
        return Some(said);
    }
    crate::exec::piped_argv(cache, root, tool, "", crate::exec::Diagnostics::Drop, &[])
}

/// A toolchain tool line's durable answer: where it is kept and the key it is
/// kept under ([`toolchain_line`]).
struct ToolchainLine {
    entry: PathBuf,
    key: String,
}

/// The durable answer of a `rustc …` or `cargo …` tool line at `root`, keyed
/// without a spawn (CLOUD-2904, promise 3): the toolchain pin by content,
/// the toolchain's channel manifest and the resolved binary by path and stat
/// identity. A pin edit, a toolchain update or a replaced binary moves the
/// key; an unchanged check asks no process. Any other file that picks the
/// toolchain, a tool manager's own config, is the row's to key through its
/// declared `inputs`, never named here (non-negotiable rule 1). `None`, and the line spawns as
/// before, where the pin names no channel or no installed toolchain matches it.
fn toolchain_line(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    tool: &[String],
) -> Option<ToolchainLine> {
    let rustup = cache
        .env()
        .var("RUSTUP_HOME")
        .map(std::ffi::OsString::from)
        .map_or_else(
            || {
                cache
                    .env()
                    .var("HOME")
                    .map(std::ffi::OsString::from)
                    .map(|home| PathBuf::from(home).join(".rustup"))
            },
            |home| Some(PathBuf::from(home)),
        )?;
    toolchain_line_in(cache.files(), &cache.env(), root, tool, &rustup)
}

/// [`toolchain_line`] with the rustup home `rustup` named, not read from the
/// environment.
fn toolchain_line_in(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    tool: &[String],
    rustup: &Path,
) -> Option<ToolchainLine> {
    let program = tool
        .first()
        .filter(|program| crate::pinned::TOOLCHAIN_PROGRAMS.contains(&program.as_str()))?;
    let pin = root.join("rust-toolchain.toml");
    let channel = crate::pinned::toolchain_channel(files, &pin)?;
    let toolchain = files
        .read_dir_at(rustup.join("toolchains"))
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|dir| {
            dir.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == channel || name.starts_with(&format!("{channel}-")))
        })?;
    let binary = toolchain.join("bin").join(program);
    let manifest = toolchain
        .join("lib")
        .join("rustlib")
        .join("multirust-channel-manifest.toml");
    let id = |path: &Path| crate::mutate::schema::content_id(files, path).unwrap_or_default();
    let stat = |path: &Path| files.identity(path).map(|(fields, _)| fields);
    let argv = batten_facts::json::to_string(tool).ok()?;
    let key = batten_facts::cache::content_key(
        "tool-line/2",
        &[
            argv.as_bytes(),
            id(&pin).as_bytes(),
            // THE MANIFEST BY ITS STAT, NOT ITS CONTENT (CLOUD-2904): rustup
            // rewrites it whenever the toolchain changes, so its identity
            // moves when its bytes do, and hashing its ~0.7 MB was 75M of an
            // unchanged check's 803M instructions.
            stat(&manifest).unwrap_or_default().as_bytes(),
            binary.to_string_lossy().as_bytes(),
            stat(&binary)?.as_bytes(),
        ],
    );
    let entry = crate::state::repo_state_dir_in(env, root)
        .ok()?
        .join("tool-lines")
        .join(blake3::hash(argv.as_bytes()).to_hex().as_str());
    Some(ToolchainLine { entry, key })
}

/// The words of `tool` after `head`, where it begins with `head`.
fn after<'a>(tool: &'a [String], head: &[&str]) -> Option<&'a [String]> {
    tool.get(..head.len())
        .filter(|start| start.iter().map(String::as_str).eq(head.iter().copied()))
        .and_then(|_| tool.get(head.len()..))
}

/// `step env` (CLOUD-2786): print the sorted `env "NAME=value"` and
/// `env "PATTERN" none` lines the declaration keys in this process's
/// environment, the lines the step cache answers the row's tool line with;
/// exit 0. 1 for a declaration that names no pattern or a malformed name, 3
/// for a keyed value that is not Unicode.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_env(
    cache: &crate::run_cache::ParseCache,
    exclude: &[String],
    patterns: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(declared) = crate::mutate::resume::declare(patterns.to_vec(), exclude.to_vec()) else {
        writeln!(
            err,
            "step env: at least one NAME or PREFIX* pattern after `--`, and --exclude takes a NAME"
        )?;
        return Ok(ExitCode::Usage);
    };
    let Some(lines) = env_lines(&declared, cache.env().vars_os()) else {
        writeln!(err, "step env: a keyed variable's value is not Unicode")?;
        return Ok(ExitCode::Internal);
    };
    for line in lines {
        writeln!(out, "{line}")?;
    }
    Ok(ExitCode::Success)
}

/// The tool line prefix the cache answers in-process for a two-tree step's
/// base half (CLOUD-2787): `batten step base -- <path>...` or `batten step base
/// --log`, by the same function [`run_base`] prints with ([`base_said`]).
///
/// ONE BASE PER LAP (CLOUD-2973): every line reads [`LAP_BASE`], the commit the
/// lap replayed the branch onto, never a ref of its own.
pub const BASE: [&str; 3] = ["batten", "step", "base"];

use crate::exec::LAP_BASE;

/// A variable as this process sees it, and for [`LAP_BASE`] unset or blank,
/// the lap's base computed here ([`computed_lap_base`]).
///
/// THE BASE IS ASKED WHERE IT IS READ, NEVER IN THE TASK RUNNER'S ENVIRONMENT
/// (CLOUD-2633): the runner config's `[env]` spawned `step lap-base` on every `mise`
/// call, 58-61 ms of every git hook, measured 4 Dec, for a value most calls
/// never read. `land` and CI still set it, and a set value wins.
#[must_use]
pub fn env_var(cache: &crate::run_cache::ParseCache, root: &Path, name: &str) -> Option<String> {
    let set = cache.published_var(name).or_else(|| cache.env().var(name));
    if name == HOST_VAR {
        return set.or_else(|| Some(HOST.to_owned()));
    }
    if name != LAP_BASE {
        return set;
    }
    set.filter(|value| !value.trim().is_empty())
        .or_else(|| computed_lap_base(cache, root))
}

/// The variable naming the target triple of the host this engine runs on,
/// which the engine supplies where the environment does not: a row builds for
/// its host with no task runner computing the triple for it.
/// Its value is [`HOST`], the triple this engine was built for.
pub const HOST_VAR: &str = "BATTEN_HOST";

/// The merge base of `HEAD` with `BATTEN_SPEC_BASE` when set and non-empty,
/// else with the declared trunk's tracking ref; `None` when none resolves.
#[must_use]
pub fn computed_lap_base(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<String> {
    // The trunk, its remotes and the merge base are read off one open.
    let _opens = crate::git::open_scope();
    let against = cache
        .env()
        .var("BATTEN_SPEC_BASE")
        .filter(|value| !value.is_empty())
        .or_else(|| {
            crate::worktree::declared_trunk(cache, root)
                .ok()
                .flatten()
                .map(|trunk| trunk.tracking)
        })?;
    batten_core::git::merge_base_of(&cache.env(), root, "HEAD", &against)
        .ok()
        .flatten()
}

/// What a `step base` line asks: the content ids of pathspecs at the lap's
/// base, or the commits over the lap's range.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BaseAsk {
    /// One `base <path> <id>` line per pathspec, read at the lap's base.
    Paths(Vec<String>),
    /// Each commit's author, committer and message over `base..HEAD`.
    Log,
}

/// The lap's base under `var`: [`LAP_BASE`]'s value when it is a full 40-hex
/// commit id, else `None`.
fn lap_base(var: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    var(LAP_BASE).filter(|value| value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The command as its key reads it (CLOUD-2904): by what it runs, never by how
/// the lap spelled it.
///
/// Measured on #1276: an unchanged red `test-replay` ran again in full (596 s)
/// because its key took the argv verbatim, and two laps over one tree spell it
/// two ways. The engine is `$BATTEN_BIN` when the lap's build is current and
/// `cargo run --quiet -p batten --` when it is not, and the base is
/// `$BATTEN_SPEC_BASE` when a bet is out and `origin/main` when none is.
///
/// - **A launcher of an engine is one word, never the engine's identity**
///   (CLOUD-3033): the release pin's cached binary is `batten-pin`; `cargo run`
///   naming only `-p batten` and `--quiet`, or the running engine at whatever
///   path (`running`), is `batten`. Any other launcher keys literally.
/// - **A word spelling the ref a `step base` tool of the row resolves is
///   `<base>`**: that tool already keys the base by its content, so its name
///   adds only the spelling.
fn keyed_command(
    command: &[String],
    tools: &[Vec<String>],
    running: &dyn Fn(&Path) -> bool,
    pinned: &dyn Fn() -> Option<(String, PathBuf)>,
    var: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    // NO ENGINE IDENTITY IN A KEY (CLOUD-3033): the step is responsible for
    // its output, so the engine that dispatched it is one word, `batten` or
    // `batten-pin`, whatever its build, version or path. Which build wrote a
    // receipt is recorded in its body, outside the key.
    if pinned_tag(command, pinned).is_some() {
        let mut keyed = vec![String::from("batten-pin")];
        keyed.extend(command.get(1..).unwrap_or_default().iter().cloned());
        return keyed;
    }
    let rest = launched_rest(command).or_else(|| {
        let first = Path::new(command.first()?);
        running(first).then(|| command.get(1..).unwrap_or_default())
    });
    let mut keyed = match rest {
        Some(rest) => {
            let mut keyed = vec![String::from("batten")];
            keyed.extend(rest.iter().cloned());
            keyed
        }
        None => command.to_vec(),
    };
    let reads_base = tools
        .iter()
        .filter_map(|tool| after(tool, &BASE))
        .any(|words| base_ask(words).is_some());
    if let Some(base) = lap_base(var).filter(|_| reads_base) {
        for word in &mut keyed {
            if *word == base {
                *word = String::from("<base>");
            }
        }
    }
    keyed
}

/// Whether `first` is the running engine: this process's own binary, or the
/// `${BATTEN_BIN}` a row expands its first word to (`expand_run`). Either is
/// keyed as `batten`, so one engine at two paths gives one key. The
/// `BATTEN_BIN` is the run's (CLOUD-2904 AU30).
fn running_engine(env: &batten_ambient::host::HostEnv, first: &Path) -> bool {
    let same = |other: &Path| {
        first == other || batten_core::git::canonical(first) == batten_core::git::canonical(other)
    };
    std::env::current_exe().is_ok_and(|exe| same(&exe))
        || env
            .var("BATTEN_BIN")
            .map(std::ffi::OsString::from)
            .is_some_and(|bin| same(Path::new(&bin)))
}

/// The release pin's tag when `command` launches exactly its cached binary
/// (CLOUD-2983), or `None`. The pin is read only for a first word that sits in
/// an engine cache (`…/engine/<tag>/<binary>`), so no other row reads it; any
/// other path, or the cache path of a tag that is not the pin, keys literally.
fn pinned_tag(
    command: &[String],
    pinned: &dyn Fn() -> Option<(String, PathBuf)>,
) -> Option<String> {
    let first = Path::new(command.first()?);
    let cache = first.parent()?.parent()?;
    if cache.file_name()? != "engine" {
        return None;
    }
    let (tag, path) = pinned()?;
    (path == first).then_some(tag)
}

/// The words after `cargo run [--quiet|-q] -p batten [--quiet|-q] --`, or
/// `None` for any other shape: another package, a feature, a profile or a
/// target each builds something else, so each keys literally.
fn launched_rest(command: &[String]) -> Option<&[String]> {
    let words: Vec<&str> = command.iter().map(String::as_str).collect();
    let ["cargo", "run", ..] = words.as_slice() else {
        return None;
    };
    let dash = words.iter().position(|word| *word == "--")?;
    let flags = words.get(2..dash)?;
    let mut package = false;
    let mut at = flags.iter();
    while let Some(word) = at.next() {
        match *word {
            "--quiet" | "-q" => {}
            "-p" | "--package" if at.next() == Some(&"batten") && !package => package = true,
            _ => return None,
        }
    }
    package.then(|| command.get(dash + 1..)).flatten()
}

/// The [`BaseAsk`] a tool line's words after [`BASE`] spell, or `None` for any
/// other shape — which keys nothing, so the step runs: `--log` alone, or `--`
/// then at least one path.
fn base_ask(words: &[String]) -> Option<BaseAsk> {
    match words.split_first()? {
        (flag, []) if flag == "--log" => Some(BaseAsk::Log),
        (dash, paths) if dash == "--" && !paths.is_empty() => Some(BaseAsk::Paths(paths.to_vec())),
        _ => None,
    }
}

/// The lines for `ask` at the lap's base ([`lap_base`]): `None` where it is
/// unset or not a commit id, or the repository cannot be read — no key, so the
/// step runs.
///
/// NO COMMIT ID ENTERS A PATHS ANSWER: a trunk that gains a commit touching
/// none of the paths moves the base after a rebase, never these lines.
fn base_said(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    ask: &BaseAsk,
    var: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let base = lap_base(var)?;
    match ask {
        BaseAsk::Paths(paths) => base_lines_at(cache, root, &base, paths),
        BaseAsk::Log => log_lines(cache, root, &base),
    }
}

/// One `commit` line per commit over `base..HEAD`, newest first: the author's
/// and committer's names and emails and the full message, each JSON-quoted.
/// The union of what the commit-message and attribution gates judge, and
/// nothing they do not (no timestamps, no tree).
fn log_lines(cache: &crate::run_cache::ParseCache, root: &Path, base: &str) -> Option<String> {
    let identities = batten_core::git::log_identities(&cache.env(), root, base).ok()??;
    let messages = batten_core::git::log_messages(&cache.env(), root, base).ok()??;
    let lines: Vec<String> = identities
        .iter()
        .map(|(author, author_email, committer, committer_email)| {
            format!(
                "commit {} {} {} {}",
                quoted(author),
                quoted(author_email),
                quoted(committer),
                quoted(committer_email)
            )
        })
        .chain(std::iter::once(format!("messages {}", quoted(&messages))))
        .collect();
    Some(lines.join("\n"))
}

/// One `base <path> <id>` line per path, `<id>` the object `commit:<path>`
/// names (`.` naming the commit's root tree), `absent` where the path is
/// missing there. `None` only when the repository cannot be read.
pub(crate) fn base_lines_at(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    commit: &str,
    paths: &[String],
) -> Option<String> {
    let mut lines = Vec::with_capacity(paths.len());
    for path in paths {
        let trimmed = path.trim_end_matches('/');
        let rev = if trimmed.is_empty() || trimmed == "." {
            format!("{commit}^{{tree}}")
        } else {
            format!("{commit}:{trimmed}")
        };
        let id = crate::git::resolve_ref(&cache.env(), root, &rev)
            .ok()?
            .unwrap_or_else(|| String::from("absent"));
        lines.push(format!("base {path} {id}"));
    }
    Some(lines.join("\n"))
}

/// `step base` (CLOUD-2787, CLOUD-2973): print the lines for `paths` (or the
/// commit log where `log`) at [`LAP_BASE`], exit 0. Exit 2 when the variable is
/// unset or not a commit id, or when neither paths nor `--log` is asked; 3 when
/// the repository cannot be read at that commit.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_base(
    cache: &crate::run_cache::ParseCache,
    paths: &[String],
    log: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let var = |name: &str| env_var(cache, cache.cwd(), name);
    base_verb(cache, cache.cwd(), paths, log, &var, out, err)
}

/// [`run_base`], reading variables through `var`.
fn base_verb(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    paths: &[String],
    log: bool,
    var: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let ask = match (log, paths.is_empty()) {
        (true, true) => BaseAsk::Log,
        (false, false) => BaseAsk::Paths(paths.to_vec()),
        _ => {
            writeln!(err, "step base: either --log or at least one path after --")?;
            return Ok(ExitCode::Usage);
        }
    };
    if lap_base(var).is_none() {
        writeln!(
            err,
            "step base: {LAP_BASE} is unset or not a 40-hex commit id"
        )?;
        return Ok(ExitCode::Usage);
    }
    let Some(lines) = base_said(cache, root, &ask, var) else {
        writeln!(
            err,
            "step base: the repository cannot be read at {LAP_BASE}"
        )?;
        return Ok(ExitCode::Internal);
    };
    writeln!(out, "{lines}")?;
    Ok(ExitCode::Success)
}

/// `step lap-base` (CLOUD-2973): print the merge base of `HEAD` with
/// `BATTEN_SPEC_BASE` when set and non-empty, else with the declared trunk's
/// tracking ref, exit 0; 3 when none resolves.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_lap_base(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(fork) = computed_lap_base(cache, root) else {
        writeln!(
            err,
            "step lap-base: no merge base of HEAD with the lap's trunk resolves"
        )?;
        return Ok(ExitCode::Internal);
    };
    writeln!(out, "{fork}")?;
    Ok(ExitCode::Success)
}

/// A free-form value as one JSON string, or the value itself where it cannot be
/// encoded (a `str` always can).
fn quoted(value: &str) -> String {
    batten_facts::json::to_string(value).unwrap_or_else(|_| value.to_owned())
}

/// The SHA-256 of the material, as lowercase hex.
fn key_of(material: &str) -> String {
    // BLAKE3 SINCE SCHEME 6 (CLOUD-2904): SHA-256 over the material was 7.8M
    // of an unchanged release check's 47M instructions.
    blake3::hash(material.as_bytes()).to_hex().to_string()
}

/// Each test binary of a nextest archive by file name, with its
/// [`artifact_digest`](crate::artifact::artifact_digest) (CLOUD-2995).
pub type Artifacts = BTreeMap<String, String>;

/// The key a stored value carries: the last field of its first line.
///
/// A receipt is `<timestamp> <key>` and a pending value is `<key>`, so one
/// reading serves both. A blank value reads as none.
pub(crate) fn stored_key(value: &str) -> Option<String> {
    value
        .lines()
        .next()?
        .split_whitespace()
        .last()
        .map(str::to_owned)
}

/// The key one family holds for `step`, or `None` — absent, unreadable and
/// malformed all read as nothing, which every caller treats as "run".
fn read_key(
    stores: &dyn batten_facts::unit_store::Stores,
    git_dir: Option<&Path>,
    family: &str,
    step: &str,
) -> Option<String> {
    stored_key(&slot_read(stores, git_dir?, family, step)?)
}

/// A per-checkout slot's row key in the `step` table (CLOUD-2979): the step,
/// then the family and the checkout's own git dir, so the pending key one
/// checkout's `check` files is never the one another checkout's `record`
/// meets, and no slot can collide with a content key, which is hex.
fn slot_key(git_dir: &Path, family: &str, step: &str) -> Vec<u8> {
    crate::record::receipt_key(step, &format!("{family}@{}", git_dir.display()))
}

/// What the `family` slot of `step` holds for the checkout at `git_dir`.
///
/// THE STORE OF THE CHECKOUT HANDED, never the working directory's guess
/// (CLOUD-2904): `git_dir` reaches the common dir the store lives under.
fn slot_read(
    stores: &dyn batten_facts::unit_store::Stores,
    git_dir: &Path,
    family: &str,
    step: &str,
) -> Option<String> {
    let units = crate::record::open_units(stores, git_dir)?;
    let bytes = units
        .get(
            batten_facts::unit_store::STEP,
            &slot_key(git_dir, family, step),
        )
        .ok()??;
    String::from_utf8(bytes).ok()
}

/// Write `value` into the `family` slot of `step` for the checkout at
/// `git_dir`. Best-effort: a slot not written costs a rerun, never a verdict.
fn slot_write(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    git_dir: &Path,
    family: &str,
    step: &str,
    value: &str,
) {
    if let Some(units) = crate::record::open_units(stores, git_dir) {
        let key = slot_key(git_dir, family, step);
        // AN EQUAL VALUE IS ALREADY THE ANSWER (5 Dec): a hit re-recorded the
        // pass it hit, and each put is a durable commit, 16 fdatasync on one
        // all-hit pre-push (strace). A read decides it without a write.
        if units
            .get(batten_facts::unit_store::STEP, &key)
            .ok()
            .flatten()
            .is_some_and(|held| held == value.as_bytes())
        {
            return;
        }
        let commit =
            crate::git::head_commit(&cache.env(), git_dir).unwrap_or_else(|_| "-".to_owned());
        // THIS CHECKOUT'S OWN STATE, NEVER SHARED (CLOUD-3044, F5): a slot is
        // keyed by this checkout's git dir, so no other container can read it,
        // and published it cost a fresh lap one push per step (`pushed=79`).
        let _ = units.put_unshared(
            batten_facts::unit_store::STEP,
            &key,
            value.as_bytes(),
            &commit,
        );
    }
}

/// Decide hit or miss, filing the pending key on a miss.
///
/// Infallible by construction: every way a key can fail to form — an authority
/// that will not load included — is [`Answer::NoKey`], so no caller can be made
/// to report an error where the step's own verdict belongs.
fn check(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    args: &[String],
    command: Option<&[String]>,
    (artifacts, at): (Option<&Artifacts>, Option<&AtCommit>),
) -> Answer {
    announce(cache, step);
    if bypassed(cache) {
        return Answer::Off;
    }
    // KEYING ONLY READS GIT, so what it opens is remembered until it answers:
    // a step opened its repository about 150 times. Never past here, the
    // step's command being free to write.
    let _opens = crate::git::open_scope();
    let row = declared(cache, root, step);
    // A STEP DECLARED UNRECEIPTED (CLOUD-3044, A9) costs less to run than to
    // key: no key is formed, no receipt read or minted; it runs, every lap.
    if let Some(why) = row.as_ref().and_then(|row| row.unreceipted.clone()) {
        if let Ok(git_dir) = crate::git::store_git_dir(&cache.env(), root) {
            slot_write(cache, cache.stores(), &git_dir, PENDING, step, "\n");
        }
        return Answer::Unreceipted(why);
    }
    // THE AT-COMMIT INDEX ANSWERS FIRST (CLOUD-2972), before any key is
    // computed or tool spawned, for a qualifying row over a clean tree.
    if let (Some(at), Some(command)) = (at, command)
        && row.as_ref().is_some_and(qualifies)
        && let Some(answer) =
            base_answer(cache, root, (step, args), command, at, &mut std::io::sink())
    {
        return answer;
    }
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok();
    let keying = cache.clock().mark();
    let material = row
        .as_ref()
        .and_then(|row| material_with(cache, root, row, args, command, artifacts));
    // WHAT THE KEY COST IS MEASURED (CLOUD-3044, A9b), so the receipt this run
    // writes can say it beside what the run cost.
    cache.memo::<crate::step::StepMemo>().key_millis.store(
        millis_of(keying.elapsed()),
        std::sync::atomic::Ordering::SeqCst,
    );
    let Some(key) = material.as_deref().map(key_of) else {
        // Blank the pending slot so a later `record` has nothing to match.
        // Best-effort: a store that will not take it leaves a `record` that
        // recomputes and refuses anyway.
        if let Some(git_dir) = &git_dir {
            slot_write(cache, cache.stores(), git_dir, PENDING, step, "\n");
        }
        return Answer::NoKey;
    };
    // THE RECEIPT FOR THIS KEY, among the step's many (CLOUD-2784): one record
    // per key it passed under, so the lookup is by the fresh key itself, and its
    // last field still has to equal that key for a hit.
    let body = receipt_read(
        cache.memo::<crate::step::StepMemo>(),
        cache.stores(),
        root,
        step,
        &key,
    );
    let ready = replay_ready(cache, step, body.as_deref());
    let observed = || {
        // THE WORKTREE'S FILES, NEVER THE CHECKOUT'S (task #31): in a lap
        // `repo_root` is the operator's checkout, so a hit was judged on files
        // the lap never tests.
        let (Some(git_dir), Some(material)) = (&git_dir, &material) else {
            return false;
        };
        crate::git::WorktreeRoot::at(root)
            .is_ok_and(|tree| observed_holds(cache.files(), git_dir, &tree, material))
    };
    let decided = decide(
        &key,
        (body.as_deref(), ready, command.is_some()),
        &crate::engine::release(),
        observed,
    );
    match decided {
        Decided::Hit => Answer::Hit(key),
        Decided::Red(failure) => Answer::Red(key, failure),
        Decided::ObservedHit => {
            // A READ-SET HIT NAMES ITSELF (8 Dec): it holds no receipt at
            // `key`, and its `hit` line read exactly like a receipt's, so a
            // lap's `lint:clippy` answering in 0.5 s on every new commit could
            // not be told from a wrong hit without one.
            let _ = writeln!(
                cache.stderr().lock(),
                "step observed {step}: no receipt at {}; the last traced pass's reads hold",
                &key[..key.len().min(12)]
            );
            Answer::Hit(key)
        }
        Decided::Suspect | Decided::Miss => {
            // The pending key is what a later `record` must match. A store
            // that will not take it costs the economy, never the verdict:
            // `record` then refuses.
            if let Some(git_dir) = &git_dir {
                slot_write(
                    cache,
                    cache.stores(),
                    git_dir,
                    PENDING,
                    step,
                    &format!("{key}\n"),
                );
            }
            if decided == Decided::Suspect {
                Answer::Suspect(key)
            } else {
                Answer::Miss(key)
            }
        }
    }
}

/// What a check decides for `key` (CLOUD-2904): the receipt decision with
/// every read already made, so it is judged over in-memory inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Decided {
    /// The receipt at `key` passed, and its replay is ready.
    Hit,
    /// No receipt at `key`, but the last traced pass's reads still hold.
    ObservedHit,
    /// This engine's failure at `key`, not flaky-suspect: not re-run.
    Red(Failure),
    /// A flaky-suspect failure at `key`: run again.
    Suspect,
    /// Nothing answers `key`: run.
    Miss,
}

/// The receipt decision for `key` over `body`, the receipt read at it,
/// whether its replay is `ready`, and whether the check `commanded` a
/// command (a check's key carries none, so it never meets a failure).
/// `release` is this engine's; `observed` reads whether the last traced
/// pass's reads still hold, asked only where nothing else answers.
///
/// A PASS AT THIS KEY IS A HIT (CLOUD-2784). ONLY THIS ENGINE'S RED IS
/// REPLAYED (CLOUD-3050). A FAILURE AT THIS KEY IS NEVER ANSWERED BY THE
/// READS (conformance A7): a flaky-suspect key runs again.
fn decide(
    key: &str,
    (body, ready, commanded): (Option<&str>, bool, bool),
    release: &str,
    observed: impl FnOnce() -> bool,
) -> Decided {
    if body.and_then(stored_key).as_deref() == Some(key) && ready {
        return Decided::Hit;
    }
    let failed = body
        .filter(|_| commanded)
        .filter(|body| !red_from_another_engine(body, release))
        .and_then(|body| failure_of(body, key));
    match failed {
        Some((failure, false)) => Decided::Red(failure),
        Some((_, true)) => Decided::Suspect,
        None if ready && observed() => Decided::ObservedHit,
        None => Decided::Miss,
    }
}

/// The failure a receipt body records for `key`, and whether it was
/// flaky-suspect: a first line `<stamp> <n>ms <key> exit <code>[ flaky]`, then
/// optional `log <handles>` and `cases <said>` lines. `None` for a pass, or for
/// anything malformed, which every caller treats as "run".
pub(crate) fn failure_of(body: &str, key: &str) -> Option<(Failure, bool)> {
    let mut lines = body.lines();
    let first: Vec<&str> = lines.next()?.split_whitespace().collect();
    let at = first.iter().position(|field| *field == key)?;
    let (word, code) = (first.get(at + 1)?, first.get(at + 2)?);
    if *word != "exit" {
        return None;
    }
    let code = code.parse::<i32>().ok().filter(|code| *code != 0)?;
    let flaky = match first.get(at + 3..)? {
        [] => false,
        ["flaky"] => true,
        _ => return None,
    };
    let mut failure = Failure {
        code,
        log: None,
        cases: None,
    };
    for line in lines {
        if let Some(log) = line.strip_prefix("log ") {
            failure.log = Some(log.to_owned());
        } else if let Some(cases) = line.strip_prefix("cases ") {
            failure.cases = Some(cases.to_owned());
        }
    }
    Some((failure, flaky))
}

/// Whether a failed run's code is a verdict over its inputs: a child's own
/// code, never a signal (`128 + N`) or a shell that could not run it.
const fn recordable_failure(code: i32) -> bool {
    1 <= code && code <= 125
}

/// Whether `command` runs the engine itself: its first word is `batten` or
/// `batten-pin`, by name at any path. AN ENGINE'S `1` AND `3` ARE NOT VERDICTS
/// (CLOUD-3033): `1` is a config it refused and `3` a run it could not complete
/// (`batten_base::exit`), so only its `2` is a red to record. A row reaching
/// the engine through `sh -c` names `sh` and keeps every code.
fn engine_row(command: &[String]) -> bool {
    command
        .first()
        .and_then(|first| Path::new(first).file_name())
        .is_some_and(|name| name == "batten" || name == "batten-pin")
}

/// Record the step's receipt, refusing when the key moved since the check.
///
/// `said` takes the one line of success; a refusal goes to `err`.
fn record(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    args: &[String],
    (command, artifacts): (Option<&[String]>, Option<&Artifacts>),
    elapsed: Option<std::time::Duration>,
    said: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    record_as(
        (cache, args),
        (cache.cwd(), step),
        (command, artifacts),
        elapsed,
        None,
        said,
        err,
    )
}

/// [`record`] a pass that took `elapsed`, its success line and then any refusal
/// said on `err`.
fn record_pass_said(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    (args, command): (&[String], &[String]),
    artifacts: Option<&Artifacts>,
    elapsed: std::time::Duration,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let mut recorded = Vec::new();
    let mut refused = Vec::new();
    let kept = record(
        cache,
        step,
        args,
        (Some(command), artifacts),
        Some(elapsed),
        &mut recorded,
        &mut refused,
    );
    let _ = err.write_all(&[recorded, refused].concat());
    kept
}

/// [`record`], of a failure when `failed` names one (CLOUD-2253): the same key,
/// the same refusals, the same slot, so a pass and a failure replace each other.
fn record_as(
    (cache, args): (&crate::run_cache::ParseCache, &[String]),
    (root, step): (&Path, &str),
    (command, artifacts): (Option<&[String]>, Option<&Artifacts>),
    elapsed: Option<std::time::Duration>,
    failed: Option<(&Failure, bool)>,
    said: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    if bypassed(cache) {
        return Ok(ExitCode::Success);
    }
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok();
    let Some(expected) = read_key(cache.stores(), git_dir.as_deref(), PENDING, step) else {
        writeln!(
            err,
            "step record: {step} — no pending key from a paired check; not recording"
        )?;
        return Ok(ExitCode::Violation);
    };
    // An authority that will not load is no key, and no key never matches: the
    // record refuses below rather than erroring in a passed step's place.
    let row = declared(cache, root, step);
    let material = row
        .as_ref()
        .and_then(|row| material_with(cache, root, row, args, command, artifacts));
    let key = material.as_deref().map(key_of);
    // THE READS THIS VERDICT RESTS ON, WRITTEN WITH IT (CLOUD-3044, B15): the
    // traced set's digest where a traced pass kept one for this declaration,
    // else the declaration itself stands for them (an untraced or journaled
    // row reads what it declares). The store refuses a receipt without it.
    let reads = git_dir
        .as_deref()
        .zip(material.as_deref())
        .and_then(|(git_dir, material)| {
            crate::record::keyed_read(
                cache.files(),
                git_dir,
                OBSERVED,
                &key_of(fixed_part(material)),
            )
        })
        .map_or_else(
            || String::from("reads declared\n"),
            |observed| format!("reads observed {}\n", shown(&key_of(&observed))),
        );
    if key.as_deref() != Some(expected.as_str()) {
        writeln!(
            err,
            "step record: {step} — the key moved while the step ran (changed inputs, or \
             a row or authority that no longer reads); a receipt now would attest bytes \
             the run never judged. Not recording"
        )?;
        return Ok(ExitCode::Violation);
    }
    // THE RUN'S WALL TIME RIDES THE RECEIPT (CLOUD-2776), between the stamp and
    // the key, so a hit can say what the run it stands for cost. The key stays
    // the last field, which is all `stored_key` reads.
    let stamp = crate::clock::rfc3339_utc(cache.clock().unix_seconds());
    let mut receipt = elapsed.map_or_else(
        || format!("{stamp} {expected}\n"),
        |elapsed| format!("{stamp} {}ms {expected}\n", elapsed.as_millis()),
    );
    if let Some((failure, flaky)) = failed {
        receipt = failure_body(&receipt, failure, flaky);
    }
    // THE ENGINE THAT WROTE IT, OUTSIDE THE KEY (CLOUD-3033): never line 1, which
    // `stored_key` reads; every other reader ignores a line it does not know.
    // A build later found wrong has its receipts revoked as a set by this line.
    if !receipt.ends_with('\n') {
        receipt.push('\n');
    }
    // A PASS CARRIES THE RECORD ITS COMMAND WROTE (CLOUD-2789), for a row that
    // `replays` one: a hit stores the lines again ([`answer_hit`]), so a fresh
    // clone that hits still has the record a policy reads.
    if failed.is_none()
        && let Some(family) = row.as_ref().and_then(|row| row.replays.as_deref())
        && let Some(text) = crate::record::stored_derived(
            &cache.env(),
            cache.stores(),
            cache.files(),
            cache.cwd(),
            family,
        )
    {
        receipt.push_str(&replay_lines(&text));
    }
    let _ = std::fmt::Write::write_fmt(
        &mut receipt,
        format_args!("engine {}\n", crate::engine::release()),
    );
    // WHAT THE KEY COST, BESIDE WHAT THE RUN COST (CLOUD-3044, A9b): never line
    // 1, which `stored_key` and `recorded_millis` read.
    let keyed = cache
        .memo::<crate::step::StepMemo>()
        .key_millis
        .load(std::sync::atomic::Ordering::SeqCst);
    if keyed != u64::MAX {
        let _ = std::fmt::Write::write_fmt(&mut receipt, format_args!("keyed {keyed}ms\n"));
    }
    receipt.push_str(&reads);
    if receipt_write(cache, cache.stores(), root, step, &expected, &receipt).is_none() {
        writeln!(
            err,
            "step record: {step} — could not write the receipt; the next run re-derives"
        )?;
        return Ok(ExitCode::Internal);
    }
    // A RECEIPT WRITTEN IS ONE MINTED (CLOUD-3043's `minted`), counted
    // only once it is durable.
    counters(cache, err, "step counters minted=1");
    if let Some(git_dir) = git_dir.as_deref() {
        // Housekeeping after the receipt is durable, so its failure costs disk,
        // never the receipt just written.
        let _ = crate::record::keyed_remove(cache.files(), git_dir, SUPERSEDED_RECEIPTS, step);
    }
    let what = if failed.is_some() { "failure " } else { "" };
    writeln!(
        said,
        "step record: {step} — recorded {what}{}",
        shown(&expected)
    )?;
    Ok(ExitCode::Success)
}

/// The line kind a pass's receipt carries a replayed record in (CLOUD-2789).
const REPLAY: &str = "replay ";

/// Whether a receipt `body` can answer `step` as a hit as far as replay goes:
/// always for a row that declares no `replays`; only when the body carries
/// [`REPLAY`] lines for one that does (CLOUD-3033's condition for leaving
/// `SCHEME` alone). A pass written before the line kind existed, or a read-set
/// hit with no receipt at its key, is then a miss that re-runs, never a hit
/// that restores nothing.
fn replay_ready(cache: &crate::run_cache::ParseCache, step: &str, body: Option<&str>) -> bool {
    let Some(row) = declared(cache, cache.cwd(), step) else {
        return true;
    };
    row.replays.is_none() || body.and_then(replayed).is_some()
}

/// `text`'s lines, each as a [`REPLAY`] line of a receipt.
fn replay_lines(text: &str) -> String {
    let mut lines = String::new();
    for line in text.lines() {
        lines.push_str(REPLAY);
        lines.push_str(line);
        lines.push('\n');
    }
    lines
}

/// The record a receipt `body` carries in [`REPLAY`] lines, or `None` where it
/// carries none.
fn replayed(body: &str) -> Option<String> {
    let mut lines = String::new();
    for line in body.lines().filter_map(|line| line.strip_prefix(REPLAY)) {
        lines.push_str(line);
        lines.push('\n');
    }
    (!lines.is_empty()).then_some(lines)
}

/// A pass's receipt line made a failure's: the code after the key, so the key
/// is no longer the line's last field, then the pointers.
pub(crate) fn failure_body(pass: &str, failure: &Failure, flaky: bool) -> String {
    use std::fmt::Write as _;
    let mut body = format!(
        "{} exit {}{}\n",
        pass.trim_end(),
        failure.code,
        if flaky { " flaky" } else { "" }
    );
    for (tag, value) in [("log", &failure.log), ("cases", &failure.cases)] {
        if let Some(value) = value {
            let _ = writeln!(body, "{tag} {value}");
        }
    }
    body
}

/// `batten step check <step> [--arg V]...`: `hit` or `miss`, in words, at exit 0.
///
/// Always exit 0: every way a key fails to form, an authority that will not load
/// included, is a `miss` that runs the step.
///
/// # Errors
///
/// An I/O error when the answer cannot be written.
pub fn run_check(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    args: &[String],
    out: &mut dyn Write,
) -> Result<ExitCode> {
    // A CHECK ANSWERS AND NEVER PUBLISHES (CLOUD-2904): draining belongs to the
    // publish path.
    let _answering = crate::land::receipts::answer_only(cache);
    let command = declared_command(cache, step);
    let answer = check(
        cache,
        cache.cwd(),
        step,
        args,
        command.as_deref(),
        (None, None),
    );
    writeln!(out, "{}", answer.line(step))?;
    Ok(ExitCode::Success)
}

/// `batten step record <step> [--arg V]...`: write the receipt a paired check
/// made possible.
///
/// Exit 2 when it refuses — no pending key, or the key moved while the step ran
/// (an authority that no longer loads is such a move) — because that is a
/// statement about the tree, not the invocation; exit 3 when the store will not
/// take the write.
///
/// # Errors
///
/// An I/O error when a line cannot be written.
pub fn run_record(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let command = declared_command(cache, step);
    record(
        cache,
        step,
        args,
        (command.as_deref(), None),
        None,
        out,
        err,
    )
}

/// The command a row's `run` declares, as `step run <step>` resolves it with
/// nothing after `--`; `None` for a row without one.
///
/// A CHECK KEYS WHAT `run` KEYS (CLOUD-2904): the command is key material, so
/// a `step check` or `step record` that left it out formed a key no run ever
/// minted, and missed every receipt — measured, `step run lint:clippy` hit
/// `eb9a3c16f962` while `step check lint:clippy` asked for `1e4baa91ad1a`.
fn declared_command(cache: &crate::run_cache::ParseCache, step: &str) -> Option<Vec<String>> {
    match resolve_command(cache, cache.cwd(), step, &[]) {
        Ok(Resolved::Run(command)) => Some(command),
        Ok(Resolved::NoFiles) | Err(_) => None,
    }
}

/// `batten step run <step> [--arg V]... -- <command...>`: the pair composed.
///
/// A hit exits 0 without running anything. A miss runs the command through
/// [`crate::exec::run`] and records only after a zero exit. A child's code in
/// the 0/1/2/3 table is the verb's — a `2` stays `2` — and one outside it is
/// `Violation`, its raw value said on `err` and kept in the failure receipt
/// (rule 5's one table; this overturned CLOUD-1090's passthrough). The check's words and the record's note
/// go to `err`, because stdout belongs to the child.
///
/// THE STEP'S VERDICT IS THE COMMAND'S, AND NOTHING ELSE'S. The cache's own
/// lines are best-effort — a stderr that will not take them never stops the
/// command running and never turns its code into another — and the record after
/// a pass is an economy whose every failure is swallowed.
///
/// # Errors
///
/// A [`crate::Passthrough`] carrying the command's non-zero in-table code, and a
/// [`crate::error::UsageError`] when the command cannot be started — each
/// [`crate::exec::run`]'s own, passed through unchanged.
///
/// `shards` above one SHARDS A JOURNALED NEXTEST MISS (CLOUD-2843): the suite
/// archived once and each `hash:k/n` partition run over it ([`run_sharded`]),
/// recorded only where the shards' cases are exactly the archive's list. Never
/// key material: a sharded pass covers the cases an unsharded one does. Any
/// other command runs as declared.
pub fn run_step(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    step: &str,
    (args, shards): (&[String], Option<u32>),
    command: &[String],
    watched: Option<&Path>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    // THE LEDGER'S SECONDS ARE THE STAGE'S OWN WALL (plan G1): `stage … hit`
    // reports the run a hit stands for (CLOUD-2776), so what a hit itself cost,
    // its key and any build ahead of the check, was never measured. Every exit
    // path of the one call is timed here, hit, ran or red.
    let wall = cache.clock().mark();
    // THE ONE BLOCKING EDGE OF A STEP (CLOUD-3135): its body is one future, so
    // the in-process node awaits it once this edge moves into the graph.
    let code = batten_ambient::runtime::shared()
        .context("step run: build the runtime")
        .and_then(|runtime| {
            runtime.block_on(run_step_once(
                (cache, run_suite),
                cache.cwd(),
                step,
                (args, shards),
                command,
                watched,
                err,
            ))
        });
    settled(
        cache,
        cache.memo::<crate::step::StepMemo>(),
        step,
        &wall,
        code,
        err,
    )
}

/// A step's run timed into the ledger and its code folded to the one table.
fn settled(
    cache: &crate::run_cache::ParseCache,
    memo: &StepMemo,
    step: &str,
    wall: &batten_ambient::clock::Mark,
    code: Result<ExitCode>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    crate::lap_counts::to_supervisor(
        cache,
        Some(step),
        crate::lap_counts::Field::Millis,
        u64::try_from(wall.elapsed().as_millis()).unwrap_or(u64::MAX),
    );
    let code = match code {
        // ONE TABLE, NO PER-VERB EXCEPTION (AGENTS.md rule 5, CLOUD-2904): a
        // child's code outside 0/1/2/3 — nextest's 100, a panic's 101 — is a
        // failed step, so it is `Violation`. The raw code is said here and kept
        // in the failure receipt, which `run_step_once` wrote before this fold.
        Err(error)
            if error
                .downcast_ref::<crate::error::Passthrough>()
                .is_some_and(|carried| ExitCode::from_code(carried.0).is_none()) =>
        {
            let raw = error
                .downcast_ref::<crate::error::Passthrough>()
                .map_or(0, |carried| carried.0);
            let _ = writeln!(err, "step run {step}: the command exited {raw}");
            return Ok(ExitCode::Violation);
        }
        code => code?,
    };
    // A UNIT WITH A PASS AND A FAILURE AT ONE KEY IS FLAKY (conformance A7):
    // it ran, it is said flaky, and the step is not green whatever it returned.
    if conflicted(memo, step) && code == ExitCode::Success {
        let _ = writeln!(
            err,
            "step run {step}: flaky — a pass and a failure are recorded for this key"
        );
        return Ok(ExitCode::Violation);
    }
    Ok(code)
}

/// `elapsed` in whole milliseconds, saturating.
fn millis_of(elapsed: std::time::Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

/// `Some(could-not-look)` when the authority as it stands now pins an engine
/// this one is not, so the step's command would meet the pin's refusal and
/// not its inputs: nothing runs and nothing is recorded. `None` otherwise,
/// including where the authority cannot be read, which the run itself reports.
fn pin_moved_under(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    step: &str,
    err: &mut dyn Write,
) -> Option<Result<ExitCode>> {
    pin_moved_under_at(files, env, root, step, err)
}

/// [`pin_moved_under`] for a step run from `start`.
fn pin_moved_under_at(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    start: &Path,
    step: &str,
    err: &mut dyn Write,
) -> Option<Result<ExitCode>> {
    // THE WORKING TREE'S AUTHORITY, NOT THE REPOSITORY'S (`worktree_root`'s
    // rule): in a lap's linked worktree `repo_root` is the OWNER checkout, so
    // an edit to the checkout's pin refused a lap judging another tree (lap
    // 14, 7 Dec: `test:skill-contract` read /home/user/batten/batten.toml).
    let root = crate::git::worktree_root(start).ok()?;
    let path = Path::new(&root).join(crate::config_model::CONFIG_FILE);
    let text = files.source_text_at(&path).ok()?;
    let refused = pin_refusal(files, env, &text, &path.display().to_string())?;
    let _ = writeln!(
        err,
        "step run {step}: not run — the authority's pin moved under this engine, so the command would meet the pin and not its inputs, and nothing is recorded: {refused}"
    );
    Some(Ok(ExitCode::Internal))
}

/// The engine's refusal of `text`'s pin, or `None` when this engine answers it.
fn pin_refusal(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    text: &str,
    source: &str,
) -> Option<String> {
    crate::engine::check(files, env, text, source, crate::engine::running_stamp)
        .err()
        .map(|refusal| refusal.to_string())
}

/// [`run_step`]'s body: one check, run and record.
async fn run_step_once(
    (cache, run_suite): (&ParseCache, &crate::mutate::schema::RunSuite),
    root: &Path,
    step: &str,
    (args, shards): (&[String], Option<u32>),
    command: &[String],
    watched: Option<&Path>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    drop(records_line(cache.memo::<crate::step::StepMemo>(), step));
    // ONE RUNNER PER STEP AT A TIME (CLOUD-2783). hk's hooks start the same
    // step in parallel, each found no receipt, and each ran it: measured on lap
    // 33, `lint:clippy` ran three times at once, ~20 minutes a lap. Held across
    // check, run and record, so a second runner waits, then reads the first's
    // receipt as a hit. A lock that cannot be taken runs unlocked: it is an
    // economy, and the step's verdict is its command's alone.
    let held = step_lock(cache, root, step);
    // TEED, NOT ONLY CAPTURED (CLOUD-2091). `exec::run`'s default stores the
    // child's bytes and prints none of them, which is right for `batten exec` and
    // wrong here: a step is a gate whose reader is a log, and on a CI runner the
    // capture store dies with the job. A failing `test:cargo` then said only
    // `ERROR task failed`, with no case named anywhere a person could read it.
    let settings = crate::config_model::ExecConfig {
        tee: true,
        ..crate::config_model::ExecConfig::DEFAULT
    };
    let mut report = Vec::new();
    let published = published_to(cache, step, shards, watched);
    let (start, done) = {
        // ONE OPEN ANSWERS WHAT IS ASKED BEFORE THE BUILD, forgotten before
        // the first await: the build and the command are free to write.
        let _opens = crate::git::open_scope();
        let start = at_commit(cache, root, shards, Some(step));
        let done = before_the_build(cache, root, (step, args), command, start.as_ref(), err);
        (start, done)
    };
    if let Some(done) = done {
        return done;
    }
    // THE SUITE IS ARCHIVED AHEAD OF THE CHECK (CLOUD-2995): a nextest run is
    // keyed on the test binaries it executes, so they exist before the key is
    // taken, and every run, sharded or not, executes this one archive.
    // THE BUILD IS TIMED APART FROM THE RUN (CLOUD-2789): `stage … ran` times
    // the command alone, so a step that waited minutes on its suite's build
    // showed a 9 s run inside a 594 s wall, and nothing named where it went.
    let run: (_, &[(String, String)], _) = (&settings, &published, &mut report);
    let archived = match archive_timed(cache, run_suite, step, command, run, err).await {
        Ok(archived) => archived,
        Err(code) => return code,
    };
    let artifacts = archived.as_ref().map(|(_, artifacts)| artifacts);
    let at = (artifacts, start.as_ref());
    let answer = match checked(cache, (root, step, args), command, at, err) {
        Ok(answer) => answer,
        Err(done) => return done,
    };
    let started = cache.clock().mark();
    // A MISS KEEPS WHAT IT FINISHES, CASE BY CASE, when the command is a
    // nextest run (CLOUD-2772): a stopped run resumes rather than re-running
    // every case it passed. Keyed by the command's own argv, never a config key,
    // so the released engine reading the authority meets nothing new. The
    // receipt's key stays the declared command's; a journal that cannot be set
    // up runs the command as declared, because the journal is an economy and
    // the step's verdict is the command's alone.
    // BY THE ROW, NEVER BY THE ARGV (CLOUD-2785): `journal = "nextest"`. NOT
    // UNDER CI (CLOUD-2850), for "Local only"'s reason: a runner that kept the
    // journal would answer a case from an earlier run.
    let journaled = journal_for(cache, root, step, command, artifacts, err);
    let declared_argv = journaled
        .as_ref()
        .map_or(command, |(argv, _)| argv.as_slice());
    let archive = archived.as_ref().map(|(archive, _)| archive.as_path());
    let running = running_argv(cache.files(), &cache.env(), declared_argv, archive, root);
    // A MISS ON LINUX IS TRACED (CLOUD-2784), so a read outside the row's
    // declared inputs is seen before a receipt is minted over it. Where no
    // tracer answers the step runs untraced and records as before, and so does
    // a row that declares itself [`UNTRACED`] (CLOUD-2789).
    let traced = traced_for(cache, step, &answer);
    let (ran, trace_files) = run_miss(
        cache,
        run_suite,
        (step, &running),
        (journaled.as_ref(), archive, shards),
        traced.as_ref(),
        (&settings, &published, &mut report, held.as_ref()),
        err,
    )
    .await;
    crate::lap_counts::to_supervisor(cache, Some(step), crate::lap_counts::Field::Ran, 1);
    after_miss(cache, cache.stores(), root, archive, journaled.as_ref());
    let elapsed = started.elapsed();
    // EVERY JOURNALED RUN SEEDS ITS PASSED CASES (CLOUD-2842, CLOUD-2961); the
    // verdict is `ran`'s, save that a run whose own key moved under it fails.
    let ran = journaled
        .as_ref()
        .and_then(|(_, root)| crate::mutate::resume::settle(cache, step, root, err))
        .map_or(ran, Ok);
    let passed = matches!(ran, Ok(ExitCode::Success));
    if !passed {
        say_exec_lines(&report, err);
        // A RUN THAT FAILED IS COUNTED RED BY THE GRAPH that ran it, never
        // here: a `red` under the step's name read as an answered receipt in
        // the ledger (`reused=1 run=0`) for a run that reused nothing.
        let run = Ran {
            root: journaled.as_ref().map(|(_, root)| root),
            outcome: &ran,
            elapsed,
            report: &report,
            artifacts,
            keyed: answer.recording().is_some(),
        };
        after_failure(cache, step, args, command, &run, err);
    }
    // A HAZARD OR AN UNREAD TRACE ENDS THE STEP UNRECORDED: a failure is the
    // hazard's own code, an unread trace leaves the step's verdict standing.
    let (gravest, observed) = lint_traces(cache, step, &trace_files, passed, err).await;
    match gravest {
        LintStop::Fail => return Ok(ExitCode::Violation),
        LintStop::Unrecorded => return ran,
        LintStop::Go => {}
    }
    // THE COMMAND HAS ENDED and nothing below awaits: one open answers what
    // the receipt, the record and its close ask.
    let _opens = crate::git::open_scope();
    if passed && answer.recording().is_some() {
        // A record that REFUSES here, the inputs having moved while the command
        // ran, costs the next run a re-derive and says so on stderr: a passing
        // step stays a passing step.
        let kept = record_pass_said(cache, step, (args, command), artifacts, elapsed, err);
        // A STORE THAT WOULD NOT TAKE THE RECEIPT FAILS THE STEP (conformance
        // T6): nothing that follows is kept either, so its unit stays owed and
        // the next run, with room again, runs it.
        if matches!(kept, Ok(ExitCode::Internal)) {
            return kept;
        }
        // AFTER `record`, which recomputes the key against the pending one:
        // kept first, the narrowed set would refuse this run's own record.
        keep_config_reads(cache, root, step, command);
        // NOT A JOURNALED RUN: its reads are made in part outside
        // the trace (the per-case journal), so what the trace saw is not all
        // the verdict read. A WATCHED run still keeps one: the watcher only
        // retires build outputs, which no verdict reads, and every step run
        // is watched, so excluding it kept no set at all.
        if let Some(observed) = observed.as_ref().filter(|_| journaled.is_none())
            && let Some(at) = observed_at(cache, root, step, (args, command), artifacts)
        {
            keep_observed(cache.files(), &at, observed);
        }
    }
    if passed {
        record_pass(cache, cache.stores(), root, step);
    }
    let _ = writeln!(err, "{}", stage_line(step, "ran", Some(millis_of(elapsed))));
    // A RED CLOSES TOO: a failing receipt decides its unit as surely as a
    // passing one, so the same commit answers red without running.
    before_close(cache, &answer, err);
    if let (Some(start), Some(value)) = (&start, answer.recording()) {
        record_close(cache, root, (step, args), command, start, value);
        say_records(cache, step, err);
    }
    ran
}

/// Say what this step's records counted, once they are closed.
fn say_records(cache: &ParseCache, step: &str, err: &mut dyn Write) {
    let line = records_line(cache.memo::<StepMemo>(), step);
    counters(cache, err, &line);
}

/// What a run settles before its build (CLOUD-3036, CLOUD-3044).
///
/// THE BASE ANSWERS FIRST: it needs no key, so it needs no archive, and a lap
/// re-run on a commit it already judged, or on a child that changes nothing
/// the step reads, paid a whole suite build only to be told so. Otherwise A
/// MISS OWES ITS UNIT FROM HERE ON: the record is written now, so a kill after
/// this leaves a record saying so.
fn before_the_build(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    (step, args): (&str, &[String]),
    command: &[String],
    start: Option<&AtCommit>,
    err: &mut dyn Write,
) -> Option<Result<ExitCode>> {
    if !bypassed(cache)
        && let Some(at) = start
        && declared(cache, root, step).as_ref().is_some_and(qualifies)
        && let Some(answer) = base_answer(cache, root, (step, args), command, at, err)
    {
        announce(cache, step);
        let _ = writeln!(err, "{}", answer.line(step));
        if let Some(done) = answered(cache, (step, args), command, start, &answer, err) {
            return Some(done);
        }
    }
    if let Some(at) = start {
        record_at_start(cache, root, (step, args), command, at);
        // K6 (conformance X6b): a run stopped here owes its unit, its start
        // record written, so the next run runs the unit and closes it once.
        batten_ambient::stop::at(&cache.env(), "K6");
        // COUNTED TOO (CLOUD-2904, the trophy): a case that stops the lap at a
        // LATER step's start (`killed_after_one_push`: f-a done, f-b held)
        // arms the `n`th K6 in process, where it held a spawned unit and
        // killed the lap.
        batten_ambient::stop::nth(&cache.env(), "K6");
    }
    None
}

/// The exit of a run answered from a receipt, a hit or a red, after indexing it
/// at the commit it began at; `None` for an answer that must run the step.
/// A hit or a recorded red, answered before anything is armed (CLOUD-2974).
///
/// A HIT MINTS NOTHING, SO IT ARMS NO WATCHER AND PUBLISHES NOTHING: the disk
/// watcher and the receipt carry cost 5.4 s around a 93 ms answer, and a hook
/// step is held to 100 ms. `None` where the step must run, or where its key
/// needs the suite archived first (a nextest command keys on the binaries it
/// executes), so that path keeps [`run_step`]'s order.
///
/// # Errors
///
/// What [`answered`] returns for a red.
pub fn answer_before_running(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    args: &[String],
    command: &[String],
    shards: Option<u32>,
    err: &mut dyn Write,
) -> Option<Result<ExitCode>> {
    if archive_argv(command, Path::new("")).is_some() {
        return None;
    }
    // ONE OPEN ANSWERS EVERY QUESTION HERE, as in [`check`]; a miss drops it
    // before the store refresh below, which writes what it pulls.
    let opens = crate::git::open_scope();
    let start = at_commit(cache, root, shards, Some(step));
    // THE AT-COMMIT BASE ANSWERS HERE, ON THE CALLER'S STREAM (CLOUD-3043):
    // through `check` its counters line went to a sink, so a step the base
    // answered reported no `diff_base` and the lap measured nothing. `check`
    // is then asked without `at`, so a miss is compared once.
    let based = start.as_ref().filter(|_| !bypassed(cache)).and_then(|at| {
        declared(cache, root, step)
            .as_ref()
            .is_some_and(qualifies)
            .then(|| base_answer(cache, root, (step, args), command, at, err))
            .flatten()
    });
    let answer = match based {
        Some(answer) => {
            announce(cache, step);
            answer
        }
        None => check(cache, root, step, args, Some(command), (None, None)),
    };
    // A MISS ASKS THE SHARED STORE ONCE MORE BEFORE IT RUNS (conformance P9):
    // a shard pool beside this lap may have receipted the unit since the lap
    // pulled, and a unit it receipted is not run twice.
    // ONLY INSIDE A LAP (8 Dec): the refresh pulls the shared store over the
    // network, and a git hook's step paid it on every miss — the first
    // `pre-push` after a commit took 62.4 s (437 proxy connects) against
    // 1.0–1.3 s for the runs after it. The shard pool it waits for runs beside
    // a lap, never beside a hook.
    let refreshed = || {
        if refreshes_on_miss(crate::land::in_this_lap(cache.cwd(), &cache.env())) {
            SHARED_STORE.get().map_or(0, |store| (store.refresh)(cache))
        } else {
            0
        }
    };
    let answer = if matches!(answer, Answer::Miss(_)) {
        drop(opens);
        if refreshed() > 0 {
            check(cache, root, step, args, Some(command), (None, None))
        } else {
            answer
        }
    } else {
        answer
    };
    // A KEYED MISS IS A KEY (CLOUD-3043 P2): with no base to compare, the key
    // decided this run, and `keys` counts what keys decide. A base that keyed
    // the step already counted it on its own line. A KEYED HIT IS NOT (17
    // Dec, measured): counting it moved A1, B1, B16, B22, D3, D4, D12, F1 and
    // P2, whose specs read a hit as `keys=0`.
    if matches!(answer, Answer::Miss(_) | Answer::Suspect(_))
        && !take_base_keyed(cache.memo::<crate::step::StepMemo>(), step)
    {
        counters(cache, err, "step counters keys=1");
    }
    if !matches!(answer, Answer::Hit(_) | Answer::Red(..)) {
        return None;
    }
    let _ = writeln!(err, "{}", answer.line(step));
    answered(cache, (step, args), command, start.as_ref(), &answer, err)
}

/// [`check`], its line said, then what answers without running: a hit or a
/// stored red ([`answered`]), or a pin that moved under the run. `Err` is that
/// exit; `Ok` is the answer a miss runs under.
fn checked(
    cache: &crate::run_cache::ParseCache,
    (root, step, args): (&Path, &str, &[String]),
    command: &[String],
    (artifacts, start): (Option<&Artifacts>, Option<&AtCommit>),
    err: &mut dyn Write,
) -> std::result::Result<Answer, Result<ExitCode>> {
    let answer = check(cache, root, step, args, Some(command), (artifacts, start));
    let _ = writeln!(err, "{}", answer.line(step));
    if let Some(done) = answered(cache, (step, args), command, start, &answer, err) {
        return Err(done);
    }
    // A STEP REFUSED BEFORE IT RAN MINTS NOTHING (#1276): the pin is not in the
    // key, so a verdict the engine-pin relation caused is no fact about the
    // key. Measured: a lap tree whose pin moved under its running engine had
    // `policy-budget`, `lint:rego:fmt` and `mutant-census` refused by the pin,
    // and each refusal was stored as a FAILURE that then answered red from the
    // shared store everywhere. The authority is re-read as it stands now.
    if let Some(done) = pin_moved_under(cache.files(), &cache.env(), root, step, err) {
        return Err(done);
    }
    Ok(answer)
}

fn answered(
    cache: &crate::run_cache::ParseCache,
    (step, args): (&str, &[String]),
    command: &[String],
    start: Option<&AtCommit>,
    answer: &Answer,
    err: &mut dyn Write,
) -> Option<Result<ExitCode>> {
    let (Answer::Hit(key) | Answer::Red(key, _)) = answer else {
        return None;
    };
    if let Some(start) = start {
        record_close(cache, cache.cwd(), (step, args), command, start, key);
        counters(
            cache,
            err,
            &records_line(cache.memo::<crate::step::StepMemo>(), step),
        );
    }
    match answer {
        Answer::Red(_, failure) => Some(answer_red(cache, step, key, failure, err)),
        _ => Some(Ok(answer_hit(cache, cache.cwd(), step, key, err))),
    }
}

/// The variables a step's command is handed.
///
/// A WATCHED STEP TELLS ITS COMMAND SO (CLOUD-2925): the watcher collects
/// from this process, outside the trace, and a collection run inside the
/// command — the rustc wrapper's — had its reads charged to the step.
/// THE WORKTREE IT WATCHES, never a bare flag (CLOUD-2789): a command that
/// reaches ANOTHER repository — a suite's fixture checkout above all — is
/// not covered by this watcher, and told only "watched" it skipped its own
/// collection and its own watcher, and every disk case under `test:cargo`
/// went red or hung. THE STEP NAMES ITSELF TO ITS COMMAND (CLOUD-2982), so a
/// child that counts cases or mutants writes under its own step and shard.
fn published_to(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    shards: Option<u32>,
    watched: Option<&Path>,
) -> Vec<(String, String)> {
    let mut published: Vec<(String, String)> = watched
        .map(|root| (DISK_WATCHED.to_owned(), root.to_string_lossy().into_owned()))
        .into_iter()
        .collect();
    let shard = shards.map_or_else(|| "-".to_owned(), |shard| shard.to_string());
    published.push((crate::lap_counts::STEP.to_owned(), step.to_owned()));
    published.push((crate::lap_counts::SHARD.to_owned(), shard));
    // ONLY DECLARED VARIABLES REACH THE UNIT (C6, C6b), as this step's value:
    // a process-wide set-once list gave every later step of an in-process
    // lap the first step's declared variables (CLOUD-3135).
    published.push(crate::exec::keep_env_entry(&env_kept(
        declared(cache, cache.cwd(), step).as_ref(),
    )));
    // THE CONFIG PARTS THE COMMAND READS (CLOUD-2784), recorded by every
    // batten process it runs. Emptied first, so the file names this run only.
    if let Some(path) = config_reads_path(cache, cache.cwd(), step) {
        if let Some(parent) = path.parent() {
            let _ = cache.files().create_dir_all_at(parent);
        }
        let emptied = cache.files().write_at(&path, ""); // stream: the recorded key commits it
        if emptied.is_ok() {
            published.push((
                batten_base::config_reads::VAR.to_owned(),
                path.to_string_lossy().into_owned(),
            ));
        }
    }
    published
}

/// The record family holding each step's last passing run's config reads.
const CONFIG_READS_FAMILY: &str = "step-config-reads";

/// Where `step`'s running command appends the config parts it reads.
fn config_reads_path(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
) -> Option<std::path::PathBuf> {
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok()?;
    Some(
        git_dir
            .join("batten-config-reads")
            .join(key_of(step).get(..SHOWN)?),
    )
}

/// The record key of `step`'s config reads under `command`: a different
/// command may read different parts, so it keys its own set.
fn config_reads_key(step: &str, command: &[String]) -> String {
    key_of(&format!(
        "{step}\n{}",
        batten_facts::json::to_string(command).unwrap_or_default()
    ))
}

/// Keep the config parts a passing run of `step` recorded reading, so the
/// next key digests those parts alone. An economy: any failure keeps none,
/// and the step then keys on every part.
fn keep_config_reads(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    command: &[String],
) {
    let (Some(path), Ok(git_dir)) = (
        config_reads_path(cache, root, step),
        crate::git::store_git_dir(&cache.env(), root),
    ) else {
        return;
    };
    let Some(parts) = batten_base::config_reads::read(cache.files(), &path) else {
        return;
    };
    let body: Vec<String> = parts.into_iter().collect();
    let _ = crate::record::keyed_write(
        cache.files(),
        &git_dir,
        CONFIG_READS_FAMILY,
        &config_reads_key(step, command),
        &body.join("\n"),
    );
}

/// The recorded config parts whose value the whole document decides, so a run
/// that read one keys every part ([`observed_config_said`]).
const WHOLE_DOCUMENT_PARTS: [&str; 1] = ["unresolvable"];

/// The bare `batten step config` line's answer for `step` under `command`,
/// narrowed to the parts its last passing run read, plus whether the whole
/// config loads (a part no run reads still fails every verb when invalid).
/// `None` where no set is kept: the caller keys on every part.
fn observed_config_said(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    command: &[String],
) -> Option<String> {
    let stores = cache.stores();
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok()?;
    let body = crate::record::keyed_read(
        cache.files(),
        &git_dir,
        CONFIG_READS_FAMILY,
        &config_reads_key(step, command),
    )?;
    let parts: Vec<String> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    // A PART DERIVED FROM THE WHOLE DOCUMENT READ IT ALL: which rows are
    // `unresolvable` is decided by every table's keys, so a run that read it
    // keys every part. Narrowed to its named parts, `config-loads` kept one key
    // through an unknown `[mutate]` key added and removed, and replayed the
    // stale failure (`4def7541b26c`, 12 Dec).
    if parts
        .iter()
        .any(|part| WHOLE_DOCUMENT_PARTS.contains(&part.as_str()))
    {
        return None;
    }
    let said = config_said(
        cache,
        stores,
        cache.files(),
        root,
        &ConfigAsk::Parts(&parts),
    )?;
    let loads = crate::resolve::committed_here(cache, root).is_ok();
    Some(format!("{said}\nconfig loads {loads}"))
}

/// A hit: the stage line for the run it stands for, then a pass.
///
/// A HIT REPORTS THE RUN IT STANDS FOR (CLOUD-2776), never its own few
/// milliseconds: a resumed lap must not look faster than the work was. The
/// matched record is the one for this key (CLOUD-2784).
fn answer_hit(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    key: &str,
    err: &mut dyn Write,
) -> ExitCode {
    let body = receipt_read(
        cache.memo::<crate::step::StepMemo>(),
        cache.stores(),
        root,
        step,
        key,
    );
    let recorded = body.as_deref().and_then(recorded_millis);
    // THE RECORD THE PASS CARRIED IS STORED AGAIN (CLOUD-2789): a hit ran
    // nothing, so a row whose command writes a record leaves it only this way.
    if let Some(family) = declared(cache, root, step).and_then(|row| row.replays)
        && let Some(text) = body.as_deref().and_then(replayed)
        && crate::record::restore_derived(
            cache.cwd(),
            &cache.env(),
            cache.stores(),
            cache.files(),
            &family,
            &text,
        )
        .is_err()
    {
        let _ = writeln!(
            err,
            "step hit: {step} — the replayed `{family}` record could not be stored"
        );
    }
    let _ = writeln!(err, "{}", stage_line(step, "hit", recorded));
    // A HIT NAMES WHEN ITS RECEIPT WAS MINTED (CLOUD-3083): `lint:clippy` hit
    // on every new commit of 8 Dec with no run in any capture, and nothing
    // said whether the receipt predated the commit it answered.
    if let Some(stamp) = body
        .as_deref()
        .and_then(|body| body.lines().next())
        .and_then(|first| first.split_whitespace().next())
    {
        let _ = writeln!(err, "step hit: {step} receipt minted {stamp}");
        // IN THE LAP RECORD TOO (CLOUD-3083): a lap's graph answers a hit in
        // process and its stderr reaches no capture, so the stamp is kept
        // where every lap line is, beside the stage's ledger row.
        if crate::land::in_this_lap(cache.cwd(), &cache.env()) {
            crate::recorder::record_lap_line(
                &cache.env(),
                cache.stores(),
                cache.files(),
                root,
                &format!("hit {step} {} minted {stamp}", &key[..key.len().min(12)]),
            );
        }
    }
    // A HIT IS MEASURED, NEVER SILENT (CLOUD-3043): it compared nothing,
    // keyed nothing new and ran nothing, and a zero-change lap says so.
    counters(cache, err, "step counters diffs=0 keys=0 minted=0");
    counters(
        cache,
        err,
        &records_line(cache.memo::<crate::step::StepMemo>(), step),
    );
    crate::lap_counts::to_supervisor(cache, Some(step), crate::lap_counts::Field::Hit, 1);
    record_pass(cache, cache.stores(), root, step);
    ExitCode::Success
}

/// A nextest suite case as `JUnit` and `nextest list` name it: its name and
/// its binary id.
type SuiteCase = (String, String);

/// The options of a `cargo nextest run` that choose what is BUILT (CLOUD-2843),
/// each with whether it takes a value: the archive takes them once, and a run
/// or a list over the archive is given none of them.
const BUILD_SCOPE: [(&str, bool); 23] = [
    ("--workspace", false),
    ("--all", false),
    ("-p", true),
    ("--package", true),
    ("--exclude", true),
    ("-F", true),
    ("--features", true),
    ("--all-features", false),
    ("--no-default-features", false),
    ("--cargo-profile", true),
    ("--release", false),
    ("-r", false),
    ("--target", true),
    ("--lib", false),
    ("--bins", false),
    ("--tests", false),
    ("--examples", false),
    ("--benches", false),
    ("--all-targets", false),
    ("--bin", true),
    ("--test", true),
    ("--example", true),
    ("--bench", true),
];

/// `options` split into the build scope ([`BUILD_SCOPE`]) and the rest, each
/// in the order written, a `--flag=value` and a `--flag value` alike.
fn split_scope(options: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut scope, mut rest) = (Vec::new(), Vec::new());
    let mut words = options.iter();
    while let Some(word) = words.next() {
        let head = word.split_once('=').map_or(word.as_str(), |(head, _)| head);
        match BUILD_SCOPE.iter().find(|(flag, _)| *flag == head) {
            Some((_, takes_value)) => {
                scope.push(word.clone());
                if *takes_value
                    && !word.contains('=')
                    && let Some(value) = words.next()
                {
                    scope.push(value.clone());
                }
            }
            None => rest.push(word.clone()),
        }
    }
    (scope, rest)
}

/// `argv` split at its first `--`: what nextest reads, and the rest with the
/// `--`, which nextest hands to the test binaries.
fn split_tail(argv: &[String]) -> (&[String], &[String]) {
    argv.split_at(
        argv.iter()
            .position(|word| word == "--")
            .unwrap_or(argv.len()),
    )
}

/// A leading `env NAME=value …` of `argv`, and the command after it.
///
/// EVERY SUITE ROW STARTS WITH ONE (CLOUD-2904): `test:cargo` and
/// `test:traced` are `env INSTA_UPDATE=no … cargo nextest run …`, and an
/// archive matched only an argv that BEGAN `cargo nextest run`, so neither row
/// ever archived. Both ran their binaries in place in the shared target, keyed
/// on none of them, and a rebuild there during a lap deleted them under it
/// (lap 8: 34 traced cases "could not run … it-<hash>: No such file").
fn env_prefix(argv: &[String]) -> (&[String], &[String]) {
    if argv.first().map(String::as_str) != Some("env") {
        return (&[], argv);
    }
    let assignments = argv
        .iter()
        .skip(1)
        .take_while(|word| !word.starts_with('-') && word.contains('='))
        .count();
    argv.split_at(1 + assignments)
}

/// The `cargo nextest archive` building what `command`, a `cargo nextest run`,
/// would run, into `archive`; `None` for any other command.
pub(crate) fn archive_argv(command: &[String], archive: &Path) -> Option<Vec<String>> {
    let (env, command) = env_prefix(command);
    let (head, _) = split_tail(command);
    let options = head.get(3..)?;
    if head.get(..3)? != ["cargo", "nextest", "run"] {
        return None;
    }
    let mut argv: Vec<String> = env.to_vec();
    argv.extend(["cargo", "nextest", "archive", "--archive-file"].map(str::to_owned));
    argv.push(archive.to_string_lossy().into_owned());
    // THE MANIFEST THE RUN NAMES (CLOUD-2784): not build scope, so the run over
    // the archive keeps it too, but the archive's own `cargo metadata` needs
    // it, or a crate off the repository root exits 102.
    let mut words = options.iter();
    while let Some(word) = words.next() {
        if word == "--manifest-path" {
            argv.push(word.clone());
            argv.extend(words.next().cloned());
        } else if word.starts_with("--manifest-path=") {
            argv.push(word.clone());
        }
    }
    argv.extend(split_scope(options).0);
    Some(argv)
}

/// The journaled argv of `step`'s `command` and the checkout it runs in, where
/// its row journals a nextest run and no CI runner is asking; `None` otherwise,
/// or where the journal cannot be set up.
/// `step run <step> --select <filterset>` (plan step 1): only the selected
/// cases of a journaled nextest row, run through the row's own case journal,
/// so each one that passes is sealed into the store the lap's run of the
/// whole row holds it from. A hand-run `cargo nextest run -E …` is admitted
/// as development (`land-stage-direct.rego`) but keeps nothing, and the lap
/// ran those cases again.
///
/// NO STEP RECEIPT: the row did not run whole, so neither its receipt nor its
/// pass is written; only its cases' passes are kept.
///
/// # Errors
///
/// The run itself could not be started.
pub fn run_selected(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    step: &str,
    filterset: &str,
    command: &[String],
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let held = step_lock(cache, cache.cwd(), step);
    let Some((mut argv, root)) = journal_for(cache, cache.cwd(), step, command, None, err) else {
        writeln!(
            err,
            "step run: --select needs a journaled nextest row; `{step}` is not one"
        )?;
        return Ok(ExitCode::Usage);
    };
    select_argv(&mut argv, filterset);
    let settings = crate::config_model::ExecConfig {
        tee: true,
        ..crate::config_model::ExecConfig::DEFAULT
    };
    let mut report = Vec::new();
    let published = published_to(cache, step, None, None);
    let journaled = (argv.clone(), root.clone());
    let (ran, _) = run_miss_now(
        cache,
        run_suite,
        (step, &argv),
        (Some(&journaled), None, None),
        None,
        (&settings, &published, &mut report, held.as_ref()),
        err,
    );
    journaled.0.run.promoter.join();
    let _ = crate::mutate::resume::promote(cache, cache.stores(), &root);
    crate::mutate::resume::settle(cache, step, &root, err).map_or(ran, Ok)
}

/// `-E <filterset>` into a nextest argv ahead of any `--`, past which nextest
/// hands the words to the test binaries, where a filter would select nothing.
fn select_argv(argv: &mut Vec<String>, filterset: &str) {
    let at = argv
        .iter()
        .position(|word| word == "--")
        .unwrap_or(argv.len());
    argv.splice(at..at, [String::from("-E"), filterset.to_owned()]);
}

/// The journaled run of `step` over `command`, or `None` with a line on
/// `err` saying why: no row, `ci` (CLOUD-2850: CI confirms independently),
/// or a journal that cannot be set up.
pub(crate) fn journal_for(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    command: &[String],
    artifacts: Option<&Artifacts>,
    err: &mut dyn Write,
) -> Option<(crate::mutate::resume::Wrapped, crate::git::WorktreeRoot)> {
    // EVERY OUTCOME IS SAID ON THE STEP'S OWN CHANNEL (9 Dec, plan Phase A):
    // the lap's `test:cargo` ran unjournaled with no line saying why, and a
    // note on the raw process stderr reached no capture a lap shows.
    if under_ci(cache) {
        let _ = writeln!(err, "batten note journal unavailable for {step}: CI is set");
        return None;
    }
    let Some(row) = declared(cache, root, step) else {
        let _ = writeln!(
            err,
            "batten note journal unavailable for {step}: its row does not resolve here"
        );
        return None;
    };
    if row.journal != Some(crate::step_table::Journal::Nextest) {
        return None;
    }
    // THE TREE UNDER TEST, NEVER THE REPOSITORY'S ROOT (task #31): `journaled`
    // keys every case on `resource_ids(root)`, the index and dirty files at
    // `root`, and in a lap's linked worktree `repo_root` is the operator's
    // checkout. State still lands in the shared store: `state_checkout` maps a
    // lap tree to its owner.
    let tree = match crate::git::WorktreeRoot::at(root) {
        Ok(tree) => tree,
        Err(why) => {
            let _ = writeln!(err, "batten note journal unavailable for {step}: {why:#}");
            return None;
        }
    };
    // A JOURNAL THAT CANNOT BE SET UP SAYS WHY (9 Dec, plan Phase A): swallowed,
    // every lap's `test:cargo` ran all 12,772 cases with no census and sealed
    // nothing, while a hand run in the same tree journaled.
    match crate::mutate::resume::journaled(cache, &tree, step, command, artifacts, &row.whole_tree)
    {
        Ok(wrapped) => {
            let _ = writeln!(
                err,
                "batten note journal set for {step} (archive: {})",
                artifacts.is_some()
            );
            Some((wrapped, tree))
        }
        Err(why) => {
            let _ = writeln!(err, "batten note journal unavailable for {step}: {why:#}");
            None
        }
    }
}

/// What a miss spawns: `declared_run` over `archive` where the suite was
/// archived ([`archive_run_argv`]), else `declared_run` as it is.
fn running_argv(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    declared_run: &[String],
    archive: Option<&Path>,
    from: &Path,
) -> Vec<String> {
    archive.map_or_else(
        || declared_run.to_vec(),
        |archive| {
            archive_run_argv(
                declared_run,
                archive,
                extract_dir(files, env, from, archive).as_deref(),
            )
        },
    )
}

/// The journaled run over `archive` (CLOUD-2995): its build scope dropped and
/// `--archive-file` added ahead of any `--`, so it runs the archived binaries
/// and builds none.
pub(crate) fn archive_run_argv(
    journaled: &[String],
    archive: &Path,
    extract: Option<&Path>,
) -> Vec<String> {
    over_archive(journaled, (archive, extract), &[])
}

/// Shard `k` of `n` (CLOUD-2843): [`archive_run_argv`] with its `hash:k/n`
/// partition added ahead of any `--`.
fn shard_argv(
    journaled: &[String],
    (archive, extract): (&Path, Option<&Path>),
    k: u32,
    n: u32,
) -> Vec<String> {
    over_archive(
        journaled,
        (archive, extract),
        &[String::from("--partition"), format!("hash:{k}/{n}")],
    )
}

/// `journaled` over `archive`, with `extra` options ahead of any `--`.
fn over_archive(
    journaled: &[String],
    (archive, extract): (&Path, Option<&Path>),
    extra: &[String],
) -> Vec<String> {
    let (env, journaled) = env_prefix(journaled);
    let (head, tail) = split_tail(journaled);
    let (program, options) = head.split_at(head.len().min(3));
    let mut argv = env.to_vec();
    argv.extend(program.iter().cloned());
    argv.extend(split_scope(options).1);
    argv.extend([
        String::from("--archive-file"),
        archive.to_string_lossy().into_owned(),
    ]);
    // EXTRACTED INTO THE OWNER'S `target/`, NEVER A TEMP DIR (#1276, lap 22):
    // a case that loads the authority in process asks whether its own binary
    // is the tree's build (`engine::built_in_at`), and nextest's default
    // extraction under `$TMPDIR` is no tree's, so every such case was refused
    // the branch's dev pin. 34 cases of `test:cargo` failed that way.
    if let Some(extract) = extract {
        argv.extend([
            String::from("--extract-to"),
            extract.to_string_lossy().into_owned(),
            String::from("--extract-overwrite"),
        ]);
    }
    argv.extend(extra.iter().cloned());
    argv.extend(tail.iter().cloned());
    argv
}

/// Where the archive at `archive` is extracted: the owner's lap target, under
/// the archive's own directory name, so two suites never share one.
fn extract_dir(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    from: &Path,
    archive: &Path,
) -> Option<std::path::PathBuf> {
    let name = archive.parent()?.file_name()?;
    let root = crate::git::worktree_root(from).ok()?;
    // ONE EXTRACTION PER RUN (15 Dec): steps sharing one archive shared its
    // directory, so the run that ended first removed the binaries another was
    // still running, and `test:reference-coverage` and `test:skill-contract`
    // were killed (137) the lap the removal shipped.
    let extracts = crate::lap_tree::cache_root(env, &root).join("nextest-extract");
    // A KILLED RUN NEVER REACHES ITS OWN REMOVAL (16 Dec): the run's end removes
    // its copy, so a run stopped by a signal left `<pid>/` behind, nothing else
    // lists `nextest-extract`, and 9.7 GB of dead runs' copies held the lap
    // volume under its 2 GB floor. Each new extraction reaps the dead ones.
    for dead in dead_extractions(&listed_extractions(files, &extracts), process_alive) {
        drop(files.remove_dir_all(&dead));
    }
    let dir = extracts.join(name).join(std::process::id().to_string());
    files.create_dir_all_at(&dir).ok()?;
    Some(dir)
}

/// Every `<archive>/<pid>` directory under `extracts`.
fn listed_extractions(
    files: &dyn crate::fsio::files::Files,
    extracts: &Path,
) -> Vec<std::path::PathBuf> {
    files
        .read_dir_at(extracts)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|archive| {
            files
                .read_dir_at(archive.path())
                .into_iter()
                .flatten()
                .flatten()
        })
        .map(|run| run.path())
        .collect()
}

/// The extractions in `runs` whose owning pid `alive` says has exited. PURE: a
/// name that is not a pid is no run's, and is kept.
fn dead_extractions(
    runs: &[std::path::PathBuf],
    alive: impl Fn(u32) -> bool,
) -> Vec<std::path::PathBuf> {
    runs.iter()
        .filter(|run| {
            run.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.parse::<u32>().ok())
                .is_some_and(|pid| !alive(pid))
        })
        .cloned()
        .collect()
}

/// An archived suite: the archive, and each binary in it by file name with
/// its digest.
type Archived = (std::path::PathBuf, Artifacts);

/// Archive the suite `command`, a `cargo nextest run`, would run (CLOUD-2995),
/// into the test-run state, and digest each binary it packs. `Ok(None)` for
/// any other command; `Err` holds the step's answer without a run: the archive
/// build's own failure, or could-not-look where it cannot be archived or read.
/// [`archive_suite`], timed: a suite that built says `stage <step> built <s>`.
async fn archive_timed(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    step: &str,
    command: &[String],
    exec: (
        &crate::config_model::ExecConfig,
        &[(String, String)],
        &mut Vec<u8>,
    ),
    err: &mut dyn Write,
) -> Result<Option<Archived>, Result<ExitCode>> {
    let building = cache.clock().mark();
    let archived = archive_suite(cache, run_suite, cache.cwd(), command, exec, err).await?;
    if archived.is_some() {
        let _ = writeln!(
            err,
            "{}",
            stage_line(step, "built", Some(millis_of(building.elapsed())))
        );
    }
    Ok(archived)
}

async fn archive_suite(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    root: &Path,
    command: &[String],
    (settings, published, report): (
        &crate::config_model::ExecConfig,
        &[(String, String)],
        &mut Vec<u8>,
    ),
    err: &mut dyn Write,
) -> Result<Option<Archived>, Result<ExitCode>> {
    if archive_argv(command, Path::new("")).is_none() {
        return Ok(None);
    }
    let planned = crate::git::repo_root(root).ok().and_then(|root| {
        // ONE ARCHIVE PER COMMAND: two nextest steps a lap runs at once each
        // wrote `test-run/suite.tar.zst`, so each could read the other's
        // archive mid-write.
        // BESIDE `test-run`, NEVER UNDER IT: the journal prunes every
        // directory under `test-run` it does not own (`retire_legacy`), so an
        // archive there was deleted between its build and its run, and every
        // nextest row exited 3 with "the archive's binaries cannot be read".
        // ONE ARCHIVE PER BUILD, NOT PER ROW (CLOUD-2907): keyed by the build
        // the command asks for, so every row building the same suite shares one
        // archive where each kept its own ~400 MB copy. Its run's filters and
        // a row's own name (`BATTEN_ARCHIVE_ROW`) select nothing the build
        // produces.
        let dir = crate::state::repo_state_dir_in(
            &cache.env(),
            &crate::git::state_checkout(&cache.env(), &root),
        )
        .ok()?
        .join(crate::state::ARCHIVE_STORE)
        .join(crate::tools::digest(
            build_key(command).join("\0").as_bytes(),
        ));
        let archive = dir.join("suite.tar.zst");
        // BUILT ASIDE, RENAMED IN: a row reading the archive keeps its open
        // file while another row of the same build replaces it, which is what
        // the per-row directories were keeping apart.
        let writing = dir.join(format!("suite.{}.tar.zst", std::process::id()));
        let archiving = archive_argv(command, &writing)?;
        cache.files().create_dir_all_at(&dir).ok()?;
        Some((root, (archive, writing), archiving))
    });
    let Some((root, (archive, writing), archiving)) = planned else {
        let _ = writeln!(err, "step run: the suite cannot be archived; not recording");
        return Err(Ok(ExitCode::Internal));
    };
    // THE WORKTREE'S OWN ROOT, NEVER THE REPOSITORY'S (task #31, 8 Dec): in a
    // linked worktree `repo_root` is the common dir's parent, the operator's
    // checkout, so the lap's `cargo nextest list` built and read that tree's
    // uncommitted edit and two nextest rows went red over it.
    let tree = crate::git::worktree_root(cache.cwd()).unwrap_or(root);
    // THE SUITE TOOL AT ITS TWO PROCESS BOUNDARIES, NEVER THE WHOLE STEP
    // (CLOUD-2904 AU24): an installed fake builds the archive and names its
    // binaries where nextest would; the plan above, the rename and every
    // refusal below run for it as they do for nextest.
    let lap_fake = run_suite.lap_fake();
    let built = match lap_fake {
        Some(suite) => match suite.build_archive(&tree, command, &writing) {
            Ok(()) => Ok(ExitCode::Success),
            Err(why) => {
                let _ = writeln!(err, "step run: the suite cannot be archived ({why})");
                Ok(ExitCode::Internal)
            }
        },
        None => {
            run_published(
                cache,
                cache.cwd(),
                (&archiving, None),
                settings,
                (published, None),
                report,
            )
            .await
        }
    };
    if !matches!(built, Ok(ExitCode::Success)) {
        drop(cache.files().remove_file_at(&writing));
        return Err(built);
    }
    if let Err(why) = cache.files().rename(&writing, &archive) {
        let _ = writeln!(err, "step run: the archive cannot be put in place ({why})");
        return Err(Ok(ExitCode::Internal));
    }
    let listed = match lap_fake {
        Some(suite) => suite.binaries(&tree, command),
        None => archived_binaries(cache, &tree, command, published),
    };
    let artifacts = match listed {
        Ok(artifacts) => artifacts,
        Err(why) => {
            let _ = writeln!(
                err,
                "step run: the archive's binaries cannot be read ({why}); not recording"
            );
            return Err(Ok(ExitCode::Internal));
        }
    };
    Ok(Some((archive, artifacts)))
}

/// The part of a nextest `command` that decides what its archive holds: the
/// flags that select packages, targets, features, profile and triple, and the
/// compiler's own environment. Everything else (filters, case names, thread
/// counts, a row's `BATTEN_ARCHIVE_ROW=`, the suite's own variables) selects or
/// runs cases and builds nothing, so rows differing only there share one build.
fn build_key(command: &[String]) -> Vec<String> {
    const VALUED: &[&str] = &[
        "-p",
        "--package",
        "--test",
        "--bin",
        "--example",
        "--bench",
        "--features",
        "-F",
        "--profile",
        "--cargo-profile",
        "--target",
        "--exclude",
        "--manifest-path",
    ];
    const BARE: &[&str] = &[
        "--workspace",
        "--all",
        "--lib",
        "--bins",
        "--tests",
        "--examples",
        "--benches",
        "--all-targets",
        "--all-features",
        "--no-default-features",
        "--release",
    ];
    let builds_env = |word: &str| {
        word.split_once('=').is_some_and(|(name, _)| {
            name == "RUSTFLAGS" || name.starts_with("CARGO_") || name.starts_with("RUSTC")
        })
    };
    let mut key = Vec::new();
    let mut words = command.iter().take_while(|word| *word != "--");
    while let Some(word) = words.next() {
        let flag = word.split_once('=').map_or(word.as_str(), |(flag, _)| flag);
        if VALUED.contains(&flag) {
            key.push(word.clone());
            if !word.contains('=') {
                key.extend(words.next().cloned());
            }
        } else if BARE.contains(&word.as_str()) || builds_env(word) {
            key.push(word.clone());
        }
    }
    key
}

/// Each test binary `command` builds, by file name, with its
/// [`artifact_digest`](crate::artifact::artifact_digest): read from the `binary-path` files nextest's
/// `binaries-only` list names, the same files the archive just packed.
///
/// UNDER THE ARCHIVE'S OWN ENVIRONMENT (`published`): a list run under
/// another one rebuilt the suite with other settings, and inside a lap that
/// rebuild failed, so every nextest row exited 3 with nothing named. Its
/// stderr is passed through, and the error says which part failed.
fn archived_binaries(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    command: &[String],
    published: &[(String, String)],
) -> Result<Artifacts, String> {
    let (_, command) = env_prefix(command);
    let (head, _) = split_tail(command);
    let mut list: Vec<String> = [
        "cargo",
        "nextest",
        "list",
        "--list-type",
        "binaries-only",
        "--message-format",
        "json",
    ]
    .map(str::to_owned)
    .to_vec();
    list.extend(split_scope(head.get(3..).ok_or("no nextest scope")?).0);
    let env: Vec<(String, Option<String>)> = published
        .iter()
        .map(|(name, value)| (name.clone(), Some(value.clone())))
        .collect();
    let (code, said) =
        crate::exec::piped_argv(cache, root, &list, "", crate::exec::Diagnostics::Pass, &env)
            .ok_or("`cargo nextest list` did not start")?;
    if code != 0 {
        return Err(format!("`cargo nextest list` exited {code}"));
    }
    binary_digests(cache.files(), &said)
        .ok_or_else(|| String::from("a listed binary cannot be read"))
}

/// [`archived_binaries`] over a `binaries-only` document already in hand.
fn binary_digests(files: &dyn crate::fsio::files::Files, document: &str) -> Option<Artifacts> {
    let parsed: batten_facts::json::Value = batten_facts::json::from_str(document).ok()?;
    let mut artifacts = Artifacts::new();
    for binary in parsed.get("rust-binaries")?.as_object()?.values() {
        let path = Path::new(binary.get("binary-path")?.as_str()?);
        let name = path.file_name()?.to_str()?.to_owned();
        artifacts.insert(name, crate::artifact::artifact_digest(files, path).ok()?);
    }
    Some(artifacts)
}

/// Every case `nextest list --message-format json` says the run selects: each
/// suite's cases whose filter match is `matches`. `None` where it will not
/// parse.
fn listed_cases(json: &str) -> Option<std::collections::BTreeSet<SuiteCase>> {
    let doc: batten_facts::json::Value = batten_facts::json::from_str(json).ok()?;
    let mut listed = std::collections::BTreeSet::new();
    for (binary, suite) in doc.get("rust-suites")?.as_object()? {
        for (name, case) in suite.get("testcases")?.as_object()? {
            if case["filter-match"]["status"] == "matches" {
                listed.insert((name.clone(), binary.clone()));
            }
        }
    }
    Some(listed)
}

/// Every case a `JUnit` report shows passed: no `failure`, `error` or
/// `skipped` beneath it. `None` where it will not parse.
fn passed_cases(xml: &str) -> Option<std::collections::BTreeSet<SuiteCase>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    Some(
        doc.descendants()
            .filter(|node| node.has_tag_name("testcase"))
            .filter(|case| {
                !case
                    .children()
                    .any(|child| matches!(child.tag_name().name(), "failure" | "error" | "skipped"))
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

/// Whether a sharded pass may stand for the whole suite (CLOUD-2843): the
/// shards' cases together are exactly `listed`, and none ran nothing
/// (CLOUD-1392's guard). Why not, otherwise.
fn shard_coverage(
    listed: &std::collections::BTreeSet<SuiteCase>,
    shards: &[std::collections::BTreeSet<SuiteCase>],
) -> Result<(), String> {
    if listed.is_empty() {
        return Err(String::from("the archive lists no case"));
    }
    if let Some(at) = shards.iter().position(std::collections::BTreeSet::is_empty) {
        return Err(format!("shard {}/{} ran no case", at + 1, shards.len()));
    }
    let union: std::collections::BTreeSet<&SuiteCase> = shards.iter().flatten().collect();
    let covered = listed.iter().filter(|case| union.contains(case)).count();
    let unlisted = union.iter().filter(|case| !listed.contains(**case)).count();
    if covered == listed.len() && unlisted == 0 {
        Ok(())
    } else {
        Err(format!(
            "the shards ran {covered} of {} listed case(s) and {unlisted} unlisted",
            listed.len()
        ))
    }
}

/// What a miss's command run is handed: the exec settings, the variables
/// published to it, the report it writes, and the step lock its body inherits.
type MissIo<'run> = (
    &'run crate::config_model::ExecConfig,
    &'run [(String, String)],
    &'run mut Vec<u8>,
    Option<&'run batten_ambient::lock_wait::Held>,
);

/// How a miss runs: the journaled argv and its checkout, the suite's archive,
/// and the shard count.
/// What a miss leaves behind, settled once its command exits.
fn after_miss(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    archive: Option<&Path>,
    journaled: Option<&(crate::mutate::resume::Wrapped, crate::git::WorktreeRoot)>,
) {
    // THE EXTRACTION ENDS WITH ITS RUN (15 Dec): every run re-extracts with
    // `--extract-overwrite`, so a kept copy is never read again, and fourteen
    // suites' 2.7 GB copies left the lap volume under its 2 GB floor.
    if let Some(dir) =
        archive.and_then(|archive| extract_dir(cache.files(), &cache.env(), root, archive))
    {
        drop(cache.files().remove_dir_all(&dir));
    }
    // THE RUN'S DEPENDENCY PASSES OUTLIVE IT only over a tree that stood for
    // the whole of it; an economy either way, so its failure is swallowed.
    if let Some((wrapped, root)) = journaled {
        wrapped.run.promoter.join();
        let _ = crate::mutate::resume::promote(cache, stores, root);
    }
}

type MissPlan<'run> = (
    Option<&'run (crate::mutate::resume::Wrapped, crate::git::WorktreeRoot)>,
    Option<&'run Path>,
    Option<u32>,
);

/// [`watch_progress`] as a task of the run's own runtime, where `root` names a
/// journaled run (CLOUD-2970 part 11): a line every
/// [`crate::mutate::schema::PROGRESS_EVERY`] cases, said to stderr. A task
/// beside the run's child, never a thread (CLOUD-2692), ended with the run.
/// Built fresh for each run, as a sharded step runs one per shard.
fn progress_beside(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    root: Option<&Path>,
) -> Option<crate::exec::Beside> {
    #[cfg(target_os = "linux")]
    {
        let state =
            root.and_then(|root| crate::mutate::resume::run_state(&cache.env(), root, step))?;
        let step = step.to_owned();
        let said = cache.stderr();
        // The task outlives this call, so it holds the run by its own clone.
        let run = cache.clone();
        Some(Box::new(move || {
            Box::pin(async move {
                watch_progress(
                    run.files(),
                    (&step, crate::mutate::schema::PROGRESS_EVERY),
                    &state,
                    &|line: &str| {
                        let _ = writeln!(said.clone(), "{line}");
                    },
                    std::future::pending::<()>(),
                )
                .await;
            })
        }))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (cache, step, root);
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn progress_due(
    (step, every): (&str, usize),
    printed: &mut usize,
    counts: (usize, usize),
) -> Option<String> {
    let done = (counts.0 + counts.1) / every.max(1);
    (done > *printed).then(|| {
        *printed = done;
        crate::mutate::resume::progress_line(step, counts)
    })
}

/// Say [`crate::mutate::resume::progress_line`] each time another `every`
/// cases of the journaled run whose state is `state` have finished, until
/// `ended` is written.
///
/// WOKEN BY THE FINISHES THEMSELVES, never a clock (CLOUD-1177): an inotify
/// watch on the journal's two directories, and the stop's eventfd.
#[cfg(target_os = "linux")]
async fn watch_progress(
    files: &dyn crate::fsio::files::Files,
    (step, every): (&str, usize),
    state: &Path,
    say: &dyn Fn(&str),
    until: impl std::future::Future<Output = ()>,
) {
    use rustix::fs::inotify;
    let Some(dirs) = crate::mutate::resume::progress_dirs_in(files, state) else {
        return;
    };
    let Ok(watch) = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)
    else {
        return;
    };
    if dirs
        .iter()
        .any(|dir| inotify::add_watch(&watch, dir, inotify::WatchFlags::CREATE).is_err())
    {
        return;
    }
    let Ok(watch) = compio::runtime::fd::PollFd::new(watch) else {
        return;
    };
    let mut until = std::pin::pin!(until);
    let mut events = [0_u8; 4096];
    let mut printed = 0;
    loop {
        let counts = crate::mutate::resume::progress_in(files, state);
        if let Some(line) = progress_due((step, every), &mut printed, counts) {
            say(&line);
        }
        // THE RUN'S END OR A NEW FINISH, whichever comes first: `until`
        // resolving ends the watch, the journal gaining an entry re-reads it.
        let mut ready = std::pin::pin!(watch.read_ready());
        let woke = std::future::poll_fn(|cx| {
            if until.as_mut().poll(cx).is_ready() {
                return std::task::Poll::Ready(None);
            }
            ready.as_mut().poll(cx).map(Some)
        })
        .await;
        match woke {
            None | Some(Err(_)) => return,
            Some(Ok(())) => {
                if rustix::io::read(&watch, &mut events).is_err() {
                    return;
                }
            }
        }
    }
}

/// A miss's command run: sharded where `shards` asks for more than one and the
/// command is a journaled nextest run ([`run_sharded`]), else once as
/// `running`, under the tracer where one answers; with the trace files to lint.
async fn run_miss(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    (step, running): (&str, &[String]),
    plan: MissPlan<'_>,
    traced: Option<&(String, std::path::PathBuf)>,
    io: MissIo<'_>,
    err: &mut dyn Write,
) -> (Result<ExitCode>, Vec<std::path::PathBuf>) {
    // A LINE EVERY `PROGRESS_EVERY` CASES, NOT AT THE END ALONE (CLOUD-2970
    // part 11): a journaled step was silent for its whole run.
    let root = plan.0.map(|(_, root)| root.path());
    run_unwatched((cache, run_suite), running, plan, traced, io, err, &|| {
        progress_beside(cache, step, root)
    })
    .await
}

/// [`run_miss`] from a frame not yet async: the one blocking edge, which
/// leaves once `run_step_once` is awaited by the node (CLOUD-3135).
fn run_miss_now(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    command: (&str, &[String]),
    plan: MissPlan<'_>,
    traced: Option<&(String, std::path::PathBuf)>,
    io: MissIo<'_>,
    err: &mut dyn Write,
) -> (Result<ExitCode>, Vec<std::path::PathBuf>) {
    match batten_ambient::runtime::shared() {
        Ok(runtime) => runtime.block_on(run_miss(cache, run_suite, command, plan, traced, io, err)),
        Err(why) => (
            Err(anyhow::Error::new(why).context("step run: build the runtime")),
            Vec::new(),
        ),
    }
}

/// Whether `chunk` holds a nextest pass line, plain or coloured.
fn names_a_pass(chunk: &[u8]) -> bool {
    chunk.windows(5).any(|window| window == b" PASS")
}

/// A step run's reader of its children's output ([`crate::exec::OnWrite`]):
/// wake the receipt drainer on a chunk holding a nextest pass line, and where
/// the run is journaled leave each pass pending under ITS state and wake ITS
/// promoter (CLOUD-2904, AU24). One push runs at a time and a wake during it is
/// drained by its next pass, so a burst costs no extra push.
fn step_output_hook(
    cache: &crate::run_cache::ParseCache,
    run: Option<&crate::mutate::resume::JournaledRun>,
) -> crate::exec::OnWrite {
    let cache = cache.clone();
    let promoter = run.map(|run| std::sync::Arc::clone(&run.promoter));
    std::sync::Arc::new(move |chunk: &[u8]| {
        // NO TRAILING SPACE IN THE MATCH (F6): nextest colours its status, so the
        // word ends in an escape (`PASS\x1b[0m [`) and ` PASS ` never matched: no
        // pass ever woke the drainer or the promoter.
        // EVERY CHUNK IS READ for a bare case's pass (CLOUD-2904, promise 2): a
        // pass line split across two chunks ends in one that names no pass.
        let left = promoter
            .as_ref()
            .map_or(0, |promoter| promoter.pending_from_output(chunk));
        if left > 0 || names_a_pass(chunk) {
            // THE PASS IS PROMOTED HERE, in the step's process (F6): a case's
            // wrapper reading the tree to check it stood was a read of the step's.
            if let Some(promoter) = &promoter {
                promoter.wake();
            }
            crate::land::receipts::wake(&cache);
        }
    })
}

#[cfg(test)]
mod pass_line_tests {
    use super::names_a_pass;

    /// Fails by: a match that needs the space after `PASS`, which nextest's
    /// coloured status never has, so no pass woke the drainer (F6, 7 Dec).
    #[test]
    fn a_pass_line_is_seen_plain_and_coloured() {
        assert!(names_a_pass(b"        PASS [   0.119s] (1/300) units u0\n"));
        assert!(names_a_pass(
            b"\x1b[32;1m        PASS\x1b[0m [   0.119s] (1/300) units u0\n"
        ));
        assert!(!names_a_pass(
            b"        FAIL [   0.119s] (1/300) units u0\n"
        ));
        assert!(!names_a_pass(b"    Starting 300 tests across 1 binary\n"));
    }
}

/// [`run_miss`] without its progress watcher.
async fn run_unwatched(
    (cache, run_suite): (
        &crate::run_cache::ParseCache,
        &crate::mutate::schema::RunSuite,
    ),
    running: &[String],
    (journaled, archive, shards): MissPlan<'_>,
    traced: Option<&(String, std::path::PathBuf)>,
    (settings, published, report, held): MissIo<'_>,
    err: &mut dyn Write,
    progress: &dyn Fn() -> Option<crate::exec::Beside>,
) -> (Result<ExitCode>, Vec<std::path::PathBuf>) {
    // THE BODY HOLDS THE LOCK TOO (CLOUD-2955): its descriptor is inherited by
    // the command, so a run whose `step run` was killed still holds it while
    // any of its processes lives, and no second body starts beside it.
    let _inherited = held.map(|held| Inherited::open(held.file()));
    // THIS RUN'S CHILDREN FEED THIS RUN'S READER (CLOUD-2904, AU24): the pass
    // lines leave pending under this run's own state and wake its promoter and
    // the drainer, never a reader set once for the whole process.
    let hook = step_output_hook(cache, journaled.map(|(wrapped, _)| &wrapped.run));
    let published = (published, Some(&hook));
    // A JOURNALED RUN THROUGH AN INSTALLED SUITE (CLOUD-3135): the fake runs
    // the lap from what `wrap` decided, held, expected and wrapped, with each
    // wrapped case kept by the real journal.
    if let (Some(suite), Some((wrapped, root))) = (run_suite.lap_fake(), journaled) {
        let ran = suite
            .run_journaled(root.path(), &wrapped.run)
            .map(|passed| {
                if passed {
                    ExitCode::Success
                } else {
                    ExitCode::Violation
                }
            });
        return (ran, Vec::new());
    }
    let sharded = shards
        .filter(|count| *count > 1)
        .zip(journaled)
        .zip(archive);
    if let Some(((count, (argv, root)), archive)) = sharded {
        return run_sharded(
            cache,
            root.path(),
            (argv, archive),
            (count, progress),
            traced,
            (settings, published, report),
            err,
        )
        .await;
    }
    let spawned: Vec<String> = match (traced, running.split_first()) {
        (Some((strace, file)), Some((program, rest))) => {
            // THE TRACER IS HANDED WHAT THE LADDER RESOLVES (CLOUD-2974), never
            // the bare name: `strace` searches PATH itself, so a pinned tool a
            // run outside the task runner reaches only through the pin read
            // `Cannot find executable 'hk'` and failed the step.
            let (resolved, mut operands) = resolved_for_trace(cache, cache.cwd(), program);
            operands.extend(rest.iter().cloned());
            crate::mutate::trace::adopt_tracer();
            std::iter::once(strace.clone())
                .chain(crate::mutate::trace::trace_args(file, &resolved, &operands))
                .collect()
        }
        _ => running.to_vec(),
    };
    (
        run_published(
            cache,
            cache.cwd(),
            (&spawned, progress()),
            settings,
            published,
            report,
        )
        .await,
        traced.map(|(_, file)| file.clone()).into_iter().collect(),
    )
}

/// `program` as the spawn ladder would launch it, from the repository root,
/// so the tracer runs what the untraced spawn would.
fn resolved_for_trace(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    program: &str,
) -> (String, Vec<String>) {
    let root = crate::git::repo_root(root).ok();
    crate::exec::resolved_argv(cache, root.as_deref().map(Path::new), program)
}

/// One command of a miss, run at the repository root with the watcher's
/// variables published (CLOUD-2925), as an unsharded run always was. Awaited
/// on the caller's runtime (CLOUD-3135): the blocking edge moves up a frame at
/// a time until the in-process node awaits the whole step.
async fn run_published(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    (argv, beside): (&[String], Option<crate::exec::Beside>),
    settings: &crate::config_model::ExecConfig,
    published: crate::exec::Published<'_>,
    report: &mut Vec<u8>,
) -> Result<ExitCode> {
    let root = crate::git::repo_root(root)?;
    crate::exec::run_owned_on(cache, &root, (argv, beside), settings, published, report).await
}

/// A sharded miss (CLOUD-2843): over the suite's archive, built once ahead of
/// the check ([`archive_suite`], CLOUD-2995), its case list read,
/// then each `hash:k/n` partition of the journaled command run over the
/// archive in turn, each traced to its own file where a tracer answers, and
/// each shard's passes read off its `JUnit` report. Cases keep their per-case
/// journal markers, so the shards' passes compose. The verdict is the first
/// failing step's code, else could-not-look where the shards do not cover the
/// list ([`shard_coverage`]); the trace files are the caller's to lint.
async fn run_sharded(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    (journaled, archive): (&[String], &Path),
    (shards, progress): (u32, &dyn Fn() -> Option<crate::exec::Beside>),
    traced: Option<&(String, std::path::PathBuf)>,
    (settings, published, report): (
        &crate::config_model::ExecConfig,
        crate::exec::Published<'_>,
        &mut Vec<u8>,
    ),
    err: &mut dyn Write,
) -> (Result<ExitCode>, Vec<std::path::PathBuf>) {
    let mut shard_traces = Vec::new();
    let list: Vec<String> = [
        "cargo",
        "nextest",
        "list",
        "--archive-file",
        &archive.to_string_lossy(),
        "--message-format",
        "json",
    ]
    .map(str::to_owned)
    .to_vec();
    let Some(listed) =
        crate::exec::piped_argv_on(cache, root, &list, "", crate::exec::Diagnostics::Drop, &[])
            .await
            .filter(|(code, _)| *code == 0)
            .and_then(|(_, said)| listed_cases(&said))
    else {
        let _ = writeln!(
            err,
            "step run: the archive's case list cannot be read; not recording"
        );
        return (Ok(ExitCode::Internal), shard_traces);
    };
    let mut ran = Vec::new();
    for k in 1..=shards {
        let argv = shard_argv(
            journaled,
            (
                archive,
                extract_dir(cache.files(), &cache.env(), root, archive).as_deref(),
            ),
            k,
            shards,
        );
        let spawned: Vec<String> = match (traced, argv.split_first()) {
            (Some((strace, file)), Some((program, rest))) => {
                let file = file.with_extension(format!("shard{k}"));
                crate::mutate::trace::adopt_tracer();
                let spawned = std::iter::once(strace.clone())
                    .chain(crate::mutate::trace::trace_args(&file, program, rest))
                    .collect();
                shard_traces.push(file);
                spawned
            }
            _ => argv,
        };
        // A STALE REPORT IS NO SHARD'S: cleared before each, so a shard that
        // wrote none reads as having run nothing.
        crate::mutate::resume::clear_report(cache, root);
        let outcome = run_published(
            cache,
            root,
            (&spawned, progress()),
            settings,
            published,
            report,
        )
        .await;
        if !matches!(outcome, Ok(ExitCode::Success)) {
            return (outcome, shard_traces);
        }
        let passed = crate::mutate::resume::report_path(cache, root)
            .and_then(|path| cache.files().source_text_at(path).ok())
            .and_then(|xml| passed_cases(&xml))
            .unwrap_or_default();
        let _ = writeln!(
            err,
            "step run: shard {k}/{shards} passed {} case(s)",
            passed.len()
        );
        ran.push(passed);
    }
    match shard_coverage(&listed, &ran) {
        Ok(()) => (Ok(ExitCode::Success), shard_traces),
        Err(why) => {
            let _ = writeln!(err, "step run: {why}; not recording");
            (Ok(ExitCode::Internal), shard_traces)
        }
    }
}

/// The keyed family a step's last pass is filed under (CLOUD-2788): per step
/// id, the tree id of `HEAD` it passed at.
///
/// A PASS, NOT A RECEIPT KEY. `step cover` asks whether a row passed at this
/// tree, and a receipt key cannot answer that: it depends on the `--arg`s the
/// caller passed, which a later verb does not have, and a schedule-only row
/// takes no receipt at all.
pub const PASSES: &str = "step-passes";

/// The PASSES slot family for `tree`: `step-passes#<tree>`, so each tree a
/// step passed at has its own slot and a revisited tree rewrites nothing.
fn passes_family(tree: &str) -> String {
    format!("{PASSES}#{tree}")
}

/// File that `step` passed at `HEAD`'s tree. Best-effort: a store that will not
/// take it costs `step cover` a refusal later, never this step its verdict.
/// Whether `path` is taken back out of the row's `inputs` by its `exclude`.
fn excluded(row: &Step, path: &str) -> bool {
    row.exclude
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|spec| crate::git::pathspec_matches(spec, path))
}

/// The tracked paths a `${FILES}` row runs over with no paths given: the index
/// entries its `inputs` select, minus `exclude`, sorted and once each. `None`
/// when the index cannot be read.
///
/// REGULAR FILES ONLY (CLOUD-2974): a symlink's index bytes are a path and a
/// gitlink's are a commit, so neither is content a linter or formatter reads;
/// handed one, prettier refuses the link outright.
fn files_of(cache: &crate::run_cache::ParseCache, root: &Path, row: &Step) -> Option<Vec<String>> {
    let facts = crate::git::index_facts(&cache.env(), root, row.inputs()).ok()?;
    let paths: std::collections::BTreeSet<String> = facts
        .values()
        .flat_map(|fact| fact.entries.iter())
        .filter(|entry| entry.mode == "100644" || entry.mode == "100755")
        .map(|entry| entry.path.clone())
        .filter(|path| !excluded(row, path))
        .collect();
    Some(paths.into_iter().collect())
}

/// [`files_of`], narrowed to the paths that differ between the commits
/// `from` and `to` (CLOUD-2974): what a git hook's commit changes. `None` when
/// either side cannot be read, which widens to every selected file and never
/// skips one.
fn changed_files(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Step,
    from: &str,
    to: &str,
) -> Option<Vec<String>> {
    let changed = crate::git::paths_changed_in(&cache.env(), root, from, to, row.inputs()).ok()?;
    let mut files = files_of(cache, root, row)?;
    files.retain(|path| changed.contains(path));
    Some(files)
}

/// A graph node's pointer when a `${FILES}` row had no file to run over.
const NO_FILES: &str = "no-files";

/// The `run[0]` that launches the release pin's cached binary (CLOUD-2983).
pub const BATTEN_PIN: &str = "batten-pin";

/// `text` with each `${NAME}` replaced from `var`, and each `${NAME:-default}`
/// from `var` where set and non-empty, else from `default` — itself expanded,
/// so `${A:-${B}}` falls back to another variable and a row needs no shell to
/// supply one. Braces match by depth.
fn expand_text(text: &str, var: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    let mut expanded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("${") {
        expanded.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let mut depth = 1usize;
        let close = after.char_indices().find_map(|(at, ch)| {
            match ch {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(at)
        });
        let Some(close) = close else {
            expanded.push_str(&rest[open..]);
            return Ok(expanded);
        };
        let (name, default) = match after[..close].split_once(":-") {
            Some((name, default)) => (name, Some(default)),
            None => (&after[..close], None),
        };
        let value = match (
            var(name).filter(|v| default.is_none() || !v.is_empty()),
            default,
        ) {
            (Some(value), _) => value,
            (None, Some(default)) => expand_text(default, var)?,
            (None, None) => {
                return Err(crate::error::UsageError::raise(format!(
                    "step run: `${{{name}}}` in the row's `run` is unset — set it, an \
                     unset variable is never an empty string"
                )));
            }
        };
        expanded.push_str(&value);
        rest = &after[close + 1..];
    }
    expanded.push_str(rest);
    Ok(expanded)
}

/// The one `run` element that splices the file list in (CLOUD-2974).
pub const FILES: &str = "${FILES}";

/// A row's `run`, expanded (CLOUD-2974): an element exactly [`FILES`] becomes
/// one element per path, every other `${NAME}` is replaced from `var` as a
/// substring, an argv\[0\] of `batten` is this engine, and an argv\[0\] of
/// [`BATTEN_PIN`] is the release pin's CACHED binary (CLOUD-2983).
///
/// # Errors
///
/// A [`crate::error::UsageError`] naming the first unset variable: an unset
/// name is a refusal, never an empty string. A [`BATTEN_PIN`] with no release
/// pin, or no binary at its cache path, refuses naming `batten engine path`:
/// a judged step never fetches.
pub fn expand_run(
    run: &[String],
    files: &[String],
    var: &dyn Fn(&str) -> Option<String>,
    engine: &dyn Fn() -> Option<String>,
    pinned: &dyn Fn() -> Option<(String, PathBuf)>,
) -> Result<Vec<String>> {
    let mut argv = Vec::with_capacity(run.len() + files.len());
    for (at, element) in run.iter().enumerate() {
        if element == FILES {
            argv.extend(files.iter().cloned());
            continue;
        }
        let mut expanded = expand_text(element, var)?;
        if at == 0
            && expanded == "batten"
            && let Some(engine) = engine()
        {
            expanded = engine;
        }
        if at == 0 && expanded == BATTEN_PIN {
            let cached = pinned().map(|(_, path)| path).filter(|path| path.is_file());
            let Some(path) = cached else {
                return Err(crate::error::UsageError::raise(format!(
                    "step run: `{BATTEN_PIN}` names the release pin's cached binary and none \
                     is cached — run `batten engine path` to fetch it"
                )));
            };
            expanded = path.to_string_lossy().into_owned();
        }
        argv.push(expanded);
    }
    Ok(argv)
}

/// What `step run <id> [-- …]` starts, decided from the row (CLOUD-2974).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Run this argv.
    Run(Vec<String>),
    /// A `${FILES}` row with no paths given and none selected: run nothing,
    /// record a pass, take no receipt.
    NoFiles,
}

/// Resolve `step run`'s command against the row's `run`.
///
/// A row without `run` runs what follows `--`, as before. A row with `run`
/// runs it; paths after `--` are accepted only where `run` spells [`FILES`].
///
/// # Errors
///
/// A [`crate::error::UsageError`] for a command after `--` on a row whose
/// `run` takes no files, an unset variable, an unreadable index, or no command
/// at all.
pub fn resolve_command(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    command: &[String],
) -> Result<Resolved> {
    let row = declared(cache, root, step);
    let Some((row, run)) = row.as_ref().and_then(|row| Some((row, row.run.as_ref()?))) else {
        if command.is_empty() {
            // A config that failed to load reads as "no row", so name the load
            // error rather than blaming the row (CLOUD-2974).
            if let Err(error) = crate::resolve::committed_here(cache, root) {
                return Err(crate::error::UsageError::raise(format!(
                    "step run {step}: the committed config did not load: {error:#}"
                )));
            }
            return Err(crate::error::UsageError::raise(format!(
                "step run {step}: no command after `--` and no `run` on the row"
            )));
        }
        return Ok(Resolved::Run(command.to_vec()));
    };
    let takes_files = run.iter().any(|element| element == FILES);
    if !command.is_empty() && !takes_files {
        return Err(crate::error::UsageError::raise(format!(
            "step run {step}: the row declares its own `run`, so nothing may follow `--` — \
             a command has one definition"
        )));
    }
    let files = if command.is_empty() && takes_files {
        let files = files_of(cache, root, row).ok_or_else(|| {
            crate::error::UsageError::raise(format!("step run {step}: the index could not be read"))
        })?;
        if files.is_empty() {
            return Ok(Resolved::NoFiles);
        }
        files
    } else {
        command.to_vec()
    };
    let var = |name: &str| env_var(cache, root, name);
    let engine = || {
        crate::own_image::named_image()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    };
    // A SOURCE PIN'S ENGINE IS THE STAMPED RUNNING ONE (8 Dec, G3): see
    // `engine::source_pinned`; a release pin still launches its cache.
    let pinned = || {
        crate::engine::pinned_path(&cache.env(), root, &Overrides::default())
            .ok()
            .flatten()
            .or_else(|| {
                crate::engine::source_pinned(cache, root).map(|path| (String::from("source"), path))
            })
    };
    expand_run(run, &files, &var, &engine, &pinned).map(Resolved::Run)
}

/// A `${FILES}` row whose set is empty: say so, record a pass, exit 0.
pub fn answer_no_files(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    step: &str,
    err: &mut dyn Write,
) -> ExitCode {
    let _ = writeln!(
        err,
        "no files — {step}: no tracked file matches its inputs; not running the step"
    );
    record_pass(cache, stores, cache.cwd(), step);
    ExitCode::Success
}

fn record_pass(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
    step: &str,
) {
    let (Ok(git_dir), Ok(Some(tree))) = (
        crate::git::store_git_dir(&cache.env(), root),
        crate::git::resolve_ref(&cache.env(), root, "HEAD^{tree}"),
    ) else {
        return;
    };
    // KEYED BY THE TREE TOO (CLOUD-2979 E10): one slot per checkout flipped
    // with every branch switch, so a zero-change lap of one branch rewrote what
    // the other's lap left. A tree already passed finds its equal value and
    // writes nothing.
    slot_write(
        cache,
        stores,
        &git_dir,
        &passes_family(&tree),
        step,
        &format!("{tree}\n"),
    );
}

/// A KNOWN FAILURE IS ANSWERED, NOT RE-RUN (CLOUD-2253): its code, the pointer
/// to its log, the cases and the command that confirms a fix, and a word to a
/// supervising lap, which stops at once. The code is the recorded run's.
fn answer_red(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    key: &str,
    failure: &Failure,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    say_failure(step, failure, err);
    let recorded = receipt_read(
        cache.memo::<crate::step::StepMemo>(),
        cache.stores(),
        cache.cwd(),
        step,
        key,
    )
    .and_then(|body| recorded_millis(&body));
    let _ = writeln!(err, "{}", stage_line(step, "red", recorded));
    red_to_supervisor(cache, cache.cwd(), step);
    crate::lap_counts::to_supervisor(cache, Some(step), crate::lap_counts::Field::Red, 1);
    // A REPLAYED RED FOLDS AS A FRESH ONE DOES (rule 5's one table): a code
    // outside 0/1/2/3 is `Violation`, its raw value said here and kept in the
    // receipt. Unfolded, a step answered its recorded 7 and run afresh its 2.
    if ExitCode::from_code(failure.code).is_none() {
        let _ = writeln!(err, "step run {step}: the command exited {}", failure.code);
        return Ok(ExitCode::Violation);
    }
    Err(crate::error::Passthrough::raise(failure.code))
}

/// What a traced pass's lint leaves the step to do.
#[derive(Debug, PartialEq, Eq)]
enum LintStop {
    /// A written or undeclared input: the step fails, unrecorded.
    Fail,
    /// A trace that cannot be read whole: no receipt, the verdict stands.
    Unrecorded,
    /// Nothing the lint can see: on to the record.
    Go,
}

/// The gravest answer over a run's traces, each removed once read.
///
/// EVERY TRACE IS LINTED, one per shard where the run was sharded, and the
/// gravest answer stands: one shard's undeclared read refuses the receipt.
/// Only a passed run's traces are linted. THE TRACE IS READ ONCE, THEN
/// REMOVED, pass or fail (lap 16): a whole test run traces to gigabytes, so one
/// kept per step filled the disk. The listing beside it is what a reader
/// needs, and it stays.
async fn lint_traces(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    trace_files: &[std::path::PathBuf],
    passed: bool,
    err: &mut dyn Write,
) -> (LintStop, Option<Accessed>) {
    let (stops, observed) = lint_all(cache, step, trace_files, passed, err).await;
    for file in trace_files {
        let _ = cache.files().remove_file_at(file);
    }
    let gravest = if stops.iter().any(|each| matches!(each, LintStop::Fail)) {
        LintStop::Fail
    } else if stops
        .iter()
        .any(|each| matches!(each, LintStop::Unrecorded))
    {
        LintStop::Unrecorded
    } else {
        LintStop::Go
    };
    (gravest, observed)
}

/// What a traced pass's lint ends the step with, saying why on `err`.
fn lint_stop(step: &str, linted: Linted, err: &mut dyn Write) -> LintStop {
    match linted {
        Linted::Wrote(count, listing) => {
            let _ = writeln!(
                err,
                "step run: {step} wrote {count} declared input(s); read {}",
                listing.display()
            );
            LintStop::Fail
        }
        Linted::Undeclared(count, listing) => {
            let _ = writeln!(
                err,
                "step run: {step} read {count} path(s) outside its inputs; read {}",
                listing.display()
            );
            LintStop::Fail
        }
        // The row no longer reads (the command moved the authority): the
        // record below recomputes the key and refuses on its own words.
        Linted::Declared | Linted::RowUnread => LintStop::Go,
        Linted::Unread => {
            // A trace that cannot be read whole proves nothing about the
            // declaration, so no receipt: the step's own verdict stands.
            let _ = writeln!(
                err,
                "step run: {step} — its trace could not be read whole; not recording"
            );
            LintStop::Unrecorded
        }
    }
}

/// What a failed run left for [`after_failure`].
struct Ran<'a> {
    /// The worktree a journaled run ran in, which holds its report.
    root: Option<&'a crate::git::WorktreeRoot>,
    /// The run's own answer.
    outcome: &'a Result<ExitCode>,
    /// How long it ran.
    elapsed: std::time::Duration,
    /// `exec`'s record of it, which names the stored streams.
    report: &'a [u8],
    /// The archived binaries its key carries ([`Artifacts`]), where it ran
    /// over an archive.
    artifacts: Option<&'a Artifacts>,
    /// Whether the answer it ran under had a key, so a failure can be filed.
    keyed: bool,
}

/// After a failed run: the flaky-suspect label and the failing cases with
/// the command that confirms a fix (a journaled run's), then the failure
/// receipt where the answer had a key and the code is a verdict (CLOUD-2253).
fn after_failure(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    args: &[String],
    command: &[String],
    run: &Ran<'_>,
    err: &mut dyn Write,
) {
    let flaky = run
        .root
        .and_then(|root| report_flaky(cache, step, root, err));
    let cases = run
        .root
        .and_then(|root| failed_cases_said(cache, root.path(), command));
    if let Some(cases) = &cases {
        let _ = writeln!(err, "step run: {step} {cases}");
    }
    let code = run
        .outcome
        .as_ref()
        .err()
        .and_then(|error| error.downcast_ref::<crate::error::Passthrough>())
        .map(|carried| carried.0)
        .filter(|code| recordable_failure(*code))
        .filter(|code| !engine_row(command) || *code == 2);
    if let (Some(code), true) = (code, run.keyed) {
        let failure = Failure {
            code,
            log: logged(run.report),
            cases,
        };
        let all_suspect =
            matches!(flaky, Some((suspects, failed)) if failed > 0 && suspects == failed);
        record_failure(
            cache,
            step,
            args,
            (command, run.artifacts),
            run.elapsed,
            (&failure, all_suspect),
            err,
        );
    }
}

/// THE FAILURE IS RECORDED LIKE A PASS, under the key the check filed, and
/// every refusal and store failure is swallowed the same way: the step's
/// verdict is its command's, and the receipt is an economy.
fn record_failure(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    args: &[String],
    (command, artifacts): (&[String], Option<&Artifacts>),
    elapsed: std::time::Duration,
    failed: (&Failure, bool),
    err: &mut dyn Write,
) {
    let mut recorded = Vec::new();
    let mut refused = Vec::new();
    let _ = record_as(
        (cache, args),
        (cache.cwd(), step),
        (Some(command), artifacts),
        Some(elapsed),
        Some(failed),
        &mut recorded,
        &mut refused,
    );
    let _ = err.write_all(&recorded);
    let _ = err.write_all(&refused);
}

/// The keyed family a step answered from a failure receipt is filed under,
/// keyed by the supervising task's pid (CLOUD-2253): the lap's gate arm reads
/// it and cancels the gate at once, so a known-red tree costs seconds.
pub const RED: &str = "step-red";

/// File that `step` was answered red under the task exported in [`TASK_PID`].
/// Best-effort, like every supervisor write: no supervisor is a no-op.
fn red_to_supervisor(cache: &crate::run_cache::ParseCache, root: &Path, step: &str) {
    let Some(pid) = cache.env().var(TASK_PID).filter(|pid| !pid.is_empty()) else {
        return;
    };
    let Ok(git_dir) = crate::git::store_git_dir(&cache.env(), root) else {
        return;
    };
    let _ = crate::record::keyed_write(
        &crate::fsio::disk::Disk,
        &git_dir,
        RED,
        pid.trim(),
        &format!("{step}\n"),
    );
}

/// The step a receipt-answered failure filed under task `pid`, if any.
pub(crate) fn red_under(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    pid: u32,
) -> Option<String> {
    crate::record::keyed_read(files, git_dir, RED, &pid.to_string())
        .map(|step| step.trim().to_owned())
        .filter(|step| !step.is_empty())
}

/// Clear what [`red_under`] reads, before a gate starts under `pid`.
pub(crate) fn clear_red(files: &dyn crate::fsio::files::Files, git_dir: &Path, pid: u32) {
    let _ = crate::record::keyed_remove(files, git_dir, RED, &pid.to_string());
}

/// A failure's pointer lines: the code and the stored log's handles, then the
/// cases and the focused command. Pointers only, never the log (rule 4).
pub(crate) fn say_failure(step: &str, failure: &Failure, err: &mut dyn Write) {
    let _ = match &failure.log {
        Some(log) => writeln!(
            err,
            "step run: {step} failed with exit {}; read {log}",
            failure.code
        ),
        None => writeln!(err, "step run: {step} failed with exit {}", failure.code),
    };
    if let Some(cases) = &failure.cases {
        let _ = writeln!(err, "step run: {step} {cases}");
    }
}

/// The capture handles `exec`'s record names, space-separated: the
/// `exec: <stream> <n> byte(s) <handle>` lines' last fields.
fn logged(report: &[u8]) -> Option<String> {
    let handles: Vec<&str> = std::str::from_utf8(report)
        .ok()?
        .lines()
        .filter(|line| line.starts_with("exec: ") && line.contains(" byte(s) "))
        .filter_map(|line| line.split_whitespace().last())
        .collect();
    (!handles.is_empty()).then(|| handles.join(" "))
}

/// A journaled run's failing cases and the command that confirms a fix: the
/// step's own argv before any `--`, filtered to exactly those cases.
fn failed_cases_said(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    command: &[String],
) -> Option<String> {
    cases_said(&crate::mutate::resume::failed(cache, root)?, command)
}

/// [`failed_cases_said`] over the `failed` cases, each `(name, binary)`.
pub(crate) fn cases_said(failed: &[(String, String)], command: &[String]) -> Option<String> {
    if failed.is_empty() {
        return None;
    }
    let names: Vec<String> = failed
        .iter()
        .map(|(name, binary)| format!("{binary} {name}"))
        .collect();
    let filter = failed
        .iter()
        .map(|(name, binary)| format!("(binary_id({binary}) & test(={name}))"))
        .collect::<Vec<_>>()
        .join(" | ");
    let program: Vec<String> = command
        .iter()
        .take_while(|word| word.as_str() != "--")
        .map(|word| shell_word(word))
        .collect();
    Some(format!(
        "failed {} case(s): {}; confirm a fix with: {} -E {}",
        failed.len(),
        names.join(", "),
        program.join(" "),
        shell_word(&filter)
    ))
}

/// `word` as one shell word: bare where nothing in it is special, otherwise
/// single-quoted.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_-./:=@,+".contains(ch));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The roster `step cover` covers: the host's required check names.
pub const ROSTER_VAR: &str = "CI_REQUIRED_CHECKS";

/// Which local step stands for each required check: `check=step` pairs,
/// comma-separated (CLOUD-2788).
pub const PROOF_VAR: &str = "CI_LOCAL_PROOF";

/// The required checks no local run stands for: names, or prefixes ending in
/// `*`, comma-separated (CLOUD-2788).
pub const EXEMPT_VAR: &str = "CI_EXEMPT_CHECKS";

/// The non-empty, trimmed entries of a comma-separated variable's value.
fn listed(value: &str) -> Vec<&str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect()
}

/// Whether the exemption `entry` covers the required check `check`: equal, or
/// a prefix when `entry` ends in `*`.
fn exempts(entry: &str, check: &str) -> bool {
    entry
        .strip_suffix('*')
        .map_or(entry == check, |prefix| check.starts_with(prefix))
}

/// What `step cover` refuses: the roster entries with neither a pass of their
/// step at `tree` nor an exemption, and the mapped checks the roster does not
/// hold. Pure over `passed`, a step id's recorded pass tree.
fn cover_gaps<'a>(
    roster: &[&'a str],
    proof: &[(&'a str, &'a str)],
    exempt: &[&str],
    tree: &str,
    passed: &dyn Fn(&str) -> Option<String>,
) -> (Vec<&'a str>, Vec<&'a str>) {
    let uncovered = roster
        .iter()
        .copied()
        .filter(|check| {
            !exempt.iter().any(|entry| exempts(entry, check))
                && !proof.iter().any(|(mapped, step)| {
                    mapped == check && passed(step).is_some_and(|at| at.trim() == tree)
                })
        })
        .collect();
    let stale = proof
        .iter()
        .map(|(mapped, _)| *mapped)
        .filter(|mapped| !roster.contains(mapped))
        .collect();
    (uncovered, stale)
}

/// `step cover` (CLOUD-2788): exit 0 iff every check [`ROSTER_VAR`] names is
/// covered by what [`PROOF_VAR`] maps it to having passed at `HEAD`'s tree, or
/// by an [`EXEMPT_VAR`] entry. A target that names a group of the committed
/// step table needs a pass at that tree for every row of the group; any other
/// target is one step (CLOUD-2974). Exit 2 naming each uncovered check and each
/// mapped check the roster does not hold; 1 for a malformed mapping; 3 when
/// the roster is unset or `HEAD` names no tree.
///
/// ALL THREE FROM THE ENVIRONMENT, never `batten.toml` or an argument: check
/// names carry spaces (`mutants (0)`), and the roster, which checks have a
/// local counterpart and which are exempt are the consumer's CI vocabulary
/// (rule 1), declared where its task runner already declares the roster.
///
/// # Errors
///
/// `out` or `err` cannot be written.
pub fn run_cover(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let var = |name: &str| cache.env().var(name).unwrap_or_default();
    let (roster, proof, exempt) = (var(ROSTER_VAR), var(PROOF_VAR), var(EXEMPT_VAR));
    let roster = listed(&roster);
    if roster.is_empty() {
        writeln!(
            err,
            "step cover: {ROSTER_VAR} is unset, so there is no roster to cover"
        )?;
        return Ok(ExitCode::Internal);
    }
    let mut pairs = Vec::new();
    for entry in listed(&proof) {
        let Some((check, step)) = entry
            .split_once('=')
            .map(|(check, step)| (check.trim(), step.trim()))
            .filter(|(check, step)| !check.is_empty() && !step.is_empty())
        else {
            writeln!(
                err,
                "step cover: {PROOF_VAR} entry is not check=step: {entry}"
            )?;
            return Ok(ExitCode::Usage);
        };
        pairs.push((check, step));
    }
    let exempt = listed(&exempt);
    let (Ok(git_dir), Ok(Some(tree))) = (
        crate::git::store_git_dir(&cache.env(), root),
        crate::git::resolve_ref(&cache.env(), root, "HEAD^{tree}"),
    ) else {
        writeln!(err, "step cover: HEAD names no tree")?;
        return Ok(ExitCode::Internal);
    };
    let one = |step: &str| slot_read(cache.stores(), &git_dir, &passes_family(&tree), step);
    // A TARGET THAT NAMES A GROUP COVERS ITS CHECK ONLY WHEN EVERY ROW OF THE
    // GROUP PASSED AT THIS TREE (CLOUD-2974), the table loaded as `run_graph`
    // loads it. A target that names no group is one row, as before.
    let steps =
        crate::resolve::committed_here(cache, root).map_or_default(|config| config.steps().clone());
    let passed = |target: &str| {
        let members: Vec<&Step> = steps
            .iter()
            .filter(|row| row.group.as_deref() == Some(target))
            .collect();
        if members.is_empty() {
            return one(target);
        }
        members
            .iter()
            .all(|row| one(&row.id).is_some_and(|at| at.trim() == tree))
            .then(|| tree.clone())
    };
    let (uncovered, stale) = cover_gaps(&roster, &pairs, &exempt, &tree, &passed);
    let stale: Vec<String> = stale
        .iter()
        .map(|check| format!("{PROOF_VAR} maps {check}"))
        .collect();
    for check in &uncovered {
        writeln!(out, "uncovered {check}")?;
    }
    for line in &stale {
        writeln!(out, "stale {line}")?;
    }
    if uncovered.is_empty() && stale.is_empty() {
        writeln!(
            err,
            "step cover: {} required check(s) covered",
            roster.len()
        )?;
        return Ok(ExitCode::Success);
    }
    writeln!(
        err,
        "step cover: {} required check(s) without a pass or exemption, {} stale mapping(s)",
        uncovered.len(),
        stale.len()
    )?;
    Ok(ExitCode::Violation)
}

/// A RED JOURNALED RUN SAYS WHETHER THE CHANGE COULD HAVE CAUSED IT
/// (CLOUD-2786): a failed case whose sealed reach still holds ran nothing that
/// moved. A label beside the trace, never a verdict: the run's exit stands.
/// Returns the suspects and the failed count, which decide whether the
/// failure receipt re-runs (CLOUD-2253).
fn report_flaky(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    root: &crate::git::WorktreeRoot,
    err: &mut dyn Write,
) -> Option<(usize, usize)> {
    use std::fmt::Write as _;
    let (suspects, failed) = crate::mutate::resume::flaky_suspects(cache, cache.stores(), root)?;
    let counts = (suspects.len(), failed);
    let Some(listing) = flaky_listing(trace_file(cache, cache.cwd(), step), failed) else {
        return Some(counts);
    };
    let body = suspects
        .iter()
        .fold(String::new(), |mut body, (name, binary)| {
            let _ = writeln!(body, "{binary} {name}");
            body
        });
    if cache.files().replace_at(&listing, body).is_ok() {
        let _ = writeln!(
            err,
            "step run: {step} flaky-suspect {} of {failed} failing case(s); read {}",
            suspects.len(),
            listing.display()
        );
    }
    Some(counts)
}

/// Where a red run's suspects are listed, beside its `trace`: only where a
/// case `failed`.
fn flaky_listing(trace: Option<std::path::PathBuf>, failed: usize) -> Option<std::path::PathBuf> {
    trace
        .map(|file| file.with_extension("flaky"))
        .filter(|_| failed > 0)
}

/// Where a step's traced run writes its trace: a file directly under the git
/// dir, which exists, so nothing is created here; the run removes it once
/// linted. `None` where the git dir cannot be found, which runs the step
/// untraced.
fn trace_file(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
) -> Option<std::path::PathBuf> {
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok()?;
    Some(git_dir.join(format!(
        "{TRACES}-{}.trace",
        crate::tools::digest(step.as_bytes())
    )))
}

/// Where THIS run of `step` traces (CLOUD-2955): [`trace_file`]'s name with
/// this process's pid before the extension, so two runs never write one file
/// and a killed run's trace is told apart from the live one's.
/// The tracer and trace file a miss of `step` runs under (CLOUD-2784), or
/// `None` where nothing is recorded, no tracer answers, or the row declares
/// itself [`UNTRACED`].
fn traced_for(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    answer: &Answer,
) -> Option<(String, std::path::PathBuf)> {
    answer
        .recording()
        .is_some()
        .then(|| crate::mutate::trace::Host::here().tracer())
        .flatten()
        .filter(|_| {
            declared(cache, cache.cwd(), step)
                .is_none_or(|row| traces(untraced(&row), row.journal.is_some(), row.inputs()))
        })
        .and_then(|strace| Some((strace, run_trace_file(cache, step)?)))
}

/// Whether a miss of a row is traced: not where it declares itself
/// [`UNTRACED`], and not where it is journaled over the whole tree.
///
/// A JOURNALED WHOLE-TREE ROW'S TRACE PROVES NOTHING (9 Dec): its lint finds a
/// read outside the inputs, which `inputs = ["."]` makes impossible, or a write
/// into them, which the journal's own start-against-end content check already
/// fails as `key moved under the run` (`resume::moved_since_start`). Traced
/// anyway, `test:cargo` wrote a 20.5 GB trace of every read of ~12,000 test
/// processes, stopped the lap at its disk floor twice, and ran every case
/// under the tracer for nothing.
fn traces(untraced: bool, journaled: bool, inputs: &[String]) -> bool {
    !(untraced || journaled && inputs.iter().map(String::as_str).eq(["."]))
}

fn run_trace_file(cache: &crate::run_cache::ParseCache, step: &str) -> Option<std::path::PathBuf> {
    trace_file(cache, cache.cwd(), step)
        .map(|file| file.with_extension(format!("{}.trace", std::process::id())))
}

/// A listing beside a trace: the step's own name, `<TRACES>-<digest>.<ext>`,
/// whichever run or shard the trace was. One listing per step, as before
/// traces were per run.
fn listing_of(trace: &Path, ext: &str) -> std::path::PathBuf {
    let name = trace
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let base = name.split('.').next().unwrap_or(name);
    trace.with_file_name(format!("{base}.{ext}"))
}

/// The exclusive lock one runner of `step` holds (CLOUD-2783), waiting until
/// any other runner of the same step lets go; released when the guard drops.
/// `None` where the git dir or the lock cannot be had.
///
/// THE WAIT IS [`batten_ambient::lock_wait`]'S (CLOUD-2789): on the other runner's
/// release, never a blocking `flock`, and a lock this process already holds
/// is refused as re-entry rather than waited on for ever.
///
/// AND A START ENDS THE LAST RUN (CLOUD-2955). Crash-only: a `step run` that
/// was killed leaves its body running, holding the lock it inherited. The lock
/// file names the pid of the `step run` that took it; where that process is
/// gone and the lock is still held, its recorded group is sent SIGKILL and the
/// wait goes on until every holder has let go. A wait on a live holder is also
/// woken by that holder's death, for the same check.
fn step_lock(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
) -> Option<batten_ambient::lock_wait::Held> {
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok()?;
    let root = crate::git::repo_root(root).ok();
    step_lock_ending(cache, &git_dir, root.as_deref(), step)
}

/// [`step_lock`] under an explicit git dir, for a case to hold.
#[cfg(test)]
fn step_lock_at(git_dir: &Path, step: &str) -> Option<batten_ambient::lock_wait::Held> {
    step_lock_ending(&crate::run_cache::ParseCache::off(), git_dir, None, step)
}

/// How many times a start re-reads the lock after a holder died under its
/// wait: each round follows a death, so this bounds a chain of them.
const LOCK_ROUNDS: usize = 16;

/// [`step_lock`]'s body: `root` is where the last run's group record is read,
/// `None` to read none.
fn step_lock_ending(
    cache: &crate::run_cache::ParseCache,
    git_dir: &Path,
    root: Option<&Path>,
    step: &str,
) -> Option<batten_ambient::lock_wait::Held> {
    use batten_ambient::lock_wait::{Mode, Stop, Taken};
    let digest = crate::tools::digest(step.as_bytes());
    let path = git_dir.join(format!("{LOCKS}-{digest}"));
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .ok()
    };
    for _ in 0..LOCK_ROUNDS {
        let holder = cache
            .files()
            .source_text_at(&path)
            .ok()
            .and_then(|body| body.trim().parse::<u32>().ok());
        let live = holder.filter(|pid| process_alive(*pid));
        if let (Some(pid), None, Some(root)) = (holder, live, root) {
            end_orphaned_run(cache.files(), &cache.env(), root, pid, open()?);
        }
        let waker = Stop::new().ok();
        // THE HOLDER'S DEATH ENDS THE WAIT (CLOUD-2692): its pidfd is polled
        // beside the lock, never watched by a thread of its own.
        #[cfg(target_os = "linux")]
        if let (Some(pid), Some(waker)) = (live, waker.as_ref())
            && let Some(pid) = i32::try_from(pid)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
            && let Ok(pidfd) =
                rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
        {
            waker.ends_on(pidfd);
        }
        if live.is_some() {
            crate::recorder::record_wait_entry(
                &cache.clock(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                root.unwrap_or(cache.cwd()),
                &format!("step-lock {step}"),
            );
        }
        let taken =
            batten_ambient::lock_wait::acquire(open()?, &path, Mode::Exclusive, waker.as_ref())
                .ok()?;
        match taken {
            Taken::Held(held) => {
                stamp(&path);
                if let Some(root) = root {
                    drop(
                        holder
                            .and_then(|pid| {
                                crate::exec::recorded_group(cache.files(), &cache.env(), root, pid)
                            })
                            .map(|(record, _)| cache.files().remove_file_at(record)),
                    );
                }
                remove_dead_traces(cache.files(), git_dir, &digest);
                return Some(held);
            }
            Taken::Stopped => {}
            Taken::Reentrant => return None,
        }
    }
    None
}

/// End the run a dead `step run` of pid `holder` left (CLOUD-2955): where the
/// lock is still held — by the body, which inherited it — the group recorded
/// under `holder` is sent SIGKILL. A free lock means nothing of that run lives,
/// and its record is only removed.
fn end_orphaned_run(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    holder: u32,
    probe: std::fs::File,
) {
    let held = probe.try_lock().is_err();
    drop(probe);
    if let Some((record, pgid)) = crate::exec::recorded_group(files, env, root, holder) {
        if held {
            crate::exec::kill_group(pgid);
        }
        drop(files.remove_file_at(record));
    }
}

/// Write this process's pid into the held lock file at `path`, in place:
/// replacing the file would put a new inode under the path and the lock on the
/// old one. TRUNCATED THROUGH AN INLINE WRITE HANDLE (CLOUD-2055): the lock's
/// own descriptor may be one Windows refuses `set_len` through.
fn stamp(path: &Path) {
    use std::io::Write as _;
    let stamped = || -> std::io::Result<()> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .set_len(0)?;
        let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
        writeln!(file, "{}", std::process::id())
    };
    let _ = stamped();
}

/// Remove every trace of the step `digest` under `git_dir`: called with its
/// lock held, so every earlier run is over and none is still writing. The
/// listings stay.
fn remove_dead_traces(files: &dyn crate::fsio::files::Files, git_dir: &Path, digest: &str) {
    let prefix = format!("{TRACES}-{digest}.");
    for entry in files.read_dir_at(git_dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|name| name.strip_prefix(&prefix)) else {
            continue;
        };
        let ext = rest.rsplit('.').next().unwrap_or(rest);
        if ext == "trace" || ext.starts_with("shard") {
            drop(files.remove_file_at(entry.path()));
        }
    }
}

/// Whether `pid` names a process that has not exited. A zombie has: its
/// descriptors, the lock among them, are closed. Off Linux, whether it can be
/// signalled.
fn process_alive(pid: u32) -> bool {
    if cfg!(target_os = "linux") {
        return crate::fsio::stream::source_text(format!("/proc/{pid}/stat")).is_ok_and(|body| {
            body.rfind(')')
                .and_then(|end| body[end + 1..].split_whitespace().next())
                .is_some_and(|state| state != "Z")
        });
    }
    #[cfg(unix)]
    {
        i32::try_from(pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// The held lock's descriptor made inheritable for the length of a run
/// (CLOUD-2955), so the body holds the lock too; close-on-exec again on drop.
struct Inherited<'held> {
    #[cfg(unix)]
    file: &'held std::fs::File,
    #[cfg(not(unix))]
    file: std::marker::PhantomData<&'held ()>,
}

impl<'held> Inherited<'held> {
    fn open(file: &'held std::fs::File) -> Self {
        #[cfg(unix)]
        {
            let _ = rustix::io::fcntl_setfd(file, rustix::io::FdFlags::empty());
            Self { file }
        }
        #[cfg(not(unix))]
        {
            let _ = file;
            Self {
                file: std::marker::PhantomData,
            }
        }
    }
}

impl Drop for Inherited<'_> {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = rustix::io::fcntl_setfd(self.file, rustix::io::FdFlags::CLOEXEC);
    }
}

/// Published to a watched step's command (CLOUD-2925): the worktree a disk
/// watcher outside the command collects for, so nothing inside the command
/// collects for THAT worktree. A collection in a traced command is reads the
/// command did not declare.
pub const DISK_WATCHED: &str = "BATTEN_DISK_WATCHED";

/// Whether an enclosing step's watcher covers the worktree at `root`
/// ([`DISK_WATCHED`] names it). Another worktree — a suite's fixture, a
/// sibling checkout — is never covered: its trees are not the ones that
/// watcher collects.
#[must_use]
pub fn watched_by_an_outer_step(cache: &crate::run_cache::ParseCache, root: &Path) -> bool {
    cache
        .env()
        .var(DISK_WATCHED)
        .map(std::ffi::OsString::from)
        .is_some_and(|watched| {
            let real = |path: &Path| cache.files().canonicalize(path);
            match (real(Path::new(&watched)), real(root)) {
                (Ok(watched), Ok(root)) => watched == root,
                _ => false,
            }
        })
}

/// The prefix of each step's run lock under the git dir ([`crate::step_state::STEP_LOCKS`]).
pub(crate) const LOCKS: &str = crate::step_state::STEP_LOCKS;

/// The prefix of each step's last trace, and its undeclared listing, under the
/// git dir.
pub(crate) const TRACES: &str = crate::step_state::STEP_TRACES;

/// What a traced run's reads say about its row's declaration.
#[derive(Debug, PartialEq, Eq)]
enum Linted {
    /// Every read was declared, outside the worktree, or ignored.
    Declared,
    /// This many worktree paths were read undeclared; the listing names them.
    Undeclared(usize, std::path::PathBuf),
    /// This many declared inputs were written (CLOUD-2786); the listing names
    /// them. Checked before [`Linted::Undeclared`].
    Wrote(usize, std::path::PathBuf),
    /// The trace could not be read whole, so nothing is proven.
    Unread,
    /// The row no longer reads; the record's own recompute decides.
    RowUnread,
}

/// A whole trace's paths, each with how the run used it.
type Accessed = Vec<(std::path::PathBuf, crate::mutate::trace::Access)>;

/// The family a step's observed read sets live under (CLOUD-2784), one record
/// per digest of its key material short of the tree ([`fixed_part`]).
pub const OBSERVED: &str = "step-observed";

/// The family each passing key's observed PATHS live under, by the content key
/// a step record carries ([`StepRecord::key`]): what the at-commit base diffs
/// against when it has them, before any key is formed (CLOUD-2784).
pub const OBSERVED_PATHS: &str = "step-observed-paths";

/// Each trace of a run linted, the gravest stop standing, and the paths every
/// trace saw where every one was read whole and passed its lint.
async fn lint_all(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    files: &[std::path::PathBuf],
    passed: bool,
    err: &mut dyn Write,
) -> (Vec<LintStop>, Option<Accessed>) {
    let mut stops = Vec::new();
    let mut observed = (passed && !files.is_empty()).then(Vec::new);
    for file in files.iter().filter(|_| passed) {
        let (linted, accessed) = lint_trace(cache, cache.cwd(), step, file).await;
        let linted_stop = lint_stop(step, linted, err);
        match (&mut observed, accessed, &linted_stop) {
            (Some(all), Some(accessed), LintStop::Go) => all.extend(accessed),
            _ => observed = None,
        }
        stops.push(linted_stop);
    }
    (stops, observed)
}

/// A key's material up to its `inputs` block: the row, its tools, its
/// command and arguments, everything but the tree.
fn fixed_part(material: &str) -> &str {
    material
        .split_once("\ninputs\n")
        .map_or(material, |(fixed, _)| fixed)
}

/// The tracked entries a key's material lists, path to object id.
fn entries_of(material: &str) -> BTreeMap<&str, &str> {
    // A FILE IS ITS MODE AND ITS ID (CLOUD-3044, conformance B20): `<mode>
    // <oid>`, the head's first two fields. By id alone a flipped executable
    // bit, or a blob turned symlink, held a read set the run no longer met.
    material
        .split_once("\ninputs\n")
        .map_or("", |(_, entries)| entries)
        .lines()
        .filter_map(|line| {
            let (head, path) = line.split_once('\t')?;
            let id_end = head
                .match_indices(' ')
                .nth(1)
                .map_or(head.len(), |(at, _)| at);
            Some((path, head.get(..id_end)?))
        })
        .collect()
}

/// What `path`, relative to `root`, is in a tree whose tracked entries are
/// `entries`, as one tab-separated line: a tracked file by its object id, a
/// directory by the digest of its tracked names sorted, a path that is not
/// there as absent. `None` for an untracked path that is there, which no key
/// covers (an ignored build output, the config).
fn observed_line(
    files: &dyn crate::fsio::files::Files,
    entries: &BTreeMap<&str, &str>,
    root: &Path,
    path: &str,
) -> Option<String> {
    if let Some(oid) = entries.get(path) {
        return Some(format!("file\t{path}\t{oid}"));
    }
    let prefix = if path.is_empty() {
        String::new()
    } else {
        format!("{path}/")
    };
    let names: std::collections::BTreeSet<&str> = entries
        .keys()
        .filter_map(|entry| entry.strip_prefix(prefix.as_str()))
        .map(|rest| rest.split('/').next().unwrap_or(rest))
        .collect();
    if !names.is_empty() {
        let names: Vec<&str> = names.into_iter().collect();
        return Some(format!("dir\t{path}\t{}", key_of(&names.join("\n"))));
    }
    if files.exists(&root.join(path)) {
        return None;
    }
    Some(format!("absent\t{path}\t-"))
}

/// The read set a run's `accessed` paths make against `material`'s tree: one
/// [`observed_line`] per path inside `root` it read or probed, sorted.
/// Writes, the git directory and ignored paths are left out; a path that is
/// not text is no set.
fn observed_set(
    files: &dyn crate::fsio::files::Files,
    material: &str,
    root: &Path,
    accessed: &[(std::path::PathBuf, crate::mutate::trace::Access)],
    ignored: &mut dyn FnMut(&str) -> bool,
) -> Option<String> {
    let entries = entries_of(material);
    let mut lines = std::collections::BTreeSet::new();
    for (path, access) in accessed {
        if *access == crate::mutate::trace::Access::Write {
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_str()?;
        if relative == ".git" || relative.starts_with(".git/") {
            continue;
        }
        if !entries.contains_key(relative) && !relative.is_empty() && ignored(relative) {
            continue;
        }
        if let Some(line) = observed_line(files, &entries, root, relative) {
            lines.insert(line);
        }
    }
    Some(lines.into_iter().collect::<Vec<_>>().join("\n"))
}

/// Whether every line of `body` still says the same of `material`'s tree.
/// An empty set holds nothing: a run that read no tracked path keys no hit.
fn observed_still(
    files: &dyn crate::fsio::files::Files,
    body: &str,
    material: &str,
    root: &Path,
) -> bool {
    let entries = entries_of(material);
    !body.trim().is_empty()
        && body.lines().all(|line| {
            line.split('\t').nth(1).is_some_and(|path| {
                observed_line(files, &entries, root, path).as_deref() == Some(line)
            })
        })
}

/// Whether the read set stored for `material`'s fixed part still holds over
/// the worktree at `root`.
fn observed_holds(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    tree: &crate::git::WorktreeRoot,
    material: &str,
) -> bool {
    crate::record::keyed_read(
        &crate::fsio::disk::Disk,
        git_dir,
        OBSERVED,
        &key_of(fixed_part(material)),
    )
    .is_some_and(|body| observed_still(files, &body, material, tree.path()))
}

/// Where a step's observed read set is kept and what it is keyed over: the
/// worktree's root, its store, and the step's key material. Discovered here,
/// once, so the functions handed them never ask the working directory
/// (CLOUD-2904). `None` where any will not form.
struct ObservedAt {
    root: crate::git::WorktreeRoot,
    git_dir: std::path::PathBuf,
    material: String,
}

/// [`ObservedAt`] for `step` run as `command` with `args` over `artifacts`.
fn observed_at(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    (args, command): (&[String], &[String]),
    artifacts: Option<&Artifacts>,
) -> Option<ObservedAt> {
    let row = declared(cache, root, step)?;
    // THE WORKTREE, AS `observed_holds` SAYS (task #31): its reads are
    // compared against files at `root`, and in a lap `repo_root` is the
    // operator's checkout. `store_git_dir` maps a lap tree to its owner's
    // store.
    let root = crate::git::WorktreeRoot::at(root).ok()?;
    let git_dir = crate::git::store_git_dir(&cache.env(), root.path()).ok()?;
    let material = material_with(cache, root.path(), &row, args, Some(command), artifacts)?;
    Some(ObservedAt {
        root,
        git_dir,
        material,
    })
}

/// Store what a traced, linted pass read, under its key's fixed part, so a
/// later tree that moved only elsewhere answers `hit`. An economy: a set that
/// will not form or store is dropped.
fn keep_observed(
    files: &dyn crate::fsio::files::Files,
    at: &ObservedAt,
    accessed: &[(std::path::PathBuf, crate::mutate::trace::Access)],
) {
    let ObservedAt {
        root,
        git_dir,
        material,
    } = at;
    let root = root.path();
    let mut cache = BTreeMap::new();
    let mut rules = crate::git::Ignores::at(root).ok();
    let mut ignored = |path: &str| {
        *cache.entry(path.to_owned()).or_insert_with(|| {
            rules
                .as_mut()
                .is_some_and(|rules| rules.ignored(path).unwrap_or(false))
        })
    };
    if let Some(body) = observed_set(files, material, root, accessed, &mut ignored) {
        let _ = crate::record::keyed_write(
            &crate::fsio::disk::Disk,
            git_dir,
            OBSERVED,
            &key_of(fixed_part(material)),
            &body,
        );
        // THE SAME READS BY THE PASS'S OWN KEY, paths only: the base a later
        // commit is compared with names this key, and is answered before any
        // key is formed, so it can read these and nothing keyed on material.
        if !body.trim().is_empty() {
            let paths: Vec<&str> = body
                .lines()
                .filter_map(|line| line.split('\t').nth(1))
                .collect();
            let _ = crate::record::keyed_write(
                &crate::fsio::disk::Disk,
                git_dir,
                OBSERVED_PATHS,
                &key_of(material),
                &paths.join("\n"),
            );
        }
    }
}

/// What `record`'s base is compared over: the paths its pass was observed to
/// read, where a traced pass kept them, else the row's declared `inputs`.
///
/// WHAT THE STEP READ, NOT WHAT IT DECLARES (CLOUD-2784): a row declaring the
/// whole tree skips a commit that touched nothing its pass read.
fn read_by(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    record: &StepRecord,
    inputs: &[String],
) -> Vec<String> {
    record
        .key
        .as_deref()
        .and_then(|key| observed_paths(cache, root, key))
        .unwrap_or_else(|| inputs.to_vec())
}

/// The paths a pass under content key `key` was observed to read, where a
/// traced pass kept them ([`keep_observed`]); `None` otherwise.
fn observed_paths(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    key: &str,
) -> Option<Vec<String>> {
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok()?;
    let body = crate::record::keyed_read(&crate::fsio::disk::Disk, &git_dir, OBSERVED_PATHS, key)?;
    let paths: Vec<String> = body
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// Read `file`'s trace against `step`'s declared inputs, writing the
/// undeclared paths, one per line, beside it.
async fn lint_trace(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    step: &str,
    file: &Path,
) -> (Linted, Option<Accessed>) {
    // THE TREE THE STEP RAN IN (task #31): a read is undeclared or not
    // against the worktree's own paths, and in a lap `repo_root` is the
    // operator's checkout, so every lap read looked like one outside the tree.
    let (Some(row), Ok(tree)) = (
        declared(cache, root, step),
        crate::git::WorktreeRoot::at(root),
    ) else {
        return (Linted::RowUnread, None);
    };
    let root = tree.path().to_path_buf();
    let cwd = cache.standing().ok().map(|dir| crate::git::canonical(&dir));
    let read = crate::mutate::trace::await_trace_on(file).await;
    crate::mutate::trace::reap_tracers(file);
    let Some(accessed) = read
        .as_deref()
        .and_then(|text| crate::mutate::trace::accesses(text, cwd.as_deref()))
    else {
        return (Linted::Unread, None);
    };
    let mut answered = BTreeMap::new();
    let mut rules = crate::git::Ignores::at(&root).ok();
    let mut ignored = |path: &str| {
        *answered.entry(path.to_owned()).or_insert_with(|| {
            rules
                .as_mut()
                .is_some_and(|rules| rules.ignored(path).unwrap_or(false))
        })
    };
    let declaration = Declaration {
        root: &root,
        inputs: row.inputs(),
        exists: &exists_specs(&row),
        config: reads_config(&row),
        runner: &runner_config(cache, cache.cwd()),
    };
    let linted = lint_accessed(cache.files(), &declaration, &accessed, file, &mut ignored);
    (linted, Some(accessed))
}

/// A row's declaration as the trace lint reads it: the worktree it is taken
/// against, its declared input pathspecs and its existence-only ones.
struct Declaration<'a> {
    root: &'a Path,
    inputs: &'a [String],
    exists: &'a [String],
    /// Whether the row reads the config through a [`CONFIG`] line.
    config: bool,
    /// `[receipt] runner_config`: the runner files a read of is a runner read.
    runner: &'a [String],
}

/// What `accessed`, a whole trace's reads and writes, says about
/// `declaration`, writing the offending paths beside `file`. Apart from
/// [`lint_trace`] so a case can hand it a synthetic trace on any host, traced
/// or not, `strace` or none (CLOUD-2789).
fn lint_accessed(
    files: &dyn crate::fsio::files::Files,
    declaration: &Declaration<'_>,
    accessed: &[(std::path::PathBuf, crate::mutate::trace::Access)],
    file: &Path,
    ignored: &mut dyn FnMut(&str) -> bool,
) -> Linted {
    let root = declaration.root;
    // THE WRITE HAZARD FIRST (CLOUD-2786): a run that wrote a declared input
    // and put it back leaves the key unmoved, though its verdict judged bytes
    // the tree never held (Rattle, Spall et al. OOPSLA 2020).
    let written: Vec<std::path::PathBuf> = accessed
        .iter()
        .filter(|(_, access)| *access == crate::mutate::trace::Access::Write)
        .map(|(path, _)| path.clone())
        .collect();
    let wrote = written_inputs(root, declaration.inputs, &written, ignored);
    if !wrote.is_empty() {
        let listing = listing_of(file, "wrote");
        let mut body = wrote.join("\n");
        body.push('\n');
        if files.replace_at(&listing, body).is_err() {
            return Linted::Unread;
        }
        return Linted::Wrote(wrote.len(), listing);
    }
    let found = undeclared(
        root,
        declaration.inputs,
        declaration.exists,
        declaration.config,
        declaration.runner,
        accessed,
        ignored,
    );
    if found.is_empty() {
        return Linted::Declared;
    }
    let listing = listing_of(file, "undeclared");
    let mut body = found.join("\n");
    body.push('\n');
    if files.replace_at(&listing, body).is_err() {
        return Linted::Unread;
    }
    Linted::Undeclared(found.len(), listing)
}

/// The declared inputs among `written` (CLOUD-2786): a worktree path under
/// `root`, outside the git dir, that a declared pathspec selects and that
/// `ignored` does not answer for, an ignored ancestor answering for all
/// beneath it — so a build's `target/` writes never count. Sorted, each once.
fn written_inputs(
    root: &Path,
    inputs: &[String],
    written: &[std::path::PathBuf],
    ignored: &mut dyn FnMut(&str) -> bool,
) -> Vec<String> {
    let mut out = std::collections::BTreeSet::new();
    for path in written {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.is_empty() || relative == ".git" || relative.starts_with(".git/") {
            continue;
        }
        if inputs
            .iter()
            .any(|spec| crate::git::pathspec_matches(spec, &relative))
        {
            out.insert(relative);
        }
    }
    out.into_iter()
        .filter(|relative| {
            let mut ancestors: Vec<&str> = relative
                .match_indices('/')
                .map(|(at, _)| &relative[..at])
                .collect();
            ancestors.push(relative);
            !ancestors.into_iter().any(&mut *ignored)
        })
        .collect()
}

/// The key's `env` lines for `declared` over `vars` (CLOUD-2786), sorted: one
/// `env "NAME=value"` per variable it keys ([`DeclaredEnv::keys`]), and one
/// `env "PATTERN" none` per declaration nothing matched. `None` where a keyed
/// value is not Unicode, which is no key.
///
/// [`DeclaredEnv::keys`]: crate::mutate::resume::DeclaredEnv::keys
fn env_lines(
    declared: &crate::mutate::resume::DeclaredEnv,
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Option<Vec<String>> {
    let mut lines = std::collections::BTreeSet::new();
    let mut matched = std::collections::BTreeSet::new();
    for (name, value) in vars {
        let Some(name) = name.to_str() else {
            continue;
        };
        if !declared.keys(name) {
            continue;
        }
        let value = value.to_str()?;
        lines.insert(format!("env {}", quoted(&format!("{name}={value}"))));
        for pattern in &declared.env {
            if crate::exec::env_matches(name, pattern) {
                matched.insert(pattern.as_str());
            }
        }
    }
    for pattern in &declared.env {
        if !matched.contains(pattern.as_str()) {
            lines.insert(format!("env {} none", quoted(pattern)));
        }
    }
    Some(lines.into_iter().collect())
}

/// The worktree paths among `touched` that `inputs` does not declare (CLOUD-2784).
///
/// Kept out: a path outside `root` (the toolchain, which `tools` keys), the git
/// dir, the root itself and every ancestor directory of a declared pathspec (a
/// run reaching a declared file walks them), anything a declared pathspec
/// selects ([`crate::git::pathspec_matches`], git's own reading), and anything
/// `ignored` answers for, judged ancestor first, so `target/` is asked once and
/// never per file beneath it. Sorted, each once.
///
/// AN `exists` SPEC DECLARES PROBES ONLY (CLOUD-2835): a path it selects, or an
/// ancestor of one, is declared for an [`Access::Probe`] and undeclared for any
/// access that reads bytes, since the key holds its presence and not its bytes.
///
/// THE CONFIG FILE IS DECLARED BY A [`CONFIG`] LINE ALONE (CLOUD-2960): it is
/// never key material through `inputs`, so a read of its bytes is declared
/// when `config` holds and undeclared when it does not, whatever `inputs`
/// selects. A probe of it is judged as any path's.
///
/// [`Access::Probe`]: crate::mutate::trace::Access::Probe
fn undeclared(
    root: &Path,
    inputs: &[String],
    exists: &[String],
    config: bool,
    runner: &[String],
    touched: &[(std::path::PathBuf, crate::mutate::trace::Access)],
    ignored: &mut dyn FnMut(&str) -> bool,
) -> Vec<String> {
    let selects = |specs: &[String], relative: &str| {
        specs
            .iter()
            .any(|spec| crate::git::pathspec_matches(spec, relative) || ancestor_of(relative, spec))
    };
    let mut out = std::collections::BTreeSet::new();
    let canonical_root = Some(crate::git::canonical(root));
    for (path, access) in touched {
        let Some(relative) = relative_read(root, canonical_root.as_deref(), path) else {
            continue;
        };
        if relative.is_empty() || relative == ".git" || relative.starts_with(".git/") {
            continue;
        }
        // THE RUNNER'S OWN CONFIG IS A RUNNER READ, as `.git/` is (CLOUD-2971):
        // in a lap worktree the stage's cwd is the tree, so the mise shim
        // inside the trace re-reads the root's config, which the owner's mise
        // read before the trace began. A row that declares one still keys on
        // its bytes; only the refusal is lifted, and only for a read.
        if runner.contains(&relative) && *access != crate::mutate::trace::Access::Write {
            continue;
        }
        let probe = *access == crate::mutate::trace::Access::Probe;
        // A ROW THAT READS THE CONFIG MAY ALSO PROBE IT (8 Dec): the engine's
        // own resolve checks the file before reading it, and a `step config`
        // row (`renovate-config-validator`) was refused for that probe once a
        // config edit made it miss.
        if relative == CONFIG_FILE && (config || !probe) {
            if !config {
                out.insert(relative);
            }
            continue;
        }
        if selects(inputs, &relative) || (probe && selects(exists, &relative)) {
            continue;
        }
        out.insert(relative);
    }
    out.into_iter()
        .filter(|relative| {
            let mut ancestors: Vec<&str> = relative
                .match_indices('/')
                .map(|(at, _)| &relative[..at])
                .collect();
            ancestors.push(relative);
            !ancestors.into_iter().any(&mut *ignored)
        })
        .collect()
}

/// `path` relative to `root`, by its canonical spelling (CLOUD-2904): `.` and
/// `..` folded by name, then, where that leaves it outside `root`, through
/// the symlinks both resolve to. `None` for a path outside the worktree. A
/// read matches the declaration by what it reached, never by how it was
/// spelled: `build.rs` reading `crates/batten/../../batten.toml` read the
/// declared `batten.toml`, and a read through a link to the root is a read of
/// the root.
fn relative_read(root: &Path, canonical_root: Option<&Path>, path: &Path) -> Option<String> {
    let mut folded = std::path::PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                folded.pop();
            }
            other => folded.push(other),
        }
    }
    let relative = folded
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .or_else(|_| {
            let canonical = crate::git::canonical(path);
            canonical
                .strip_prefix(canonical_root.ok_or(())?)
                .map(Path::to_path_buf)
                .map_err(|_| ())
        });
    relative
        .ok()
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
}

/// Whether `dir` is an ancestor directory of what `spec` selects: the literal
/// part of the spec, up to its first wildcard, lies beneath `dir`.
fn ancestor_of(dir: &str, spec: &str) -> bool {
    let spec = spec.strip_prefix("./").unwrap_or(spec);
    let literal = spec
        .find(['*', '?', '[', '\\'])
        .map_or(spec, |at| &spec[..at]);
    literal
        .strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// `batten step graph run <group>... [--jobs N]` (CLOUD-2785): every row of
/// each group, each as a child process from its `run` argv, a row starting only
/// once every `depends_on` exited 0, at most `jobs` at once (or the group's own
/// `NAME=N`).
///
/// THE GROUPS ARE TIERS, RUN IN ORDER, AND A RED ONE STOPS NOTHING BY ITSELF
/// (CLOUD-2904): a later group starts once every earlier one has ENDED, and a
/// failure skips only the rows naming it in `depends_on`, in its own group or
/// a later one. Twenty-one laps of #1276 each surfaced one red because a red
/// first tier skipped every later one, so the suite never ran in a lap; an
/// order is not an input, and only a declared edge is. A dependency on a row
/// that never ran in this lap (its group not named, or named later) skips the
/// row too. Every red row, a skipped one with the red row it waited on, is
/// listed once more at the end.
///
/// [`run_graph`] over the bytes the next commit holds (CLOUD-2974): in place
/// where the working tree matches the index, so a receipt keyed on those bytes
/// answers it; else in the kept worktree moved to the index
/// ([`crate::lap_tree::staged`]). The git hooks run this in place of a stash: nothing in the
/// checkout is written, reset or restored, so an unstaged byte can neither
/// change a verdict nor be lost by one.
///
/// # Errors
///
/// An index that will not read, or a staged worktree that will not link.
pub fn run_graph_staged(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    groups: &[String],
    jobs: Option<&str>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let here = cache
        .standing()
        .context("step graph: no working directory")?;
    // THE COMMIT'S RANGE, `HEAD` TO THE INDEX: the paths a `${FILES}` row is
    // handed, so a hook judges what the commit changes and nothing else.
    let index = crate::gitwrite::index_commit(&cache.env(), &here)?;
    let range = (crate::git::head_commit(&cache.env(), &here)?, index.clone());
    if crate::git::unstaged(&cache.env(), &here)? == 0 {
        return run_graph_over(
            cache,
            run_suite,
            cache.cwd(),
            groups,
            jobs,
            Some(&range),
            err,
        );
    }
    let tree = crate::lap_tree::staged(cache.files(), &cache.env(), &here, &index)?;
    let staged = cache
        .clone()
        .with_cwd(&tree.dir)
        .with_context(|| format!("step graph: no directory for {}", tree.dir.display()))?;
    run_graph_over(
        &staged,
        run_suite,
        staged.cwd(),
        groups,
        jobs,
        Some(&range),
        err,
    )
}

/// A CHILD PROCESS PER NODE, never `run_step` on a thread: `check`, `record`
/// and `declared` read the working directory, `announce` pushes one phase per
/// process, and a tee writes to the process's own streams. The spawn is
/// [`crate::exec::run_with`], the placed boundary, so the inventory does not
/// grow; a node's lines carry its task runner's own prefix.
///
/// Prints one pointer line per node (`ran <code> <seconds>` or `skipped`) and
/// the peak concurrency reached, and exits with the worst node's code.
///
/// EACH NODE'S VERDICT IS WRITTEN WHEN THE NODE ENDS (CLOUD-2838):
/// `step graph: <ok|red> <group> <id> <exit> <seconds> <pointer>`, the pointer
/// being its captured streams' handles, comma-joined, or `-`. The per-group and
/// end-of-lap lists still follow, and they come after every node. On #1276 a
/// tier-2 red waited behind the ~25-minute suite before anyone could read it.
///
/// # Errors
///
/// An I/O error when a line cannot be written.
pub fn run_graph(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    groups: &[String],
    jobs: Option<&str>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    run_graph_over(cache, run_suite, cache.cwd(), groups, jobs, None, err)
}

/// The rows of `rows` this lap's share takes (CLOUD-1544): a row is this
/// share's where its id's digest falls in it, so adding a row never moves
/// another between shares, as a cut by listing position does. A row the share
/// leaves joins `left`, done for its dependents: another share runs it. Every
/// row where no share is set.
fn this_share<'a>(
    cache: &crate::run_cache::ParseCache,
    rows: Vec<&'a Step>,
    left: &mut Vec<String>,
) -> Vec<&'a Step> {
    let Some((share, of)) = lap_share(cache) else {
        return rows;
    };
    let (kept, others): (Vec<&Step>, Vec<&Step>) = rows
        .into_iter()
        .partition(|row| share_of(&row.id, of) == share);
    left.extend(others.iter().map(|row| row.id.clone()));
    kept
}

/// The variable naming this lap's share of a shard pool, `k/n` with `k < n`
/// (CLOUD-1544). Unset, or spelt otherwise, the lap runs every row.
pub const LAP_SHARE_ENV: &str = "BATTEN_LAP_SHARE";

/// This lap's share `(k, n)`, from [`LAP_SHARE_ENV`].
fn lap_share(cache: &crate::run_cache::ParseCache) -> Option<(u64, u64)> {
    let value = cache.env().var(LAP_SHARE_ENV)?;
    let (share, of) = value.split_once('/')?;
    let (share, of): (u64, u64) = (share.parse().ok()?, of.parse().ok()?);
    (share < of).then_some((share, of))
}

/// The share of `of` that unit `id` falls in: its digest, never its position.
fn share_of(id: &str, of: u64) -> u64 {
    let digest = blake3::hash(id.as_bytes());
    let mut head = [0_u8; 8];
    head.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_le_bytes(head) % of
}

/// The rows `group` names by id, comma-joined, or none where any id names no
/// row; each named row's dependency the list leaves out goes to `unnamed`.
fn rows_by_id<'steps>(
    steps: &'steps [Step],
    group: &str,
    unnamed: &mut Vec<String>,
) -> Vec<&'steps Step> {
    let named: Vec<&str> = group.split(',').collect();
    let rows: Vec<&Step> = steps
        .iter()
        .filter(|row| named.contains(&row.id.as_str()))
        .collect();
    if rows.len() != named.len() {
        return Vec::new();
    }
    for row in &rows {
        for dependency in &row.depends_on {
            if !named.contains(&dependency.as_str()) {
                unnamed.push(dependency.clone());
            }
        }
    }
    rows
}

/// [`run_graph`], with `${FILES}` rows narrowed to the paths `range`'s two
/// commits differ in (CLOUD-2974).
fn run_graph_over(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    root: &Path,
    groups: &[String],
    jobs: Option<&str>,
    range: Option<&(String, String)>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let positive = |text: &str| text.parse::<std::num::NonZeroUsize>().ok();
    let jobs = match jobs.map(positive) {
        None => None,
        Some(Some(jobs)) => Some(jobs),
        Some(None) => {
            writeln!(err, "step graph: --jobs takes a positive integer")?;
            return Ok(ExitCode::Usage);
        }
    };
    let steps = match crate::resolve::committed_here(cache, root) {
        Ok(config) => config.steps().clone(),
        Err(error) => {
            writeln!(err, "step graph: the step table did not load: {error}")?;
            return Ok(ExitCode::Usage);
        }
    };
    // EVERY GROUP IS RESOLVED BEFORE ANY ROW RUNS, so a misspelt third group is
    // a usage error, not a refusal an hour in.
    let mut phases: Vec<(&str, Vec<&Step>, Option<std::num::NonZeroUsize>)> = Vec::new();
    // ROWS NAMED BY ID ARE THE WHOLE RUN (CLOUD-2974): a git hook names the
    // checks a commit runs, and a dependency it did not name (`tree-clean`, a
    // lap's ordering row) is not part of that run, so it holds no row back.
    let mut unnamed: Vec<String> = Vec::new();
    for spelled in groups {
        let (group, bound) = match spelled.split_once('=') {
            None => (spelled.as_str(), jobs),
            Some((group, bound)) => {
                let Some(bound) = positive(bound) else {
                    writeln!(
                        err,
                        "step graph: {spelled}: a group's bound is a positive integer"
                    )?;
                    return Ok(ExitCode::Usage);
                };
                (group, Some(bound))
            }
        };
        let mut rows: Vec<&Step> = steps
            .iter()
            .filter(|row| row.group.as_deref() == Some(group))
            .collect();
        // A ROW BY ITS ID, WHERE NO GROUP HAS THE NAME (CLOUD-2974): a git hook
        // names the rows it runs, since a row's one group is its lap's, and the
        // checks a commit runs are a few of the `ci` group's rows. Ids joined
        // by commas are ONE phase, run together as a group's rows are.
        if rows.is_empty() {
            rows = rows_by_id(&steps, group, &mut unnamed);
        }
        if rows.is_empty() {
            writeln!(
                err,
                "step graph: no [[step]] row is in group {group}, or has that id"
            )?;
            return Ok(ExitCode::Usage);
        }
        rows = this_share(cache, rows, &mut unnamed);
        phases.push((group, rows, bound));
    }
    // A LAP ENDS WITH ITS STARTER (CLOUD-2955): armed once the table resolved,
    // before any row runs, so a SIGKILLed `mise run verify` or `land` takes
    // every node, gate and step under this graph with it.
    crate::exec::end_with_starter(cache);
    let mut done: BTreeMap<String, i32> = unnamed.into_iter().map(|id| (id, 0)).collect();
    let mut because: BTreeMap<String, String> = BTreeMap::new();
    let mut worst = 0_i32;
    for (group, rows, bound) in &phases {
        let outcome = graph_phase(
            (cache, run_suite),
            root,
            group,
            rows,
            (*bound, range),
            &mut done,
            err,
        );
        // A STOP REACHED ON A WORKER ENDS THE LAP HERE, on the graph's own
        // thread, as the kill there would have (CLOUD-2904).
        cache.env().stops().reraise();
        because.extend(outcome.because.clone());
        for line in &outcome.lines {
            writeln!(err, "step graph: {line}")?;
        }
        writeln!(
            err,
            "step graph: {group} peak {} of {}",
            outcome.peak,
            bound.map_or_else(|| String::from("unbounded"), |jobs| jobs.to_string())
        )?;
        worst = worst.max(outcome.worst);
        // A LAP'S RECEIPTS LEAVE ONCE A GROUP (8 Dec): its steps write the
        // local store only (`receipts::arms_here`), so this is the push.
        if crate::land::in_this_lap(cache.cwd(), &cache.env())
            && let Ok(root) = crate::git::repo_root(cache.cwd())
        {
            crate::land::receipts::export_now(cache, &root);
        }
    }
    // THE LAP'S ONE LIST OF REDS (CLOUD-2789): every row that ran and failed, in
    // run order, after every group has finished — the pointer each needs is its
    // id and code, and its own output is above, under its runner's prefix.
    for (group, rows, _) in &phases {
        for row in rows {
            if let Some(code) = done.get(&row.id).filter(|code| **code != 0) {
                let how = if *code == SKIPPED {
                    format!(
                        "skipped {}",
                        because.get(&row.id).map_or("", String::as_str)
                    )
                } else {
                    format!("ran {code}")
                };
                writeln!(err, "step graph: red {group} {} {how}", row.id)?;
            }
        }
    }
    if worst == 0 {
        return Ok(ExitCode::Success);
    }
    ExitCode::from_code(worst).map_or_else(|| Err(crate::error::Passthrough::raise(worst)), Ok)
}

/// Spawn one graph node. WHAT A HOOK PUBLISHED REACHES THE NODE (5 Dec): run
/// in the hook's own process, the graph hands its children the pairs the hook
/// would have put in a spawned graph's environment.
async fn spawn_node(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    argv: &[String],
    settings: &crate::config_model::ExecConfig,
    report: &mut dyn Write,
) -> Result<ExitCode> {
    let root = crate::git::repo_root(root)?;
    let mut published = cache.published().to_vec();
    // A NODE OF A GRAPH ALREADY RUNNING (#1276): its `step run` runs in place,
    // never as a lap of its own; a git hook's graph runs in the checkout.
    published.push((GRAPH_NODE.to_owned(), String::from("1")));
    crate::exec::run_in_with_env_on(cache, &root, argv, settings, &published, report).await
}

/// Set on every node a graph spawns: the `step run` it starts is that graph's
/// node, run in place, never a filtered lap of its own (#1276).
pub const GRAPH_NODE: &str = "BATTEN_GRAPH_NODE";

/// The code a skipped row is recorded under: never a code a child exits with,
/// so the red list can tell a row that ran and failed from one that never ran.
const SKIPPED: i32 = -1;

/// A keyed node answered in this process: its code and pointer, or `None`
/// when it must spawn.
///
/// A HIT IS ANSWERED IN THIS PROCESS (2026-12-05): the child `step run` asks
/// `answer_before_running` first and exits on a hit, so spawning it bought a
/// second engine start, config load and tree read per row (6 execve on an
/// all-hit pre-push, 269.6 ms measured). Only a miss spawns.
fn answered_in_process(
    cache: &crate::run_cache::ParseCache,
    row: &Step,
    narrowed: Option<&[String]>,
) -> Option<(i32, Option<String>)> {
    let Ok(Resolved::Run(command)) =
        resolve_command(cache, cache.cwd(), &row.id, narrowed.unwrap_or_default())
    else {
        return None;
    };
    let mut said = Vec::new();
    let Some(done) =
        answer_before_running(cache, cache.cwd(), &row.id, &[], &command, None, &mut said)
    else {
        // A MISS LEAVES THE BASE LINE TO THE RUN (17 Dec, B2, E2): the ask
        // marked the step's base reported and its lines go unsaid, so the
        // run that follows found it reported and the lap counted no key.
        // Saying the ask's lines instead counted its keyed miss twice (B16,
        // P2): the run says them all.
        if let Ok(mut reported) = cache.memo::<crate::step::StepMemo>().base_reported.lock() {
            reported.remove(&row.id);
        }
        return None;
    };
    let _ = cache.stderr().write_all(&said);
    let code = match done {
        Ok(code) => code.code(),
        Err(error) => error
            .downcast_ref::<crate::error::Passthrough>()
            .map_or(ExitCode::Internal.code(), |carried| carried.0),
    };
    if code == 0 {
        record_pass(cache, cache.stores(), cache.cwd(), &row.id);
        return Some((code, None));
    }
    // A RED ANSWERED IN PROCESS KEEPS ITS POINTER (CLOUD-3050): a failure
    // receipt names the streams of the run that failed, and `say_failure`
    // wrote them into `said`. Returning `None` here left the verdict line `-`,
    // so a lap's red named no log at all. `verdict_line` keeps only the
    // `<stream>:<handle>` fields.
    Some((code, Some(String::from_utf8_lossy(&said).into_owned())))
}

/// One group of [`run_graph`]: its rows, run as child processes, against the
/// codes every earlier group left in `done`.
/// The graph's `wait step <id>` line, flushed before the node starts, and the
/// same wait in the recorder's ledger.
fn say_waiting(cache: &crate::run_cache::ParseCache, root: &Path, id: &str) {
    {
        let mut out = cache.stderr().lock();
        let _ = writeln!(out, "step graph: wait step {id}");
        let _ = out.flush();
    }
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        &format!("step {id}"),
    );
}

/// The engine a graph's node runs with. A GRAPH RUN IN PROCESS NAMES ITS ENGINE
/// (CLOUD-2904): inside a library caller this process's executable is the
/// caller's, so a published `BATTEN_BIN` is read first. Only an in-process
/// publish carries one; a spawned graph is its own engine. THEN THE
/// ENVIRONMENT'S `BATTEN_BIN`, BEFORE THIS EXECUTABLE (#1276), as
/// [`running_engine`] reads it: a test harness spawned as the engine ran its
/// whole suite per node.
fn node_engine(cache: &ParseCache) -> Option<String> {
    cache
        .published_var("BATTEN_BIN")
        .or_else(|| cache.env().var("BATTEN_BIN"))
        .or_else(|| {
            crate::own_image::named_image()
                .ok()
                .map(|path| path.to_string_lossy().into_owned())
        })
}

fn graph_phase<'a>(
    (cache, run_suite): (&'a ParseCache, &'a RunSuite),
    root: &'a Path,
    group: &str,
    rows: &[&'a Step],
    (jobs, range): (Option<std::num::NonZeroUsize>, Option<&'a (String, String)>),
    done: &mut BTreeMap<String, i32>,
    err: &mut dyn Write,
) -> Scheduled {
    let bound = jobs.map_or(usize::MAX, std::num::NonZeroUsize::get);
    let run = |row: &'a Step| -> RowRun<'a> {
        Box::pin(async move {
            let mut settings = crate::config_model::ExecConfig::DEFAULT;
            settings.tee = true;
            // A KEYED ROW IS ANSWERED THROUGH ITS RECEIPT (CLOUD-2974): the node
            // is this engine's own `step run <id>`, a hit or a run and a record.
            // A `${FILES}` row whose set is empty starts nothing and passes.
            let takes_files = row
                .run
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|element| element == FILES);
            // A GIT HOOK'S RANGE NARROWS `${FILES}` TO WHAT THE COMMIT CHANGES
            // (CLOUD-2974): handed no paths, a row reads every tracked file its
            // inputs select, which measured 2,576 ms for `merge-conflict-markers`
            // on a one-file commit.
            let narrowed = range
                .filter(|_| takes_files)
                .and_then(|(from, to)| changed_files(cache, root, row, from, to));
            let selected = narrowed
                .clone()
                .or_else(|| takes_files.then(|| files_of(cache, root, row)).flatten());
            if row.is_keyed() && takes_files && selected.as_ref().is_some_and(Vec::is_empty) {
                record_pass(cache, cache.stores(), root, &row.id);
                return (0, Some(String::from(NO_FILES)));
            }
            if row.is_keyed()
                && let Some(answered) = answered_in_process(cache, row, narrowed.as_deref())
            {
                return answered;
            }
            let engine = || node_engine(cache);
            let argv = if row.is_keyed() {
                let Some(engine) = engine() else {
                    // A NODE THAT NEVER SPAWNED STILL NAMES WHY (#1276): its verdict
                    // line carries `-`, so this line is the only pointer it has.
                    not_run(cache, &row.id, "no engine to run it with");
                    return (ExitCode::Internal.code(), None);
                };
                let mut argv = vec![engine, "step".into(), "run".into(), row.id.clone()];
                if let Some(paths) = &narrowed {
                    argv.push("--".into());
                    argv.extend(paths.iter().cloned());
                }
                argv
            } else {
                let var = |name: &str| env_var(cache, root, name);
                let pinned = || {
                    crate::engine::pinned_path(&cache.env(), root, &Overrides::default())
                        .ok()
                        .flatten()
                };
                match expand_run(
                    row.run.as_deref().unwrap_or_default(),
                    narrowed.as_deref().unwrap_or_default(),
                    &var,
                    &engine,
                    &pinned,
                ) {
                    Ok(argv) => argv,
                    Err(error) => {
                        not_run(
                            cache,
                            &row.id,
                            &format!("its `run` did not expand: {error}"),
                        );
                        return (ExitCode::Usage.code(), None);
                    }
                }
            };
            // THE EXEC REPORT IS KEPT FOR ITS CAPTURE HANDLES (CLOUD-2838): the
            // pointer a node's verdict line carries ([`logged`]).
            let mut report = Vec::new();
            // EVERY WAIT IS NAMED BEFORE IT STARTS (conformance T1): a node whose
            // command never returns leaves this as the record's last line, so a
            // reader knows which unit holds the lap without a timer ending it.
            say_waiting(cache, root, &row.id);
            // A NON-ZERO CHILD ARRIVES AS A `Passthrough` carrying its own code,
            // which may sit outside the §7 table; anything else is a spawn that
            // never decided, which is internal.
            let whole = narrowed.is_none();
            let ran = run_node(
                (cache, run_suite),
                root,
                row,
                whole,
                &argv,
                &settings,
                &mut report,
            )
            .await;
            let code = node_code(cache, &row.id, ran, &mut report);
            // A NODE THAT EXITS 0 PASSED AT THIS TREE (CLOUD-2788), schedule-only
            // nodes included: they take no receipt, and `step cover` reads this.
            if code == 0 {
                record_pass(cache, cache.stores(), root, &row.id);
                // A PASSED NODE'S RECEIPT LEAVES AS IT LANDS (conformance A8):
                // another container laping this head reuses it while this group
                // still runs. The drainer coalesces the wakes; the group end's
                // `export_now` below still waits for every row to be pushed.
                if crate::land::in_this_lap(cache.cwd(), &cache.env())
                    && let Ok(root) = crate::git::repo_root(cache.cwd())
                {
                    crate::land::receipts::export_soon(cache, &root);
                }
            }
            (code, logged_or_said(cache, &row.id, code, &report))
        })
    };
    let mut emit = |line: String| {
        let _ = writeln!(err, "step graph: {line}");
        let _ = err.flush();
    };
    schedule(cache, group, rows, bound, done, &run, &mut emit)
}

/// THE RUN'S OWN ACCOUNT ON A RED (F5, 17 Dec): its exec lines (how it ended,
/// where its bytes went) were kept only in the failure record, so a red that
/// exited 3 in 70 ms named no cause anywhere a reader looks.
fn say_exec_lines(report: &[u8], err: &mut dyn Write) {
    for line in String::from_utf8_lossy(report).lines() {
        let _ = writeln!(err, "exec report: {line}");
    }
}

/// A node's exit code from its run: a child's own code, carried, or internal
/// for an error inside the engine, which is said on stderr and in `report`.
/// AN ERROR NAMES ITS CAUSE (F5, 17 Dec): a node that failed inside the
/// engine exited 3 with its error dropped, so the red's capture held only
/// the step's own lines.
fn node_code(
    cache: &crate::run_cache::ParseCache,
    step: &str,
    ran: Result<ExitCode>,
    report: &mut Vec<u8>,
) -> i32 {
    match ran {
        Ok(code) => code.code(),
        Err(error) => {
            let carried = error.downcast_ref::<crate::error::Passthrough>();
            if carried.is_none() {
                let said = format!("step graph: {step} failed: {error:#}\n");
                let _ = cache.stderr().write_all(said.as_bytes());
                report.extend_from_slice(said.as_bytes());
            }
            carried.map_or(ExitCode::Internal.code(), |carried| carried.0)
        }
    }
}

/// A node's run (CLOUD-2904): in process through the installed [`NodeRunner`]
/// where the graph runs in process (a published `BATTEN_BIN`) and the node is
/// keyed and handed no paths, its lines echoed to stderr; else spawned, as
/// every node of a spawned graph is.
async fn run_node(
    (cache, run_suite): (
        &crate::run_cache::ParseCache,
        &crate::mutate::schema::RunSuite,
    ),
    root: &Path,
    row: &Step,
    unnarrowed: bool,
    argv: &[String],
    settings: &crate::config_model::ExecConfig,
    report: &mut dyn Write,
) -> Result<ExitCode> {
    // IN PROCESS IS A PUBLISHED ENGINE OR A LAP SCOPE (#1276): a library
    // caller that scoped its lap and published nothing spawned each keyed
    // node instead of answering it here.
    let in_process = cache.published_var("BATTEN_BIN").is_some() || cache.lap_env().is_some();
    let runner = in_process
        .then(|| NODE_RUNNER.get().copied())
        .flatten()
        .filter(|_| row.is_keyed() && unnarrowed);
    let Some(runner) = runner else {
        return spawn_node(cache, root, argv, settings, report).await;
    };
    // AN IN-PROCESS NODE IS AWAITED ON THE GRAPH'S RUNTIME (CLOUD-3135): the
    // step's body is one future, so the graph's other rows take their turns at
    // its awaits, never on a blocking thread around a nested `block_on`. AN
    // UNWIND STAYS THE NODE'S: an armed stop recorded itself on the run's
    // environment, where the graph re-raises it.
    let mut lines = Vec::new();
    let ran = Unwinding(runner(cache, run_suite, root, &row.id, &mut lines))
        .await
        .map_err(|_panic| anyhow::anyhow!("step graph: the in-process node panicked"))?;
    let _ = cache.stderr().write_all(&lines);
    // AN IN-PROCESS NODE'S LINES ARE STORED AS A SPAWNED NODE'S ARE (A7): its
    // graph line points at them, where the lap's reader finds the step's own
    // words; echoed only, a red read `-` and named no cause.
    let stored = crate::git::repo_root(root).ok().and_then(|root| {
        crate::capture::store(
            cache,
            cache.files(),
            &root,
            crate::capture::Stream::Stderr,
            &lines,
        )
        .ok()
    });
    if let Some(capture) = stored {
        let _ = writeln!(
            report,
            "exec: stderr {} byte(s) {}",
            lines.len(),
            capture.handle()
        );
    }
    ran
}

/// A future whose unwind is its output's `Err`, as a joined thread's is: an
/// awaited node that panics ends the node, never the graph's runtime.
struct Unwinding<F>(F);

impl<F: std::future::Future + Unpin> std::future::Future for Unwinding<F> {
    type Output = std::thread::Result<F::Output>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let inner = &mut self.0;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            std::pin::Pin::new(inner).poll(cx)
        })) {
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Ok(std::task::Poll::Ready(output)) => std::task::Poll::Ready(Ok(output)),
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    }
}

/// The library's `step run <id>`, for a node a graph run in process runs in
/// process (CLOUD-2904): installed by the library, so this module never names
/// the verb's caller. A FUTURE, awaited on the graph's runtime (CLOUD-3135).
pub type NodeRunner = for<'run> fn(
    &'run crate::run_cache::ParseCache,
    &'run crate::mutate::schema::RunSuite,
    &'run Path,
    &'run str,
    &'run mut Vec<u8>,
) -> NodeRun<'run>;

/// One in-process node's run, as [`NodeRunner`] starts it.
pub type NodeRun<'run> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<ExitCode>> + 'run>>;

/// [`run_step`] on the runtime the caller is already driving: the body an
/// in-process node awaits (CLOUD-3135).
///
/// # Errors
///
/// As [`run_step`].
pub async fn run_step_on(
    cache: &crate::run_cache::ParseCache,
    run_suite: &crate::mutate::schema::RunSuite,
    step: &str,
    (args, shards): (&[String], Option<u32>),
    command: &[String],
    watched: Option<&Path>,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let wall = cache.clock().mark();
    let code = run_step_once(
        (cache, run_suite),
        cache.cwd(),
        step,
        (args, shards),
        command,
        watched,
        err,
    )
    .await;
    settled(
        cache,
        cache.memo::<crate::step::StepMemo>(),
        step,
        &wall,
        code,
        err,
    )
}

// PROCESS-WIDE: a function table the binary installs once at startup, the same for every run
/// The installed [`NodeRunner`], if any.
static NODE_RUNNER: std::sync::OnceLock<NodeRunner> = std::sync::OnceLock::new();

/// Install the [`NodeRunner`]; a second install keeps the first.
pub fn install_node_runner(runner: NodeRunner) {
    let _ = NODE_RUNNER.set(runner);
}

/// The line a spawned node that failed with no capture handle owes its red
/// (#1276): its verdict line carries `-`, so the exec report's tail (bounded
/// to its last 8 lines) is the only cause it can name. `None` when it passed
/// or has a pointer.
/// A node's capture pointer ([`logged`]), and where a red has none, its
/// [`unlogged_red`] line said on stderr so the red still names a cause.
/// A graph node's verdict line from its exec `report`, as the graph composes
/// it: [`logged_or_said`] then [`verdict_line`] (CLOUD-2904). The seam a case
/// drives with exec's own report, over a drain budget its event needs.
#[doc(hidden)]
#[must_use]
pub fn node_verdict(
    cache: &crate::run_cache::ParseCache,
    group: &str,
    id: &str,
    code: i32,
    seconds: f64,
    report: &[u8],
) -> String {
    verdict_line(
        group,
        id,
        code,
        seconds,
        logged_or_said(cache, id, code, report).as_deref(),
    )
}

fn logged_or_said(
    cache: &crate::run_cache::ParseCache,
    id: &str,
    code: i32,
    report: &[u8],
) -> Option<String> {
    let log = logged(report);
    if let Some(line) = unlogged_red(id, code, log.is_some(), report) {
        let _ = writeln!(cache.stderr().lock(), "{line}");
    }
    log
}

fn unlogged_red(id: &str, code: i32, has_pointer: bool, report: &[u8]) -> Option<String> {
    if code == 0 || has_pointer {
        return None;
    }
    let text = String::from_utf8_lossy(report);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(8)..].join(" | ");
    let tail = if tail.is_empty() {
        "nothing"
    } else {
        tail.as_str()
    };
    Some(format!(
        "step graph: {id} exit {code} left no capture — its exec report said: {tail}"
    ))
}

/// Says on stderr why graph node `id` never spawned: its verdict line
/// carries `-`, so this is the only pointer it has (#1276).
fn not_run(cache: &crate::run_cache::ParseCache, id: &str, why: &str) {
    let _ = writeln!(cache.stderr().lock(), "step graph: {id} not run — {why}");
}

/// A node's verdict line as it ends (CLOUD-2838), after `step graph: `:
/// `<ok|red> <group> <id> <exit> <seconds> <pointer>`. The pointer is the
/// node's capture handles joined by `,`, so it stays one field, or `-`.
fn verdict_line(group: &str, id: &str, code: i32, seconds: f64, log: Option<&str>) -> String {
    let verdict = if code == 0 { "ok" } else { "red" };
    // ONLY `<stream>:<handle>` FIELDS (CLOUD-2838): `logged` takes the last
    // field of any `exec: … byte(s) …` line, and a held pipe's line ends in
    // `open`, which is no handle and must never reach the pointer.
    let handles: Vec<&str> = log
        .unwrap_or_default()
        .split_whitespace()
        .filter(|field| {
            field.split_once(':').is_some_and(|(stream, handle)| {
                matches!(stream, "stdout" | "stderr") && !handle.is_empty()
            })
        })
        .collect();
    let pointer = if log == Some(NO_FILES) {
        String::from(NO_FILES)
    } else if handles.is_empty() {
        String::from("-")
    } else {
        handles.join(",")
    };
    format!("{verdict} {group} {id} {code} {seconds:.3} {pointer}")
}

/// What a scheduled graph did: a pointer line per node, the most rows that ran
/// at once, and the worst code.
struct Scheduled {
    lines: Vec<String>,
    /// Each skipped row's `(<dependency> red|not run)`, as decided when it
    /// was skipped (CLOUD-2904): by the closing list a later group may have
    /// run the dependency.
    because: BTreeMap<String, String>,
    peak: usize,
    worst: i32,
}

/// One row's run on the graph's runtime: its code and capture pointer.
type RowRun<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = (i32, Option<String>)> + 'a>>;

/// Run `rows` as a dependency graph with at most `bound` at once, each through
/// `run`, recording each row's code in `done`. Each row's [`verdict_line`]
/// goes to `emit` the moment its run returns. A `depends_on` names a row of
/// its own group (the step table refuses any other at load). Pure over `run`,
/// so the order, the bound and the skips are testable without a process.
///
/// EVERY ROW IN FLIGHT IS A FUTURE ON ONE RUNTIME (CLOUD-3135), never a thread
/// per row: a spawned row awaits its child there, and a row run in process is
/// the runtime's blocking pool's ([`run_node`]).
fn schedule<'a>(
    cache: &crate::run_cache::ParseCache,
    group: &str,
    rows: &[&'a Step],
    bound: usize,
    done: &mut BTreeMap<String, i32>,
    run: &dyn Fn(&'a Step) -> RowRun<'a>,
    emit: &mut dyn FnMut(String),
) -> Scheduled {
    // EACH ROW BY ITS POSITION, and what runs is the SET of positions in
    // flight, never a count (CLOUD-2789): a count a change stops decrementing
    // left the loop waiting on an arrival nothing would ever send, which hung
    // the suite instead of failing a case.
    let mut waiting: Vec<(usize, &'a Step)> = rows.iter().copied().enumerate().collect();
    let mut lines = Vec::new();
    let mut because = BTreeMap::new();
    let mut peak = 0_usize;
    let mut worst = 0_i32;
    let Ok(runtime) = batten_ambient::runtime::shared() else {
        for (_, row) in waiting {
            lines.push(format!("{} skipped (no runtime)", row.id));
            because.insert(row.id.clone(), String::from("(no runtime)"));
            done.insert(row.id.clone(), SKIPPED);
        }
        return Scheduled {
            lines,
            because,
            peak,
            worst: ExitCode::Internal.code(),
        };
    };
    runtime.block_on(async {
        let mut running: Vec<(usize, &'a Step, batten_ambient::clock::Mark, RowRun<'a>)> =
            Vec::new();
        loop {
            // A ROW WHOSE DEPENDENCY FAILED NEVER STARTS, and neither does any
            // row waiting on it: repeat until no skip uncovers another.
            // A dependency outside this group that no earlier group recorded
            // never will (CLOUD-2904): waiting on it would leave the row
            // unrecorded, so it is skipped as not run.
            while let Some((at, dependency, how)) =
                waiting.iter().enumerate().find_map(|(at, (_, row))| {
                    row.depends_on.iter().find_map(|dependency| {
                        match done.get(dependency.as_str()) {
                            Some(0) => None,
                            Some(_) => Some((at, dependency.clone(), "failed")),
                            None if rows.iter().any(|other| other.id == *dependency) => None,
                            None => Some((at, dependency.clone(), "not run")),
                        }
                    })
                })
            {
                let (_, row) = waiting.remove(at);
                lines.push(format!("{} skipped ({dependency} {how})", row.id));
                // A SKIPPED ROW IS ONE OF THE GRAPH'S REDS, counted here.
                crate::lap_counts::to_supervisor(
                    cache,
                    Some("-"),
                    crate::lap_counts::Field::Red,
                    1,
                );
                let reason = if how == "failed" { "red" } else { how };
                because.insert(row.id.clone(), format!("({dependency} {reason})"));
                done.insert(row.id.clone(), SKIPPED);
            }
            // A STOP REACHED ON ANY THREAD ENDS THE LAP (CLOUD-2904): nothing
            // more starts, and what is in flight drains (no lock outlives the
            // stop) before the graph unwinds with it.
            if cache.env().stops().pending() {
                waiting.clear();
            }
            while running.len() < bound {
                let Some(at) = waiting.iter().position(|(_, row)| {
                    row.depends_on
                        .iter()
                        .all(|dependency| done.get(dependency.as_str()) == Some(&0))
                }) else {
                    break;
                };
                let (position, row) = waiting.remove(at);
                running.push((position, row, cache.clock().mark(), run(row)));
                peak = peak.max(running.len());
            }
            if running.is_empty() {
                break;
            }
            // THE FIRST ROW TO ANSWER, whichever it is: every row in flight is
            // polled on each wake.
            let (at, (code, log)) = std::future::poll_fn(|cx| {
                running
                    .iter_mut()
                    .enumerate()
                    .find_map(|(at, (_, _, _, row))| {
                        match std::future::Future::poll(row.as_mut(), cx) {
                            std::task::Poll::Ready(answer) => Some((at, answer)),
                            std::task::Poll::Pending => None,
                        }
                    })
                    .map_or(std::task::Poll::Pending, std::task::Poll::Ready)
            })
            .await;
            let (_, row, started, _) = running.swap_remove(at);
            let seconds = started.elapsed().as_secs_f64();
            let id = row.id.as_str();
            emit(verdict_line(group, id, code, seconds, log.as_deref()));
            // THE LAP'S RED COUNT IS THE GRAPH'S (10 Dec, lap on `dfc4445`:
            // `red=4` beside seven reds that ran): a step killed before it
            // could report, or refused by its trace lint, is red here and
            // nowhere else. Counted under no step, so no ledger row moves.
            if code != 0 {
                crate::lap_counts::to_supervisor(
                    cache,
                    Some("-"),
                    crate::lap_counts::Field::Red,
                    1,
                );
            }
            lines.push(format!("{id} ran {code} {seconds:.3}"));
            worst = worst.max(code);
            done.insert(id.to_owned(), code);
        }
    });
    Scheduled {
        lines,
        because,
        peak,
        worst,
    }
}

/// The run time a receipt recorded: the `<n>ms` field of its first line, or
/// `None` for a receipt written before it carried one.
fn recorded_millis(body: &str) -> Option<u64> {
    body.lines()
        .next()?
        .split_whitespace()
        .find_map(|field| field.strip_suffix("ms")?.parse().ok())
}

/// `stage <step> <hit|ran> <seconds>`: one line per step, a count and never a
/// payload (rule 4), so a lap's log answers what each stage cost (CLOUD-2776).
/// A receipt too old to say is `-`.
fn stage_line(step: &str, how: &str, millis: Option<u64>) -> String {
    let seconds = millis.map_or_else(
        || String::from("-"),
        |millis| format!("{}.{:03}", millis / 1000, millis % 1000),
    );
    format!("stage {step} {how} {seconds}")
}

/// The digest `enforce --half tree --inputs-digest` prints when run in `dir`,
/// taken in-process: what the `[[step]]` cache keys that tool line on without
/// spawning a build and a policy load for it (step 17, this module).
///
/// # Errors
///
/// As [`tree_inputs_digest`].
pub fn tree_inputs_digest_in(cache: &crate::run_cache::ParseCache, dir: &Path) -> Result<String> {
    tree_inputs_digest(cache, &batten_core::roots::anchor_at(cache.files(), dir))
}

/// The digest `run_inputs_digest` prints.
///
/// # Errors
///
/// When the baseline's path does not resolve under `root`.
pub fn tree_inputs_digest(cache: &crate::run_cache::ParseCache, root: &Path) -> Result<String> {
    fn frame(hasher: &mut blake3::Hasher, label: &str, bytes: Option<&[u8]>) {
        hasher.update(label.as_bytes());
        hasher.update(b"\0");
        match bytes {
            Some(bytes) => {
                hasher.update(&(bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
            }
            None => {
                hasher.update(b"none");
            }
        }
        hasher.update(b"\n");
    }
    // THROUGH THE RUN'S FILESYSTEM (AU31): every out-of-tree input this digest
    // folds is read where the run's other readers read it.
    let files = cache.files();
    let read = |path: Option<std::path::PathBuf>| {
        path.and_then(|path| {
            files
                .open(&path)
                .and_then(crate::fsio::stream::whole_bytes_of)
                .ok()
        })
    };
    let mut hasher = blake3::Hasher::new();
    frame(
        &mut hasher,
        "baseline",
        read(crate::baseline::path(cache, files, root)?).as_deref(),
    );
    let mut records: Vec<(String, Vec<u8>)> =
        crate::admission::store_dir(files, &cache.env(), root)
            .ok()
            .and_then(|dir| files.list(&dir).ok().map(|names| (dir, names)))
            .into_iter()
            .flat_map(|(dir, names)| names.into_iter().map(move |name| (dir.join(&name), name)))
            .filter(|(path, _)| path.extension().is_some_and(|ext| ext == "json"))
            .filter_map(|(path, name)| Some((name, read(Some(path))?)))
            .collect();
    records.sort();
    frame(
        &mut hasher,
        "admissions",
        Some(&(records.len() as u64).to_le_bytes()),
    );
    for (name, bytes) in &records {
        frame(&mut hasher, &format!("admission {name}"), Some(bytes));
    }
    for rev in ["HEAD", "HEAD^2"] {
        let blocks = crate::git::commit_record(&cache.env(), root, rev)
            .ok()
            .map(|record| {
                let mut text = String::new();
                for block in crate::admission::blocks(&record.body) {
                    text.push_str(&block.claimed);
                    text.push('\t');
                    text.push_str(&crate::admission::canonical(&block.binding));
                    text.push('\n');
                }
                text
            });
        frame(
            &mut hasher,
            &format!("blocks {rev}"),
            blocks.as_deref().map(str::as_bytes),
        );
    }
    // The recorder stores the tree half reads (CLOUD-2329): exactly what the
    // run is handed, so a moved record re-keys the half.
    frame(
        &mut hasher,
        "records",
        crate::recorder::recorded_for_digest(cache, root)
            .as_deref()
            .map(str::as_bytes),
    );
    frame(
        &mut hasher,
        "secret-key",
        read(crate::secrets::key_path(cache, root).ok()).as_deref(),
    );
    frame(
        &mut hasher,
        crate::resolve::LOCAL_CONFIG_FILE,
        read(Some(root.join(crate::resolve::LOCAL_CONFIG_FILE))).as_deref(),
    );
    for name in crate::resolve::SETTINGS
        .iter()
        .filter_map(|setting| setting.env)
    {
        let value = cache.env().var(name).map(std::ffi::OsString::from);
        frame(
            &mut hasher,
            name,
            value.as_ref().map(|value| value.as_encoded_bytes()),
        );
    }
    Ok(hasher.finalize().to_hex().to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    /// Fails by: a commit's ancestry walked again by a later step of the run
    /// (its history gone, the second walk reads nothing), a walk handed to
    /// another run, or a walk that read nothing kept as the answer.
    #[test]
    fn a_commits_ancestry_is_walked_once_a_run() {
        let dir = crate::scratch::scratch("step-walk-once");
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::write(dir.join("a.md"), "").unwrap();
        crate::gitwrite::commit_paths(&dir, &["a.md".to_owned()], "chore: seed").unwrap();
        let env = batten_ambient::host::HostEnv::default().sealed();
        let head = crate::git::resolve_ref(&env, &dir, "HEAD")
            .unwrap()
            .unwrap();
        let run = || crate::run_cache::ParseCache::off().with_host_env(env.clone());
        let (one, two) = (run(), run());
        let objects = dir.join(".git").join("objects");
        let away = dir.join("objects-away");
        std::fs::rename(&objects, &away).unwrap();
        assert!(super::walked_once(&two, &dir, head.clone()).is_empty());
        std::fs::rename(&away, &objects).unwrap();
        let walked = vec![head.clone()];
        assert_eq!(super::walked_once(&one, &dir, head.clone()), walked);
        assert_eq!(super::walked_once(&two, &dir, head.clone()), walked);
        std::fs::rename(&objects, &away).unwrap();
        assert_eq!(super::walked_once(&one, &dir, head.clone()), walked);
        assert!(super::walked_once(&run(), &dir, head).is_empty());
    }

    /// A TREE'S INPUTS DIGEST READS ITS COMMITS UNDER THE RUN'S CEILING (27
    /// Dec, CLOUD-2904 AU30): a run fenced above the checkout cannot read
    /// `HEAD`, so its digest is not the open run's.
    ///
    /// Fails by: the commit records read under the process slot — both runs
    /// read `HEAD`, and the digests agree.
    #[test]
    fn a_trees_digest_reads_its_commits_under_the_runs_ceiling() {
        let dir = crate::scratch::scratch("step-digest-ceiling");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let nested = dir.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("c.md"), "").unwrap();
        crate::gitwrite::commit_paths(&dir, &["a/b/c.md".to_owned()], "chore: seed").unwrap();
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            dir.join("a").display().to_string(),
        );
        let digest = |env: batten_ambient::host::HostEnv| {
            let cache = crate::run_cache::ParseCache::off().with_host_env(env);
            super::tree_inputs_digest(&cache, &nested).unwrap()
        };
        assert_ne!(
            digest(open),
            digest(fenced),
            "a run fenced above the checkout reads no commit"
        );
    }

    /// THE HOST A RECORD IS SCOPED TO IS THE RUN'S (AU30): two runs stating
    /// different host overrides digest the same step run differently, and a
    /// run stating none digests it as the compiled host, whatever the
    /// process's own environment holds.
    ///
    /// Fails by: the override read back from the process slot, where neither
    /// run's statement is set, so all three digests agree.
    #[test]
    fn a_records_host_is_read_from_the_runs_environment() {
        let digest = |env: batten_ambient::host::HostEnv| {
            let cache = crate::run_cache::ParseCache::off().with_host_env(env);
            run_digest(&cache, &[String::from("a")], &[String::from("b")], None)
        };
        let stated = |triple: &str| {
            digest(batten_ambient::host::HostEnv::default().set(super::HOST_OVERRIDE_ENV, triple))
        };
        let unstated =
            digest(batten_ambient::host::HostEnv::default().unset(super::HOST_OVERRIDE_ENV));
        let one = stated("one-unknown-triple");
        let two = stated("two-unknown-triple");
        assert_ne!(one, two, "each run's own override scopes its record");
        assert_ne!(one, unstated);
        assert_ne!(two, unstated);
    }

    /// Fails by: the flaky mark held process-wide, so a step in the same
    /// in-process lap as one that read a flaky key is held not green too; or
    /// a mark not taken by its read, so the step's next run is held as well.
    #[test]
    fn a_flaky_mark_is_its_own_steps_and_taken_once() {
        let cache = crate::run_cache::ParseCache::off();
        let memo = cache.memo::<crate::step::StepMemo>();
        memo.conflicted
            .lock()
            .unwrap()
            .insert("flaky-step".to_owned());
        assert!(
            !super::conflicted(
                crate::run_cache::ParseCache::off().memo::<crate::step::StepMemo>(),
                "flaky-step"
            ),
            "another run's step is not held for this run's flaky key"
        );
        assert_eq!(
            (
                super::conflicted(memo, "other-step"),
                super::conflicted(memo, "flaky-step"),
                super::conflicted(memo, "flaky-step"),
            ),
            (false, true, false)
        );
    }

    /// A run's step counts are its own (CLOUD-2904 AU30): a record written,
    /// a base line said and a key timed in one run reach no other run.
    ///
    /// Fails by: the records, base or key-time bookkeeping held process-wide,
    /// so a second in-process run reports the first one's `records=`, finds
    /// its base already said, or stamps the first one's key cost.
    #[test]
    fn a_runs_step_counts_are_its_own() {
        let cache = crate::run_cache::ParseCache::off();
        let another = crate::run_cache::ParseCache::off();
        cache
            .memo::<crate::step::StepMemo>()
            .records
            .lock()
            .unwrap()
            .insert(b"unit\0head\0run".to_vec());
        let mut said = Vec::new();
        super::base_counters(
            &cache,
            cache.memo::<crate::step::StepMemo>(),
            &mut said,
            "unit",
            "step counters keys=1",
        );
        super::base_keyed(cache.memo::<crate::step::StepMemo>(), "unit", true);
        cache
            .memo::<crate::step::StepMemo>()
            .key_millis
            .store(7, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            super::records_line(another.memo::<crate::step::StepMemo>(), "unit"),
            "step counters records=0",
            "another run reports none of this run's records"
        );
        let mut another_said = Vec::new();
        super::base_counters(
            &cache,
            another.memo::<crate::step::StepMemo>(),
            &mut another_said,
            "unit",
            "step counters keys=1",
        );
        assert!(
            !another_said.is_empty(),
            "another run says its own base line"
        );
        assert!(
            !super::take_base_keyed(another.memo::<crate::step::StepMemo>(), "unit"),
            "another run's base did not key"
        );
        assert_eq!(
            another
                .memo::<crate::step::StepMemo>()
                .key_millis
                .load(std::sync::atomic::Ordering::SeqCst),
            u64::MAX,
            "another run formed no key"
        );
        assert_eq!(
            super::records_line(cache.memo::<crate::step::StepMemo>(), "unit"),
            "step counters records=1"
        );
        assert!(super::take_base_keyed(
            cache.memo::<crate::step::StepMemo>(),
            "unit"
        ));
    }

    /// Fails by: a key taken by another digest than BLAKE3, which scheme 6
    /// names (CLOUD-2904): a SHA-256 key would read every receipt of this
    /// scheme as another key's.
    #[test]
    fn a_key_is_the_blake3_of_its_material() {
        assert_eq!(
            (key_of("material"), SCHEME),
            (blake3::hash(b"material").to_hex().to_string(), 6)
        );
    }

    /// Fails by: the `--raw` config line answered from a record kept for other
    /// bytes, so an edited authority keyed as the old one (CLOUD-2904); or an
    /// answer that is not the derivation's own.
    #[test]
    fn the_raw_config_line_is_its_bytes_derivation_kept_by_content() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let stores = batten_facts::unit_store::InMemory::over(memory.clone());
        let root = memory.scratch("step-config-raw");
        let one = "engine = \"1\"\n[[step]]\nid = \"a\"\nrun = [\"true\"]\n";
        let two = "engine = \"1\"\n[[step]]\nid = \"b\"\nrun = [\"true\"]\n";
        let derived = |text: &str| {
            crate::config::config_raw(text).map(|raw| format!("config raw {}", key_of(&raw)))
        };
        // Each text under its own blob id; a hit reads no bytes at all.
        let first = config_raw_said(
            &batten_ambient::host::HostEnv::default(),
            &stores,
            &root,
            "blob-one",
            || Some(one.to_owned()),
        );
        let kept = config_raw_said(
            &batten_ambient::host::HostEnv::default(),
            &stores,
            &root,
            "blob-one",
            || None,
        );
        assert_eq!(
            (
                first == derived(one),
                kept == first,
                config_raw_said(
                    &batten_ambient::host::HostEnv::default(),
                    &stores,
                    &root,
                    "blob-two",
                    || { Some(two.to_owned()) }
                ) == derived(two),
                derived(one) != derived(two),
            ),
            (true, true, true, true),
            "each answer is its blob's derivation; a kept one is served unread"
        );
    }

    /// A KEPT CONFIG LINE IS UNDER THE RUN'S STATE ROOT (27 Dec, CLOUD-2904
    /// AU30).
    ///
    /// Fails by: `config_kept` placing its entry under the process's state
    /// root — another run then reads this run's line.
    #[test]
    fn a_kept_config_line_is_under_the_runs_state_root() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("step-config-state-root");
        let stores = batten_facts::unit_store::InMemory::default();
        let run = |data: &str| {
            batten_ambient::host::HostEnv::default()
                .sealed()
                .set("XDG_DATA_HOME", data)
        };
        let (one, other) = (run("/run/one"), run("/run/other"));
        let ask = |env: &batten_ambient::host::HostEnv, said: Option<&str>| {
            config_kept(env, &stores, &root, ("config-parts/1", "blob", &[]), || {
                said.map(str::to_owned)
            })
        };
        assert_eq!(ask(&one, Some("kept")).as_deref(), Some("kept"));
        assert_eq!(
            ask(&one, None).as_deref(),
            Some("kept"),
            "the premise: a run reads back the line it kept"
        );
        assert_eq!(
            ask(&other, None),
            None,
            "another run's state root holds none of this run's lines"
        );
    }

    /// Fails by: a config parts line derived again for a blob and parts already
    /// answered, a parse on every check (CLOUD-2904, promise 3); or one kept
    /// for other parts or other bytes answering this ask.
    #[test]
    fn a_config_parts_line_is_kept_by_blob_and_parts() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let stores = batten_facts::unit_store::InMemory::over(memory.clone());
        let root = memory.scratch("step-config-parts");
        let parts = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let ask = |oid: &str, names: &[String], said: Option<&str>| {
            config_kept(
                &batten_ambient::host::HostEnv::default(),
                &stores,
                &root,
                ("config-parts/1", oid, names),
                || said.map(str::to_owned),
            )
        };
        let (step, rule) = (parts(&["step"]), parts(&["rule"]));
        let first = ask("blob-one", &step, Some("config \"step\" one"));
        assert_eq!(
            (
                ask("blob-one", &step, None) == first,
                ask("blob-one", &rule, None),
                ask("blob-two", &step, None),
            ),
            (true, None, None),
            "a kept answer is served unread; other parts or bytes derive their own"
        );
    }

    /// Fails by: a toolchain line kept under a key that does not move when
    /// its binary is replaced or its pin is edited, so a new toolchain answers
    /// the old version (CLOUD-2904, promise 3); or one that moves with nothing
    /// changed, so every check spawns again.
    #[test]
    fn a_toolchain_line_rekeys_on_a_replaced_binary_or_an_edited_pin() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("step-toolchain-line");
        let rustup = root.join("rustup");
        let bin = rustup.join("toolchains/9.9.9-host/bin");
        memory.create_dir_all_at(&bin).unwrap();
        memory.write_at(bin.join("rustc"), "old").unwrap();
        memory
            .write_at(
                root.join("rust-toolchain.toml"),
                "[toolchain]\nchannel = \"9.9.9\"\n",
            )
            .unwrap();
        let tool = [String::from("rustc"), String::from("-vV")];
        let key = || {
            toolchain_line_in(
                &memory,
                &batten_ambient::host::HostEnv::default(),
                &root,
                &tool,
                &rustup,
            )
            .map(|line| line.key)
        };
        let first = key().expect("a pinned, installed toolchain keys its line");
        let again = key().unwrap();
        memory.write_at(bin.join("rustc"), "a newer build").unwrap();
        let replaced = key().unwrap();
        memory
            .write_at(
                root.join("rust-toolchain.toml"),
                "[toolchain]\nchannel = \"9.9.9\"\ncomponents = [\"clippy\"]\n",
            )
            .unwrap();
        let edited = key().unwrap();
        // THE MANIFEST KEYS BY DEVICE, INODE, SIZE AND NANOSECOND TIMES: a
        // rewrite at the same size, which an mtime-only stamp can miss within
        // its tick, still re-keys.
        let manifest =
            rustup.join("toolchains/9.9.9-host/lib/rustlib/multirust-channel-manifest.toml");
        memory
            .create_dir_all_at(manifest.parent().unwrap())
            .unwrap();
        memory.write_at(&manifest, "v1").unwrap();
        let manifested = key().unwrap();
        memory.write_at(&manifest, "v2").unwrap();
        let rewritten = key().unwrap();
        assert_eq!(
            (
                first == again,
                first == replaced,
                replaced == edited,
                manifested == rewritten
            ),
            (true, false, false, false),
            "unchanged holds; a replaced binary, an edited pin and a same-size \
             manifest rewrite each move the key"
        );
    }

    use super::*;

    /// **A LONG STEP PRINTS PROGRESS BEFORE IT ENDS** (CLOUD-2970 part 11):
    /// a `stage <step> reused …, ran …` line is owed each time another
    /// threshold of cases has finished, and none before; its counts are the
    /// journal's alone.
    ///
    /// THE RULE OVER COUNTS AS DATA (CLOUD-2904): the case compiled a toy crate
    /// of 121 cases, one sleeping three seconds, to read the binary's stderr,
    /// 4.2 s solo. [`progress_due`] is the decision; the watch that feeds it is
    /// [`the_progress_watch_says_what_the_journal_holds`].
    ///
    /// Fails by: a journaled step silent until its one end line, a line said
    /// with fewer finished, one said twice for one threshold, or a count the
    /// journal does not hold.
    #[test]
    fn a_long_step_prints_progress_before_it_ends() {
        let mut printed = 0;
        let mut said = Vec::new();
        for counts in [(0, 1), (1, 2), (1, 3), (2, 3), (2, 4), (2, 7), (2, 8)] {
            said.extend(progress_due(("suite", 4), &mut printed, counts));
        }
        assert_eq!(
            said,
            ["stage suite reused 1, ran 3", "stage suite reused 2, ran 7"],
            "one line a threshold crossed, none before"
        );
        assert!(said.iter().all(|line| !line.contains("remaining")));
    }

    /// The progress watch reads the journal's finishes under the run state and
    /// says the line they owe, then ends when the run does. The finishes are
    /// written and the end signalled before it starts, so its one pass is the
    /// whole case: no clock and no wait.
    ///
    /// Fails by: the watch reading another directory than the journal writes,
    /// saying nothing over finishes it holds, or never ending.
    #[test]
    fn the_progress_watch_says_what_the_journal_holds() {
        progress_watch_says_what_the_journal_holds();
    }

    /// The case's body: the watch exists on Linux alone, so
    /// elsewhere the case is the empty arm below, compiled on every target.
    #[cfg(target_os = "linux")]
    fn progress_watch_says_what_the_journal_holds() {
        let state = crate::fixture_root::fixture_root("step-progress");
        let [hit, spawned] =
            crate::mutate::resume::progress_dirs_in(&batten_fsio::disk::Disk, &state)
                .expect("the dirs");
        std::fs::write(hit.join("case-0"), "").unwrap();
        for n in 1..4 {
            std::fs::write(spawned.join(format!("case-{n}")), "").unwrap();
        }
        let said = std::sync::Mutex::new(Vec::<String>::new());
        // THE RUN HAS ALREADY ENDED: `until` is ready, so the watch's one pass
        // over the journal is the whole case.
        batten_ambient::runtime::shared()
            .expect("a runtime")
            .block_on(watch_progress(
                &batten_fsio::disk::Disk,
                ("suite", 4),
                &state,
                &|line: &str| {
                    said.lock().unwrap().push(line.to_owned());
                },
                std::future::ready(()),
            ));
        assert_eq!(said.into_inner().unwrap(), ["stage suite reused 1, ran 3"]);
    }

    #[cfg(not(target_os = "linux"))]
    fn progress_watch_says_what_the_journal_holds() {}

    /// A STEP REFUSED BEFORE IT RAN MINTS NOTHING (#1276): the authority as it
    /// stands is re-read before the spawn, and a pin this engine is not stops
    /// the step there. A config with no pin is never refused.
    ///
    /// Fails by: the pre-spawn reading dropped or answering `None` for a
    /// mismatched pin, so the command runs into the pin and its refusal is
    /// receipted as a red.
    #[test]
    fn a_pin_this_engine_is_not_is_refused_before_the_spawn() {
        let mismatched = "version = 1\nengine = { release = \"v9.9.9\" }\n";
        assert!(
            pin_refusal(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                mismatched,
                "batten.toml"
            )
            .is_some()
        );
        assert!(
            pin_refusal(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                "version = 1\n",
                "batten.toml"
            )
            .is_none()
        );
    }

    /// A LAP'S WORKTREE IS JUDGED BY ITS OWN PIN (7 Dec, lap 14): the owner
    /// checkout pins an engine this one is not, the linked worktree the step
    /// runs in pins none, and the step is not refused.
    ///
    /// Fails by: the pin read through `repo_root`, which from a linked
    /// worktree is the owner checkout, so an edit there refused the lap.
    #[test]
    fn a_linked_worktree_is_judged_by_its_own_pin() {
        let owner = crate::scratch::scratch("step-pin-worktree").join("owner");
        crate::gitwrite::init_on_main(&owner).expect("a repository");
        std::fs::write(
            owner.join(crate::config_model::CONFIG_FILE),
            "version = 1\n",
        )
        .expect("the authority");
        crate::gitwrite::commit_paths(
            &owner,
            &[crate::config_model::CONFIG_FILE.to_owned()],
            "chore: seed",
        )
        .expect("a commit");
        let (lap, _) = crate::lap_tree::provision(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default().sealed(),
            &owner,
            "HEAD",
        )
        .expect("a lap tree");
        let tree = lap.dir.clone();
        std::fs::write(
            owner.join(crate::config_model::CONFIG_FILE),
            "version = 1\nengine = { release = \"v9.9.9\" }\n",
        )
        .expect("move the owner's pin");
        let mut err = Vec::new();
        assert!(
            pin_moved_under_at(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &tree,
                "s",
                &mut err
            )
            .is_none(),
            "{}",
            String::from_utf8_lossy(&err)
        );
        assert!(
            pin_moved_under_at(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &owner,
                "s",
                &mut err
            )
            .is_some()
        );
    }

    /// An ELF object with `.text`, `.debug_line` and a build-id note, written
    /// at test time (CLOUD-2784 Q4: fixtures are built, never committed).
    fn elf(text: &[u8], debug: &[u8], build_id: &[u8]) -> Vec<u8> {
        use object::write::Object;
        use object::{Architecture, BinaryFormat, Endianness, SectionFlags, SectionKind};
        let mut obj = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let t = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        obj.append_section_data(t, text, 16);
        let d = obj.add_section(Vec::new(), b".debug_line".to_vec(), SectionKind::Debug);
        obj.append_section_data(d, debug, 1);
        let n = obj.add_section(
            Vec::new(),
            b".note.gnu.build-id".to_vec(),
            SectionKind::Note,
        );
        obj.append_section_data(n, build_id, 4);
        obj.section_mut(n).flags = SectionFlags::Elf { sh_flags: 0x2 };
        obj.write().unwrap()
    }

    #[test]
    fn config_ask_reads_raw_alone_and_refuses_raw_with_parts() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let none: &[String] = &[];
        assert_eq!(config_ask(&words(&[])), Some(ConfigAsk::Parts(none)));
        assert_eq!(config_ask(&words(&["--raw"])), Some(ConfigAsk::Raw));
        assert_eq!(config_ask(&words(&["--raw", "forge"])), None);
        assert_eq!(
            config_ask(&words(&["--", "--raw"])),
            Some(ConfigAsk::Parts(&words(&["--raw"])))
        );
        assert_eq!(config_ask(&words(&["--", ""])), None);
        assert_eq!(config_ask(&words(&["forge"])), None);
        let base = "engine = \"1\"\n[[step]]\nid = \"a\"\ngroup = \"x\"\n";
        let raw = |text: &str| crate::config::config_raw(text).unwrap();
        assert_eq!(raw(base), raw(&base.replace("\"1\"", "\"2\"")));
        assert_ne!(raw(base), raw(&base.replace("\"x\"", "\"y\"")));
    }

    /// The named config parts the committed step table narrows its rows to
    /// (CLOUD-2784), each row's list as its `step config --` line names it.
    const NARROWED: [&[&str]; 5] = [
        &["forge"],
        &["forge", "must_land_on"],
        &["forge", "attribution"],
        &[
            "forge",
            "commit",
            "protected",
            "redirect",
            "rule",
            "pattern",
            "ready",
        ],
        &["forge", "rule"],
    ];

    /// Fails by: an edit to a part not moving a row that names it
    /// (`an_edit_to_<part>_moves_<row>`), or an edit to another table moving
    /// one that does not (`an_edit_to_another_table_does_not_move_<row>`), for
    /// every row list of [`NARROWED`] and every part one of them names.
    #[test]
    fn an_edit_to_a_part_moves_exactly_the_rows_that_name_it() {
        let tables = [
            ("forge", "[forge]\nkind = \"github\"\n", "github", "gitlab"),
            (
                "must_land_on",
                "must_land_on = \"origin/main\"\n",
                "main",
                "trunk",
            ),
            (
                "attribution",
                "[attribution]\nidentity_deny = [\"a\"]\n",
                "\"a\"",
                "\"b\"",
            ),
            ("commit", "[commit]\nmax = 72\n", "72", "73"),
            (
                "protected",
                "[[protected]]\npath = \"p\"\n",
                "\"p\"",
                "\"q\"",
            ),
            ("redirect", "[[redirect]]\nfrom = \"f\"\n", "\"f\"", "\"g\""),
            ("rule", "[[rule]]\nid = \"r\"\n", "\"r\"", "\"s\""),
            ("pattern", "[[pattern]]\nid = \"t\"\n", "\"t\"", "\"u\""),
            ("ready", "[ready]\nlabel = \"x\"\n", "\"x\"", "\"y\""),
            ("other", "[other]\nv = 1\n", "1", "2"),
        ];
        let base: String = {
            let mut top: Vec<&str> = tables
                .iter()
                .filter(|(_, text, _, _)| !text.starts_with('['))
                .map(|(_, text, _, _)| *text)
                .collect();
            top.extend(
                tables
                    .iter()
                    .filter(|(_, text, _, _)| text.starts_with('['))
                    .map(|(_, text, _, _)| *text),
            );
            top.join("\n")
        };
        for names in NARROWED {
            let parts: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            let before = config_digest(&base, &parts).expect("the base parses");
            for (table, text, from, to) in &tables {
                let edited = base.replacen(text, &text.replacen(from, to, 1), 1);
                assert_ne!(edited, base, "{table} is edited");
                let after = config_digest(&edited, &parts).expect("the edit parses");
                assert_eq!(
                    before != after,
                    names.contains(table),
                    "an edit to {table} under {names:?}"
                );
            }
        }
    }

    #[test]
    fn a_release_arm_digest_ignores_its_debug_sections() {
        let base = crate::artifact::loaded_digest(&elf(b"\x90\xc3", b"line 1", b"id-a"));
        assert_eq!(
            base,
            crate::artifact::loaded_digest(&elf(b"\x90\xc3", b"line 2 longer", b"id-a"))
        );
        assert_eq!(
            base,
            crate::artifact::loaded_digest(&elf(b"\x90\xc3", b"line 1", b"id-b"))
        );
        assert_ne!(
            base,
            crate::artifact::loaded_digest(&elf(b"\xcc\xc3", b"line 1", b"id-a"))
        );
        assert_ne!(
            crate::artifact::loaded_digest(b"not elf"),
            crate::artifact::loaded_digest(b"not elf!")
        );
    }

    /// Key material over `entries`, each `(path, oid)`, as `material_as` lays
    /// it out.
    fn tree(entries: &[(&str, &str)]) -> String {
        let mut lines = vec![String::from("step \"s\""), String::from("inputs")];
        lines.extend(
            entries
                .iter()
                .map(|(path, oid)| format!("100644 {oid} 0\t{path}")),
        );
        lines.join("\n")
    }

    /// The read set a run of `accessed` paths under `/r` makes over `material`.
    fn read_set(material: &str, accessed: &[(&str, crate::mutate::trace::Access)]) -> String {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let accessed: Vec<_> = accessed
            .iter()
            .map(|(path, access)| (std::path::PathBuf::from(path), *access))
            .collect();
        observed_set(&*memory, material, Path::new("/r"), &accessed, &mut |_| {
            false
        })
        .unwrap()
    }

    /// Fails by: an edit to a file the run did not read moving the observed
    /// set (no hit), or one to a file it read, a name added to a directory it
    /// listed or a file created where it probed leaving the set holding.
    #[test]
    fn an_observed_read_set_holds_only_where_the_run_looked() {
        use crate::mutate::trace::Access::{Probe, Read, Write};
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let base = tree(&[("a.rs", "1"), ("b.rs", "2"), ("cases/x", "3")]);
        let body = read_set(
            &base,
            &[
                ("/r/a.rs", Read),
                ("/r/cases", Probe),
                ("/r/gone", Probe),
                ("/r/out", Write),
                ("/elsewhere/lib.so", Read),
            ],
        );
        assert_eq!(body.lines().count(), 3, "{body}");
        let root = Path::new("/r");
        assert_eq!(fixed_part(&base), "step \"s\"");
        assert!(observed_still(&*memory, &body, &base, root));
        assert!(observed_still(
            &*memory,
            &body,
            &tree(&[("a.rs", "1"), ("b.rs", "9"), ("cases/x", "3")]),
            root
        ));
        assert!(!observed_still(
            &*memory,
            &body,
            &tree(&[("a.rs", "9"), ("b.rs", "2"), ("cases/x", "3")]),
            root
        ));
        assert!(!observed_still(
            &*memory,
            &body,
            &tree(&[
                ("a.rs", "1"),
                ("b.rs", "2"),
                ("cases/x", "3"),
                ("cases/y", "4")
            ]),
            root
        ));
        assert!(!observed_still(
            &*memory,
            &body,
            &tree(&[
                ("a.rs", "1"),
                ("b.rs", "2"),
                ("cases/x", "3"),
                ("gone", "5")
            ]),
            root
        ));
        assert!(
            !observed_still(&*memory, "", &base, root),
            "an empty set holds nothing"
        );
    }

    /// Fails by: a listing keyed on anything but its tracked names sorted, so
    /// an entry's content or a nested path moves it.
    #[test]
    fn a_listed_directory_is_keyed_by_its_names_alone() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let line = |material: &str| {
            observed_line(&*memory, &entries_of(material), Path::new("/r"), "d").unwrap()
        };
        let base = line(&tree(&[("d/a", "1"), ("d/b/c", "2")]));
        assert_eq!(base, line(&tree(&[("d/a", "7"), ("d/b/z", "8")])));
        assert_ne!(base, line(&tree(&[("d/a", "1"), ("d/c", "2")])));
    }

    /// A scratch worktree declaring `src/a.rs`, and the trace file a lint of
    /// it writes its listings beside (CLOUD-2789).
    fn lint_fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = crate::scratch::scratch(name);
        let root = dir.join("root");
        std::fs::create_dir_all(root.join("src")).unwrap();
        (root, dir.join("trace"))
    }

    /// A fixture's `[receipt] runner_config`: two names, neither this
    /// repository's runner, so a case proves the list is read, not a constant.
    fn runner_names() -> Vec<String> {
        vec!["runner.toml".to_owned(), "runner.lock".to_owned()]
    }

    /// [`lint_accessed`] over `accessed`, for a row declaring `src/a.rs` in
    /// `root`, with nothing ignored.
    fn lint(
        root: &Path,
        file: &Path,
        accessed: &[(std::path::PathBuf, crate::mutate::trace::Access)],
    ) -> Linted {
        let declaration = Declaration {
            root,
            inputs: &[String::from("src/a.rs")],
            exists: &[],
            config: false,
            runner: &runner_names(),
        };
        lint_accessed(
            &batten_fsio::disk::Disk,
            &declaration,
            accessed,
            file,
            &mut |_| false,
        )
    }

    // Fails by: a run that only READ its declared input read as one that
    // wrote it (the write filter inverted), or an empty write list read as a
    // write hazard. A synthetic trace, so it judges on every host, under a
    // tracer or with no `strace` (CLOUD-2789).
    #[test]
    fn a_read_of_a_declared_input_is_declared() {
        use crate::mutate::trace::Access;
        let (root, file) = lint_fixture("step-lint-read");
        let accessed = [(root.join("src/a.rs"), Access::Read)];
        assert_eq!(lint(&root, &file, &accessed), Linted::Declared);
    }

    // Fails by: a run that wrote its declared input judged on its reads alone,
    // or its listing not naming the input written.
    #[test]
    fn a_write_to_a_declared_input_is_the_write_hazard() {
        use crate::mutate::trace::Access;
        let (root, file) = lint_fixture("step-lint-wrote");
        let accessed = [
            (root.join("src/a.rs"), Access::Write),
            (root.join("other"), Access::Read),
        ];
        let listing = file.with_extension("wrote");
        assert_eq!(
            lint(&root, &file, &accessed),
            Linted::Wrote(1, listing.clone())
        );
        assert_eq!(
            crate::fsio::stream::source_text(&listing).unwrap(),
            "src/a.rs\n"
        );
    }

    // Fails by: a worktree read outside the declaration passed as declared,
    // or its listing not naming it.
    #[test]
    fn a_read_outside_the_declaration_is_undeclared() {
        use crate::mutate::trace::Access;
        let (root, file) = lint_fixture("step-lint-undeclared");
        let accessed = [
            (root.join("src/a.rs"), Access::Read),
            (root.join("other"), Access::Read),
        ];
        let listing = file.with_extension("undeclared");
        assert_eq!(
            lint(&root, &file, &accessed),
            Linted::Undeclared(1, listing.clone())
        );
        assert_eq!(
            crate::fsio::stream::source_text(&listing).unwrap(),
            "other\n"
        );
    }

    // Fails by: a `step config` row refused for probing the config it reads
    // (renovate-config-validator, 8 Dec), or a row that declares no config
    // read let probe it undeclared.
    #[test]
    fn a_config_reading_row_may_probe_the_config() {
        use crate::mutate::trace::Access;
        let root = std::path::Path::new("/r");
        let probe = [(root.join(CONFIG_FILE), Access::Probe)];
        let none = |_: &str| false;
        assert!(undeclared(root, &[], &[], true, &[], &probe, &mut { none }).is_empty());
        assert_eq!(
            undeclared(root, &[], &[], false, &[], &probe, &mut { none }),
            vec![CONFIG_FILE.to_owned()]
        );
    }

    // Fails by: a declared input refused because of the spelling it was read
    // through (CLOUD-2904: `build.rs` read `crates/batten/../../batten.toml`,
    // and `lint:clippy` was refused for a file its row declares), whether that
    // spelling is a `..` segment or a symlink to the root; or a row that
    // declares no read of the config let read it.
    #[test]
    fn a_declared_input_read_through_any_spelling_is_declared() {
        use crate::mutate::trace::Access;
        let root = crate::scratch::scratch("step-undeclared-spelling");
        std::fs::create_dir_all(root.join("src")).expect("a source dir");
        std::fs::write(root.join("src/a.rs"), "").expect("an input");
        std::fs::write(root.join(CONFIG_FILE), "").expect("the config");
        let inputs = ["src/a.rs".to_owned()];
        let mut touched = vec![
            (root.join("crates/x/../../src/a.rs"), Access::Read),
            (root.join("crates/x/../..").join(CONFIG_FILE), Access::Read),
        ];
        // A LINK TO THE ROOT WHERE THE HOST HAS ONE: the `..` spelling above is
        // asserted everywhere, the link only where it can be made.
        let alias = root.with_extension("alias");
        if cfg!(unix) {
            let _ = std::fs::remove_file(&alias);
            link_to(&root, &alias);
            touched.push((alias.join("src/a.rs"), Access::Read));
            touched.push((alias.join(CONFIG_FILE), Access::Read));
        }
        // Declared: the input by its inputs, the config by a `step config` line.
        let found = undeclared(&root, &inputs, &[], true, &[], &touched, &mut |_| false);
        assert!(found.is_empty(), "{found:?}");
        // Neither declared: both found, whatever spelling reached them.
        let found = undeclared(&root, &[], &[], false, &[], &touched, &mut |_| false);
        assert_eq!(
            found,
            ["batten.toml", "src/a.rs"].map(String::from).to_vec()
        );
        // The config read wants its `step config` line; `inputs` alone is not one.
        let with_config = ["src/a.rs".to_owned(), CONFIG_FILE.to_owned()];
        let found = undeclared(&root, &with_config, &[], false, &[], &touched, &mut |_| {
            false
        });
        assert_eq!(found, ["batten.toml"].map(String::from).to_vec());
        let _ = std::fs::remove_file(&alias);
    }

    /// A symlink at `at` naming `target`.
    #[cfg(unix)]
    fn link_to(target: &std::path::Path, at: &std::path::Path) {
        std::os::unix::fs::symlink(target, at).expect("a symlink to the root");
    }

    /// No case links where the host cannot: every caller checks `cfg!(unix)`.
    #[cfg(not(unix))]
    fn link_to(_: &std::path::Path, _: &std::path::Path) {
        unreachable!("a link is made only under cfg!(unix)")
    }

    // Fails by: a lap worktree's stage refused for its mise shim re-reading
    // the root's runner config (CLOUD-2971), or the exemption widened to a
    // nested file of the same name.
    #[test]
    fn the_runner_config_read_from_a_lap_tree_is_not_undeclared() {
        use crate::mutate::trace::Access;
        let (root, file) = lint_fixture("step-lint-runner");
        let mut accessed: Vec<_> = runner_names()
            .iter()
            .map(|name| (root.join(name), Access::Read))
            .collect();
        accessed.push((root.join("runner.toml"), Access::Probe));
        accessed.push((root.join("src/a.rs"), Access::Read));
        assert_eq!(lint(&root, &file, &accessed), Linted::Declared);
        accessed.push((root.join("sub/runner.toml"), Access::Read));
        let listing = file.with_extension("undeclared");
        assert_eq!(
            lint(&root, &file, &accessed),
            Linted::Undeclared(1, listing.clone())
        );
        assert_eq!(
            crate::fsio::stream::source_text(&listing).unwrap(),
            "sub/runner.toml\n"
        );
    }

    // Fails by: the runner exemption read from a constant rather than the
    // declared `[receipt] runner_config` (rule 1), so a runner file the
    // config does not name is lifted, or one it names is refused.
    #[test]
    fn only_a_declared_runner_file_is_a_runner_read() {
        use crate::mutate::trace::Access;
        let read = |name: &str| vec![(Path::new("/repo").join(name), Access::Read)];
        let named = runner_names();
        let found = |runner: &[String], name: &str| {
            super::undeclared(
                Path::new("/repo"),
                &[],
                &[],
                false,
                runner,
                &read(name),
                &mut |_| false,
            )
        };
        assert!(found(&named, "runner.toml").is_empty());
        assert_eq!(found(&named, "other.toml"), ["other.toml"]);
        assert_eq!(found(&[], "runner.toml"), ["runner.toml"]);
    }

    // Fails by: a hazard or an undeclared read letting the step record, a
    // trace that cannot be read whole recorded or failed, a clean lint
    // stopping the step, or a stop not saying why.
    #[test]
    fn each_lint_ends_the_step_as_its_kind_requires() {
        let stop = |linted: Linted| {
            let mut err = Vec::new();
            let stop = lint_stop("s", linted, &mut err);
            (stop, String::from_utf8(err).unwrap())
        };
        let listing = std::path::PathBuf::from("l");
        assert_eq!(
            stop(Linted::Wrote(2, listing.clone())),
            (
                LintStop::Fail,
                String::from("step run: s wrote 2 declared input(s); read l\n")
            )
        );
        assert_eq!(
            stop(Linted::Undeclared(3, listing)),
            (
                LintStop::Fail,
                String::from("step run: s read 3 path(s) outside its inputs; read l\n")
            )
        );
        assert_eq!(stop(Linted::Declared), (LintStop::Go, String::new()));
        assert_eq!(stop(Linted::RowUnread), (LintStop::Go, String::new()));
        assert_eq!(
            stop(Linted::Unread),
            (
                LintStop::Unrecorded,
                String::from("step run: s — its trace could not be read whole; not recording\n")
            )
        );
    }

    /// Fails by: a cleared red left standing, so a gate started under the
    /// same task reads the last one's failure as its own.
    #[test]
    fn a_cleared_red_is_no_longer_read() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("step-red-clear");
        crate::record::keyed_write(&files, &git_dir, RED, "42", "lint:clippy\n").unwrap();
        assert_eq!(
            red_under(&files, &git_dir, 42).as_deref(),
            Some("lint:clippy")
        );
        clear_red(&files, &git_dir, 42);
        assert_eq!(red_under(&files, &git_dir, 42), None);
    }

    /// Fails by: the code read at a fixed offset from the line's start rather
    /// than two past the key, so a pass line of any other shape loses the
    /// failure written after it.
    #[test]
    fn a_failure_is_read_back_wherever_its_key_sits() {
        let failure = Failure {
            code: 3,
            log: None,
            cases: None,
        };
        for pass in ["45ms key", "stamp 45ms key", "a stamp 45ms key"] {
            let body = failure_body(pass, &failure, true);
            let (read, flaky) = failure_of(&body, "key").expect(pass);
            assert_eq!((read.code, flaky), (3, true), "{pass}");
        }
    }

    #[cfg(test)]
    /// Fails by: a miss or a suspect recording under any key but its own, or
    /// a hit recording at all.
    #[test]
    fn an_answer_records_under_its_own_key() {
        assert_eq!(Answer::Miss(String::from("k1")).recording(), Some("k1"));
        assert_eq!(Answer::Suspect(String::from("k2")).recording(), Some("k2"));
        assert_eq!(Answer::Hit(String::from("k3")).recording(), None);
        assert_eq!(Answer::NoKey.recording(), None);
    }

    /// Fails by: a field taken as a capture handle when only one of its two
    /// halves holds — a stream with no handle, or a handle under another
    /// name — so `stderr:` or a held pipe's `held:open` reaches the pointer.
    #[test]
    fn a_verdict_line_points_only_at_named_stream_handles() {
        assert_eq!(
            super::verdict_line("g", "a", 0, 1.0, Some("exec: stdout:h1 held:open stderr:")),
            "ok g a 0 1.000 stdout:h1"
        );
    }

    /// Fails by: a red that another engine wrote replayed as this engine's
    /// verdict (CLOUD-3050), or a red this engine wrote, or one written before
    /// receipts named their engine, no longer answered.
    #[test]
    fn a_red_is_replayed_only_by_the_engine_that_wrote_it() {
        let body = "t 2ms k exit 1\nengine v1\n";
        assert!(red_from_another_engine(body, "v2"), "another engine's red");
        assert!(!red_from_another_engine(body, "v1"), "this engine's red");
        assert!(
            !red_from_another_engine("t 2ms k exit 1\n", "v2"),
            "a receipt naming no engine reads as before"
        );
    }

    /// Fails by: a red answered from a failure receipt reaching the graph's
    /// verdict line as `-` (CLOUD-3050) — `say_failure`'s words no longer
    /// carrying the stored handles in a form `verdict_line` keeps.
    #[test]
    fn a_spawned_red_without_a_pointer_names_its_exec_report() {
        assert_eq!(
            unlogged_red("lint:clippy", 101, false, b"exec: exit 101\n").as_deref(),
            Some(
                "step graph: lint:clippy exit 101 left no capture — its exec report said: exec: exit 101"
            )
        );
        assert_eq!(
            unlogged_red("x", 2, false, b"").as_deref(),
            Some("step graph: x exit 2 left no capture — its exec report said: nothing")
        );
        assert_eq!(unlogged_red("x", 2, true, b"exec: exit 2\n"), None);
        assert_eq!(unlogged_red("x", 0, false, b""), None);
        let long: String = (0..20).fold(String::new(), |mut acc, n| {
            use std::fmt::Write as _;
            let _ = writeln!(acc, "l{n}");
            acc
        });
        let said = unlogged_red("x", 1, false, long.as_bytes()).unwrap_or_default();
        assert!(
            said.ends_with("l12 | l13 | l14 | l15 | l16 | l17 | l18 | l19"),
            "{said}"
        );
        assert!(!said.contains("l11"), "{said}");
    }

    #[test]
    fn a_red_from_a_failure_receipt_points_at_the_run_that_failed() {
        let failure = Failure {
            code: 2,
            log: Some(String::from("stdout:aa11 stderr:bb22")),
            cases: None,
        };
        let mut said = Vec::new();
        say_failure("lint:x", &failure, &mut said);
        let said = String::from_utf8(said).unwrap();
        assert_eq!(
            super::verdict_line("ci", "lint:x", 2, 0.05, Some(&said)),
            "red ci lint:x 2 0.050 stdout:aa11,stderr:bb22"
        );
    }

    /// Fails by: a pass, a signal (`128 + N`) or a shell that could not run
    /// the child recorded as a verdict over the inputs.
    #[test]
    fn only_a_childs_own_failure_code_is_recordable() {
        for code in [1, 2, 125] {
            assert!(recordable_failure(code), "{code}");
        }
        for code in [0, 126, 127, 130, -1] {
            assert!(!recordable_failure(code), "{code}");
        }
    }

    /// Fails by: a run with no failed case listing its suspects.
    #[test]
    fn suspects_are_listed_only_where_a_case_failed() {
        let trace = || Some(std::path::PathBuf::from("/g/step.trace"));
        assert_eq!(flaky_listing(trace(), 0), None);
        assert_eq!(
            flaky_listing(trace(), 1),
            Some(std::path::PathBuf::from("/g/step.flaky"))
        );
        assert_eq!(flaky_listing(None, 1), None);
    }

    #[test]
    fn a_held_step_lock_excludes_its_own_step_and_no_other() {
        // Fails by: the lock not exclusive (two runners of one step both run),
        // or keyed by something coarser than the step (two steps serialise).
        let dir = crate::scratch::scratch("step-lock");
        let held = step_lock_at(&dir, "lint:clippy").expect("the first runner locks");
        let path =
            |step: &str| dir.join(format!("{LOCKS}-{}", crate::tools::digest(step.as_bytes())));
        let same = std::fs::File::open(path("lint:clippy")).unwrap();
        assert!(
            matches!(same.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "a second runner of the same step waits"
        );
        assert!(
            step_lock_at(&dir, "cross-check").is_some(),
            "another step is not held up"
        );
        drop(held);
        assert!(same.try_lock().is_ok(), "and the lock is released on drop");
    }

    #[test]
    fn only_a_trace_no_runner_holds_is_swept() {
        // Fails by: a live runner's trace removed from under it, or a killed
        // runner's trace kept for ever (the 15 GB that blocked lap 34).
        let dir = crate::scratch::scratch("step-trace-sweep");
        let trace = |step: &str| {
            dir.join(format!(
                "{TRACES}-{}.trace",
                crate::tools::digest(step.as_bytes())
            ))
        };
        // A RUNNER WRITES ITS TRACE AFTER TAKING ITS LOCK: taking it removes
        // every trace an earlier run of that step left (CLOUD-2955).
        let held = step_lock_at(&dir, "running").expect("the live runner locks");
        std::fs::write(trace("running"), "live").unwrap();
        std::fs::write(trace("killed"), "orphaned").unwrap();
        assert_eq!(
            crate::step_state::sweep_orphaned_traces(&crate::fsio::disk::Disk, &dir),
            (1, 8)
        );
        assert!(trace("running").exists(), "a held step's trace stays");
        assert!(!trace("killed").exists(), "an unheld one is gone");
        drop(held);
    }

    /// Fails by: a cleared red left behind, so a gate starting under a reused
    /// pid reads the last gate's failed step as its own.
    #[test]
    fn clearing_a_red_step_leaves_nothing_under_its_pid() {
        let files = crate::fsio::memory::Memory::new();
        let dir = files.scratch("step-red-clear");
        crate::record::keyed_write(&files, &dir, RED, "41", "lint\n").unwrap();
        crate::record::keyed_write(&files, &dir, RED, "42", "test\n").unwrap();
        assert_eq!(red_under(&files, &dir, 41).as_deref(), Some("lint"));
        clear_red(&files, &dir, 41);
        assert_eq!(red_under(&files, &dir, 41), None);
        assert_eq!(
            red_under(&files, &dir, 42).as_deref(),
            Some("test"),
            "only that pid"
        );
    }

    #[test]
    fn the_stored_key_is_the_last_field_of_the_first_line() {
        assert_eq!(
            stored_key("2026-09-29T00:00:00Z abc\n").as_deref(),
            Some("abc")
        );
        assert_eq!(stored_key("abc\n").as_deref(), Some("abc"));
        // A blanked pending slot is no key, never an empty one that a blank
        // recomputation could match.
        assert_eq!(stored_key("\n"), None);
        assert_eq!(stored_key(""), None);
    }

    #[test]
    fn the_key_is_a_full_digest_and_a_line_shows_only_a_pointer_to_it() {
        let key = key_of("step \"a\"");
        assert_eq!(key.len(), 64);
        assert_ne!(key, key_of("step \"b\""));
        let line = Answer::Hit(key.clone()).line("a");
        assert!(line.starts_with("hit "), "{line}");
        assert!(line.contains(&key[..SHOWN]), "{line}");
        assert!(
            !line.contains(&key),
            "a line carries a pointer, not the key: {line}"
        );
    }

    /// Fails by: a receipt's `<n>ms` field misread, a receipt written before it
    /// carried one read as a time, or a stage line's seconds mis-rendered.
    /// Fails by: a prefix exemption matched only exactly, an exact one as a
    /// prefix, a pass at another tree or of another step counted, or a mapped
    /// check outside the roster dropped instead of reported.
    #[test]
    fn cover_counts_a_pass_at_this_tree_or_an_exemption() {
        assert!(super::exempts("windows", "windows"));
        assert!(!super::exempts("windows", "windows-arm"));
        assert!(super::exempts("dist (*", "dist (x86_64)"));
        assert!(!super::exempts("dist (*", "dist"));
        let roster = ["a", "b", "c", "win"];
        let proof = [("a", "sa"), ("b", "sb"), ("z", "sz")];
        let passed = |step: &str| match step {
            "sa" => Some(String::from("t1\n")),
            "sb" => Some(String::from("t0\n")),
            _ => None,
        };
        let (uncovered, stale) = super::cover_gaps(&roster, &proof, &["win"], "t1", &passed);
        assert_eq!(
            uncovered,
            ["b", "c"],
            "b passed at another tree, c is unmapped"
        );
        assert_eq!(stale, ["z"]);
    }

    #[test]
    fn a_selection_goes_ahead_of_the_binaries_operands() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let mut argv = words(&[
            "cargo",
            "nextest",
            "run",
            "--workspace",
            "--",
            "--nocapture",
        ]);
        select_argv(&mut argv, "test(x)");
        assert_eq!(
            argv,
            words(&[
                "cargo",
                "nextest",
                "run",
                "--workspace",
                "-E",
                "test(x)",
                "--",
                "--nocapture"
            ])
        );
        let mut bare = words(&["cargo", "nextest", "run"]);
        select_argv(&mut bare, "test(y)");
        assert_eq!(bare, words(&["cargo", "nextest", "run", "-E", "test(y)"]));
    }

    #[test]
    fn a_stage_line_reads_the_recorded_run_and_renders_seconds() {
        assert_eq!(
            recorded_millis("2026-11-16T00:00:00Z 1250ms abc\n"),
            Some(1250)
        );
        assert_eq!(recorded_millis("2026-11-16T00:00:00Z abc\n"), None);
        assert_eq!(stage_line("s", "ran", Some(1250)), "stage s ran 1.250");
        assert_eq!(stage_line("s", "ran", Some(7)), "stage s ran 0.007");
        assert_eq!(stage_line("s", "hit", None), "stage s hit -");
    }

    // FIRST IN, FIRST OUT, AND EXACTLY THE EXCESS (CLOUD-2784): an off-by-one
    // keeps 33 or drops 2, newest-first drops the receipt just written, and an
    // unstable tie drops whichever the directory listed first.
    // EACH RULE OF THE TRACE LINT, ONE PATH APIECE (CLOUD-2784): dropping any
    // clause turns its path undeclared, or declares the one that is not.
    #[test]
    fn only_an_undeclared_unignored_worktree_read_is_undeclared() {
        let root = std::path::Path::new("/repo");
        let touched: Vec<std::path::PathBuf> = [
            "/repo/a/x.rs",         // under a declared pathspec
            "/repo",                // the root
            "/repo/deep",           // an ancestor of a declared pathspec
            "/repo/.git/HEAD",      // the git dir
            "/usr/lib/libc.so",     // outside the worktree
            "/repo/target/debug/t", // ignored, by its ancestor
            "/repo/b",              // undeclared
            "/repo/c/missing",      // undeclared, a probe that found nothing
            "/repo/b",              // repeated
        ]
        .map(std::path::PathBuf::from)
        .to_vec();
        let touched: Vec<(std::path::PathBuf, crate::mutate::trace::Access)> = touched
            .into_iter()
            .map(|path| (path, crate::mutate::trace::Access::Read))
            .collect();
        let inputs = vec!["a".to_owned(), "deep/er/file".to_owned()];
        let mut asked = Vec::new();
        let mut ignored = |path: &str| {
            asked.push(path.to_owned());
            path == "target"
        };
        let found = super::undeclared(root, &inputs, &[], false, &[], &touched, &mut ignored);
        assert_eq!(found, vec!["b".to_owned(), "c/missing".to_owned()]);
        assert!(
            !asked.iter().any(|path| path == "target/debug/t"),
            "an ignored ancestor answers for everything beneath it: {asked:?}"
        );
    }

    // AN EXISTENCE INPUT ADMITS A PROBE AND NEVER A BYTE READ (CLOUD-2835):
    // cargo asks whether a sibling's `src/lib.rs` is there and reads none of
    // it, so a probe is declared, and a read of the same path is not.
    #[test]
    fn an_existence_input_admits_a_probe_and_never_a_byte_read() {
        use crate::mutate::trace::Access::{Probe, Read};
        let root = std::path::Path::new("/repo");
        let touched: Vec<(std::path::PathBuf, crate::mutate::trace::Access)> = [
            ("/repo/sib/src/lib.rs", Probe),  // probed: declared
            ("/repo/sib/build.rs", Probe),    // probed, absent: declared
            ("/repo/sib/src/main.rs", Probe), // probed, then read below
            ("/repo/sib/src/main.rs", Read),  // a byte read of it
            ("/repo/sib/README.md", Read),    // read, never probed
            ("/repo/input", Read),            // a content input: any access
            ("/repo/other/build.rs", Probe),  // a probe nothing declares
        ]
        .map(|(path, access)| (std::path::PathBuf::from(path), access))
        .to_vec();
        let inputs = vec!["input".to_owned()];
        let exists = [
            "sib/src/lib.rs",
            "sib/src/main.rs",
            "sib/build.rs",
            "sib/README.md",
        ]
        .map(str::to_owned)
        .to_vec();
        let found = super::undeclared(root, &inputs, &exists, false, &[], &touched, &mut |_| false);
        assert_eq!(
            found,
            ["other/build.rs", "sib/README.md", "sib/src/main.rs"].map(str::to_owned)
        );
    }

    /// A LIBRARY LOOKUP NEVER REFUSES A RECEIPT, A TREE READ STILL DOES
    /// (CLOUD-2870): the linker's bare `libgcc_s.so.1` probe that refused
    /// `lint:clippy`, and the loader's bare open, read end to end, name no
    /// undeclared path, and a real read of an undeclared repo file beside them
    /// is still named.
    ///
    /// Fails by: the trace walk keeping the bare soname (it is listed, the
    /// exit-2 refusal), or the lint dropping a relative read it should keep
    /// (`build.rs` vanishes, a receipt over an input nobody declared).
    #[test]
    fn a_library_lookup_is_never_undeclared_and_a_tree_read_still_is() {
        let trace = "7     execve(\"/bin/sh\", [\"sh\"], 0x0 /* 0 vars */) = 0\n\
             7     access(\"libgcc_s.so.1\", F_OK)     = -1 ENOENT (No such file or directory)\n\
             7     openat(AT_FDCWD</repo>, \"libgcc_s.so.1\", O_RDONLY|O_CLOEXEC) = -1 ENOENT \
             (No such file or directory)\n\
             7     openat(AT_FDCWD</repo>, \"src/x.rs\", O_RDONLY|O_CLOEXEC) = 3</repo/src/x.rs>\n\
             7     openat(AT_FDCWD</repo>, \"build.rs\", O_RDONLY|O_CLOEXEC) = 3</repo/build.rs>\n\
             7     +++ exited with 0 +++\n";
        let root = Path::new("/repo");
        let accessed = crate::mutate::trace::accesses(trace, Some(root)).expect("a whole trace");
        let inputs = vec!["src".to_owned()];
        let found = super::undeclared(root, &inputs, &[], false, &[], &accessed, &mut |_| false);
        assert_eq!(found, vec!["build.rs".to_owned()]);
    }

    /// Fails by: an artifact line missing from the key, or a constant digest
    /// in it (a rebuilt test binary answering from the old receipt).
    #[test]
    fn a_changed_test_binary_misses_the_row_key() {
        let root = crate::scratch::scratch("step-artifact-key");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "tree").unwrap();
        let row: Step =
            toml::from_str("id = \"s\"\ninputs = [\"input\"]\ntools = [[\"echo\", \"v1\"]]\n")
                .unwrap();
        let command = ["cargo", "nextest", "run"].map(String::from);
        let key = |digests: &[(&str, &str)]| {
            let artifacts: super::Artifacts = digests
                .iter()
                .map(|(name, digest)| ((*name).to_owned(), (*digest).to_owned()))
                .collect();
            super::material_with(
                &crate::run_cache::ParseCache::off(),
                &root,
                &row,
                &[],
                Some(&command),
                Some(&artifacts),
            )
            .map(|material| super::key_of(&material))
            .expect("the row keys")
        };
        let held = key(&[("a-1", "aa"), ("b-2", "bb")]);
        assert_eq!(
            key(&[("a-1", "aa"), ("b-2", "bb")]),
            held,
            "same binaries, same key"
        );
        assert_ne!(
            key(&[("a-1", "aa"), ("b-2", "cc")]),
            held,
            "one binary's digest moving misses the row key"
        );
        assert_ne!(key(&[("a-1", "aa")]), held, "a binary gone misses it");
    }

    /// Fails by: a binary keyed by its nextest id or full path rather than its
    /// file name, or an unreadable document read as no binaries.
    #[test]
    fn binary_digests_reads_each_binary_by_file_name() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let dir = memory.scratch("step-binary-digests");
        let bin = dir.join("fix-0123");
        memory.write_at(&bin, "bytes").unwrap();
        let document = batten_facts::json::json!({
            "rust-binaries": {"fix": {"binary-path": bin.to_string_lossy()}}
        })
        .to_string();
        let digests = super::binary_digests(&*memory, &document).expect("the document reads");
        assert_eq!(
            digests.get("fix-0123").map(String::as_str),
            Some(
                crate::artifact::artifact_digest(&*memory, &bin)
                    .unwrap()
                    .as_str()
            )
        );
        assert_eq!(super::binary_digests(&*memory, "{}"), None);
    }

    /// Fails by: the unsharded run keeping its build scope (a rebuild beside
    /// the archive) or not naming the archive ahead of `--`.
    #[test]
    fn an_archive_run_drops_the_build_scope_and_names_the_archive() {
        let argv = |words: &[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            super::archive_run_argv(
                &argv(&[
                    "cargo",
                    "nextest",
                    "run",
                    "--workspace",
                    "--config-file",
                    "c",
                    "--",
                    "x"
                ]),
                Path::new("a.tar.zst"),
                None
            ),
            argv(&[
                "cargo",
                "nextest",
                "run",
                "--config-file",
                "c",
                "--archive-file",
                "a.tar.zst",
                "--",
                "x"
            ])
        );
    }

    /// Fails by: an edit to an existence path's bytes moving the key (every
    /// sibling-crate edit re-running the row), or adding or removing one
    /// leaving it unmoved (a receipt over a target cargo no longer builds).
    #[test]
    fn an_existence_input_keys_on_presence_and_never_on_bytes() {
        let tree = |name: &str, lib: &str, build: Option<&str>| {
            let root = crate::scratch::scratch(name);
            crate::gitwrite::init_on_main(&root).unwrap();
            std::fs::create_dir_all(root.join("sib/src")).unwrap();
            std::fs::write(root.join("input"), "x\n").unwrap();
            std::fs::write(root.join("sib/src/lib.rs"), lib).unwrap();
            let mut paths = vec![String::from("input"), String::from("sib/src/lib.rs")];
            if let Some(build) = build {
                std::fs::write(root.join("sib/build.rs"), build).unwrap();
                paths.push(String::from("sib/build.rs"));
            }
            crate::gitwrite::commit_paths(&root, &paths, "tree").unwrap();
            root
        };
        let row: Step = toml::from_str(
            "id = \"s\"\ninputs = [\"input\"]\ntools = [[\"echo\", \"v1\"], \
             [\"batten\", \"step\", \"exists\", \"--\", \"sib/src/lib.rs\", \"sib/build.rs\"]]\n",
        )
        .unwrap();
        assert_eq!(
            super::exists_specs(&row),
            ["sib/src/lib.rs", "sib/build.rs"].map(str::to_owned),
            "the lint reads the line's pathspecs"
        );
        let key = |root: &Path| material(root, &row, &[], None).expect("the row keys");
        let held = key(&tree("step-exists-one", "pub fn a() {}\n", None));
        assert_eq!(
            key(&tree("step-exists-edited", "pub fn b() {}\n", None)),
            held,
            "an edit to an existence path's bytes keeps the key"
        );
        let built = tree(
            "step-exists-added",
            "pub fn a() {}\n",
            Some("fn main() {}\n"),
        );
        assert_ne!(key(&built), held, "adding a target file moves the key");
        assert_eq!(
            key(&tree("step-exists-again", "pub fn a() {}\n", None)),
            held,
            "and without it the key is the one it was"
        );
        // THE WORKTREE MUST AGREE: an untracked target cargo would probe is
        // no key at all, never a receipt that cannot see it.
        let untracked = tree("step-exists-untracked", "pub fn a() {}\n", None);
        std::fs::write(untracked.join("sib/build.rs"), "fn main() {}\n").unwrap();
        assert_eq!(material(&untracked, &row, &[], None), None);
        // A LINE THAT DECLARES NOTHING KEYS NOTHING: no pathspec, or a magic
        // one this build reads as selecting nothing.
        for words in [&["--"][..], &["--", ":(exclude)sib"], &["sib/src/lib.rs"]] {
            let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
            assert_eq!(super::exists_ask(&words), None, "{words:?}");
        }
    }

    /// Fails by: the verb and the cache answering the line differently, which
    /// would make the printed answer a second, unchecked authority.
    #[test]
    fn the_exists_line_is_answered_in_process_as_the_verb_prints_it() {
        let root = crate::scratch::scratch("step-exists-line");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::create_dir_all(root.join("sib/src")).unwrap();
        std::fs::write(root.join("sib/src/lib.rs"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("sib/src/lib.rs")], "lib").unwrap();
        let line: Vec<String> = [
            "batten",
            "step",
            "exists",
            "--",
            "sib/src/lib.rs",
            "sib/build.rs",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(
            tool_said(&crate::run_cache::ParseCache::off(), &root, &line),
            Some((0, String::from("exists \"sib/src/lib.rs\"")))
        );
        let absent: Vec<String> = ["batten", "step", "exists", "--", "sib/build.rs"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(
            tool_said(&crate::run_cache::ParseCache::off(), &root, &absent),
            Some((0, String::from("exists none"))),
            "nothing present still says something, so the step keys"
        );
    }

    fn suite(cases: &[&str]) -> std::collections::BTreeSet<super::SuiteCase> {
        cases
            .iter()
            .map(|case| ((*case).to_owned(), String::from("batten")))
            .collect()
    }

    // A SHARDED PASS IS A RECEIPT ONLY OVER THE WHOLE LIST (CLOUD-2843): the
    // shards' cases together are the archive's, and none ran nothing.
    #[test]
    fn shards_record_only_when_their_union_is_the_list_and_none_is_empty() {
        let listed = suite(&["a", "b", "c", "d"]);
        let four = [suite(&["a"]), suite(&["b"]), suite(&["c"]), suite(&["d"])];
        assert_eq!(super::shard_coverage(&listed, &four), Ok(()));
        // ONE SHARD'S MARKERS DROPPED: its cases are in no shard.
        let dropped = [suite(&["a"]), suite(&["b"]), suite(&["c"])];
        let refused = super::shard_coverage(&listed, &dropped).unwrap_err();
        assert!(refused.contains("3 of 4"), "{refused}");
        let empty = [suite(&["a", "b"]), suite(&[]), suite(&["c", "d"])];
        let refused = super::shard_coverage(&listed, &empty).unwrap_err();
        assert!(refused.contains("shard 2/3 ran no case"), "{refused}");
        let extra = [suite(&["a", "b"]), suite(&["c", "d", "e"])];
        let refused = super::shard_coverage(&listed, &extra).unwrap_err();
        assert!(refused.contains("1 unlisted"), "{refused}");
        let refused = super::shard_coverage(&std::collections::BTreeSet::new(), &four).unwrap_err();
        assert!(refused.contains("lists no case"), "{refused}");
    }

    /// Fails by: an archived run extracting under `$TMPDIR`, where a case that
    /// loads the authority in process is no tree's build and is refused the
    /// branch's dev pin (#1276, lap 22).
    /// Fails by: two rows building one suite keyed apart by their names or
    /// filters, or rows building different suites keyed together.
    #[test]
    fn rows_building_one_suite_share_one_archive_key() {
        let argv = |words: &[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        let clippy = argv(&[
            "env",
            "BATTEN_ARCHIVE_ROW=lint:clippy",
            "cargo",
            "nextest",
            "run",
            "--workspace",
            "--no-run",
        ]);
        let tests = argv(&[
            "env",
            "INSTA_UPDATE=no",
            "cargo",
            "nextest",
            "run",
            "--workspace",
            "-E",
            "test(=a)",
            "--test-threads",
            "1",
        ]);
        assert_eq!(build_key(&clippy), build_key(&tests));
        let narrower = argv(&[
            "cargo", "nextest", "run", "-p", "batten", "--test", "it", "x::",
        ]);
        assert_ne!(build_key(&tests), build_key(&narrower));
        let featured = argv(&[
            "cargo",
            "nextest",
            "run",
            "--workspace",
            "--features",
            "regorus/http",
        ]);
        assert_ne!(build_key(&tests), build_key(&featured));
    }

    #[test]
    fn only_a_dead_runs_extraction_is_reaped() {
        let runs: Vec<std::path::PathBuf> = ["/x/a/10", "/x/a/11", "/x/b/12", "/x/b/keep"]
            .iter()
            .map(std::path::PathBuf::from)
            .collect();
        assert_eq!(
            dead_extractions(&runs, |pid| pid == 11),
            vec![
                std::path::PathBuf::from("/x/a/10"),
                std::path::PathBuf::from("/x/b/12")
            ]
        );
    }

    #[test]
    fn an_archived_run_extracts_where_it_is_told() {
        let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        assert_eq!(
            super::archive_run_argv(
                &words("cargo nextest run -p x -- --nocapture"),
                Path::new("/s/suite.tar.zst"),
                Some(Path::new("/t/nextest-extract/s")),
            ),
            words(
                "cargo nextest run --archive-file /s/suite.tar.zst --extract-to \
                 /t/nextest-extract/s --extract-overwrite -- --nocapture"
            )
        );
    }

    // THE ARCHIVE TAKES THE BUILD SCOPE ONCE, and each shard runs the journaled
    // command over the archive with its partition, never the scope again.
    #[test]
    fn a_shard_runs_the_journaled_command_over_the_archive_with_its_partition() {
        let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        let command = words("cargo nextest run --workspace -p x --no-fail-fast -- --nocapture");
        let archive = std::path::Path::new("/s/suite.tar.zst");
        assert_eq!(
            super::archive_argv(&command, archive),
            Some(words(
                "cargo nextest archive --archive-file /s/suite.tar.zst --workspace -p x"
            ))
        );
        let journaled = words(
            "cargo nextest run --workspace -p x --no-fail-fast --config-file /s/n.toml -- --nocapture",
        );
        assert_eq!(
            super::shard_argv(&journaled, (archive, None), 2, 4),
            words(
                "cargo nextest run --no-fail-fast --config-file /s/n.toml --archive-file \
                 /s/suite.tar.zst --partition hash:2/4 -- --nocapture"
            )
        );
        assert_eq!(
            super::archive_argv(&words("cargo test --workspace"), archive),
            None,
            "only a nextest run shards"
        );
    }

    /// Fails by: the archive built without the row's `--manifest-path`, so
    /// nextest's `cargo metadata` looks for `Cargo.toml` at the repository
    /// root and a crate anywhere else exits 102 (CLOUD-2784).
    #[test]
    fn the_archive_reads_the_manifest_the_run_names() {
        let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        let archive = std::path::Path::new("/s/a.tar.zst");
        for (command, kept) in [
            (
                "cargo nextest run --manifest-path units/Cargo.toml --no-fail-fast",
                "--manifest-path units/Cargo.toml",
            ),
            (
                "cargo nextest run --manifest-path=units/Cargo.toml",
                "--manifest-path=units/Cargo.toml",
            ),
        ] {
            assert_eq!(
                super::archive_argv(&words(command), archive),
                Some(words(&format!(
                    "cargo nextest archive --archive-file /s/a.tar.zst {kept}"
                ))),
                "{command}"
            );
        }
    }

    #[test]
    fn the_listed_and_passed_cases_are_read_as_nextest_writes_them() {
        let listed = r#"{"rust-suites":{"batten":{"testcases":{
            "a":{"ignored":false,"filter-match":{"status":"matches"}},
            "b":{"ignored":true,"filter-match":{"status":"mismatch","reason":"ignored"}}}}}}"#;
        assert_eq!(super::listed_cases(listed), Some(suite(&["a"])));
        let junit = r#"<testsuites><testsuite name="batten">
            <testcase name="a" classname="batten"/>
            <testcase name="f" classname="batten"><failure message="x"/></testcase>
            <testcase name="s" classname="batten"><skipped/></testcase>
            </testsuite></testsuites>"#;
        assert_eq!(super::passed_cases(junit), Some(suite(&["a"])));
        assert_eq!(super::passed_cases("<not"), None);
    }

    #[test]
    fn the_whole_tree_declared_leaves_nothing_undeclared() {
        let touched = vec![(
            std::path::PathBuf::from("/repo/anything"),
            crate::mutate::trace::Access::Read,
        )];
        let found = super::undeclared(
            std::path::Path::new("/repo"),
            &[".".to_owned()],
            &[],
            false,
            &[],
            &touched,
            &mut |_| false,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn an_ancestor_is_the_literal_part_of_a_spec_beneath_it() {
        assert!(super::ancestor_of("crates", "crates/batten/src"));
        assert!(super::ancestor_of("crates", "crates/*/src"));
        assert!(!super::ancestor_of("crate", "crates/batten"));
        assert!(!super::ancestor_of("crates/batten", "crates"));
    }

    // TODAY'S BYTES, LITERALLY (CLOUD-2785): before rows could schedule, the
    // key's row line was the whole row serialized, and this is that string for
    // this row. A field added to the projection, or one leaking from `Step`,
    // changes it and re-runs every step on its next lap.
    #[test]
    fn only_id_inputs_and_tools_are_key_material() {
        let keyed = |run: Option<&str>, group: Option<&str>| crate::step_table::Step {
            id: String::from("s"),
            inputs: Some(vec![String::from("a")]),
            tools: Some(vec![vec![String::from("t"), String::from("--version")]]),
            run: run.map(|word| vec![word.to_owned()]),
            group: group.map(str::to_owned),
            depends_on: group.map_or_else(Vec::new, |_| vec![String::from("x")]),
            verdict: group.map(|_| crate::step_table::Verdict::Exit),
            journal: group.map(|_| crate::step_table::Journal::Nextest),
            whole_tree: Vec::new(),
            replays: None,
            unreceipted: None,
            exclude: None,
        };
        let today = r#"row {"id":"s","inputs":["a"],"tools":[["t","--version"]]}"#;
        assert_eq!(super::row_line(&keyed(None, None)).as_deref(), Some(today));
        assert_eq!(
            super::row_line(&keyed(Some("go"), Some("g"))).as_deref(),
            Some(today)
        );
        let mut node = keyed(Some("go"), Some("g"));
        node.inputs = None;
        node.tools = None;
        assert_eq!(
            super::row_line(&node),
            None,
            "a schedule-only node keys nothing"
        );
    }

    #[test]
    fn every_miss_says_miss_first_and_only_a_hit_says_hit() {
        for answer in [Answer::Off, Answer::NoKey, Answer::Miss(key_of("x"))] {
            assert!(answer.line("a").starts_with("miss"), "{answer:?}");
            assert!(!answer.is_hit(), "{answer:?}");
        }
        assert!(Answer::Hit(key_of("x")).is_hit());
    }

    /// Fails by: a tool that exits zero saying nothing, or fails while saying
    /// something, still keying a receipt the toolchain never vouched for.
    #[test]
    fn a_tool_must_both_exit_zero_and_say_something() {
        let root = crate::scratch::scratch("step-material");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "input").unwrap();
        let row = |tool: &[&str]| Step {
            id: String::from("s"),
            inputs: Some(vec![String::from("input")]),
            tools: Some(vec![tool.iter().map(|word| (*word).to_owned()).collect()]),
            run: None,
            group: None,
            depends_on: Vec::new(),
            verdict: None,
            journal: None,
            whole_tree: Vec::new(),
            replays: None,
            unreceipted: None,
            exclude: None,
        };
        // The platform's own shell spells each tool: one that answers, one
        // that exits zero saying nothing, and one that answers and fails.
        let (answers, silent, fails): (&[&str], &[&str], &[&str]) = if cfg!(windows) {
            (
                &["cmd", "/C", "echo v1"],
                &["cmd", "/C", "rem"],
                &["cmd", "/C", "echo v1& exit 1"],
            )
        } else {
            (&["echo", "v1"], &["true"], &["sh", "-c", "echo v1; exit 1"])
        };
        assert!(
            material(&root, &row(answers), &[], None).is_some(),
            "the premise: a tool that answers keys the step"
        );
        assert_eq!(material(&root, &row(silent), &[], None), None);
        assert_eq!(material(&root, &row(fails), &[], None), None);
    }

    /// A row read as the committed table would read it, so a field added to
    /// [`Step`] cannot break the env cases below.
    fn env_row(id: &str) -> Step {
        toml::from_str(&format!(
            "id = \"{id}\"\ninputs = [\"input\"]\ntools = [[\"echo\", \"v1\"]]\n"
        ))
        .unwrap()
    }

    /// Fails by: more rows at once than the bound, a row started past a failed
    /// dependency or before a passing one, a row's verdict line dropped, or a
    /// run that never returns once every row has answered.
    #[test]
    fn a_graph_runs_within_its_bound_and_skips_past_a_failure() {
        let cache = crate::run_cache::ParseCache::off();
        let row = |id: &str, after: &[&str]| -> Step {
            let after: Vec<String> = after.iter().map(|id| format!("\"{id}\"")).collect();
            toml::from_str(&format!(
                "id = \"{id}\"\ninputs = [\"input\"]\ntools = [[\"echo\", \"v1\"]]\n\
                 depends_on = [{}]\n",
                after.join(", ")
            ))
            .unwrap()
        };
        let rows = [
            row("a", &[]),
            row("b", &[]),
            row("c", &["a"]),
            row("d", &["b"]),
            row("e", &["d"]),
        ];
        let rows: Vec<&Step> = rows.iter().collect();
        let run = |step: &Step| -> RowRun<'_> {
            Box::pin(std::future::ready((
                if step.id == "b" { 5 } else { 0 },
                None,
            )))
        };
        for bound in [1, 2] {
            let mut done = BTreeMap::new();
            let mut emitted = Vec::new();
            let scheduled = schedule(&cache, "g", &rows, bound, &mut done, &run, &mut |line| {
                emitted.push(line);
            });
            assert_eq!(scheduled.peak, bound, "a and b may start together");
            assert_eq!(scheduled.worst, 5);
            let codes: Vec<(&str, i32)> =
                done.iter().map(|(id, code)| (id.as_str(), *code)).collect();
            assert_eq!(
                codes,
                [("a", 0), ("b", 5), ("c", 0), ("d", SKIPPED), ("e", SKIPPED)]
            );
            assert_eq!(
                emitted.len(),
                3,
                "one verdict line per row run: {emitted:?}"
            );
            assert_eq!(scheduled.lines.len(), 5, "{:?}", scheduled.lines);
        }
    }

    /// `vars` as the process environment iterator [`env_lines`] reads.
    fn env_vars(
        pairs: &[(&str, &str)],
    ) -> impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)> {
        pairs
            .iter()
            .map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v)))
            .collect::<Vec<_>>()
            .into_iter()
    }

    // TODAY'S KEY, LITERALLY (CLOUD-2786): captured before the env lines
    // existed. A row whose `tools` carry no `batten step env` entry keys
    // exactly as it did, so no receipt is lost to the declaration's arrival.
    // The literal was captured on unix, where the index mode it hashes is
    // `100644`; elsewhere the absence of env lines is the whole assertion.
    /// CLOUD-3033: every key carries the receipt scheme version, so raising it
    /// misses everything, with a command or without one.
    /// Fails by: the `scheme` line dropped from the material, or pushed only
    /// for a commanded row.
    #[test]
    fn a_raised_scheme_version_changes_every_key() {
        let root = crate::scratch::scratch("step-scheme");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "input").unwrap();
        let row = env_row("cloud-3033-scheme");
        let line = format!("\nscheme {SCHEME}\n");
        let bare = material(&root, &row, &[], None).unwrap();
        assert!(bare.contains(&line), "{bare}");
        let run = vec![String::from("true")];
        let commanded = material(&root, &row, &[], Some(&run)).unwrap();
        assert!(commanded.contains(&line), "{commanded}");
    }

    /// CLOUD-3033: an edit under `crates/` (which moves the engine digest)
    /// keeps the key of a `batten` row whose inputs do not read `crates`.
    /// Fails by: the engine digest, or any tree-wide build fact, in the key.
    #[test]
    fn a_crates_edit_keeps_the_key_of_a_row_that_does_not_read_crates() {
        let root = crate::scratch::scratch("step-crates-edit");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::create_dir_all(root.join("crates")).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        std::fs::write(root.join("crates/lib.rs"), "fn a() {}\n").unwrap();
        let paths = [String::from("input"), String::from("crates/lib.rs")];
        crate::gitwrite::commit_paths(&root, &paths, "base").unwrap();
        let row = env_row("cloud-3033-crates");
        let run = vec![String::from("batten"), String::from("check")];
        let key = || material(&root, &row, &[], Some(&run)).unwrap();
        let before = key();
        std::fs::write(root.join("crates/lib.rs"), "fn b() {}\n").unwrap();
        crate::gitwrite::commit_paths(&root, &paths, "edit").unwrap();
        assert_eq!(before, key());
    }

    #[test]
    fn a_row_without_env_keys_as_before() {
        let root = crate::scratch::scratch("step-env-pin");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "input").unwrap();
        let row = env_row("cloud-2786-pin");
        let material = material(&root, &row, &[], None).unwrap();
        assert!(!material.contains("\nenv "), "{material}");
        if cfg!(unix) {
            assert_eq!(
                key_of(&material),
                // Moved by the `scheme` line (CLOUD-3033): first at
                // `scheme 1`, then at each rise, now 3 (A7's address); then by
                // the `host` line leaving the key (CLOUD-3044, C10); then 5;
                // now 6, the key a BLAKE3 of its material (CLOUD-2904).
                "2c8fb7f36f828942e4ea798b07489c5cba937ecd00cbdf38e527ce67daa99c2b",
                "{material}"
            );
        }
    }

    /// A KEY CARRIES ONLY WHAT CHANGES THE RESULT (CLOUD-3044, conformance
    /// C10): the engine's build triple is no part of any key, so engines of
    /// one scheme on two hosts share receipts. A step whose result depends on
    /// the host declares a tool line that prints it, as `rustc -vV` does.
    ///
    /// Fails by: a `host` line, or any engine-build fact, back in the material.
    #[test]
    fn the_engine_host_is_no_part_of_a_key() {
        let root = crate::scratch::scratch("step-host-triple");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "input").unwrap();
        let row = env_row("cloud-2973-host");
        let bare = material(&root, &row, &[], None).unwrap();
        let run = vec![String::from("true")];
        let commanded = material(&root, &row, &[], Some(&run)).unwrap();
        for material in [&bare, &commanded] {
            assert!(
                !material.lines().any(|line| line.starts_with("host ")),
                "{material}"
            );
        }
    }

    /// Fails by: a declared variable's value, a newly set declared variable,
    /// or a declaration matching nothing leaving the key unmoved.
    #[test]
    fn a_declared_env_value_moves_the_key() {
        let declared = crate::mutate::resume::declare(
            vec![
                String::from("DATABASE_URL"),
                String::from("APP_*"),
                String::from("ABSENT"),
            ],
            Vec::new(),
        )
        .unwrap();
        let lines = |pairs: &[(&str, &str)]| env_lines(&declared, env_vars(pairs)).unwrap();
        let base = lines(&[("DATABASE_URL", "a"), ("APP_MODE", "x")]);
        assert_eq!(
            base,
            vec![
                String::from(r#"env "ABSENT" none"#),
                String::from(r#"env "APP_MODE=x""#),
                String::from(r#"env "DATABASE_URL=a""#),
            ]
        );
        assert_ne!(base, lines(&[("DATABASE_URL", "b"), ("APP_MODE", "x")]));
        assert_ne!(base, lines(&[("DATABASE_URL", "a"), ("APP_MODE", "y")]));
        assert_ne!(
            base,
            lines(&[("DATABASE_URL", "a"), ("APP_MODE", "x"), ("APP_NEW", "1")])
        );
        assert_ne!(
            base,
            lines(&[("DATABASE_URL", "a"), ("APP_MODE", "x"), ("ABSENT", "")]),
            "a declaration that starts matching moves the key"
        );
    }

    /// Fails by: an excluded per-run variable, or an undeclared one, moving
    /// the key (every run a miss), or an exclusion read as a prefix.
    #[test]
    fn an_excluded_variable_does_not_move_the_key() {
        let declared = crate::mutate::resume::declare(
            vec![String::from("APP_*")],
            vec![String::from("APP_PID")],
        )
        .unwrap();
        let lines = |pairs: &[(&str, &str)]| env_lines(&declared, env_vars(pairs)).unwrap();
        let base = lines(&[("APP_MODE", "x"), ("APP_PID", "1"), ("TERM", "a")]);
        assert_eq!(
            base,
            lines(&[("APP_MODE", "x"), ("APP_PID", "2"), ("TERM", "b")])
        );
        assert_eq!(base, lines(&[("APP_MODE", "x")]));
        assert_ne!(
            base,
            lines(&[("APP_MODE", "x"), ("APP_PID2", "1")]),
            "an exclusion names one variable, never a prefix"
        );
    }

    /// Fails by: a `batten step env` tool line spawned (a process per lap, and
    /// the released engine answering a verb it lacks with no key), answered
    /// with anything but [`env_lines`]' own lines, or a malformed line keyed
    /// rather than refused. `step env` and the cache share the lines, so the
    /// verb prints exactly what the key hashes.
    #[test]
    fn the_env_line_is_answered_in_process() {
        let cache = crate::run_cache::ParseCache::off();
        let root = crate::scratch::scratch("step-env-in-process");
        let line = |words: &[&str]| -> Vec<String> {
            crate::mutate::resume::ENV
                .iter()
                .chain(words)
                .map(|word| (*word).to_owned())
                .collect()
        };
        // A name no environment sets: its line is `none`, whatever runs this.
        let absent = "BATTEN_CLOUD_2786_NEVER_SET";
        assert_eq!(
            tool_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &line(&["--", absent])
            ),
            Some((0, format!(r#"env "{absent}" none"#)))
        );
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_env(&cache, &[], &[absent.to_owned()], &mut out, &mut err).unwrap();
        assert_eq!(code, ExitCode::Success);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("env \"{absent}\" none\n")
        );
        for malformed in [
            &["--", "lower"][..],
            &[absent][..],
            &["--"][..],
            &["--bogus", "--", absent][..],
        ] {
            assert_eq!(
                tool_said(
                    &crate::run_cache::ParseCache::off(),
                    &root,
                    &line(malformed)
                ),
                Some((1, String::new())),
                "{malformed:?}"
            );
        }
        let mut out = Vec::new();
        let code = run_env(
            &cache,
            &[String::from("A*")],
            &[absent.to_owned()],
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(
            code,
            ExitCode::Usage,
            "an exclusion is a name, never a pattern"
        );
        assert!(out.is_empty());
    }

    /// Fails by: the engine's own digest line spawned rather than answered
    /// in-process (a build and a policy load per lap), answered with anything
    /// but `--inputs-digest`'s own digest, or a key that holds when the
    /// out-of-tree state it digests moves.
    #[test]
    fn the_inputs_digest_line_is_answered_in_process() {
        let root = crate::scratch::scratch("step-inputs-digest");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "input").unwrap();
        let native: Vec<String> = INPUTS_DIGEST
            .iter()
            .map(|word| (*word).to_owned())
            .collect();
        let digest = tree_inputs_digest_in(&crate::run_cache::ParseCache::off(), &root).unwrap();
        assert_eq!(
            tool_said(&crate::run_cache::ParseCache::off(), &root, &native),
            Some((0, digest.clone()))
        );
        let row = Step {
            id: String::from("s"),
            inputs: Some(vec![String::from("input")]),
            tools: Some(vec![native]),
            run: None,
            group: None,
            depends_on: Vec::new(),
            verdict: None,
            journal: None,
            whole_tree: Vec::new(),
            replays: None,
            unreceipted: None,
            exclude: None,
        };
        let held = material(&root, &row, &[], None).expect("the line keys the step");
        assert!(held.contains(&digest), "keyed on the in-process digest");
        std::fs::write(
            root.join(crate::resolve::LOCAL_CONFIG_FILE),
            "version = 1\n",
        )
        .unwrap();
        assert_ne!(
            material(&root, &row, &[], None),
            Some(held),
            "a moved local config moves the key"
        );
    }

    /// Fails by: the committed config read off the disk, so a config only the
    /// run's filesystem holds goes unread and one it lacks is read anyway
    /// (AU31).
    #[test]
    fn the_committed_config_is_read_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let root = crate::scratch::scratch("step-config-files");
        crate::testing::contain_state(&root.join("state"));
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join(CONFIG_FILE), "version = 1\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from(CONFIG_FILE)], "config").unwrap();
        let files = crate::fsio::memory::Memory::new();
        assert_eq!(
            config_said(
                &crate::run_cache::ParseCache::off(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &root,
                &ConfigAsk::Raw
            ),
            None,
            "a config the run's filesystem lacks is unread"
        );
        files.create_dir_all(&root).unwrap();
        files
            .replace(&root.join(CONFIG_FILE), b"version = 1\n")
            .unwrap();
        assert!(
            config_said(
                &crate::run_cache::ParseCache::off(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &root,
                &ConfigAsk::Raw
            )
            .is_some(),
            "the config the run's filesystem holds is read"
        );
    }

    /// Fails by: the digest reading the override store off the disk, so an
    /// admission only the run's filesystem holds leaves the key where it was
    /// (AU31).
    #[test]
    fn the_inputs_digest_reads_admissions_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let root = crate::scratch::scratch("step-inputs-digest-files");
        crate::gitwrite::init_on_main(&root).unwrap();
        // The store's address is the repository's canonical path, so the run's
        // filesystem holds that directory too.
        let holding_the_root = || {
            let files = std::sync::Arc::new(crate::fsio::memory::Memory::new());
            files.create_dir_all(&root).unwrap();
            files
        };
        let files = holding_the_root();
        let cache = crate::run_cache::ParseCache::off().with_files(files.clone());
        let before = tree_inputs_digest_in(&cache, &root).unwrap();
        let store = crate::admission::store_dir(cache.files(), &cache.env(), &root).unwrap();
        files.create_dir_all(&store).unwrap();
        files.replace(&store.join("a.json"), b"{}").unwrap();
        assert_ne!(
            tree_inputs_digest_in(&cache, &root).unwrap(),
            before,
            "an admission only the run's filesystem holds moves the digest"
        );
        assert_eq!(
            tree_inputs_digest_in(
                &crate::run_cache::ParseCache::off().with_files(holding_the_root()),
                &root
            )
            .unwrap(),
            before,
            "the record went to the run's filesystem, not the disk"
        );
    }

    /// Fails by: a record under the git directory changing with no tracked
    /// change and the tree half's key holding, which would let a receipt answer
    /// a `records`-reading rule over lines it never judged (CLOUD-2329).
    #[test]
    fn a_moved_record_moves_the_inputs_digest() {
        let root = crate::scratch::scratch("step-inputs-digest-record");
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::write(root.join("input"), "x\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("input")], "input").unwrap();
        let before = tree_inputs_digest_in(&crate::run_cache::ParseCache::off(), &root).unwrap();
        let git_dir =
            crate::git::git_dir(&batten_ambient::host::HostEnv::default(), &root).unwrap();
        let branch =
            crate::git::record_key(&batten_ambient::host::HostEnv::default(), &root).unwrap();
        let path = crate::recorder::record_path(&git_dir, "plan", &branch, None);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "CLOUD-1 planned\n").unwrap();
        let recorded = tree_inputs_digest_in(&crate::run_cache::ParseCache::off(), &root).unwrap();
        assert_ne!(before, recorded, "a new record moves the key");
        std::fs::write(&path, "CLOUD-2 planned\n").unwrap();
        assert_ne!(
            recorded,
            tree_inputs_digest_in(&crate::run_cache::ParseCache::off(), &root).unwrap(),
            "an edited record moves the key"
        );
    }

    /// A linear history and the ids of its first three commits: `r[0]` (src
    /// x, docs 1), `r[1]` (docs 2 only), `r[2]` (src y), then a HEAD commit on
    /// top, so each one's merge base with HEAD is that commit itself.
    fn based(name: &str) -> (std::path::PathBuf, Vec<String>) {
        let root = crate::scratch::scratch(name);
        crate::gitwrite::init_on_main(&root).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        let paths = [String::from("src/lib.rs"), String::from("docs/a.md")];
        let mark = |file: &str, text: &str| {
            std::fs::write(root.join(file), text).unwrap();
            crate::gitwrite::commit_paths(&root, &paths, file).unwrap();
            crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &root).unwrap()
        };
        std::fs::write(root.join("docs/a.md"), "1\n").unwrap();
        let marked = vec![
            mark("src/lib.rs", "x\n"),
            mark("docs/a.md", "2\n"),
            mark("src/lib.rs", "y\n"),
        ];
        mark("docs/a.md", "3\n");
        (root, marked)
    }

    fn ask(paths: &[&str]) -> BaseAsk {
        BaseAsk::Paths(paths.iter().map(|path| (*path).to_owned()).collect())
    }

    /// A variable lookup where [`LAP_BASE`] is `base` and nothing else is set.
    fn at(base: &str) -> impl Fn(&str) -> Option<String> + '_ {
        move |name: &str| (name == LAP_BASE).then(|| base.to_owned())
    }

    const NO_VAR: &dyn Fn(&str) -> Option<String> = &|_| None;

    /// Fails by: a base half keyed on the base's COMMIT id, which moves with a
    /// trunk commit touching none of the declared paths (CLOUD-2787).
    #[test]
    fn a_base_commit_moving_with_the_same_trees_keeps_the_key() {
        let (root, r) = based("step-base-same-trees");
        let one = base_said(
            &crate::run_cache::ParseCache::off(),
            &root,
            &ask(&["src"]),
            &at(&r[0]),
        )
        .unwrap();
        assert_eq!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["src"]),
                &at(&r[1])
            ),
            Some(one.clone()),
            "r2 moved only docs"
        );
        assert!(one.starts_with("base src "), "{one}");
        assert!(!one.contains(r[0].as_str()), "no commit id in the lines");
    }

    /// Fails by: a base half blind to a declared path's content, or one that
    /// drops a missing path rather than keying it `absent`.
    #[test]
    fn a_base_path_changing_moves_the_key() {
        let (root, r) = based("step-base-path-moves");
        let one = base_said(
            &crate::run_cache::ParseCache::off(),
            &root,
            &ask(&["src"]),
            &at(&r[0]),
        )
        .unwrap();
        assert_ne!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["src"]),
                &at(&r[2])
            ),
            Some(one)
        );
        assert_eq!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["nowhere"]),
                &at(&r[0])
            )
            .as_deref(),
            Some("base nowhere absent")
        );
    }

    /// Fails by: two rows of one lap reading two bases, or `BATTEN_SPEC_BASE`
    /// (or any variable but the lap's) moving what a row keys (CLOUD-2973).
    #[test]
    fn every_step_of_a_lap_keys_the_same_base() {
        let (root, r) = based("step-base-one-lap");
        let lap = at(&r[0]);
        let with_spec = |name: &str| match name {
            LAP_BASE => Some(r[0].clone()),
            "BATTEN_SPEC_BASE" => Some(r[2].clone()),
            _ => None,
        };
        let src = base_said(
            &crate::run_cache::ParseCache::off(),
            &root,
            &ask(&["src"]),
            &lap,
        )
        .unwrap();
        let both = base_said(
            &crate::run_cache::ParseCache::off(),
            &root,
            &ask(&["src", "docs"]),
            &lap,
        )
        .unwrap();
        assert!(both.starts_with(&src), "one base under both rows: {both}");
        assert_eq!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["src"]),
                &with_spec
            ),
            Some(src)
        );
    }

    /// A STEP'S TRACE IS PLACED UNDER THE RUN'S CEILING (26 Dec, ring S1,
    /// CLOUD-2904): the git directory a traced run writes beside is found by
    /// the run's own environment, whatever the process's environment holds.
    ///
    /// Fails by: `trace_file` handing git the process slot instead of
    /// `cache.env()` — the fenced run then walks past its ceiling and traces
    /// into a store its run cannot see.
    #[test]
    fn a_steps_trace_is_placed_under_the_runs_ceiling() {
        let root = crate::scratch::scratch("step-trace-ceiling");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).expect("a nested directory");
        let env = batten_ambient::host::HostEnv::default().sealed();
        let open = crate::run_cache::ParseCache::off().with_host_env(env.clone());
        let fenced = crate::run_cache::ParseCache::off().with_host_env(env.set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        ));
        assert!(
            trace_file(&open, &nested, "fmt").is_some(),
            "the premise: an unfenced run finds the store"
        );
        assert_eq!(
            trace_file(&fenced, &nested, "fmt"),
            None,
            "the run's own ceiling fences the store"
        );
    }

    /// Fails by: a `step base` read with no lap base, or with one that is not
    /// a full commit id, keying whatever a default would resolve (CLOUD-2973).
    #[test]
    fn a_step_base_without_a_lap_base_is_refused() {
        let (root, r) = based("step-base-unset");
        assert_eq!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["src"]),
                NO_VAR
            ),
            None
        );
        let short = &r[0][..12];
        assert_eq!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["src"]),
                &at(short)
            ),
            None
        );
        assert_eq!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &ask(&["src"]),
                &at("origin/main")
            ),
            None
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            base_verb(
                &crate::run_cache::ParseCache::off(),
                &root,
                &[String::from("src")],
                false,
                NO_VAR,
                &mut out,
                &mut err
            )
            .unwrap(),
            ExitCode::Usage
        );
        assert!(out.is_empty());
    }

    /// Fails by: the log form blind to a commit's message or identity, so a
    /// reword over an identical tree hits on the commit gates (CLOUD-2973).
    #[test]
    fn the_log_form_keys_each_commits_people_and_words() {
        let (root, r) = based("step-base-log");
        let log = base_said(
            &crate::run_cache::ParseCache::off(),
            &root,
            &BaseAsk::Log,
            &at(&r[1]),
        )
        .unwrap();
        assert_eq!(
            log.lines()
                .filter(|line| line.starts_with("commit "))
                .count(),
            2
        );
        assert!(
            log.lines().any(|line| line.starts_with("messages ")),
            "{log}"
        );
        assert_ne!(
            base_said(
                &crate::run_cache::ParseCache::off(),
                &root,
                &BaseAsk::Log,
                &at(&r[2])
            ),
            Some(log)
        );
    }

    /// The words of a `step base` line after [`BASE`].
    fn base_words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    /// CLOUD-2787's `a_base_without_inputs_is_refused`: a `step base` line
    /// naming no path and no `--log` is no declaration, so the row keys
    /// nothing and runs, and the verb refuses it as a usage error. The removed
    /// `--ref` spelling is no declaration either (CLOUD-2973).
    #[test]
    fn a_base_without_inputs_is_refused() {
        assert_eq!(base_ask(&base_words(&["--"])), None);
        assert_eq!(
            base_ask(&base_words(&["--ref", "origin/main", "--", "src"])),
            None
        );
        assert_eq!(base_ask(&base_words(&["--log", "--", "src"])), None);
        assert_eq!(base_ask(&base_words(&["--", "src"])), Some(ask(&["src"])));
        assert_eq!(base_ask(&base_words(&["--log"])), Some(BaseAsk::Log));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let sha = "0".repeat(40);
        assert_eq!(
            base_verb(
                &crate::run_cache::ParseCache::off(),
                Path::new("/"),
                &[],
                false,
                &at(&sha),
                &mut out,
                &mut err
            )
            .unwrap(),
            ExitCode::Usage
        );
    }

    /// Fails by: every exit code recorded as a verdict over the inputs,
    /// including a clean exit, a signal (`128 + N`) and a shell that could not
    /// run the command (`126`, `127`).
    #[test]
    fn only_a_childs_own_failing_code_is_recordable() {
        for code in [1, 2, 125] {
            assert!(recordable_failure(code), "{code}");
        }
        for code in [0, 126, 127, 130, 137, -1] {
            assert!(!recordable_failure(code), "{code}");
        }
    }

    /// Fails by: the capture-handle filter joined with `||`, so any `exec:`
    /// line, or any line mentioning `byte(s)`, contributes its last word.
    #[test]
    fn only_an_exec_capture_line_names_a_handle() {
        let report = b"exec: stdout 12 byte(s) h1\n\
                       exec: did not reach EOF in time\n\
                       other 3 byte(s) h2\n\
                       exec: stderr 4 byte(s) h3\n";
        assert_eq!(logged(report).as_deref(), Some("h1 h3"));
        assert_eq!(logged(b"exec: no capture here\n"), None);
    }

    /// Fails by: the git-dir exclusion joined with `&&`, so `.git` itself or a
    /// path beneath it counts as a written declared input.
    #[test]
    fn a_write_under_the_git_dir_is_never_a_written_input() {
        let root = std::path::Path::new("/r");
        let written = [".git", ".git/index", "src/a.rs"].map(|path| root.join(path));
        let inputs = [String::from("."), String::from(".git")];
        assert_eq!(
            written_inputs(root, &inputs, &written, &mut |_| false),
            ["src/a.rs"]
        );
    }

    /// Fails by: an answer that may not record naming a key to record under.
    #[test]
    fn only_a_run_that_may_record_names_its_key() {
        assert_eq!(Answer::Miss("k".to_owned()).recording(), Some("k"));
        assert_eq!(Answer::Suspect("k".to_owned()).recording(), Some("k"));
        assert_eq!(Answer::Hit("k".to_owned()).recording(), None);
        assert_eq!(Answer::Off.recording(), None);
        assert_eq!(Answer::NoKey.recording(), None);
    }

    /// Fails by: a failure receipt marked flaky read as malformed (so run
    /// rather than run as a suspect), or another trailing word read as flaky.
    #[test]
    fn a_failure_receipt_reads_its_flaky_mark() {
        let (failure, flaky) = failure_of("1 2ms k exit 3 flaky", "k").unwrap();
        assert_eq!(failure.code, 3);
        assert!(flaky);
        assert_eq!(
            failure_of("1 2ms k exit 3", "k").map(|(_, f)| f),
            Some(false)
        );
        assert!(failure_of("1 2ms k exit 3 other", "k").is_none());
    }

    /// Fails by: the repository root, spelled `.`, `./`, `/` or empty, looked
    /// up as a path inside the commit rather than as its tree.
    #[test]
    fn the_root_spellings_name_the_commits_tree() {
        let dir = crate::scratch::scratch("step-base-root");
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::write(dir.join("a"), "a\n").unwrap();
        crate::gitwrite::commit_paths(&dir, &["a".to_owned()], "one").unwrap();
        let tree = crate::git::resolve_ref(
            &batten_ambient::host::HostEnv::default(),
            &dir,
            "HEAD^{tree}",
        )
        .unwrap()
        .unwrap();
        for path in [".", "./", "/", ""] {
            assert_eq!(
                base_lines_at(
                    &crate::run_cache::ParseCache::off(),
                    &dir,
                    "HEAD",
                    &[path.to_owned()]
                ),
                Some(format!("base {path} {tree}")),
                "{path:?}"
            );
        }
    }
}

/// CLOUD-2904: one tree, two laps, one key, whichever launcher and base
/// spelling each lap used.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod keyed_command_tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    /// `test-replay`'s base tool: `origin/main`, or `$BATTEN_SPEC_BASE`.
    fn tools() -> Vec<Vec<String>> {
        vec![words("batten step base -- crates")]
    }

    const BIN: &str = "/repo/target/debug/batten";

    /// The key's command for `command` under `spec` as `$BATTEN_LAP_BASE`,
    /// with `BIN` the running engine when `running`.
    fn key(command: &str, spec: Option<&str>, running: bool) -> Vec<String> {
        let is_running = |path: &Path| running && path == Path::new(BIN);
        let var = |name: &str| (name == LAP_BASE).then(|| spec.map(String::from)).flatten();
        keyed_command(&words(command), &tools(), &is_running, &|| None, &var)
    }

    /// The key's command for `command` with the release pin `pin` as
    /// `(tag, cache path)` (CLOUD-2983).
    fn key_pinned(command: &str, pin: Option<(&str, &str)>) -> Vec<String> {
        let pinned = || pin.map(|(tag, path)| (String::from(tag), PathBuf::from(path)));
        keyed_command(
            &words(command),
            &tools(),
            &|_: &Path| false,
            &pinned,
            &|_: &str| None,
        )
    }

    const STATE_A: &str = "/state/a/engine/vA/batten";
    const STATE_B: &str = "/state/b/engine/vA/batten";

    /// CLOUD-3033: the pin is not in the key, so moving it keeps every key.
    /// Fails by: the tag kept in the pinned arm's word.
    #[test]
    fn a_pin_move_keeps_every_key() {
        let b = "/state/a/engine/vB/batten";
        let at_a = key_pinned(&format!("{STATE_A} commit check"), Some(("vA", STATE_A)));
        let at_b = key_pinned(&format!("{b} commit check"), Some(("vB", b)));
        assert_eq!(at_a, at_b);
        assert_eq!(at_b.first().map(String::as_str), Some("batten-pin"));
    }

    #[test]
    fn two_containers_with_one_pin_share_a_judge_rows_key() {
        let a = key_pinned(&format!("{STATE_A} commit check"), Some(("vA", STATE_A)));
        let b = key_pinned(&format!("{STATE_B} commit check"), Some(("vA", STATE_B)));
        assert_eq!(a, b);
    }

    #[test]
    fn a_launcher_that_is_not_the_cached_pin_keys_literally() {
        let pin = Some(("vA", STATE_A));
        let other = key_pinned("/usr/bin/batten commit check", pin);
        assert_eq!(other, words("/usr/bin/batten commit check"));
        let stale = "/state/a/engine/vZ/batten";
        let unpinned = key_pinned(&format!("{stale} commit check"), pin);
        assert_eq!(unpinned, words(&format!("{stale} commit check")));
    }

    /// CLOUD-3033: the running engine at two paths gives one key, the word
    /// `batten`. Fails by: the path, or anything read off the binary, kept.
    /// The engine a row's first word names is the RUN'S `BATTEN_BIN`
    /// (CLOUD-2904 AU30): a path stated only on the run's environment is the
    /// running engine, and a run that unsets it names no such engine.
    /// Fails by: `BATTEN_BIN` read from the process's environment.
    #[test]
    fn the_running_engine_is_the_one_the_run_names() {
        let named =
            batten_ambient::host::HostEnv::default().set("BATTEN_BIN", "/au30/engine/batten");
        assert!(running_engine(&named, Path::new("/au30/engine/batten")));
        let unnamed = batten_ambient::host::HostEnv::default().unset("BATTEN_BIN");
        assert!(!running_engine(&unnamed, Path::new("/au30/engine/batten")));
    }

    #[test]
    fn the_running_engine_at_two_paths_gives_one_key() {
        let at = |path: &'static str| {
            keyed_command(
                &words(&format!("{path} check")),
                &tools(),
                &|first: &Path| first == Path::new(path),
                &|| None,
                &|_: &str| None,
            )
        };
        let one = at("/usr/local/bin/batten");
        assert_eq!(one, at("/state/engine/batten"));
        assert_eq!(one, words("batten check"));
    }

    #[test]
    fn batten_pin_on_a_cold_cache_refuses_naming_engine_path() {
        let run = words("batten-pin commit check");
        let pinned = || {
            Some((
                String::from("vA"),
                PathBuf::from("/nonexistent/engine/vA/batten"),
            ))
        };
        let refused = expand_run(&run, &[], &|_: &str| None, &|| None, &pinned)
            .expect_err("a cold cache refuses");
        assert!(
            format!("{refused:#}").contains("batten engine path"),
            "{refused:#}"
        );
    }

    /// Fails by: the C6b scrub dropping the lap's own variables, so every
    /// `batten` a unit runs judges itself outside the lap and pushes on each
    /// write (8,459 pushes on one lap, 8 Dec).
    #[test]
    fn every_unit_keeps_the_laps_plumbing_whatever_it_declares() {
        let kept = env_kept(None);
        for name in LAP_PLUMBING {
            assert!(kept.iter().any(|kept| kept == name), "{name} kept");
        }
    }

    #[test]
    fn a_declared_default_fills_an_unset_or_empty_variable_and_only_those() {
        let run = vec![String::from("${T:-target}/x")];
        let none = |_: &str| None;
        let pinned = || None;
        let unset = expand_run(&run, &[], &none, &|| None, &pinned).unwrap();
        assert_eq!(unset, vec![String::from("target/x")]);
        let empty = |_: &str| Some(String::new());
        let blank = expand_run(&run, &[], &empty, &|| None, &pinned).unwrap();
        assert_eq!(blank, vec![String::from("target/x")]);
        let set = |_: &str| Some(String::from("/t"));
        let given = expand_run(&run, &[], &set, &|| None, &pinned).unwrap();
        assert_eq!(given, vec![String::from("/t/x")]);
        let bare = vec![String::from("${T}")];
        assert!(expand_run(&bare, &[], &none, &|| None, &pinned).is_err());
    }

    #[test]
    fn the_engine_supplies_its_host_triple() {
        assert_eq!(
            env_var(
                &crate::run_cache::ParseCache::off(),
                Path::new("/"),
                HOST_VAR
            )
            .as_deref(),
            Some(HOST)
        );
    }

    #[test]
    fn a_default_may_name_another_variable() {
        let run = vec![String::from("${A:-${B}}/x")];
        let only_b = |name: &str| (name == "B").then(|| String::from("b"));
        let fell = expand_run(&run, &[], &only_b, &|| None, &|| None).unwrap();
        assert_eq!(fell, vec![String::from("b/x")]);
        let both = |name: &str| Some(name.to_lowercase());
        let kept = expand_run(&run, &[], &both, &|| None, &|| None).unwrap();
        assert_eq!(kept, vec![String::from("a/x")]);
        let none = |_: &str| None;
        assert!(expand_run(&run, &[], &none, &|| None, &|| None).is_err());
    }

    #[test]
    fn batten_pin_on_a_warm_cache_launches_the_cached_binary() {
        let dir = crate::scratch::scratch("step-batten-pin-warm");
        let bin = dir.join("batten");
        std::fs::write(&bin, b"").unwrap();
        let pinned = || Some((String::from("vA"), bin.clone()));
        let argv = expand_run(
            &words("batten-pin commit check"),
            &[],
            &|_: &str| None,
            &|| None,
            &pinned,
        )
        .unwrap();
        assert_eq!(argv.first().map(PathBuf::from), Some(bin.clone()));
    }

    #[test]
    fn two_laps_over_one_tree_key_one_command_under_either_launcher_and_base() {
        let lap = "0123abcd0123abcd0123abcd0123abcd0123abcd";
        let cargo = key(
            &format!("cargo run --quiet -p batten -- test replay --base {lap}"),
            Some(lap),
            false,
        );
        let built = key(&format!("{BIN} test replay --base {lap}"), Some(lap), true);
        assert_eq!(cargo, built);
        let expected: Vec<String> = ["batten", "test", "replay", "--base", "<base>"]
            .map(String::from)
            .into();
        assert_eq!(cargo, expected);
    }

    #[test]
    fn a_binary_that_is_not_the_running_engine_keys_literally() {
        let line = format!("{BIN} test replay --base origin/main");
        assert_eq!(key(&line, None, false)[0], BIN);
        assert_ne!(
            key(&line, None, false),
            key(
                "cargo run -p batten -- test replay --base origin/main",
                None,
                false
            )
        );
    }

    #[test]
    fn cargo_building_anything_else_keys_literally() {
        for line in [
            "cargo run -p other -- test replay",
            "cargo run --release -p batten -- test replay",
            "cargo run -p batten --features x -- test replay",
            "cargo run -- test replay",
        ] {
            assert_eq!(key(line, None, false)[0], "cargo", "{line}");
        }
    }

    #[test]
    fn a_base_spelled_differently_from_the_laps_is_kept() {
        let lap = "0123abcd0123abcd0123abcd0123abcd0123abcd";
        for other in ["other/ref", "origin/main"] {
            let line = format!("cargo run -p batten -- test replay --base {other}");
            assert_eq!(key(&line, Some(lap), false).last().unwrap(), other);
        }
    }
}

/// The receipt decision over in-memory receipts (CLOUD-2904): each branch the
/// conformance rows' counters rest on, with no store, tree or lap. cargo-mutants
/// over `decide` against these cases alone: 4 caught, 3 unviable, 0 missed.
#[cfg(test)]
mod decide_tests {
    use super::{Decided, Failure, decide};

    const KEY: &str = "k1";
    const ENGINE: &str = "0.0.1";

    fn pass() -> String {
        format!("2026-01-01T00:00:00Z 5ms {KEY}\n")
    }

    fn red(flaky: bool, engine: &str) -> String {
        let flaky = if flaky { " flaky" } else { "" };
        format!("2026-01-01T00:00:00Z 5ms {KEY} exit 2{flaky}\nengine {engine}\n")
    }

    /// A1: a pass at the key, replay ready, is a hit without asking the reads.
    #[test]
    fn a_pass_at_the_key_is_a_hit() {
        let decided = decide(KEY, (Some(&pass()), true, true), ENGINE, || {
            panic!("a hit never asks the reads")
        });
        assert_eq!(decided, Decided::Hit, "A1");
    }

    /// A0b: a pass at the key whose replay is not ready runs.
    #[test]
    fn a_pass_not_ready_runs() {
        assert_eq!(
            decide(KEY, (Some(&pass()), false, true), ENGINE, || true),
            Decided::Miss,
            "A0b"
        );
    }

    /// R1: this engine's red at the key is replayed, not run.
    #[test]
    fn this_engines_red_is_replayed() {
        let failure = Failure {
            code: 2,
            log: None,
            cases: None,
        };
        assert_eq!(
            decide(KEY, (Some(&red(false, ENGINE)), true, true), ENGINE, || {
                true
            }),
            Decided::Red(failure),
            "R1"
        );
    }

    /// CLOUD-3050: another engine's red runs again under this one.
    #[test]
    fn another_engines_red_runs() {
        assert_eq!(
            decide(
                KEY,
                (Some(&red(false, "9.9.9")), true, true),
                ENGINE,
                || false
            ),
            Decided::Miss,
            "CLOUD-3050"
        );
    }

    /// A7: a flaky-suspect red runs again, and the reads never answer it.
    #[test]
    fn a_flaky_red_runs_and_the_reads_never_answer_it() {
        assert_eq!(
            decide(KEY, (Some(&red(true, ENGINE)), true, true), ENGINE, || {
                panic!("A7: a failure at the key never asks the reads")
            }),
            Decided::Suspect,
            "A7"
        );
    }

    /// A check carries no command, so it never meets a failure at its key.
    #[test]
    fn a_check_never_meets_a_failure() {
        assert_eq!(
            decide(
                KEY,
                (Some(&red(false, ENGINE)), true, false),
                ENGINE,
                || false
            ),
            Decided::Miss,
            "check"
        );
    }

    /// B: no receipt at a moved key and the last pass's reads hold is a hit;
    /// reads that moved, or a replay not ready, run.
    #[test]
    fn held_reads_answer_a_moved_key() {
        assert_eq!(
            decide(KEY, (None, true, true), ENGINE, || true),
            Decided::ObservedHit,
            "B"
        );
        assert_eq!(
            decide(KEY, (None, true, true), ENGINE, || false),
            Decided::Miss,
            "B2"
        );
        assert_eq!(
            decide(KEY, (None, false, true), ENGINE, || panic!(
                "a replay not ready never asks the reads"
            )),
            Decided::Miss,
            "not ready"
        );
    }
}

/// The base choice over in-memory records (CLOUD-2904): which closed record a
/// lap compares against, in the order it asks, with no store or repository.
/// cargo-mutants over `Bases` against these cases alone: 3 caught, 4
/// unviable, 0 missed; over `Bases::compared`, `keyed_against` and
/// `diff_counters`: 8 caught, 3 unviable, 0 missed.
#[cfg(test)]
mod bases_tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::{Bases, DiffBase, StepRecord, diff_counters, keyed_against};
    use crate::lap_counts::Base;

    fn record(tree: &str, branch: &str, seq: u64) -> StepRecord {
        StepRecord {
            tree: tree.to_owned(),
            nonfile: String::from("n"),
            branch: branch.to_owned(),
            engine: String::from("e"),
            key: Some(format!("k-{tree}")),
            owed: false,
            inproc: String::from("-"),
            seq,
        }
    }

    fn commits(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn trees(bases: Bases<'_>) -> Vec<(&str, DiffBase)> {
        bases
            .in_order()
            .map(|(record, kind)| (record.tree.as_str(), kind))
            .collect()
    }

    /// D1: a branch moving forward compares against its own newest record,
    /// nearest first along its commits.
    #[test]
    fn the_branchs_own_newest_record_comes_first() {
        let records = BTreeMap::from([
            (String::from("c1"), record("t1", "work", 1)),
            (String::from("c2"), record("t2", "work", 2)),
        ]);
        let bases = Bases::of(&records, Some(commits(&["c2", "c1"])), "work", Vec::new());
        assert_eq!(trees(bases)[0], ("t2", DiffBase::Record), "D1");
        assert_eq!(bases.answered(&records["c2"]), Base::Branch, "D1");
    }

    /// D3: a rebase gave every commit a new id, so no record is on the
    /// branch's commits; the one written last under its name is the base.
    #[test]
    fn a_rebased_branch_falls_back_to_its_last_named_record() {
        let records = BTreeMap::from([
            (String::from("old1"), record("t1", "work", 1)),
            (String::from("old2"), record("t2", "work", 7)),
            (String::from("other"), record("t3", "else", 9)),
        ]);
        let bases = Bases::of(
            &records,
            Some(commits(&["new2", "new1"])),
            "work",
            Vec::new(),
        );
        assert_eq!(trees(bases), [("t2", DiffBase::Record)], "D3");
        assert_eq!(bases.answered(&records["old2"]), Base::Last, "D3");
        assert_eq!(bases.held(), [Base::Last], "D3");
    }

    /// E1: a branch off the target with no record of its own compares
    /// against the nearest record on the target, as a target diff.
    #[test]
    fn a_branch_off_the_target_compares_against_the_target() {
        let records = BTreeMap::from([
            (String::from("m1"), record("t1", "main", 1)),
            (String::from("m2"), record("t2", "main", 2)),
        ]);
        let bases = Bases::of(&records, Some(Vec::new()), "work", commits(&["m2", "m1"]));
        assert_eq!(trees(bases), [("t2", DiffBase::Target)], "E1");
        assert_eq!(bases.answered(&records["m2"]), Base::MergeBase, "E1");
        assert_eq!(bases.held(), [Base::MergeBase], "E1");
    }

    /// D10: a base whose tree cannot be read widens the lookup to the next
    /// base, never out of it; with none readable, there is no comparison.
    #[test]
    fn an_unreadable_base_widens_to_the_next() {
        let records = BTreeMap::from([
            (String::from("b1"), record("pruned", "work", 3)),
            (String::from("m1"), record("tm", "main", 1)),
        ]);
        let bases = Bases::of(&records, Some(commits(&["b1"])), "else", commits(&["m1"]));
        let read = |base: &StepRecord| {
            (base.tree != "pruned").then(|| BTreeSet::from([String::from("a.txt")]))
        };
        let compared = bases
            .compared(read)
            .map(|(base, kind, diffs)| (base.tree.as_str(), kind, diffs));
        assert_eq!(
            compared,
            Some((
                "tm",
                DiffBase::Target,
                BTreeSet::from([String::from("a.txt")])
            )),
            "D10"
        );
        assert!(bases.compared(|_| None).is_none(), "D10: none readable");
    }

    /// B1, B2, C5: a lap keys only where a read path changed or the key's
    /// non-file parts moved; otherwise the base answers.
    #[test]
    fn a_lap_keys_only_on_a_changed_read_or_non_file_part() {
        let base = record("t", "work", 1);
        let none = BTreeSet::new();
        let one = BTreeSet::from([String::from("a.txt")]);
        assert!(!keyed_against(&none, "n", &base), "B1: nothing moved");
        assert!(keyed_against(&one, "n", &base), "B2: a read path changed");
        assert!(
            keyed_against(&none, "moved", &base),
            "C5: a non-file part moved"
        );
        assert_eq!(
            diff_counters(DiffBase::Record, false),
            "step counters diffs=1 diff_base=record keys=0",
            "B1"
        );
        assert_eq!(
            diff_counters(DiffBase::Target, true),
            "step counters diffs=1 diff_base=target keys=1",
            "E2"
        );
    }

    /// D2: every held base is asked in order: branch, last named, then target.
    #[test]
    fn every_held_base_is_asked_in_order() {
        let records = BTreeMap::from([
            (String::from("b1"), record("tb", "work", 3)),
            (String::from("n1"), record("tn", "work", 5)),
            (String::from("m1"), record("tm", "main", 1)),
        ]);
        let bases = Bases::of(&records, Some(commits(&["b1"])), "work", commits(&["m1"]));
        assert_eq!(
            trees(bases),
            [
                ("tb", DiffBase::Record),
                ("tn", DiffBase::Record),
                ("tm", DiffBase::Target)
            ],
            "D2"
        );
        assert_eq!(
            bases.held(),
            [Base::Branch, Base::Last, Base::MergeBase],
            "D2"
        );
    }

    /// No records: no base, and none held, so the key decides.
    #[test]
    fn no_records_hold_no_base() {
        let records = BTreeMap::new();
        let bases = Bases::of(&records, None, "work", commits(&["m1"]));
        assert!(trees(bases).is_empty(), "A0");
        assert!(bases.held().is_empty(), "A0");
    }
}
