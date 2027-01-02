//! Mutation coverage over the declared gate set (CLOUD-418, CLOUD-1267).
//!
//! # What this decides, and why nothing else in the tree decides it
//!
//! The obligation this repository already had was *"a rule ships with a runnable
//! gate"* — a gate that EXISTS. Nothing required evidence that it
//! DISCRIMINATES, and a test which passes on both the fixed and the broken code
//! satisfies every other rule here. That is this repo's most-repeated failure:
//! `land`'s refusal branch was dead for months (CLOUD-235), `timeout-check`'s
//! budgets were placeholders that could not fire (CLOUD-352), a shape rule whose
//! `pattern` was a program could never match and read as coverage (CLOUD-401) —
//! and then it happened live while building the landing lease, where a
//! concurrency test written for a real race PASSED ON THE BROKEN CODE.
//!
//! So: a gate is covered when a stated one-line corruption of it makes a NAMED
//! case in its declared suite go RED. **A pass under mutation is the defect.**
//!
//! # Why this is a verb rather than the shell task it replaces
//!
//! Its predecessor was `mise-tasks/mutant.sh`, and the predecessor could not
//! reach a single policy module: it resolved a gate's SOURCE with a Rego
//! fallback and its SUITE as a bats file named after the gate, unconditionally, so a mutation
//! applied to a `.rego` module had no suite that could turn red. Measured at the
//! time of the port: 32 modules, 32 `#MUTANT-EXEMPT` rows, 29 of them citing
//! that exact hole, 0 with a bats suite, and 141 compiled-binary tiers the
//! runner could not see.
//!
//! That hole was unfixable in place. `shell edit refused` declares one route,
//! `rule read first`, with no override and no hatch, so the coverage
//! mechanism could only be retired (CLOUD-1111 enumerated the three resolutions
//! and rejected the two that meant editing the program). This module is that
//! retirement.
//!
//! # The effect class
//!
//! `Cost::Effect` on the spawning side: it stages a tracked tree and runs
//! suites, so it cannot be `check`, which is declared `read` and structurally
//! cannot spawn (§5). CLOUD-1171 settled that the engine spawning is legitimate
//! — `batten perf` ships and runs hyperfine — and `perf.rs` is the shape this
//! follows.
//!
//! # The one behavioural change, and everything conserved around it
//!
//! **A gate's suite comes from a DECLARED mapping**: `#MUTANT-SUITE <path>`
//! beside the `#MUTANT` rows, and nothing else (CLOUD-2160). A source declaring
//! none, or naming a path no runner here recognizes, reports `no-suite` and runs
//! nothing — a guessed suite is a guessed verdict. A
//! `.rego` module can therefore name a crate's `tests/<x>.rs` — the tier
//! that actually drives the engine — as the suite a mutation must redden. The
//! declaration is read PER SOURCE: a preset gate is a directory of modules, and
//! each module's rows run under its own module's suite (see `Gate::suite_for`).
//!
//! Everything else is conserved from the predecessor, one signal at a time,
//! because each of them is a could-not-look and collapsing one into a pass is
//! the defect this exists to refuse: `no-such-gate`, `no-suite`,
//! `no-mutant-declared` (the anti-vacuity term — a listed gate with no
//! declaration FAILS, it is not skipped), `malformed-row`, `case-already-red`,
//! `names-no-case`, `filter-names-every-case`, `unappliable-mutation`,
//! `inert-mutation`, `self-mutating-row` and `SURVIVED`.
//!
//! Four harness properties travel with them:
//!
//! * **The tracked file is never mutated in place.** Mutating in place staged a
//!   mutant into a pushed commit on 2026-08-12; every run builds a throwaway
//!   copy of the tracked tree and mutates THAT.
//! * **The copy is a repository.** A suite whose gate asks git for its own
//!   enclosing worktree otherwise answered about whatever repository enclosed
//!   `$TMPDIR`, and the case came back red for a reason that had nothing to do
//!   with the mutation.
//! * **The tree is restored between rows.** A gate composing over a sibling was
//!   otherwise judged against the sibling's mutant, so the survivor it reported
//!   changed with the sweep ORDER — worse than a missed one.
//! * **The case must be GREEN before it is mutated.** "Red under mutation" is
//!   only evidence if the row was green without it; a case that can never pass
//!   is red either way and every mutation aimed at it reads as caught.
//!
//! # `#MUTANT-OWNER` is not an exemption
//!
//! A file may declare `#MUTANT-OWNER <KEY>|<one line>`. It is echoed on that
//! file's survivor lines and **changes no exit code** — the sweep is still red.
//! It exists so a predicate already known to be dead is reported with the row
//! that owns it rather than as an anonymous survivor. A declaration that
//! suppressed the finding would be the laundering this whole module refuses.
//!
//! # Output and exit
//!
//! Pointer-only (non-negotiable rule 4): the gate, the mutation id and the case.
//! Never a diff, and never a line of a mutated source. The exit contract is
//! [`crate::ExitCode`]'s: `0` every declared mutation caught, `2` the verdict (a
//! survivor, or any per-row finding), `3` could-not-look — a gate whose declared
//! suite cannot be resolved or run — and `1` usage.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// Write one sweep progress line to `$out` and say the step advanced to the
/// supervisor the run `$cache` names (CLOUD-2789; AU30, never the process's
/// environment): the line a person reads and the stamp the land's self-stall
/// arm reads are one write, so no stage can report to the log and stay still to
/// the lap. MEASURED ON #1276 at add313832: the declared sweep printed all 204
/// of its rows over 9,754 s and the lap was cancelled as stalled, because only
/// the judging loop told the task it moved.
///
/// Every `mutate sweep: row …` and `mutate schema: …` line goes through this,
/// and `every_sweep_line_says_the_step_advanced` refuses one written any other
/// way.
macro_rules! advance {
    ($cache:expr, $out:expr, $($arg:tt)*) => {{
        let line = ::std::format!($($arg)*);
        $crate::step::advanced($cache, &line);
        ::std::writeln!($out, "{line}")
    }};
}

pub mod cover;
pub mod resume;
pub mod schema;
pub mod shown;
pub mod stable;
pub mod trace;

/// The declaration markers, bare — the comment opener is [`OPENERS`]'s business.
///
/// Beside the code rather than in a manifest: a declaration in a second file is
/// a second authority that drifts.
///
/// **THE OPENER USED TO BE PART OF THE MARKER, AND THAT EXCLUDED AN ENTIRE
/// IMPLEMENTATION LANGUAGE** (CLOUD-1369). These read `#MUTANT `, matched with
/// `strip_prefix` and no trim, so a declaration could only live in a `#`-comment
/// file — bash or Rego. `#MUTANT` is not valid Rust, so no predicate in
/// a crate's `src/**` could carry one, while `obligations-bound` demands the
/// declared obligation file carry exactly that row. The pair was unsatisfiable
/// for every Rust change, and a shell suite was no escape because
/// `V-SHELL-RULE-ADDED` refuses adding one.
///
/// The measured cost was not the gap itself: CLOUD-1349's "shown able to fail"
/// was performed BY HAND — predicate edited to a constant, suite re-run, result
/// read by eye, edit reverted — which is a gated-model verdict standing where
/// non-negotiable rule 3 wants a command and an exit code. The revert then took
/// the uncommitted implementation with it.
///
/// **The trailing space is still load-bearing and is what keeps the four apart**:
/// `MUTANT ` can never match `MUTANT-EXEMPT`, whatever opener precedes it.
const ROW: &str = "MUTANT ";
const SUITE: &str = "MUTANT-SUITE ";
const OWNER: &str = "MUTANT-OWNER ";
const EXEMPT: &str = "MUTANT-EXEMPT ";

/// The comment openers a declaration may follow, longest first.
///
/// **Longest first is correctness, not tidiness.** Neither of these is a prefix
/// of the other today, so the order is inert — but a future opener that shares a
/// lead character with another (`#` and `#!`, say) would resolve to whichever
/// matched first, and a marker read against the shorter one keeps the remainder
/// in its slug. Sorting by length removes the class rather than relying on
/// today's set.
///
/// **An opener is required, and a bare marker is NOT a declaration.** A row must
/// be a comment in its own language or it is source the compiler will reject, and
/// accepting a bare `MUTANT ` would read a line of prose in any file as a
/// declaration.
const OPENERS: &[&str] = &["//", "#"];

/// The namespace an inline task's name carries (CLOUD-1909).
///
/// **A PREFIX, BECAUSE NAMES COLLIDE ACROSS A RETIREMENT.** The retirement
/// campaign keeps a program's name when it moves the body inline, so
/// `mise-tasks/<name>.sh` and `[tasks."<name>"]` routinely name the same gate
/// across a retirement. A bare name would resolve the shell program and leave the
/// inline block's declared rows unread while they read as declared.
const TASK_PREFIX: &str = "task-";

/// The file inline tasks are declared in, as the consumer names it.
///
/// **NAMED BY THE CONSUMER, NEVER BY THE CRATE** — non-negotiable rule 1, and
/// `document_facts::no_artifact_name_reaches_the_core` refused the first draft of
/// this route for spelling the manifest's filename here. Which file carries a
/// task table is a fact about the repository, so it arrives the way the enforced
/// set already does: `$MUTANT_TASKS`, declared beside `$MUTANT_GATES`.
///
/// **UNSET SWITCHES THE ROUTE OFF, and that is the safe direction.** A `task-`
/// name then resolves to nothing, which the sweep reports `no-such-gate` and the
/// census reports as a name resolving to no subject — a could-not-look, never a
/// quiet pass. Read from the environment for `suite_bound`'s reason: the runner's
/// own knobs arrive there, and this is one.
fn task_manifest(cache: &crate::run_cache::ParseCache) -> Option<String> {
    cache
        .env()
        .var("MUTANT_TASKS")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| declared_mutate(cache)?.tasks)
}

/// The committed `[mutate]` table (CLOUD-2974): where the preset and task arms
/// are declared when no environment overrides them, so a bare `mutate census`
/// censuses what a lap under the task runner does. Read through the run's
/// parse cache, which remembers the parse for the run.
fn declared_mutate(cache: &crate::run_cache::ParseCache) -> Option<crate::config_model::Mutate> {
    crate::resolve::committed(cache, cache.cwd(), &crate::resolve::Overrides::default())
        .ok()?
        .mutate()
        .clone()
}

/// The lap's base, `$BATTEN_LAP_BASE` (CLOUD-2973), against which a sweep
/// narrows the enforced set to the gates a change touched (CLOUD-2072). Unset or
/// blank, or under [`WHOLE_TREE`], the sweep covers the whole set, as it always
/// has. Read from the environment for `task_manifest`'s reason: the sweep's
/// scope is declared there. ONE BASE PER LAP: no variable of the sweep's own.
#[must_use]
pub fn changed_since(cache: &crate::run_cache::ParseCache) -> Option<String> {
    if whole_tree(cache) {
        return None;
    }
    crate::step::env_var(cache, cache.cwd(), crate::exec::LAP_BASE)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// The variable that asks `mutate cargo` for the whole workspace's mutants
/// rather than a change's (CLOUD-2849): the scheduled sweep's scope, declared
/// in the environment beside [`changed_since`]'s base for that function's
/// reason.
pub const WHOLE_TREE: &str = "MUTANT_WHOLE_TREE";

/// Whether [`WHOLE_TREE`] is set to anything but blank.
///
/// THE SCHEDULE'S PROOF OVER EVERY RUST SOURCE (CLOUD-2849): with the
/// hand-written Rust rows retired onto cargo-mutants, a sweep that only ever
/// listed a diff left code no change touches with no mutation judged against
/// its suite at all. A whole-tree run lists `--workspace` and carries no base.
#[must_use]
pub fn whole_tree(cache: &crate::run_cache::ParseCache) -> bool {
    cache
        .env()
        .var(WHOLE_TREE)
        .is_some_and(|value| !value.trim().is_empty())
}

/// The lines of one inline task's table, header included, or `None` where the
/// manifest declares no such task (CLOUD-1909).
///
/// **THE BLOCK, NEVER THE FILE, and that is the whole of the route.** Every inline
/// gate shares one source file, so a reader that took the file would let each
/// `task-` gate claim every `#MUTANT` row in it — and a sweep would then apply one
/// task's mutation against another task's suite and call the result coverage.
///
/// **ANCHORED TO A LINE THAT IS THE HEADER.** `[tasks.verify]` is spelled inside
/// comments hundreds of lines above the table it names; a substring search reads
/// the wrong region, which is the measured failure on CLOUD-1329. Both spellings
/// are accepted because both are valid TOML and the manifest uses both.
///
/// **THE BLOCK ENDS AT THE NEXT TABLE HEADER, NOT AT THE NEXT `[`.** A task body is
/// shell, and shell opens lines with `[` and `[[` at column zero — `ci-wait`'s body
/// does. A header carries no whitespace (`[tasks."build:release"]`, `[prune.cold]`),
/// and a shell test always does (`[ -n "$x" ]`), so that is the discriminator. The
/// opposite error would end the block inside a body and drop every declaration
/// written below it.
///
/// Public because the suites that pin a task's own body read it through this, so
/// there is one definition of where a task's table begins and ends rather than one
/// per suite.
#[must_use]
pub fn task_block(lines: &[String], name: &str) -> Option<Vec<String>> {
    let quoted = format!("[tasks.\"{name}\"]");
    let bare = format!("[tasks.{name}]");
    let start = lines.iter().position(|line| {
        let trimmed = line.trim_end();
        trimmed == quoted || trimmed == bare
    })?;
    let rest = lines[start + 1..]
        .iter()
        .take_while(|line| !is_table_header(line))
        .cloned();
    Some(std::iter::once(lines[start].clone()).chain(rest).collect())
}

/// Whether a manifest line opens a TOML table: `[` at column zero, `]` at the end,
/// and no whitespace between — which no line of shell satisfies.
fn is_table_header(line: &str) -> bool {
    let trimmed = line.trim_end();
    trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.chars().any(char::is_whitespace)
}

/// Every task name the manifest declares a table for, in file order.
fn task_names(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| is_table_header(line))
        .filter_map(|line| {
            let inner = line.trim_end().strip_prefix("[tasks.")?.strip_suffix(']')?;
            let name = inner
                .strip_prefix('"')
                .and_then(|quoted| quoted.strip_suffix('"'))
                .unwrap_or(inner);
            // A nested table (`[tasks.x.env]`) is part of its task, not a task.
            (!name.contains('.') || inner.starts_with('"')).then(|| name.to_owned())
        })
        .collect()
}

/// The lines a gate's declarations are read from, out of one of its sources.
///
/// Every source but the manifest is read whole, exactly as before. The manifest is
/// read as the named task's block alone — for a `task-` gate, so its reads cannot
/// reach another task's rows (CLOUD-1909).
fn declaring_lines(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    name: &str,
    source: &str,
) -> Option<Vec<String>> {
    declaring_in(cache, name, source, lines_of(cache.files(), root, source)?)
}

/// [`declaring_lines`] over a source's lines already read: the task block a
/// `task-` gate owns, else every line.
fn declaring_in(
    cache: &crate::run_cache::ParseCache,
    name: &str,
    source: &str,
    lines: Vec<String>,
) -> Option<Vec<String>> {
    match name.strip_prefix(TASK_PREFIX) {
        Some(task) if task_manifest(cache).as_deref() == Some(source) => task_block(&lines, task),
        _ => Some(lines),
    }
}

/// Strip a marker from a line, whatever comment opener introduced it.
///
/// Returns the row's body, or `None` where this line is not that declaration.
/// Leading whitespace is deliberately NOT trimmed: a declaration is a top-level
/// statement about the file, and permitting an indented one would let a marker
/// inside a nested block or a doc example read as a declaration of the whole
/// source.
fn strip_marker(line: &str, marker: &str) -> Option<String> {
    OPENERS
        .iter()
        .find_map(|opener| line.strip_prefix(opener)?.strip_prefix(marker))
        .map(str::to_owned)
}

/// What `no-suite` names for a gate none of whose sources declares a suite.
const UNDECLARED: &str = "undeclared";

/// Where the consumer keeps its presets, one directory per preset of `.rego`
/// modules, relative to the repository root: `$MUTANT_PRESETS`, read as
/// `MUTANT_TASKS` is, beside the rest of the sweep's scope. Unset, there is no
/// preset arm: the crate names no directory of a consumer's (rule 1,
/// CLOUD-2711).
fn presets_dir(cache: &crate::run_cache::ParseCache) -> Option<String> {
    cache
        .env()
        .var("MUTANT_PRESETS")
        .or_else(|| declared_mutate(cache)?.presets)
        .map(|value| value.trim().trim_end_matches('/').to_owned())
        .filter(|value| !value.is_empty())
}

/// One declared mutation: `#MUTANT <slug>|<script>|<case>`.
///
/// **Exactly three fields, counted before the split.** That is the root the
/// other evasions grow from: splitting first collapses every extra `|` into the
/// case filter, so a script containing one is silently truncated AND its tail
/// becomes part of the filter — an alternation with an empty leading branch,
/// which selects the whole suite. Both halves then read as coverage. Measured:
/// four rows in this tree carried 5 and 7 fields after a repair that left the
/// old tail in place, and the sweep called every one of them caught.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The mutation's id, reported with the gate.
    pub slug: String,
    /// The `sed` script applied to the source.
    pub script: String,
    /// The substring naming the case this mutation must redden.
    pub want: String,
    /// The source file this row was read from, repo-relative. A gate may have
    /// several (a preset is a directory), and each row mutates its own file.
    pub source: String,
    /// The `MUTANT-SUITE` this row is judged under, as declared: the nearest
    /// one above it in its source, else that source's first; `None` where the
    /// source declares none (CLOUD-2193). Kept as written so a declaration no
    /// runner recognizes can be named in the row's `no-suite`.
    pub suite: Option<String>,
    /// [`Row::suite`] as a runner resolves it, or `None` where it names no
    /// runner here; [`Gate::suite_for`] hands this back by reference.
    pub resolved: Option<Suite>,
}

/// How a gate's suite is run.
///
/// One variant per harness, and the declared mapping is what chooses between
/// them: the predecessor hardcoded one runner and could not express a second,
/// which is the whole of CLOUD-1267.
///
/// **THE NATIVE HARNESSES ARE CLOUD-2160's**, and they are here because the
/// consumers this verb serves are `tofu`, `kyverno`, `conftest` and Python, and no
/// mutation tool exists for Rego or Kyverno. The `#MUTANT` rows, their `sed`
/// scripts and the file arm already work on `.tf`, YAML, `.rego` and `.py`; only
/// the runner set was missing. Each arm reads the HARNESS'S OWN case verdict,
/// never its exit code alone (`probe_verdict.rs`'s rule): a failing case and a
/// run that could not load both exit non-zero, and only the first is evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suite {
    /// A Rust suite, run as `cargo test -- <case>`. The path is carried to be
    /// READ — for the existence check and the case census — and never to be
    /// turned into a target name.
    Cargo { path: String },
    /// `*.tftest.hcl`, run as `tofu test -json -filter=<file>`. The case is the
    /// `run` block's name, matched exactly against the `test_run` lines.
    Tofu { path: String },
    /// `kyverno-test.yaml`, run as `kyverno test <dir> -t <selector>`. The case
    /// is the `policy=…,rule=…,resource=…` selector, matched exactly.
    Kyverno { path: String },
    /// `*.rego`, run as `conftest verify -p <dir>`. The case is the `test_`
    /// rule's name, matched exactly. conftest has no case filter.
    Conftest { path: String },
    /// `test_*.py` or `*_test.py`, run as `pytest <file> -k <case>`. The case
    /// is a `-k` substring filter, as libtest's is for `Cargo`.
    Pytest { path: String },
    /// `policy:<module>.rego`: the module's own in-module `test_` rules, run by
    /// this engine's `policy test` over the staged tree (CLOUD-2904). The case
    /// is the full `test_` rule's name, matched exactly, so a row is judged by
    /// the module's isolated test rather than an end-to-end `it` case. Named
    /// apart from a bare `.rego` path, which stays `conftest`'s.
    Policy { path: String },
}

/// The prefix a `#MUTANT-SUITE` path carries to name [`Suite::Policy`].
pub const POLICY_SUITE: &str = "policy:";

impl Suite {
    /// The suite a declared path names, or `None` for a path this runner has no
    /// runner for — which is reported rather than guessed at.
    #[must_use]
    pub fn declared(path: &str) -> Option<Self> {
        if let Some(module) = path.strip_prefix(POLICY_SUITE) {
            return has_extension(module, "rego").then(|| Suite::Policy {
                path: module.to_owned(),
            });
        }
        let file = Path::new(path)
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        let path = path.to_owned();
        if file.ends_with(".tftest.hcl") {
            return Some(Suite::Tofu { path });
        }
        if file == "kyverno-test.yaml" {
            return Some(Suite::Kyverno { path });
        }
        if has_extension(&path, "rego") {
            return Some(Suite::Conftest { path });
        }
        if has_extension(&path, "py") && (file.starts_with("test_") || file.ends_with("_test.py")) {
            return Some(Suite::Pytest { path });
        }
        if !has_extension(&path, "rs") {
            return None;
        }
        // THE EXTENSION DECIDES AND NO PART OF THE PATH NAMES A TARGET.
        //
        // This used to derive `--test <stem>` from the file stem, on the reading
        // that "a target's name is its file stem wherever cargo found it". That
        // invoked non-negotiable rule 1 correctly and then broke it one level
        // down: a cargo target NAME is not a property of a source file at all.
        // Cargo compiles `tests/<dir>/main.rs` as one target and every sibling
        // in that directory as a MODULE inside it, so a stem is the target's
        // name only in the flat layout — itself a convention, and one this
        // repository stopped using (CLOUD-1267).
        //
        // Measured: after that move, every declared Rust suite resolved to a
        // `--test` argument naming no target, so all 32 answered `no-suite` —
        // exit 3, could-not-look, with the mapping silently enforcing nothing.
        //
        // So the runner asks for no target. `want` is a libtest substring
        // filter, which selects the case wherever it was compiled to, and that
        // is layout-agnostic in a way no path rule can be.
        Some(Suite::Cargo { path })
    }

    /// The repo-relative path of the file the suite lives in.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Suite::Cargo { path }
            | Suite::Tofu { path }
            | Suite::Kyverno { path }
            | Suite::Conftest { path }
            | Suite::Pytest { path }
            | Suite::Policy { path } => path,
        }
    }
}

/// One gate the sweep judges.
#[derive(Debug, Clone)]
pub struct Gate {
    /// The name `$MUTANT_GATES` carries — a task name, a module stem, or a
    /// preset name. Task names carry no extension, so every arm builds the
    /// filename rather than assuming the name is one (CLOUD-865).
    pub name: String,
    /// The sources this gate's rows are read from, repo-relative.
    pub sources: Vec<String>,
    /// The first source's declared suite, which a row whose own source declares
    /// none runs under — or `None` where no source declares one, which the
    /// sweep reports as `no-suite (undeclared)` and runs nothing for.
    ///
    /// **NO DEFAULT, AND THERE USED TO BE ONE** (CLOUD-2160). An undeclared
    /// source fell back to a bats file named after the gate, run through a
    /// runner this repository no longer carries — so the code still read as a
    /// supported route, and a consumer plan built on it before review caught it.
    pub suite: Option<Suite>,
    /// The first declared suite path no runner here recognizes, reported as
    /// `no-suite (<path>)` rather than guessed at.
    pub unrunnable: Option<String>,
    /// Every `#MUTANT-SUITE` each source declares, in order, keyed by that
    /// source.
    ///
    /// **EVERY DECLARATION, NOT ONE PER GATE OR PER SOURCE.** A preset gate is
    /// a directory of modules, and each module declares the suite its own cases
    /// live in; a module may declare several, each over the rows below it
    /// (CLOUD-2193). Keeping only the first found made every later line decide
    /// nothing: the census counted the wrong file, a declaration naming a
    /// missing file was never checked, and a change to it selected no sweep.
    /// [`Gate::suites`] reads this; a row's own is on the row.
    pub own_suites: BTreeMap<String, Vec<Suite>>,
    /// The declared mutations, in file then declaration order.
    pub rows: Vec<Row>,
    /// The owning row a known-dead predicate declares, echoed on a survivor and
    /// deciding nothing.
    pub owner: Option<String>,
}

impl Gate {
    /// The suite a row is judged under: the declaration above it in its own
    /// source (CLOUD-2193), else, where its source declares none, the gate's.
    /// `None` where neither resolves, including a declaration no runner here
    /// recognizes, which costs that row alone ([`Row::suite`] names it).
    #[must_use]
    pub fn suite_for<'a>(&'a self, row: &'a Row) -> Option<&'a Suite> {
        match &row.suite {
            Some(_) => row.resolved.as_ref(),
            None => self.suite.as_ref(),
        }
    }

    /// Every suite this gate's rows run under, the gate's own first, each once.
    #[must_use]
    pub fn suites(&self) -> Vec<&Suite> {
        let mut all: Vec<&Suite> = self.suite.iter().collect();
        for suite in self.own_suites.values().flatten() {
            if !all.contains(&suite) {
                all.push(suite);
            }
        }
        all
    }
}

/// What one row, or one gate, resolved to.
///
/// Every variant except [`Verdict::Caught`] is a finding. They are separate
/// variants rather than one failure because the predecessor's whole design is
/// that a could-not-look is distinguishable from "every mutation caught" —
/// collapsing them is the vacuous pass this module exists to refuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The mutation reddened the case it names. The only clean answer.
    Caught,
    /// The mutation ran and the case stayed green.
    Survived { want: String },
    /// The name resolves to no shell task, module or preset.
    NoSuchGate,
    /// The gate's declared suite does not exist.
    NoSuite { suite: String },
    /// The gate is in the enforced set and declares no mutation. The
    /// anti-vacuity term: without it the sweep reports success over a set it
    /// never touched.
    NoMutantDeclared,
    /// The row does not carry exactly three fields, or its case field is not
    /// one case (`rows_in`); `why` says which.
    MalformedRow { why: String },
    /// The filter matched no case, on either the clean or the mutated run.
    NamesNoCase { want: String },
    /// The suite was still running at its bound and was killed (CLOUD-1860).
    ///
    /// **ITS OWN VARIANT BECAUSE IT NAMES A DIFFERENT ARTIFACT.** A killed run
    /// selects no case, so this was indistinguishable from [`Verdict::NamesNoCase`]
    /// and reported as one — which points the reader at the DECLARATION, the one
    /// thing that is not wrong. The declaration is correct, the case exists, and
    /// what ran out was the clock.
    SuiteTimedOut { seconds: u64 },
    /// The runner printed no summary, so it never ran the suite — a build that
    /// failed or was contended (CLOUD-1910). Not the row's fault, and reported
    /// apart from [`Verdict::NamesNoCase`] so nobody fixes the wrong thing.
    SuiteDidNotRun { want: String, cause: String },
    /// The harness ran and reported the named case ERRORED rather than failed —
    /// a run that could not load what it was asked to judge (CLOUD-2160).
    ///
    /// **ITS OWN VARIANT, AND A COULD-NOT-LOOK, because the exit code cannot
    /// tell the two apart.** A parse-broken `.tf`, a policy conftest cannot
    /// load and a pytest collection error all exit non-zero exactly as a failing
    /// case does, so a sweep reading the code would call every mutation that
    /// breaks the parse `caught`. Only the case's own failure kills a mutant.
    CaseErrored { want: String },
    /// The suite never read the mutated copy the overlay held for this row, so
    /// it judged the UNMUTATED module (CLOUD-2839). Its reader leaves a receipt
    /// beside a copy it read ([`crate::preset::OVERLAY_READ`]), and none was
    /// there.
    ///
    /// **A COULD-NOT-LOOK, NEVER A SURVIVOR.** A reader that fell back to the
    /// embedded text in silence ran green over code nobody mutated, and that
    /// green run was reported `SURVIVED`: CLOUD-2836's one-off survivor.
    OverlayUnread { want: String },
    /// The case was already red before the mutation, so its redness afterwards
    /// is not evidence.
    CaseAlreadyRed { want: String },
    /// The filter selected more than the case it names — the whole suite under
    /// a substring filter, or a second case of the same name in a Cargo suite's
    /// binary — so redness could come from elsewhere and the row stops naming a
    /// case.
    FilterNamesEveryCase { want: String },
    /// The script would not apply.
    UnappliableMutation,
    /// The script changed nothing, so it proves nothing.
    InertMutation,
    /// The diff touched only declaration lines: a pattern spelled literally
    /// matches its own row, so the gate's behaviour is untouched and the
    /// mutation survives every run while reading as enforced coverage.
    SelfMutatingRow,
    /// A registered runner's program does not answer here (CLOUD-1746).
    RunnerAbsent,
    /// Two registered runners claim one source, so which judged it is unknown.
    RunnerOverlap,
    /// A declared row in a source a registered runner owns (CLOUD-2253). That
    /// runner judges the source and never reads the row, so the row is
    /// coverage-shaped nothing: refused, never skipped. 868 such rows
    /// accumulated in Rust while the sweep passed over them in silence.
    RunnerOwned {
        /// The runner that owns the source.
        runner: &'static str,
    },
    /// A `command` runner exited with neither 0 (caught) nor 2 (survived), or
    /// ran out of time, so it said nothing about the mutants (CLOUD-2211).
    ///
    /// NOT 1 FOR A SURVIVOR, because 1 is what an uncaught exception or a
    /// crashed wrapper exits with: reading it as a survivor would report a
    /// broken runner as a coverage gap, and reading it as caught would report it
    /// as coverage.
    RunnerErrored { code: Option<i32> },
}

impl Verdict {
    /// Whether this verdict is a finding at all.
    #[must_use]
    pub const fn is_finding(&self) -> bool {
        !matches!(self, Verdict::Caught)
    }

    /// Whether this verdict says the runner could not look, rather than saying
    /// something about the gate's coverage.
    ///
    /// The split decides the exit code, and it is the acceptance CLOUD-1267
    /// states in its own words: a gate whose declared suite cannot be resolved
    /// or run is exit `3` and must stay distinguishable from "every mutation
    /// caught".
    #[must_use]
    pub const fn could_not_look(&self) -> bool {
        matches!(
            self,
            Verdict::NoSuchGate
                | Verdict::NoSuite { .. }
                | Verdict::NamesNoCase { .. }
                | Verdict::SuiteTimedOut { .. }
                | Verdict::SuiteDidNotRun { .. }
                | Verdict::CaseErrored { .. }
                | Verdict::OverlayUnread { .. }
                | Verdict::CaseAlreadyRed { .. }
                | Verdict::UnappliableMutation
                | Verdict::RunnerAbsent
                | Verdict::RunnerOverlap
                | Verdict::RunnerErrored { .. }
        )
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Caught => write!(out, "caught"),
            Verdict::Survived { want } => write!(out, "SURVIVED ({want})"),
            Verdict::NoSuchGate => write!(out, "no-such-gate"),
            Verdict::NoSuite { suite } => write!(out, "no-suite ({suite})"),
            Verdict::NoMutantDeclared => write!(out, "no-mutant-declared"),
            Verdict::MalformedRow { why } => write!(out, "malformed-row ({why})"),
            Verdict::NamesNoCase { want } => write!(out, "names-no-case ({want})"),
            Verdict::SuiteTimedOut { seconds } => {
                write!(out, "suite-timed-out ({seconds}s)")
            }
            Verdict::SuiteDidNotRun { want, cause } => {
                write!(out, "suite-did-not-run ({want}): {cause}")
            }
            Verdict::CaseErrored { want } => write!(out, "case-errored ({want})"),
            Verdict::OverlayUnread { want } => write!(out, "overlay-unread ({want})"),
            Verdict::CaseAlreadyRed { want } => write!(out, "case-already-red ({want})"),
            Verdict::FilterNamesEveryCase { want } => {
                write!(out, "filter-names-every-case ({want})")
            }
            Verdict::UnappliableMutation => write!(out, "unappliable-mutation"),
            Verdict::InertMutation => write!(out, "inert-mutation"),
            Verdict::SelfMutatingRow => write!(out, "self-mutating-row"),
            Verdict::RunnerAbsent => write!(out, "runner-absent"),
            Verdict::RunnerOverlap => write!(out, "runner-overlap"),
            Verdict::RunnerOwned { runner } => write!(out, "runner-owned ({runner})"),
            Verdict::RunnerErrored { code: Some(code) } => {
                write!(out, "runner-errored (exit {code})")
            }
            Verdict::RunnerErrored { code: None } => write!(out, "runner-errored (no exit)"),
        }
    }
}

/// One reported line: a pointer and a verdict, never a payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The gate's name.
    pub gate: String,
    /// The mutation's id, absent for a gate-level verdict.
    pub slug: Option<String>,
    /// What the runner decided.
    pub verdict: Verdict,
    /// The owning row a known-dead predicate declares. Echoed, never acted on.
    pub owner: Option<String>,
}

impl fmt::Display for Finding {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.slug {
            Some(slug) => write!(out, "{}/{slug} {}", self.gate, self.verdict)?,
            None => write!(out, "{} {}", self.gate, self.verdict)?,
        }
        match &self.owner {
            Some(owner) => write!(out, " [owner {owner}]"),
            None => Ok(()),
        }
    }
}

/// What a whole sweep answered.
#[derive(Debug, Clone)]
pub struct Sweep {
    /// Every finding: the gate-level ones, then the rows', each in sorted gate
    /// order.
    pub findings: Vec<Finding>,
    /// How many declared mutations this sweep judged.
    pub declared: usize,
    /// How many of `declared` were answered from the row record rather than
    /// run ([`sweep_shard`]); always 0 where [`crate::step::bypassed`] holds.
    pub recorded: usize,
    /// How many gates this sweep answered for: a gate-level finding reported,
    /// or a row judged ([`sweep_shard`]).
    pub gates: usize,
}

impl Sweep {
    /// The exit code this sweep answers with.
    #[must_use]
    pub fn code(&self) -> crate::ExitCode {
        if self.findings.iter().any(|f| f.verdict.could_not_look()) {
            return crate::ExitCode::Internal;
        }
        if self.findings.is_empty() {
            crate::ExitCode::Success
        } else {
            crate::ExitCode::Violation
        }
    }

    /// How many findings are could-not-look rather than a verdict about
    /// coverage.
    ///
    /// THE SUMMARY LINE MUST NOT ADD THE TWO TOGETHER, and it did: a set naming
    /// gates a tree does not carry reported `124 of 0 declared mutation(s) …
    /// were not caught`, which states a coverage verdict over a denominator of
    /// zero — the exact conflation the variants above are separate to prevent,
    /// re-introduced one layer up in the rendering. The exit code was right
    /// throughout, which is what made it survive: nothing that reads the code
    /// could see it.
    #[must_use]
    pub fn unlooked(&self) -> usize {
        self.count(Class::Unlooked)
    }

    /// How many findings are rows the suite stayed green under: the only ones
    /// a coverage verdict over `declared` is about.
    #[must_use]
    pub fn survived(&self) -> usize {
        self.count(Class::Survived)
    }

    /// How many findings are rows that prove nothing as written, whatever the
    /// suite does: inert, self-mutating, malformed, or naming every case.
    #[must_use]
    pub fn row_defects(&self) -> usize {
        self.count(Class::RowDefect)
    }

    /// How many findings are about a gate rather than a row of it: no row
    /// declared, or a source a runner owns. NOT OVER `declared` (#1276): a set
    /// of one rowless gate read `1 of 0 declared mutation(s) … were not caught`.
    #[must_use]
    pub fn gate_level(&self) -> usize {
        self.count(Class::GateLevel)
    }

    fn count(&self, class: Class) -> usize {
        self.findings
            .iter()
            .filter(|f| f.verdict.class() == class)
            .count()
    }
}

/// Which line of a sweep's summary a verdict is counted on. Every verdict has
/// exactly one, BY AN EXHAUSTIVE MATCH ([`Verdict::class`]), so a new variant
/// cannot fall into a count it does not belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Caught,
    Survived,
    RowDefect,
    GateLevel,
    Unlooked,
}

impl Verdict {
    const fn class(&self) -> Class {
        match self {
            Verdict::Caught => Class::Caught,
            Verdict::Survived { .. } => Class::Survived,
            Verdict::MalformedRow { .. }
            | Verdict::FilterNamesEveryCase { .. }
            | Verdict::InertMutation
            | Verdict::SelfMutatingRow => Class::RowDefect,
            Verdict::NoMutantDeclared | Verdict::RunnerOwned { .. } => Class::GateLevel,
            Verdict::NoSuchGate
            | Verdict::NoSuite { .. }
            | Verdict::NamesNoCase { .. }
            | Verdict::SuiteTimedOut { .. }
            | Verdict::SuiteDidNotRun { .. }
            | Verdict::CaseErrored { .. }
            | Verdict::OverlayUnread { .. }
            | Verdict::CaseAlreadyRed { .. }
            | Verdict::UnappliableMutation
            | Verdict::RunnerAbsent
            | Verdict::RunnerOverlap
            | Verdict::RunnerErrored { .. } => Class::Unlooked,
        }
    }
}

// ---------------------------------------------------------------------------
// Reading the declarations.
// ---------------------------------------------------------------------------

/// Whether a repo-relative path carries this extension.
///
/// Through `Path` rather than a suffix test, because a suffix test also matches
/// a filename that merely ends in those bytes with no separator before them.
fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|found| found == extension)
}

/// Every line of `path` under `root`, or `None` where it will not read.
fn lines_of(files: &dyn crate::fsio::files::Files, root: &Path, path: &str) -> Option<Vec<String>> {
    let text = files.lines_at(root.join(path)).ok()?;
    Some(text.map_while(Result::ok).collect())
}

/// The value after a marker on the first line that carries it.
///
/// Goes through [`strip_marker`] rather than `strip_prefix`, and that is the half
/// of CLOUD-1369 a compiler cannot catch: dropping the `#` from the marker
/// constants left this function matching a BARE `MUTANT-SUITE ` at column zero,
/// which no file in the tree carries. It compiled clean and would have silently
/// stopped resolving every landed `.rego` declaration — a suite reading as
/// undeclared, an owner and an exemption reading as absent. Compile-clean
/// and gate-dead is the same shape `rules/policy-modules.md` opens with.
fn declared(lines: &[String], marker: &str) -> Option<String> {
    lines.iter().find_map(|line| strip_marker(line, marker))
}

/// Every well-formed `#MUTANT` row in one source under `root`, for a census that
/// applies them (CLOUD-2255): a malformed row is the sweep's to report.
#[must_use]
pub fn rows_of(files: &dyn crate::fsio::files::Files, root: &Path, source: &str) -> Vec<Row> {
    lines_of(files, root, source).map_or_default(|lines| {
        rows_in(&lines, source)
            .into_iter()
            .filter_map(std::result::Result::ok)
            .collect()
    })
}

/// Why [`rows_in`] refuses a three-field row whose case field is not one case.
const NOT_ONE_CASE: &str = "case field is not one case";

/// The `#MUTANT` rows in one source, refusing a row that is not three fields,
/// as `(slug, why)`.
///
/// The count precedes the split because after the split the evidence is gone: a
/// case filter holding a `|` is indistinguishable from one that meant to.
///
/// A CASE FIELD IS ONE CASE NAME, so whitespace or a marker (an opener then
/// `MUTANT`) in it is refused here (CLOUD-2586). Removing a row together with its line break glued
/// the next line's `//MUTANT-SUITE <path>` onto the row above: three fields
/// still, a case that names nothing, and the suite switch lost. The sweep read
/// it `names-no-case` only when it reached that source; the census reads every
/// row and names this one by `path:line`.
///
/// EACH ROW CARRIES THE SUITE ABOVE IT (CLOUD-2193). A source may declare
/// several (`land.rs` declares four, `lib.rs` fifteen), and every author of a
/// later one wrote its rows under it; reading only the first judged them all
/// under the first, so a change to a later suite selected no sweep and the
/// every-case check counted the wrong file. A row above every declaration
/// keeps the first, which is all a single-declaration source ever had.
fn rows_in(lines: &[String], source: &str) -> Vec<std::result::Result<Row, (String, String)>> {
    let first = declared(lines, SUITE);
    let mut above = first.clone();
    let mut rows = Vec::new();
    for line in lines {
        if let Some(suite) = strip_marker(line, SUITE) {
            above = Some(suite);
            continue;
        }
        let Some(body) = strip_marker(line, ROW) else {
            continue;
        };
        let fields: Vec<&str> = body.split('|').collect();
        let [slug, script, want] = fields.as_slice() else {
            let why = format!("{} fields, want 3", fields.len());
            rows.push(Err((fields[0].to_owned(), why)));
            continue;
        };
        let glued = OPENERS
            .iter()
            .any(|opener| want.contains(&format!("{opener}MUTANT")));
        if glued || want.contains(char::is_whitespace) {
            rows.push(Err(((*slug).to_owned(), String::from(NOT_ONE_CASE))));
            continue;
        }
        rows.push(Ok(Row {
            slug: (*slug).to_owned(),
            script: (*script).to_owned(),
            want: (*want).to_owned(),
            source: source.to_owned(),
            resolved: above.as_deref().and_then(Suite::declared),
            suite: above.clone(),
        }));
    }
    rows
}

/// The sources a gate name resolves to, in the order the predecessor resolved
/// them: a shell task first, then a module of the same name, then a preset
/// directory — and after the engine and inline-task arms, a name that IS a
/// repo-relative file path.
///
/// The preset arm is CLOUD-1267's addition and it is not decoration: a preset
/// ships to every consumer and its predicates are the ones a `[[pattern]]` row
/// cannot reach, so a runner blind to that directory is blind to the class the
/// sweep exists to find.
#[must_use]
pub fn sources_for(cache: &crate::run_cache::ParseCache, root: &Path, name: &str) -> Vec<String> {
    let task = format!("mise-tasks/{name}.sh");
    if cache.files().is_file(&root.join(&task)) {
        return vec![task];
    }
    let module = format!("policy/{name}.rego");
    if cache.files().is_file(&root.join(&module)) {
        return vec![module];
    }
    let mut found: Vec<String> = presets_dir(cache)
        .and_then(|presets| {
            cache
                .files()
                .list(&root.join(&presets).join(name))
                .ok()
                .map(|files| (presets, files))
        })
        .map_or_default(|(presets, files)| {
            files
                .iter()
                .filter(|file| has_extension(file, "rego"))
                .map(|file| format!("{presets}/{name}/{file}"))
                .collect()
        });
    // Sorted so the sweep is byte-stable: a directory read has no order, and a
    // report whose row order varies per run cannot be diffed.
    found.sort();
    if !found.is_empty() {
        return found;
    }
    // THE INLINE-TASK ARM (CLOUD-1909), LAST OF ALL, so it stays additive:
    // a name that resolved to anything before still resolves to exactly that, so
    // no landed gate changes meaning by growing a same-named task block.
    if let Some(task) = name.strip_prefix(TASK_PREFIX)
        && let Some(manifest) = task_manifest(cache)
        && lines_of(cache.files(), root, &manifest)
            .is_some_and(|lines| task_block(&lines, task).is_some())
    {
        return vec![manifest];
    }
    // THE FILE ARM (CLOUD-1991), after every other for the same additive reason: a
    // predicate evaluated by a tool the engine does not host — a Pkl module beside
    // the hook config it reads, say — lives in a file no arm above can name. The
    // gate name IS that file's repo-relative path, so a row declared in it mutates
    // the predicate itself rather than a caller's spelling of it. A kebab gate name
    // carries no extension, so no landed name can start resolving here.
    if is_source_path(name) && cache.files().is_file(&root.join(name)) {
        return vec![name.to_owned()];
    }
    Vec::new()
}

/// Whether a gate name is a repo-relative file path the file arm may resolve: it
/// carries an extension, and every component is a plain name — so it can neither
/// be absolute nor climb out of the root with `..`.
fn is_source_path(name: &str) -> bool {
    let path = Path::new(name);
    path.extension().is_some()
        && path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
}

/// Resolve one gate name against the tree.
///
/// `None` where the name resolves to no source at all — the caller reports
/// `no-such-gate` rather than skipping, because a name in the set that resolves
/// to nothing is exactly the drift the census exists to find.
#[must_use]
pub fn resolve(cache: &crate::run_cache::ParseCache, root: &Path, name: &str) -> Option<Gate> {
    gate_of(cache, root, name, &sources_for(cache, root, name))
}

/// The gate `name` is over `sources`, or `None` for no source: [`resolve`]'s
/// reading, apart from where the sources were found.
fn gate_of(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    name: &str,
    sources: &[String],
) -> Option<Gate> {
    if sources.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    let mut malformed = Vec::new();
    let mut suite = None;
    let mut unrunnable = None;
    let mut own_suites = BTreeMap::new();
    let mut owner = None;
    for source in sources {
        let Some(lines) = declaring_lines(cache, root, name, source) else {
            continue;
        };
        // EVERY DECLARATION IN THE SOURCE, NOT ITS FIRST (CLOUD-2193): each
        // is a suite some of its rows run under, so each is one a change can
        // weaken. A source's FIRST naming a path no runner here recognizes is
        // reported as `no-suite` under that path for the gate, as before; a
        // later one costs only the rows under it ([`Gate::suite_for`]).
        let mut own = Vec::new();
        for (index, raw) in lines
            .iter()
            .filter_map(|line| strip_marker(line, SUITE))
            .enumerate()
        {
            match Suite::declared(&raw) {
                Some(resolved) => {
                    suite = suite.or(Some(resolved.clone()));
                    own.push(resolved);
                }
                None if index == 0 => unrunnable = unrunnable.or(Some(raw)),
                None => {}
            }
        }
        if !own.is_empty() {
            own_suites.insert(source.clone(), own);
        }
        owner = owner.or_else(|| declared(&lines, OWNER));
        for row in rows_in(&lines, source) {
            match row {
                Ok(row) => rows.push(row),
                Err(bad) => malformed.push(bad),
            }
        }
    }
    // A malformed row is carried as a row whose script cannot apply, so the
    // caller reports it in place rather than losing it: the predecessor
    // reported it and counted it as declared, and a repair that dropped it
    // would make a broken declaration cheaper than an honest one.
    for (head, why) in malformed {
        rows.push(Row {
            slug: head,
            script: String::new(),
            want: format!("\u{0}malformed:{why}"),
            source: sources[0].clone(),
            suite: None,
            resolved: None,
        });
    }
    Some(Gate {
        name: name.to_owned(),
        sources: sources.to_vec(),
        suite,
        unrunnable,
        own_suites,
        rows,
        owner,
    })
}

/// The enforced set: the committed `[mutate].gates`, expanded, then every name
/// `$MUTANT_GATES` adds (CLOUD-2010).
///
/// **ONE COMMITTED AUTHORITY, PLUS A RAISE-ONLY OVERRIDE** (house-style §8). The
/// set used to be the variable alone, which only this repository's own task
/// runner set, so every consumer refused with `MUTANT_GATES is unset`. The
/// variable still adds names and can never remove one the table declares.
///
/// An empty set is fatal rather than an empty sweep: a task that silently
/// covers nothing is the defect this exists to refuse, one level up.
///
/// # Errors
///
/// Both empty, a `[mutate]` glob or scope that does not compile, or a tree
/// whose tracked paths cannot be listed for a glob, is a usage error
/// (→ exit `1`).
pub fn enforced_set(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    table: Option<&crate::config_model::Mutate>,
) -> Result<Vec<String>> {
    let mut names = committed(cache, root, table)?;
    let raw = cache.env().var("MUTANT_GATES").unwrap_or_default();
    for name in raw
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !names.iter().any(|have| have == name) {
            names.push(name.to_owned());
        }
    }
    if names.is_empty() {
        bail!(
            "the enforced set is empty — `[mutate].gates` in the committed batten.toml declares \
             no gate and $MUTANT_GATES adds none. An empty set makes this a sweep that silently \
             covers nothing, which is the defect it exists to refuse."
        );
    }
    Ok(names)
}

/// The gates one sweep judges: `names` itself where `wanted` is empty, else
/// exactly the `wanted` names, in the set's order (CLOUD-2904, `--gate`).
///
/// # Errors
///
/// A wanted name the enforced set does not hold: a selector that matched
/// nothing and swept nothing would read as a pass over a gate never judged.
pub fn selected_gates(names: Vec<String>, wanted: &[String]) -> Result<Vec<String>> {
    if wanted.is_empty() {
        return Ok(names);
    }
    let unknown: Vec<&String> = wanted.iter().filter(|name| !names.contains(name)).collect();
    if !unknown.is_empty() {
        bail!(
            "--gate names {} that the enforced set does not hold; a gate is swept only from \
             `[mutate].gates` and `$MUTANT_GATES`",
            unknown
                .iter()
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(names
        .into_iter()
        .filter(|name| wanted.contains(name))
        .collect())
}

/// The committed table's gates, each glob expanded to the names its matches
/// already have as subjects, in tracked-path order.
fn committed(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    table: Option<&crate::config_model::Mutate>,
) -> Result<Vec<String>> {
    let Some(table) = table else {
        return Ok(Vec::new());
    };
    // Compiled here, where an error can still be a usage error, so the census's
    // declaration arm below never meets a scope it cannot read.
    crate::path_set::PathSet::scope(&table.scope)?;
    let declared = &table.gates;
    let tracked = if declared.iter().any(|entry| entry.contains('*')) {
        crate::git::tracked_paths(&cache.env(), root)
            .context("mutate: could not list the tracked tree to expand `[mutate].gates`")?
    } else {
        std::collections::BTreeSet::new()
    };
    let mut names: Vec<String> = Vec::new();
    for entry in declared {
        let expanded = if entry.contains('*') {
            let selector = crate::selector::Selector::new(entry)?;
            let matched: Vec<String> = tracked
                .iter()
                .filter(|path| selector.matches(path))
                .map(|path| subject_name(cache, root, path))
                .collect();
            // A glob matching nothing stays as written: it resolves to no
            // source, so the census names it rather than the set shrinking
            // silently around it.
            if matched.is_empty() {
                vec![entry.clone()]
            } else {
                matched
            }
        } else {
            vec![entry.clone()]
        };
        for name in expanded {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    Ok(names)
}

/// The name a tracked file already has as a subject: `X` for `policy/X.rego`,
/// the task name for `mise-tasks/X.sh`, the preset for a preset's module — and its own path, the file arm's name, for a
/// file no other arm names.
///
/// **CHECKED BY RESOLVING IT BACK**, so a name is only offered where
/// [`sources_for`] would take it to this very file: a module whose stem a shell
/// task also carries resolves to the task, and gets its path instead.
fn subject_name(cache: &crate::run_cache::ParseCache, root: &Path, path: &str) -> String {
    let presets = presets_dir(cache).map(|presets| format!("{presets}/"));
    let candidates = [
        path.strip_prefix("mise-tasks/")
            .and_then(|rest| rest.strip_suffix(".sh"))
            .map(str::to_owned),
        path.strip_prefix("policy/")
            .and_then(|rest| rest.strip_suffix(".rego"))
            .map(str::to_owned),
        presets
            .as_deref()
            .and_then(|presets| path.strip_prefix(presets))
            .and_then(|rest| rest.split_once('/'))
            .map(|(name, _)| name.to_owned()),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|name| {
            !name.contains('/')
                && sources_for(cache, root, name)
                    .iter()
                    .any(|source| source == path)
        })
        .unwrap_or_else(|| path.to_owned())
}

// ---------------------------------------------------------------------------
// Narrowing the set to a change (CLOUD-2072).
// ---------------------------------------------------------------------------

/// The enforced gates a change can move, so a sweep can run at admission over
/// the gates a pull request touched rather than on a schedule over all of them.
///
/// A gate is touched when a changed path is one of its sources, or one of
/// [`Gate::suites`] whose CODE changed (`code_changed`, the paths whose
/// non-comment remainder moved): a weaker suite is the commonest way a gate stops
/// discriminating, so a change to the suite alone must re-sweep its rows, and a
/// comment edit to one cannot weaken it. A source is read whole, comments
/// included, because a gate's rows are comment lines in it.
///
/// A changed path inside a PRESET gate's directory touches that gate too, and
/// that is what reaches a DELETED module: `resolve` reads the tree as it is now,
/// so a module the change removed is no longer among the gate's sources, and a
/// match on sources alone let the deletion pass unswept (review of #1099).
///
/// A gate whose rows another registered runner owns is touched like any other,
/// so the sweep reaches its rows and refuses each as `runner-owned`: a row is
/// never judged by two runners, and never passed over by both.
///
/// A name that resolves to nothing is KEPT. Narrowing it away would turn the
/// sweep's `no-such-gate` report into silence; could-not-look widens here as it
/// does in `ci suites`.
#[must_use]
pub fn touched(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    names: &[String],
    changed: &std::collections::BTreeSet<String>,
    code_changed: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    names
        .iter()
        .filter(|name| {
            resolve(cache, root, name)
                .is_none_or(|gate| changed_by(cache, root, &gate, name, changed, code_changed))
        })
        .cloned()
        .collect()
}

/// Whether the change moves `gate`: a changed path is one of its sources, a
/// [`Gate::suites`] entry whose code changed, inside its preset directory, or a
/// file one of its rows' cases lives in ([`case_files`], #1276) whose code
/// changed ([`touched`]'s arms).
fn changed_by(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    gate: &Gate,
    name: &str,
    changed: &std::collections::BTreeSet<String>,
    code_changed: &std::collections::BTreeSet<String>,
) -> bool {
    let by_source = gate.sources.iter().any(|path| changed.contains(path));
    // A suite whose every row is judged by its module's own case is never run
    // (#1276), so it touches nothing; any other declaration still does,
    // including one no row sits under yet (CLOUD-2193).
    let unrun = |suite: &Suite| {
        let mut judged = gate
            .rows
            .iter()
            .filter(|row| gate.suite_for(row) == Some(suite))
            .peekable();
        judged.peek().is_some() && judged.all(|row| judged_by_module(cache, root, row))
    };
    let by_suite = || {
        gate.suites()
            .iter()
            .any(|s| code_changed.contains(s.path()) && !unrun(s))
    };
    let by_preset = || {
        presets_dir(cache).is_some_and(|presets| {
            let dir = format!("{presets}/{name}/");
            changed.iter().any(|path| path.starts_with(&dir))
        })
    };
    let by_case = || {
        gate.rows.iter().any(|row| {
            gate.suite_for(row).is_some_and(|suite| {
                case_files(
                    cache.files(),
                    cache.memo::<crate::mutate::SweepMemo>(),
                    root,
                    suite,
                    &row.want,
                )
                .iter()
                .any(|path| code_changed.contains(path))
            })
        })
    };
    by_source || by_suite() || by_preset() || by_case()
}

/// The names of `names` a change ENROLLED since `base` (#1276): a gate joining
/// the set moves nothing of its own, so [`touched`] alone never swept it, and a
/// new gate's first survivor waited for some later edit to its source.
///
/// READ FROM THE TWO FILES THE SET IS DECLARED IN, the committed authority's
/// `[mutate]` and the task manifest `$MUTANT_TASKS` names beside
/// `$MUTANT_GATES`, and only where the change touched one: a name occurring
/// more often in one now than at `base` was enrolled. A glob newly written
/// there enrolls every name whose sources it matches. It counts words, not
/// keys, so a name newly mentioned elsewhere in either file widens the sweep,
/// which is the direction could-not-look takes here; a base that cannot be
/// read is an empty file, and widens the same way.
#[must_use]
pub fn enrolled_since(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    base: &str,
    names: &[String],
    changed: &std::collections::BTreeSet<String>,
) -> std::collections::BTreeSet<String> {
    let mut declaring = vec![crate::config_model::CONFIG_FILE.to_owned()];
    declaring.extend(task_manifest(cache));
    let mut grown: BTreeMap<String, isize> = BTreeMap::new();
    for path in declaring.iter().filter(|path| changed.contains(*path)) {
        let now = cache
            .files()
            .source_text_at(root.join(path))
            .unwrap_or_default();
        let then = crate::git::show(&cache.env(), root, base, path).unwrap_or_default();
        for word in set_words(&now) {
            *grown.entry(word.to_owned()).or_default() += 1;
        }
        for word in set_words(&then) {
            *grown.entry(word.to_owned()).or_default() -= 1;
        }
    }
    let new: std::collections::BTreeSet<String> = grown
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(word, _)| word)
        .collect();
    let globs: Vec<crate::selector::Selector> = new
        .iter()
        .filter(|word| word.contains('*'))
        .filter_map(|word| crate::selector::Selector::new(word).ok())
        .collect();
    names
        .iter()
        .filter(|name| {
            new.contains(*name)
                || (!globs.is_empty()
                    && resolve(cache, root, name).is_some_and(|gate| {
                        gate.sources
                            .iter()
                            .any(|source| globs.iter().any(|glob| glob.matches(source)))
                    }))
        })
        .cloned()
        .collect()
}

/// The words a set declaration can carry a name or glob in: runs of the
/// characters a gate name, path or glob is spelled with.
fn set_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || "._-/*".contains(c)))
        .filter(|word| !word.is_empty())
}

// ---------------------------------------------------------------------------
// The runner registry (CLOUD-1746).
// ---------------------------------------------------------------------------

/// The registry's declaration: `<runner>=<glob>[,<glob>…]`, entries split by `;`.
///
/// AN ENVIRONMENT VALUE, BESIDE `$MUTANT_GATES`, for `task_manifest`'s reason:
/// the sweep's whole scope is declared there today, and CLOUD-2010 moves the set
/// into config together rather than one key at a time.
pub const RUNNERS: &str = "MUTANT_RUNNERS";

/// Which registered runner this invocation ALSO runs, by its id, after the
/// declared runner's sweep. Unset runs the declared runner alone, which is what
/// `verify` does; a CI job sets it where the runner is installed.
pub const RUNNER: &str = "MUTANT_RUNNER";

/// The shard this invocation takes, as `k/n` with `k` counted from zero: slice
/// `k` of the declared runner's rows ([`shard_owns_row`]), and the registered
/// runner's own shard `k`.
pub const SHARD: &str = "MUTANT_SHARD";

/// The gates whose GATE-LEVEL findings one `$MUTANT_SHARD` of `k/n` reports:
/// every `n`-th of the sorted set, starting at `k`, so each is reported once.
///
/// Rows are sliced finer, by [`shard_owns_row`] (CLOUD-2533): slicing by gate put
/// a 45-row gate on one shard, past the `mutants` job's bound. Sorted first, so
/// every shard of one run slices the same order and the slices partition the set.
///
/// # Errors
///
/// A value that is not `k/n` with `n > 0` and `k < n`.
pub fn shard_of(names: &[String], shard: &str) -> Result<Vec<String>, String> {
    Ok(by_shard(names, Some(shard_parsed(shard)?))
        .into_iter()
        .filter(|(_, owned)| *owned)
        .map(|(name, _)| name.clone())
        .collect())
}

/// Every name once, sorted, with whether `shard` owns it: the one order every
/// shard of a run numbers the gates in, so [`shard_of`] and [`sweep_shard`]
/// agree. Gates are dealt by the same rule as rows, [`shard_owns_row`].
fn by_shard(names: &[String], shard: Option<(usize, usize)>) -> Vec<(&String, bool)> {
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort();
    sorted.dedup();
    sorted
        .into_iter()
        .enumerate()
        .map(|(index, name)| (name, shard_owns_row(index, shard)))
        .collect()
}

/// Whether the declared row numbered `index` (counted across the sorted gates,
/// each gate's rows as declared) is this shard's to judge: every row when
/// unsharded, else every `n`-th starting at `k`.
///
/// BY ROW, NOT BY GATE (CLOUD-2533). A gate's rows share one staged tree and one
/// suite build, so a gate split across shards pays that build on each; that is
/// one warm build against a shard that cannot finish at all.
#[must_use]
pub fn shard_owns_row(index: usize, shard: Option<(usize, usize)>) -> bool {
    shard.is_none_or(|(k, n)| index % n == k)
}

/// A mutation runner the registry can name.
///
/// CLOSED, for [`Program`]'s reason (CLOUD-1924): a runner is a program this
/// module spawns and an outcome format it reads, so a new one is a variant a
/// reviewer reads rather than an argv a consumer types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunnerKind {
    /// The hand-rolled runner: applies each declared `MUTANT` row's sed script
    /// and requires the case the row names to go red. It owns every source no
    /// other runner is registered for, so no source is ever owned by none.
    Declared,
    /// `cargo mutants --in-diff`: generates its own mutants over the changed
    /// functions of the Rust sources it owns, and runs against each the suites
    /// that source declares beside its own unit tests.
    CargoMutants,
    /// The consumer's own mutation tool (CLOUD-2211), run once over the sources
    /// it owns. Its argv is committed `[mutate] command`, so the CLOSED principle
    /// above still holds: the program is one a reviewer reads in the authority,
    /// and only its exit code is read — 0 caught, 2 survived, anything else
    /// [`Verdict::RunnerErrored`].
    Command,
}

impl RunnerKind {
    /// The id the registry and `$MUTANT_RUNNER` spell.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            RunnerKind::Declared => "declared",
            RunnerKind::CargoMutants => "cargo-mutants",
            RunnerKind::Command => "command",
        }
    }

    /// The runner an id names, or `None` for an id no runner carries.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        [
            RunnerKind::Declared,
            RunnerKind::CargoMutants,
            RunnerKind::Command,
        ]
        .into_iter()
        .find(|kind| kind.id() == id)
    }
}

/// Which registered runner owns which sources.
///
/// Every source has exactly one owner: the first registered runner whose glob
/// matches it, else [`RunnerKind::Declared`]. Two runners matching one source is
/// [`Registry::owner`]'s error, because a source judged twice is a second
/// mutation system and a source judged by the wrong one is a silent gap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    owns: Vec<(RunnerKind, String)>,
    /// The `command` runner's argv, from committed `[mutate] command`.
    command: Vec<String>,
}

impl Registry {
    /// Read a declaration (see [`RUNNERS`]).
    ///
    /// # Errors
    ///
    /// An entry with no `=`, a runner id no variant carries, or a glob given to
    /// the declared runner, which owns by default and takes none.
    pub fn parse(raw: &str) -> Result<Self> {
        let mut owns = Vec::new();
        for entry in raw
            .split(';')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            let Some((id, globs)) = entry.split_once('=') else {
                bail!("{RUNNERS} entry `{entry}` is not `<runner>=<glob>[,<glob>]`");
            };
            let Some(kind) = RunnerKind::parse(id.trim()) else {
                bail!(
                    "{RUNNERS} names `{}`, which is no runner: the runners are `declared`, \
                     `cargo-mutants` and `command`",
                    id.trim()
                );
            };
            if kind == RunnerKind::Declared {
                bail!(
                    "{RUNNERS} gives `declared` globs, but it owns every source no other runner \
                     is registered for and takes none"
                );
            }
            for glob in globs
                .split(',')
                .map(str::trim)
                .filter(|glob| !glob.is_empty())
            {
                owns.push((kind, glob.to_owned()));
            }
        }
        Ok(Self {
            owns,
            ..Self::default()
        })
    }

    /// Attach the `command` runner's committed argv (CLOUD-2211).
    ///
    /// # Errors
    ///
    /// The registry registers `command` and `[mutate] command` declares no argv:
    /// a runner with nothing to run would otherwise be found absent only where it
    /// runs, as a could-not-look, rather than here as the usage error it is.
    pub fn with_command(mut self, argv: &[String]) -> Result<Self> {
        if argv.is_empty() && self.registered().contains(&RunnerKind::Command) {
            bail!(
                "{RUNNERS} registers `command`, and `[mutate] command` in batten.toml declares no \
                 argv for it to run"
            );
        }
        self.command = argv.to_vec();
        Ok(self)
    }

    /// The registry `$MUTANT_RUNNERS` declares; unset is the empty registry, in
    /// which the declared runner owns everything.
    ///
    /// # Errors
    ///
    /// [`Registry::parse`]'s.
    pub fn from_env(cache: &crate::run_cache::ParseCache) -> Result<Self> {
        Self::parse(&cache.env().var(RUNNERS).unwrap_or_default())
    }

    /// The runner that owns `path`.
    ///
    /// # Errors
    ///
    /// Two different runners register a glob matching it.
    pub fn owner(&self, path: &str) -> Result<RunnerKind> {
        let owners: std::collections::BTreeSet<RunnerKind> = self
            .owns
            .iter()
            .filter(|(_, glob)| crate::selector::glob_match(glob, path))
            .map(|(kind, _)| *kind)
            .collect();
        let mut owners = owners.into_iter();
        match (owners.next(), owners.next()) {
            (None, _) => Ok(RunnerKind::Declared),
            (Some(kind), None) => Ok(kind),
            (Some(first), Some(second)) => bail!(
                "{RUNNERS} registers both `{}` and `{}` for {path}; a source has one owner",
                first.id(),
                second.id()
            ),
        }
    }

    /// Whether the declared runner judges `row`. An overlap answers yes, so
    /// the row is still judged by someone while [`run_registered`] reports it.
    #[must_use]
    pub fn declares(&self, row: &Row) -> bool {
        self.owner(&row.source)
            .map_or(true, |kind| kind == RunnerKind::Declared)
    }

    /// Every runner the registry names besides the declared one, each once.
    #[must_use]
    pub fn registered(&self) -> Vec<RunnerKind> {
        let kinds: std::collections::BTreeSet<RunnerKind> =
            self.owns.iter().map(|(kind, _)| *kind).collect();
        kinds.into_iter().collect()
    }
}

/// What a registered runner decided about a change.
#[derive(Debug, Clone, Default)]
pub struct Registered {
    /// Every finding, a pointer each: the source and line of a missed mutant,
    /// or a source the runner could not judge.
    pub findings: Vec<Finding>,
    /// How many mutants the runner generated and ran.
    pub mutants: usize,
    /// How many changed sources it owned.
    pub sources: usize,
}

/// The changed sources `kind` owns: present in the tree, so a deleted file,
/// which has nothing left to mutate, is not one.
#[must_use]
pub fn owned_changes(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    changed: &std::collections::BTreeSet<String>,
    registry: &Registry,
    kind: RunnerKind,
) -> Vec<String> {
    changed
        .iter()
        .filter(|path| files.is_file(&root.join(path)))
        .filter(|path| registry.owner(path).is_ok_and(|owner| owner == kind))
        .cloned()
        .collect()
}

/// Whether each registered runner's program answers in `root`, as a finding per
/// runner that does not (`runner-absent`, could-not-look).
///
/// Checked before a registered runner is run (`$MUTANT_RUNNER`), so a runner
/// that is not installed reads as could-not-look rather than as a clean sweep.
///
/// CARGO-MUTANTS RUNS NEXTEST (`--test-tool nextest`), so nextest is probed
/// beside it and reported as its own [`NEXTEST`] finding (CLOUD-2466 item 4).
#[must_use]
pub fn unresolvable(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    registry: &Registry,
) -> Vec<Finding> {
    // A LOOKUP, NEVER A PROBE RUN: the consumer's program has no `--version`
    // contract, and running it would be the sweep itself.
    absent_runners(registry, |program| resolves(cache, root, program))
        .into_iter()
        .map(runner_absent)
        .collect()
}

/// The runners `registry` needs whose program does not answer, by id: `command`
/// says whether a `command` runner's program resolves.
fn absent_runners(registry: &Registry, command: impl Fn(&str) -> bool) -> Vec<&'static str> {
    registry
        .registered()
        .into_iter()
        .filter(|kind| match kind {
            // The declared runner is this module; cargo-mutants runs as itself.
            RunnerKind::Declared | RunnerKind::CargoMutants => false,
            RunnerKind::Command => !registry
                .command
                .first()
                .is_some_and(|program| command(program)),
        })
        .map(RunnerKind::id)
        .collect()
}

/// The runner every declared Cargo suite runs under, as its `runner-absent`
/// names it.
pub const NEXTEST: &str = "cargo-nextest";

/// The could-not-look finding for a runner whose program does not answer.
fn runner_absent(runner: &str) -> Finding {
    Finding {
        gate: runner.to_owned(),
        slug: None,
        verdict: Verdict::RunnerAbsent,
        owner: None,
    }
}

/// The [`NEXTEST`] `runner-absent` a Cargo sweep owes BEFORE it builds
/// anything, where `cargo nextest` does not answer from `root` (CLOUD-2881).
///
/// The schema sweep judges every mutant under nextest, and it used to learn
/// nextest was missing only when its first judging run failed — after the
/// schema build, measured at 7-20 minutes cold. Asked first, a missing runner
/// is could-not-look in seconds.
#[must_use]
pub fn nextest_absent(run_suite: &crate::mutate::schema::RunSuite, root: &Path) -> Option<Finding> {
    (!run_suite.reach().runner_answers(root)).then(|| runner_absent(NEXTEST))
}

/// The `runner-absent` for a registered runner the sweep could not fetch.
#[must_use]
pub fn absent(runner: RunnerKind) -> Finding {
    runner_absent(runner.id())
}

/// Whether `program` names something runnable from `root`: a path (any name
/// with a separator) that is a file, or a bare name found on `PATH`.
fn resolves(cache: &crate::run_cache::ParseCache, root: &Path, program: &str) -> bool {
    if program.contains('/') {
        return cache.files().is_file(&root.join(program));
    }
    cache
        .env()
        .var("PATH")
        .map(std::ffi::OsString::from)
        .is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| cache.files().is_file(&dir.join(program)))
        })
}

/// What a `command` runner's exit says (CLOUD-2211): 0 caught, 2 survived, and
/// anything else — 1 included, which is a crash's code — could-not-look.
#[must_use]
fn command_verdict(ran: &Ran) -> Verdict {
    match ran.outcome {
        Outcome::Passed => Verdict::Caught,
        Outcome::Failed(Some(2)) => Verdict::Survived {
            want: String::from("exit 2"),
        },
        Outcome::Failed(code) => Verdict::RunnerErrored { code },
        Outcome::TimedOut => Verdict::RunnerErrored { code: None },
    }
}

/// The `command` runner (CLOUD-2211): the committed argv once, over every owned
/// source, in the checkout. The tool owns its own staging, and `$MUTANT_SHARD`
/// reaches it through the inherited environment unchanged.
fn run_command(
    host_env: &batten_ambient::host::HostEnv,
    root: &Path,
    registry: &Registry,
    sources: &[String],
) -> Result<Option<Finding>> {
    let Some((program, args)) = registry.command.split_first() else {
        bail!("mutate: `command` is registered and `[mutate] command` declares no argv");
    };
    let args: Vec<String> = args.iter().chain(sources).cloned().collect();
    let ran = spawn(
        host_env,
        root,
        Program::Command(program),
        &args,
        &[],
        runner_bound(host_env),
    )?;
    let verdict = command_verdict(&ran);
    Ok(verdict.is_finding().then(|| Finding {
        gate: RunnerKind::Command.id().to_owned(),
        slug: None,
        verdict,
        owner: None,
    }))
}

/// Judge a change for `kind`: every changed path two runners claim is a
/// `runner-overlap`, and the `command` runner runs once over the sources it
/// owns (cargo-mutants runs as itself; the declared runner is the sweep).
///
/// # Errors
///
/// The `command` runner cannot be spawned; a `shard` that is not `k/n` with
/// `k < n`, which [`shard_parsed`] never yields.
pub fn run_registered(
    files: &dyn crate::fsio::files::Files,
    host_env: &batten_ambient::host::HostEnv,
    root: &Path,
    registry: &Registry,
    changed: &std::collections::BTreeSet<String>,
    kind: RunnerKind,
    shard: Option<(usize, usize)>,
) -> Result<Registered> {
    if let Some((k, n)) = shard
        && shard_bounded(k, n).is_none()
    {
        bail!("mutate: shard {k}/{n} is not `k/n` with 0 <= k < n");
    }
    let mut result = Registered::default();
    for path in changed {
        if let Err(reason) = registry.owner(path) {
            let _ = reason;
            result.findings.push(Finding {
                gate: kind.id().to_owned(),
                slug: Some(path.clone()),
                verdict: Verdict::RunnerOverlap,
                owner: None,
            });
        }
    }
    let sources = owned_changes(files, root, changed, registry, kind);
    result.sources = sources.len();
    // ONLY THE `command` RUNNER IS RUN HERE. cargo-mutants runs as itself
    // (`cargo mutants --in-diff`), and the declared runner is the sweep.
    if kind == RunnerKind::Command && !sources.is_empty() {
        result
            .findings
            .extend(run_command(host_env, root, registry, &sources)?);
    }
    Ok(result)
}

/// The nextest settings that decide a verdict, chosen by the sweep on BOTH of
/// its nextest runners (the declared Cargo arm and cargo-mutants) so no profile
/// or inherited variable does (CLOUD-2466 item 9). `retries` turns a killing
/// case's flaky pass into a survivor; a profile's `default-filter` intersects
/// with `-E` and empties the selection; a `status-level` below `pass` hides the
/// lines the declared arm counts, so its clean run names no case.
///
/// THE TIMEOUT IS NOT HERE, because cargo-nextest 0.9.104 has no flag for it
/// (`cargo nextest run --help`): a profile's `terminate-after` still bounds a
/// case inside the sweep's own bound (CLOUD-2590).
///
/// `--fail-fast`: A MUTANT IS DECIDED BY ITS FIRST FAILING CASE.
/// `.config/nextest.toml` sets `fail-fast = false` so a suite run reports every
/// failure, which a mutant run has no use for: measured on CLOUD-2595,
/// `declared -> None` failed case after case for 53s until the bound cut it off
/// as TIMEOUT, a caught mutant graded as a finding. A clean run is unchanged, so
/// the declared arm still counts every case it names.
const NEXTEST_VERDICT_FLAGS: [&str; 4] = [
    "--retries=0",
    "--ignore-default-filter",
    "--status-level=pass",
    "--fail-fast",
];

/// The shard a `$MUTANT_SHARD` of `value` asks for: none when it is unset or
/// blank, else its raw text for [`parse_shard`] to read or refuse.
#[must_use]
pub fn shard_set(value: Option<String>) -> Option<String> {
    value.filter(|shard| !shard.trim().is_empty())
}

/// `$MUTANT_SHARD`'s `k/n`, or the usage error that refuses it.
///
/// # Errors
///
/// A value that is not `k/n` with `n > 0` and `k < n`.
pub fn shard_parsed(shard: &str) -> Result<(usize, usize), String> {
    parse_shard(shard).ok_or_else(|| format!("{SHARD}={shard} is not `k/n` with 0 <= k < n"))
}

/// `$MUTANT_SHARD`'s `k/n`, or `None` where it is not one (`k < n`, `n > 0`).
#[must_use]
pub fn parse_shard(shard: &str) -> Option<(usize, usize)> {
    let (k, n) = shard.trim().split_once('/')?;
    let (k, n) = (k.trim().parse().ok()?, n.trim().parse().ok()?);
    shard_bounded(k, n)
}

/// `(k, n)` where it names a shard (`k < n`, so `n > 0`), else `None`: the one
/// statement of the bound, for the text [`parse_shard`] reads and the tuple
/// [`run_registered`] is handed.
const fn shard_bounded(k: usize, n: usize) -> Option<(usize, usize)> {
    if k < n { Some((k, n)) } else { None }
}

/// How long one registered run over one source may take: a build per mutant.
fn runner_bound(env: &batten_ambient::host::HostEnv) -> std::time::Duration {
    std::time::Duration::from_secs(
        env.var("BATTEN_MUTATE_RUNNER_TIMEOUT")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .unwrap_or(21_600),
    )
}

// ---------------------------------------------------------------------------
// The staged tree.
// ---------------------------------------------------------------------------

/// A throwaway copy of the tracked tree, made a repository, that every mutation
/// is applied to.
#[derive(Debug)]
pub struct Staged {
    dir: PathBuf,
    /// The path most recently corrupted, restored before the next row.
    dirty: Option<String>,
    /// The digest of the unmutated tree this was staged from: every tracked
    /// path and its working bytes ([`Staged::new`]).
    tree: String,
    /// Each unmutated control run this sweep, keyed by [`control_key`]
    /// (CLOUD-2253): the control is a function of its case and the tree, never
    /// of the row, so a case many rows name runs it once.
    controls: std::collections::HashMap<String, Selection>,
    /// The run's environment: the copy is listed, staged and committed
    /// under it, never the process's.
    env: batten_ambient::host::HostEnv,
    /// The run's filesystem: the tree is read from it and staged into it.
    files: std::sync::Arc<dyn crate::fsio::files::Files>,
}

impl Staged {
    /// Stage the tracked tree under `dir`.
    ///
    /// **The WORKING copy of each tracked file, never `git archive HEAD`.**
    /// Tracked-only, so an untracked scratch file cannot change a verdict — but
    /// the working bytes, because the moment this matters most is while a gate
    /// and its suite are being written, and a sweep that could only see the last
    /// commit would report `names-no-case` over every case not yet committed.
    ///
    /// # Errors
    ///
    /// Any failure to stage is could-not-look (→ exit `3`).
    pub fn new(
        files: std::sync::Arc<dyn crate::fsio::files::Files>,
        env: &batten_ambient::host::HostEnv,
        root: &Path,
        dir: PathBuf,
    ) -> Result<Self> {
        let tracked = crate::git::tracked_paths(env, root)
            .context("mutate: could not list the tracked tree to stage it")?;
        reconcile(&*files, &dir, &tracked)?;
        let mut tree = blake3::Hasher::new();
        for path in &tracked {
            let from = root.join(path);
            // A tracked path can be absent from the working tree (deleted but
            // not committed) and a symlink is copied as what it points at, so
            // both are skipped rather than failing the stage.
            if !files.is_file(&from) {
                continue;
            }
            // THE TREE'S DIGEST, read off the bytes the stage reads anyway: the
            // unmutated tree every control runs against ([`control_key`]).
            // HASHED AS IT STREAMS (CLOUD-3134): the file is never held whole.
            let mut file = blake3::Hasher::new();
            crate::stream::pump(
                files
                    .open(&from)
                    .with_context(|| format!("mutate: could not stage {path}"))?,
                &mut [&mut file],
            )
            .with_context(|| format!("mutate: could not stage {path}"))?;
            tree.update(path.as_bytes());
            tree.update(&[0]);
            tree.update(file.finalize().as_bytes());
            let to = dir.join(path);
            // COPIED ONLY WHERE THE BYTES DIFFER, and this is an economy with a
            // correctness argument rather than a shortcut. A declared suite can
            // be a compiled tier, and cargo's fingerprint is keyed on mtime — so
            // re-copying an unchanged source would rebuild the whole crate on
            // every sweep, which is what makes a Rust-tier gate affordable at
            // all. The staged bytes are still exactly the tracked bytes; the
            // only thing preserved is the timestamp of a file nothing changed.
            copy_if_changed(&*files, &from, &to)
                .with_context(|| format!("mutate: could not stage {path}"))?;
        }
        let staged = Staged {
            dir,
            dirty: None,
            tree: tree.finalize().to_hex().to_string(),
            controls: std::collections::HashMap::new(),
            env: env.clone(),
            files,
        };
        let tracked: Vec<String> = tracked.into_iter().collect();
        staged.make_a_repository(&tracked)?;
        Ok(staged)
    }

    /// THE COPY MUST BE A REPOSITORY, and this is a defect rather than a nicety
    /// (CLOUD-480). A staged tree carries tracked bytes and no `.git`, so a
    /// suite whose gate asks git for its own enclosing worktree ran against
    /// whatever repository enclosed the temporary directory — or none — and the
    /// case came back red for a reason that had nothing to do with the
    /// mutation. The runner then reported `case-already-red`, naming the SUITE
    /// for a defect in this harness.
    ///
    /// The identity is the engine's own, so a contributor with no global
    /// `user.email` gets the same throwaway commit as CI.
    ///
    /// **RE-RUNNABLE, AND THAT IS WHAT THE OLD `--allow-empty` WAS FOR.** The
    /// staged tree PERSISTS between runs by design — that is what keeps an
    /// unchanged source's timestamp and a compiled tier affordable — so every run
    /// after the first commits a tree identical to `HEAD`'s. `commit_paths` takes
    /// the current `HEAD` as the parent and commits regardless, where a plain
    /// `git commit` exited 1 and this step bailed naming the wrong thing.
    fn make_a_repository(&self, tracked: &[String]) -> Result<()> {
        // IN-PROCESS (review of #962): `git init`, `git add -A` and `git commit
        // --allow-empty` were three spawns of the one program this crate stopped
        // invoking. `commit_paths` commits the tracked list and writes the index,
        // so a suite asking git what is tracked reads what `add -A` staged.
        crate::gitwrite::commit_paths(&self.dir, tracked, "mutate: the tree under judgement")
            .context(
                "mutate: could not make the staged tree a repository; a suite that resolves \
                 its own root would answer about the wrong one",
            )
    }

    /// Restore the previous row's subject.
    ///
    /// **The tree is restored between rows**, and this is a defect the per-row
    /// copy does not cover (CLOUD-480): that copy restores THIS row's subject,
    /// and nothing restored the LAST row's, so the throwaway tree accumulated
    /// corruption and a gate that composes over a sibling was judged against the
    /// sibling's mutant. A survivor that depends on sweep ORDER is worse than a
    /// missed one, because it reports a finding about the suite that changes
    /// with the set.
    ///
    /// # Errors
    ///
    /// A failed restore is could-not-look (→ exit `3`).
    pub fn restore(&mut self, root: &Path) -> Result<()> {
        let Some(path) = self.dirty.take() else {
            return Ok(());
        };
        copy_if_changed(&*self.files, &root.join(&path), &self.dir.join(&path))
            .with_context(|| format!("mutate: could not restore {path} in the staged tree"))?;
        self.index(&path)
    }

    /// Put the committed bytes of `path` back and record it as this row's
    /// subject.
    ///
    /// # Errors
    ///
    /// A failed stage is could-not-look (→ exit `3`).
    pub fn stage_subject(&mut self, root: &Path, path: &str) -> Result<()> {
        copy_if_changed(&*self.files, &root.join(path), &self.dir.join(path))
            .with_context(|| format!("mutate: could not stage {path}"))?;
        self.index(path)?;
        self.dirty = Some(path.to_owned());
        Ok(())
    }

    /// Stage `path`'s working bytes in the staged tree's index.
    ///
    /// **THE INDEX IS PART OF THE TREE UNDER JUDGEMENT** (CLOUD-2789). A gate
    /// that reads the committed rule reads the index, never the checkout, by
    /// design (`lock_complete`'s `the_index_answers_not_the_worktree_for_the_committed_rule`).
    /// A mutation written to the working copy alone was invisible to it, so
    /// a consumer's `settings-unlocked` row survived a suite that denies the
    /// same bytes staged. Every write to the staged tree, mutant and restore
    /// alike, is staged with it, so the index never disagrees with the copy.
    ///
    /// # Errors
    ///
    /// A failed stage is could-not-look (→ exit `3`).
    fn index(&self, path: &str) -> Result<()> {
        crate::gitwrite::stage_paths(&self.env, &self.dir, &[path.to_owned()])
            .with_context(|| format!("mutate: could not stage {path} in the staged tree's index"))
    }

    /// The staged tree's root.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// Copy `from` over `to` only where the bytes differ (review of #962).
///
/// A copy always bumps the destination's mtime, so staging the clean subject
/// and restoring it made cargo see a changed source on every row and rebuild
/// inside the timed run. Leaving identical bytes untouched keeps the tree warm.
fn copy_if_changed(
    files: &dyn crate::fsio::files::Files,
    from: &Path,
    to: &Path,
) -> std::io::Result<()> {
    // COMPARED CHUNK BY CHUNK (CLOUD-3134); an unreadable source still errors.
    let source = files.open(from)?;
    if crate::fsio::stream::same_contents_of(Ok(source), files.open(to)) {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        files.create_dir_all(parent)?;
    }
    files.copy(from, to).map(|_| ())
}

/// The manifest of what a previous run staged, inside the staged tree.
const MANIFEST: &str = ".mutate-staged";

/// Remove the paths a PREVIOUS run staged that the tracked set no longer names,
/// and record what this one stages.
///
/// The staged tree PERSISTS between runs so an unchanged source keeps its
/// timestamp — which is what makes a compiled tier affordable — and a persisted
/// tree that only ever grew would judge a gate against a file this checkout
/// deleted.
///
/// **A MANIFEST RATHER THAN A WALK, and that is a measured defect rather than a
/// preference.** The first version walked the staged tree and removed every file
/// the tracked set did not name. A suite run inside that tree writes its own
/// artifacts there — a `cargo` build directory reached **1.1 GB** on the first
/// live sweep — so the walk then spent its time recursing through, and deleting,
/// a build nothing asked it to judge. The manifest touches exactly the paths a
/// run put there and never looks at anything else.
fn reconcile(
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    tracked: &std::collections::BTreeSet<String>,
) -> Result<()> {
    // THE OLD MANIFEST FOLDED AS IT STREAMS (CLOUD-3134); the first path that
    // will not clear stops the read and is the error.
    let cleared = files.open(&dir.join(MANIFEST)).and_then(|manifest| {
        crate::fsio::stream::fold_lines_of(manifest, Ok(()), |_, path| {
            if path.is_empty() || tracked.contains(path) {
                return std::ops::ControlFlow::Continue(Ok(()));
            }
            let stale = dir.join(path);
            match files.is_file(&stale).then(|| files.remove_file(&stale)) {
                Some(Err(why)) => std::ops::ControlFlow::Break(
                    Err(why).with_context(|| format!("mutate: could not clear {path}")),
                ),
                Some(Ok(())) | None => std::ops::ControlFlow::Continue(Ok(())),
            }
        })
    });
    cleared.unwrap_or(Ok(()))?;
    let manifest: Vec<&str> = tracked.iter().map(String::as_str).collect();
    files
        .replace_at(dir.join(MANIFEST), manifest.join("\n"))
        .context("mutate: could not record what was staged")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Spawning.
// ---------------------------------------------------------------------------

/// How one spawned program ended (CLOUD-2246): one answer, where `ok`, `code`
/// and `timed_out` were three fields whose readers combined them in different
/// orders, and `apply` read a timeout as the row's own refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It exited zero.
    Passed,
    /// It exited non-zero, with its code, `None` for a child ended by a signal.
    /// The `command` runner's whole contract is the code (CLOUD-2211).
    Failed(Option<i32>),
    /// Its bound expired and this process killed the child
    /// (CLOUD-1860).
    ///
    /// **CARRIED RATHER THAN INFERRED, because inferring it is the defect.** A
    /// killed child wrote no case line, so `selected` is 0 and the caller
    /// reported `names-no-case` — *a filter that matches nothing* — for a case
    /// that is present, reachable and green. That sends whoever reads the sweep
    /// to repair a declaration which is already correct, and it is how 109 of 341
    /// declared mutations sat unlooked-at while the verb reported coverage.
    TimedOut,
}

/// What one spawned program answered.
#[derive(Debug)]
pub struct Ran {
    /// How it ended.
    pub outcome: Outcome,
    /// Its combined output, which is scanned for case lines and never reported.
    pub output: String,
    /// Its standard output alone, for a program whose answer is a document
    /// (nextest's binary list, cargo's metadata) that stderr would corrupt.
    pub stdout: String,
}

impl Ran {
    /// Whether it exited zero.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.outcome == Outcome::Passed
    }
}

/// The unified patch `cargo mutants --in-diff` reads: each changed source's
/// bytes at `base` against its working bytes, written in process (CLOUD-2255).
///
/// It was `git diff <base> -- <sources>`, spawned, on the reason that `gix`
/// writes no unified patch; [`crate::git::unified_hunks`] does, in process, and
/// [`crate::git::read_at`] reads the base blob with no argv. A source absent
/// at `base` diffs from empty, a deleted one to empty, as `git diff` shows them.
///
/// # Errors
///
/// When `root` is not a repository this binary can open, or `base` resolves to
/// something that is not a tree.
pub fn in_diff_patch(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    base: &str,
    sources: &[String],
) -> Result<String> {
    use std::fmt::Write as _;
    let mut patch = String::new();
    for source in sources {
        let before = match crate::git::read_at(env, root, base, source)? {
            crate::git::BaseBlob::Found { text, .. } => text,
            _ => String::new(),
        };
        let after = files.source_text_at(root.join(source)).unwrap_or_default();
        if before == after {
            continue;
        }
        let _ = writeln!(patch, "--- a/{source}\n+++ b/{source}");
        patch.push_str(&crate::git::unified_hunks(&before, &after)?);
    }
    Ok(patch)
}

/// The programs this module runs, CLOSED (CLOUD-1924).
///
/// `spawn` took the program as a free string, so its one `#[expect]` covered
/// whatever a caller named while its reason named none of them — the per-site
/// ban laundered through a parameter. A variant per program means the reason
/// below can say, for each, why no in-process route exists, and a new program is
/// a new variant a reviewer reads rather than a string nobody does.
#[derive(Clone, Copy)]
enum Program<'a> {
    /// Builds the staged tree's test binaries once before any row is timed
    /// (CLOUD-1910). There is no in-process compiler.
    Cargo,
    /// The consumer's declared suite runner, re-run against the mutant: the verb.
    Suite(&'a str),
    /// The consumer's own mutation tool, `[mutate] command`'s first element
    /// (CLOUD-2211): committed in the reviewed authority, like a suite runner.
    Command(&'a str),
    /// One test binary nextest handed the schema's reach recorder
    /// ([`schema`]): the case under measurement, which no in-process route
    /// can run.
    Test(&'a str),
    /// The syscall tracer a reach case runs under ([`schema`]), recording the
    /// files it touches: nothing in-process sees a child process's reads.
    Tracer(&'a str),
}

impl Program<'_> {
    const fn name(&self) -> &str {
        match self {
            Program::Cargo => "cargo",
            Program::Suite(program)
            | Program::Command(program)
            | Program::Test(program)
            | Program::Tracer(program) => program,
        }
    }
}

use crate::own_image::running_image;

/// Run a program to completion in `dir`, capturing what it said.
fn spawn(
    host_env: &batten_ambient::host::HostEnv,
    dir: &Path,
    program: Program<'_>,
    args: &[String],
    env: &[(String, String)],
    // The bound is the CALLER'S, so this function has no opinion about how long
    // its child should take (CLOUD-1860). Passing the duration rather than the
    // `Suite` keeps `spawn` a process primitive: it is also what the two suite
    // arms already differ by, and threading the suite here would put a second
    // reader of that distinction one level below the one that owns it.
    bound: std::time::Duration,
) -> Result<Ran> {
    spawn_as(host_env, dir, program, args, env, bound, Said::Captured)
}

/// Where a spawned program's output goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    /// Into [`Ran::output`] for the caller to read once it has exited, and to
    /// this process's stderr as it is written ([`pump_into`]).
    Captured,
    /// Straight to this process's stderr, as it is written, for a runner whose
    /// verdict is a file it writes (cargo-mutants' `mutants.out`): measured on
    /// #1132, capturing it left fifteen shards' logs silent for 111 minutes and
    /// lost every mutant they judged when their bound stopped them.
    Streamed,
    /// Into [`Ran::output`] only, shown nowhere: for a run whose verdict is a
    /// report it writes and whose sweep prints its own progress (the schema's
    /// judging runs). MEASURED ON #1276: teed, 4,797 judging runs replayed
    /// cargo's warnings into the sweep's stderr, and `hk`, which holds a
    /// step's output, was killed by the OOM killer at 7.4 GB.
    Kept,
}

impl Said {
    /// Whether the child's stderr is shown as it is written.
    const fn stderr_echo(self) -> Echo {
        match self {
            Self::Captured | Self::Streamed => Echo::Shown,
            Self::Kept => Echo::Quiet,
        }
    }
}

fn spawn_as(
    host_env: &batten_ambient::host::HostEnv,
    dir: &Path,
    program: Program<'_>,
    args: &[String],
    env: &[(String, String)],
    bound: std::time::Duration,
    said: Said,
) -> Result<Ran> {
    spawn_scrubbed((host_env, dir), program, args, env, bound, said, scrubbed)
}

/// [`spawn_as`] for a suite run, which inherits no `NEXTEST_*` or `MUTANT_*`
/// ([`suite_scrubbed`]).
fn spawn_suite(
    host_env: &batten_ambient::host::HostEnv,
    dir: &Path,
    program: Program<'_>,
    args: &[String],
    env: &[(String, String)],
    bound: std::time::Duration,
    said: Said,
) -> Result<Ran> {
    // THE SUITE NAMES WHO IT RUNS FOR, so a SIGKILL of this process ends it
    // too ([`watch_owner_as`]).
    spawn_suite_beside(host_env, (dir, program, args), env, bound, (said, None))
}

/// [`spawn_suite`] with `beside` run on the suite's runtime for as long as the
/// suite runs (CLOUD-3135): a watcher of what it writes is a task, never a
/// thread beside it.
fn spawn_suite_beside(
    host_env: &batten_ambient::host::HostEnv,
    (dir, program, args): (&Path, Program<'_>, &[String]),
    env: &[(String, String)],
    bound: std::time::Duration,
    said: (Said, Option<crate::capture::Watching<'_>>),
) -> Result<Ran> {
    // THE SUITE NAMES WHO IT RUNS FOR, so a SIGKILL of this process ends it
    // too ([`watch_owner_as`]).
    spawn_command(
        host_env,
        (dir, program, args),
        suite_plan(env, inherited(host_env)),
        bound,
        said,
    )
}

/// The names this process inherited: what a spawn scrubs from ([`Scrub`]).
fn inherited(host_env: &batten_ambient::host::HostEnv) -> Vec<String> {
    // AND EVERY NAME A SCOPED ENVIRONMENT SETS (#1276): the door hands those to
    // each child too, so a name set only in scope escaped the scrub.
    let mut names: Vec<String> = host_env
        .vars_os()
        .filter_map(|(key, _)| key.into_string().ok())
        .collect();
    for (name, value) in host_env.stated() {
        if value.is_some() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The command [`spawn_suite`] runs, over the `inherited` names: `env` and the
/// suite's owner set, and every name [`suite_scrubbed`] takes removed.
fn suite_plan(env: &[(String, String)], inherited: Vec<String>) -> EnvPlan {
    let mut env = env.to_vec();
    env.push((SUITE_OWNER.to_owned(), std::process::id().to_string()));
    env_plan(&env, (suite_scrubbed, inherited))
}

/// Which inherited variables a spawn removes, given the names it inherited
/// and the env it sets ([`scrubbed`], [`suite_scrubbed`]).
type Scrub = fn(std::vec::IntoIter<String>, &[(String, String)]) -> Vec<String>;

/// [`spawn_as`] with `scrub` naming the inherited variables to remove.
fn spawn_scrubbed(
    (host_env, dir): (&batten_ambient::host::HostEnv, &Path),
    program: Program<'_>,
    args: &[String],
    env: &[(String, String)],
    bound: std::time::Duration,
    said: Said,
    scrub: Scrub,
) -> Result<Ran> {
    spawn_command(
        host_env,
        (dir, program, args),
        env_plan(env, (scrub, inherited(host_env))),
        bound,
        (said, None),
    )
}

/// `program` with `args` in `dir`: every name `scrub` takes of `inherited`
/// removed, then `env` set.
fn env_plan(env: &[(String, String)], (scrub, inherited): (Scrub, Vec<String>)) -> EnvPlan {
    EnvPlan {
        removed: scrub(inherited.into_iter(), env),
        set: env.to_vec(),
    }
}

/// What a spawn does to the environment it inherits ([`env_plan`]): the
/// inherited names it removes, then the pairs it sets. Data, so a case reads
/// it without a spawn; the one site that spawns builds its command from it.
#[derive(Debug, PartialEq, Eq)]
struct EnvPlan {
    removed: Vec<String>,
    set: Vec<(String, String)>,
}

/// Run `program` with `args` in `dir`, its environment as `plan` says,
/// under `bound`, its output as `said` asks: the module's one spawn site.
fn spawn_command(
    host_env: &batten_ambient::host::HostEnv,
    (dir, program, args): (&Path, Program<'_>, &[String]),
    plan: EnvPlan,
    bound: std::time::Duration,
    (said, beside): (Said, Option<crate::capture::Watching<'_>>),
) -> Result<Ran> {
    let program = program.name();
    let mut command = batten_ambient::process::declared_in(host_env, program);
    command.args(args).current_dir(dir);
    for key in plan.removed {
        command.env_remove(key);
    }
    for (key, value) in plan.set {
        command.env(key, value);
    }
    // A suite reads stdin, and the sweep's own declarations used to be on it —
    // measured on `claimed-keys`, where each invocation SWALLOWED the rows after
    // the one it was running, three declared rows reached two, and the sweep
    // reported "every one caught". Nothing here feeds a suite from stdin, and
    // closing it is what keeps that true if anything ever does.
    command.stdin(std::process::Stdio::null());
    // OUR OWN WATCHDOG, BECAUSE THE RUNNER'S CHARGES FOR EVERY RED CASE
    // (CLOUD-1726, and this closes the question that row left open).
    //
    // The earlier reading blamed `.output()` reading two pipes to EOF while
    // bats' watchdog subshell still held them. That is wrong, and the
    // measurement that settles it does not involve this process at all — bats
    // invoked straight from a shell, output to `/dev/null`, stdin closed, the
    // same lent runner and the same `run` helper:
    //
    // | case | bound 3 | bound 6 |
    // | ---- | ------- | ------- |
    // | passing | 0.086s | 0.084s |
    // | FAILING | 3.086s | 6.092s |
    //
    // The discriminator is the case's VERDICT, not the capture. `bats-exec-test`
    // aborts its countdown on a normal finish and does not on a failing one, so
    // the bound is paid in full by exactly the outcome a mutation sweep exists
    // to produce: a caught mutation IS a red case. Every row this sweep gets
    // right was buying the whole watchdog, which is why the cost read as linear
    // in the bound and why unsetting it looked like a fix.
    //
    // So the bound moves here and `BATS_TEST_TIMEOUT` goes. The requirement is
    // unchanged and is the reason a bound has to exist at all — a mutant that
    // hangs is precisely what a sweep must survive — but a watchdog that only
    // fires on a hang costs nothing on the rows that pass.
    //
    // ITS OWN GROUP, ENDED WHOLE — see `wait_bounded`, which records why the
    // direct child alone left every hung suite's test binary alive under init.
    //
    // PIPES, PUMPED AS THEY ARE WRITTEN (#1276). Each captured stream is read by
    // its own thread through `exec::pump`, which writes every chunk to this
    // process's stderr and to the capture file before reading the next: the
    // output is visible while the child runs, the file still holds all of it
    // for the caller to parse, and a blocked sink stalls the child's write
    // rather than growing a buffer. Both pipes drain concurrently, so the 64 KiB
    // deadlock a wait-then-read had is not reachable. It replaced files read at
    // exit, which left a 485 s schema build showing nothing.
    let capture = host_env.temp_dir().join(format!(
        "batten-mutate-{}-{}",
        std::process::id(),
        CAPTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    // ONLY A CAPTURE HAS A DIRECTORY (15 Dec): a streamed child writes to this
    // process's stderr and leaves nothing to read back, and the create and
    // remove of an empty one were ~5 ms of every journaled case's ~25 ms
    // wrapper, 300 times over in one F6 lap.
    if !matches!(said, Said::Streamed) {
        fs::create_dir_all(&capture).with_context(|| {
            format!(
                "mutate: could not create the capture directory {}",
                capture.display()
            )
        })?;
    }
    let out_path = capture.join("stdout");
    let err_path = capture.join("stderr");
    // ON ONE COMPLETION RUNTIME (CLOUD-2692): the suite's pipes are written to
    // their files as tasks beside its wait, never a thread per pipe or per
    // wait; past the bound its group gets `TERM`, then the kill.
    let mut command = crate::capture::on_runtime(&command);
    let _ = command.stdin(std::process::Stdio::null());
    let mut sinks: (crate::capture::Sinks, crate::capture::Sinks) = (Vec::new(), Vec::new());
    match said {
        Said::Streamed => {
            let _ = command.stdout(std::process::Stdio::from(crate::exec::stderr()));
            let _ = command.stderr(std::process::Stdio::from(crate::exec::stderr()));
        }
        Said::Captured | Said::Kept => {
            let _ = command.stdout(std::process::Stdio::piped());
            let _ = command.stderr(std::process::Stdio::piped());
            let open = |path: &Path| {
                fs::File::create(path) // stream: a child's captured stream
                    .with_context(|| format!("mutate: could not open {}", path.display()))
            };
            sinks = (
                into_sinks(sinks_of(open(&out_path)?, Echo::Quiet)),
                into_sinks(sinks_of(open(&err_path)?, said.stderr_echo())),
            );
        }
    }
    crate::exec::lead_group(&mut command);
    let forwarding =
        crate::exec::Forwarding::arm(crate::exec::GroupDecision::OWNED, crate::exec::GROUP_GRACE)?;
    let (runtime, child) = crate::capture::spawned(|| command.spawn())
        .with_context(|| format!("mutate: could not run {program}"))?;
    forwarding.adopt(child.id())?;
    let listed = LiveSuite::list(child.id());
    let waited = crate::capture::drive(
        &runtime,
        child,
        None,
        crate::capture::Timing {
            bound: Some(bound),
            term_grace: Some(TERMINATE_GRACE),
            drain: crate::exec::PIPE_DRAIN_TIMEOUT,
            end_group: true,
        },
        (sinks, beside),
    );
    drop(listed);
    let forwarded = forwarding.finish();
    #[cfg(unix)]
    if let Some(signal) = forwarded {
        reraise(signal)?;
    }
    #[cfg(not(unix))]
    let _ = forwarded;
    let (status, timed_out) =
        waited.with_context(|| format!("mutate: could not wait for {program}"))?;
    // The ONE place a `Ran` may say `TimedOut`: `finish` describes a child that
    // reached its own exit, and only the bound expiring here makes that untrue.
    Ok(bounded(
        finish(status, &out_path, &err_path, &capture),
        timed_out,
    ))
}

/// A finished run as [`wait_bounded`] ended it: `TimedOut` where the bound
/// expired, whatever status the killed child exited with, and as it ran
/// otherwise.
fn bounded(ran: Ran, timed_out: bool) -> Ran {
    if timed_out {
        Ran {
            outcome: Outcome::TimedOut,
            ..ran
        }
    } else {
        ran
    }
}

/// Whether a captured stream is also shown on this process's stderr.
///
/// **STDOUT IS THE CALLER'S DATA, STDERR ITS PROGRESS** (#1276). Echoing both
/// put cargo-mutants' `--list --json`, every mutant's whole diff, into the gate
/// log: 58 MB on one lap, where `disk_watch.rs`'s own text matched the
/// `disk-full` environment row and a red baseline was reported as a full disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Echo {
    /// Captured to its file only.
    Quiet,
    /// Captured, and shown as it is written.
    Shown,
}

/// The sinks a captured stream is pumped into: its file, and this process's
/// stderr where `echo` shows it.
fn sinks_of(file: fs::File, echo: Echo) -> Vec<Box<dyn std::io::Write + Send>> {
    let mut sinks: Vec<Box<dyn std::io::Write + Send>> = vec![Box::new(file)];
    if echo == Echo::Shown {
        sinks.push(Box::new(crate::exec::stderr()));
    }
    sinks
}

/// `sinks` as [`crate::capture::drive`] takes them.
fn into_sinks(sinks: Vec<Box<dyn std::io::Write + Send>>) -> crate::capture::Sinks {
    sinks
        .into_iter()
        .map(|sink| sink as Box<dyn std::io::Write>)
        .collect()
}

/// How many more `SIGKILL`s [`sweep_group`] sends before it stops asking.
///
/// DARWIN ONLY PAYS FOR THE RACE IT HAS (CLOUD-2784): Linux restarts a `fork`
/// that races a group signal, so [`kill_group`]'s one signal already reached
/// every member, and 1024 more signal-and-yield passes after EVERY case cost a
/// journaled run ~2050 syscalls a case, all wrappers spinning at once.
// Its one non-Linux reader is the tests' sweep: the suite's own callers are
// Linux-only since the owner watch became a pidfd wait.
#[cfg(all(unix, not(target_os = "linux"), test))]
const SWEEPS: usize = 1024;
#[cfg(target_os = "linux")]
const SWEEPS: usize = 1;

/// [`sweep_group`] where there are no process groups.
#[cfg(all(not(unix), test))]
fn sweep_group(_leader: u32) {}

/// Kill `leader`'s group again, [`SWEEPS`] times with a yield between, after
/// [`kill_group`] and BEFORE the leader is reaped.
///
/// **DARWIN'S FORK DOES NOT RESTART UNDER A GROUP SIGNAL** (CLOUD-2514). Linux
/// restarts a `fork` that races a signal to the parent's group, so the child is
/// either never made or signalled with it; Darwin lets the child join the group
/// unsignalled. Measured on the `macos` runner: the group kill ended a suite's
/// background subshell while it was forking `sleep`, and the `sleep` lived on in
/// the leader's group, reparented to init, holding what the suite held.
///
/// **BEFORE THE REAP, FOR [`wait_bounded`]'S OWN REASON.** The leader is still an
/// unreaped zombie, so its pid — which IS the group id — cannot be reused while
/// the sweep signals it, and every `SIGKILL` reaches this suite's group or
/// nobody. The zombie also keeps the group answering, so the sweep runs its full
/// count rather than stopping at the first `ESRCH`: a bounded cost of microseconds
/// per suite, against a build per mutant.
#[cfg(any(target_os = "linux", all(unix, test)))]
fn sweep_group(leader: u32) {
    let Some(group) = rustix::process::Pid::from_raw(i32::try_from(leader).unwrap_or_default())
    else {
        return;
    };
    for _ in 0..SWEEPS {
        let Ok(()) = rustix::process::kill_process_group(group, rustix::process::Signal::KILL)
        else {
            return;
        };
        std::thread::yield_now();
    }
}

/// How long a timed-out runner has to end what it started before `SIGKILL`.
/// Declared on every platform: only the `SIGTERM` it times is unix's, and
/// `capture::drive` gates that itself.
const TERMINATE_GRACE: std::time::Duration = std::time::Duration::from_secs(15);

/// `SIGTERM` the process group `leader` leads, through [`crate::exec::signal_group`].
/// Best effort, as [`kill_group`]. Linux only, as its callers are.
#[cfg(target_os = "linux")]
fn terminate_group(leader: u32) {
    if let Some(group) = rustix::process::Pid::from_raw(i32::try_from(leader).unwrap_or_default()) {
        crate::exec::signal_group(group, rustix::process::Signal::TERM);
    }
}

/// Re-raise the signal the sweep was sent, after its suite group is gone.
#[cfg(unix)]
fn reraise(signal: i32) -> Result<()> {
    // The one re-raise, so registered terminate work runs here too. It restores
    // the default disposition and raises on self, so this does not return.
    crate::exec::terminate(signal).context("mutate: re-raise the signal the sweep was sent")
}

/// Read back what the child wrote and drop the capture.
///
/// One place, because both the ordinary exit and the hang path answer with the
/// same shape and a second copy is how the two drift apart.
fn finish(
    status: std::process::ExitStatus,
    out_path: &Path,
    err_path: &Path,
    capture: &Path,
) -> Ran {
    let stdout = crate::fsio::stream::source_text(out_path).unwrap_or_default();
    let mut output = stdout.clone();
    output.push_str(&crate::fsio::stream::source_text(err_path).unwrap_or_default());
    // Best effort: a capture left behind is a few bytes under the system temp
    // directory, and failing a sweep over housekeeping would trade a real
    // verdict for tidiness.
    let _ = fs::remove_dir_all(capture);
    // The ordinary path. The hang path above overrides it, and it is the ONE
    // caller that may: a `Ran` built anywhere else describes a child that
    // reached its own exit.
    let outcome = if status.success() {
        Outcome::Passed
    } else {
        Outcome::Failed(status.code())
    };
    Ran {
        outcome,
        output,
        stdout,
    }
}

// PROCESS-WIDE: a sequence unique within the process, so two runs in it never share a name
/// Distinguishes concurrent captures within one process; the pid separates
/// processes. A counter rather than a random name, so a leftover directory names
/// the call that made it.
static CAPTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How long a suite may run before the sweep stops waiting for it.
///
/// **PER SUITE KIND, AND THE SPLIT IS THE FIX (CLOUD-1860).** One number served
/// both, justified as *"one filtered case over a staged toy tree rather than a
/// repository's whole suite"*. That is true of bats and false of cargo, and it
/// was never revisited when CLOUD-1267 introduced Rust suites — so **every** one
/// of them was killed mid-build and reported as a filter that matched nothing.
/// Measured: 109 of 341 declared mutations, the whole Rust half of CLOUD-418's
/// mechanism, reading as enforced coverage while looking at nothing.
///
/// * **The native harnesses get 120s** (CLOUD-2160): each runs one file's cases
///   and has no build step, so the bound covers interpreter or plugin start-up
///   and the cases, never a compile.
/// * **Cargo gets a bound that admits a build**, because it cannot avoid one. The
///   sweep's `CARGO_TARGET_DIR` is isolated by construction (CLOUD-1315), so the
///   first row pays a cold workspace build — measured at 414s here and at 21
///   minutes on a smaller container (CLOUD-1603) — and every later row pays a
///   recompile of whatever the mutation touched. The case itself then runs in
///   0.00s, so this number is bounding compilation and nothing else.
///
/// Overridable by one env var for both, because a consumer whose suite is
/// genuinely slower needs a way up that is not editing the engine; the name is
/// batten's own so it cannot collide with a namespace any runner owns.
/// An explicit override applies to whichever kind is running — a reader setting
/// it is answering for their own tree, not for this split.
/// The bound for the sweep's own housekeeping (probing a runner, writing the
/// change's patch), which is not a suite and must not borrow one's number
/// (CLOUD-1860).
///
/// Named rather than inlined because the alternative is a bare `30` beside two
/// calls that have nothing to do with a test runner, which is how the suite
/// bound came to cover a case it was never measured against. These are local
/// file operations over an already-staged tree; a minute is generous and a hang
/// here is a real defect rather than a slow build.
const HOUSEKEEPING_BOUND: std::time::Duration = std::time::Duration::from_secs(60);

fn suite_bound(cache: &crate::run_cache::ParseCache, suite: &Suite) -> std::time::Duration {
    let declared = match suite {
        Suite::Cargo { .. } => 900,
        Suite::Tofu { .. }
        | Suite::Kyverno { .. }
        | Suite::Conftest { .. }
        | Suite::Pytest { .. }
        | Suite::Policy { .. } => 120,
    };
    std::time::Duration::from_secs(
        cache
            .env()
            .var("BATTEN_MUTATE_SUITE_TIMEOUT")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .unwrap_or(declared),
    )
}

/// How long the one staged BUILD may take, before any row runs (CLOUD-1910).
///
/// **The per-case bound was paying for the compile.** A Cargo suite's first
/// filtered run built the whole staged tree inside [`suite_bound`]'s 30 seconds,
/// so any change touching engine source made row one exceed it: the run was
/// killed before libtest printed a summary, and every later row passed on the
/// warm cache. Measured twice on one branch, first as `names-no-case` on every
/// row, then as `suite-did-not-run` on the first row alone. The build is paid
/// once, here, under a bound sized for a build rather than for one case.
fn build_bound(env: &batten_ambient::host::HostEnv) -> std::time::Duration {
    std::time::Duration::from_secs(
        env.var("BATTEN_MUTATE_BUILD_TIMEOUT")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .unwrap_or(1800),
    )
}

/// `SIGKILL` the process group `leader` leads, and the leader itself.
///
/// No grace of its own. Where the runner TIMED OUT, [`wait_bounded`] first gives
/// it one bounded `SIGTERM` ([`TERMINATE_GRACE`]), for a runner that leads groups
/// of its own; on its other paths this is the only signal. The leader is
/// signalled as well so that a group that somehow did not
/// form still ends its direct child — a leak the descendant case would report,
/// never a hang. Best effort, because `ESRCH` means the process is already gone,
/// which is the outcome being asked for. Linux only, as its callers are.
#[cfg(target_os = "linux")]
fn kill_group(leader: u32) {
    if let Some(group) = rustix::process::Pid::from_raw(i32::try_from(leader).unwrap_or_default()) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        let _ = rustix::process::kill_process(group, rustix::process::Signal::KILL);
    }
}

// ---------------------------------------------------------------------------
// An orphaned sweep (CLOUD-2854).
// ---------------------------------------------------------------------------

// PROCESS-WIDE: the process groups this process leads, which it must end when it is signalled
/// The suite groups this process leads right now, by leader pid.
static LIVE_SUITES: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// One suite group listed in [`LIVE_SUITES`], unlisted when this drops.
struct LiveSuite(u32);

impl LiveSuite {
    /// List `leader`'s group until the returned value drops.
    fn list(leader: u32) -> Self {
        if let Ok(mut live) = LIVE_SUITES.lock() {
            live.push(leader);
        }
        Self(leader)
    }
}

impl Drop for LiveSuite {
    fn drop(&mut self) {
        if let Ok(mut live) = LIVE_SUITES.lock() {
            live.retain(|leader| *leader != self.0);
        }
    }
}

/// How long an orphaned sweep's suites have to end what they started after
/// `SIGTERM`, before `SIGKILL`: short, because nobody waits on this answer.
#[cfg(target_os = "linux")]
const ORPHAN_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// End this sweep, and every suite group it leads, once its parent is gone
/// (CLOUD-2854).
///
/// A capped `mutant:changed` had its mise killed while `--continue-on-error`
/// went on into `mutant:rust`: that sweep ran under init for hours, writing to
/// an output nobody read and holding the schema mirror's lock, so the next sweep
/// refused. A process group does not reach it (mise leads one per task, which
/// the kill missed), and `PR_SET_PDEATHSIG` fires on the spawning THREAD's exit
/// in a threaded mise. So the verb waits on its parent itself: a pidfd of the
/// parent it started under, readable when that parent exits, with no timer. On
/// exit it says one could-not-look line, ends each listed suite group and exits
/// 3; the `flock` the sweep holds drops with the process.
///
/// LINUX ONLY: rustix's `kevent` is `unsafe` and this crate forbids it, so a
/// Darwin sweep keeps the behaviour it had.
pub(crate) fn watch_parent() {
    watch_parent_as("mutate");
}

/// [`watch_parent`] for the verb `verb`, which names it in the could-not-look
/// line. `land` takes it too (9 Dec): a `mise run land` stopped from above left
/// its `land lap` under init, holding the land singleton, so the next land was
/// refused until a hand `pkill`. Crash-only, so ending is all it owes: the next
/// land's boundary reaps what its stages left.
pub(crate) fn watch_parent_as(verb: &'static str) {
    // THE VERB NAMES ONLY THE LINUX ARM'S LINE (cross-check): used there alone.
    #[cfg(not(target_os = "linux"))]
    let _ = verb;
    #[cfg(target_os = "linux")]
    {
        let Some(parent) = rustix::process::getppid() else {
            return;
        };
        // GONE BEFORE THE PIDFD, OR REPARENTED SINCE: no wait owed. Otherwise
        // the process's one lifeline waits on it (CLOUD-3135).
        match rustix::process::pidfd_open(parent, rustix::process::PidfdFlags::empty()) {
            Ok(pidfd) if rustix::process::getppid() == Some(parent) => {
                crate::exec::lifeline::when_gone(
                    pidfd,
                    Box::new(move || {
                        orphaned(verb, parent);
                    }),
                );
            }
            _ => orphaned(verb, parent),
        }
    }
}

/// The variable a suite run carries naming the pid it runs FOR ([`spawn_suite`]):
/// the sweep or reach seed that started it, which its case wrappers watch
/// ([`watch_owner_as`]).
pub(crate) const SUITE_OWNER: &str = "BATTEN_SUITE_OWNER";

/// End this case's whole suite once the process it runs for is gone (#1276,
/// conformance F7).
///
/// A sweep or seed sent `SIGKILL` can end nothing, and its nextest leads a group of
/// its own, so a kill of the seed's group missed it: eight F7 runs left eight
/// nextests under init for hours, the held case waiting on a hold nobody would
/// release, holding the build the collector would not touch while the disk
/// fell to 2.2 GB. The parent watch above cannot see it: nextest, the parent,
/// is alive. So each case wrapper also waits on the OWNER [`SUITE_OWNER`] names
/// and, once it exits (or was gone already), sends its nextest `SIGTERM`, which
/// ends every case group it leads; each other wrapper's parent watch then ends
/// that wrapper. Unset (a suite no sweep started), nothing is watched.
///
/// Returns the owner being watched, for the wrapper to ask ([`Owner::gone`])
/// before it reports what its case did.
#[must_use]
pub(crate) fn watch_owner_as(verb: &'static str) -> Option<Owner> {
    // THE VERB NAMES ONLY THE LINUX ARM'S LINE (cross-check): used there alone.
    #[cfg(not(target_os = "linux"))]
    {
        let _ = verb;
        None
    }
    #[cfg(target_os = "linux")]
    {
        let owner = batten_ambient::host::var(SUITE_OWNER)
            .and_then(|pid| pid.parse::<i32>().ok())
            .and_then(rustix::process::Pid::from_raw)?;
        let pidfd = rustix::process::pidfd_open(owner, rustix::process::PidfdFlags::empty());
        let watched = pidfd.as_ref().ok().and_then(|fd| fd.try_clone().ok());
        // THE SUITE THIS PROCESS STARTED UNDER, held by a pidfd taken now (10
        // Dec): read at the owner's end, `getppid()` named whoever this process
        // had been reparented to, and a recorder orphaned with its seed's
        // nextest sent its `SIGTERM` to the lap's child subreaper, ending the
        // lap's own suites (143). A pidfd names one process for good; once that
        // process is gone, signalling it reaches nobody.
        let suite = rustix::process::getppid().and_then(|parent| {
            rustix::process::pidfd_open(parent, rustix::process::PidfdFlags::empty()).ok()
        });
        let ended = move || {
            let _ = std::io::Write::write_fmt(
                &mut crate::exec::stderr(),
                format_args!(
                    "{verb}: suite owner {} is gone; could not look, ending its suite\n",
                    owner.as_raw_nonzero()
                ),
            );
            if let Some(suite) = &suite {
                let _ = rustix::process::pidfd_send_signal(suite, rustix::process::Signal::TERM);
            }
            // AND EVERY GROUP THIS PROCESS LEADS (15 Dec): a recorder's case
            // leads a group of its own, so exiting alone left it running
            // under the lap's subreaper, holding the step lock it inherited,
            // and every later `test:cargo` waited on that lock for good.
            let live = LIVE_SUITES.lock().map_or_default(|live| live.clone());
            for leader in &live {
                kill_group(*leader);
                sweep_group(*leader);
            }
            std::process::exit(crate::ExitCode::Internal.code())
        };
        match pidfd {
            Ok(pidfd) => crate::exec::lifeline::when_gone(pidfd, Box::new(ended)),
            Err(rustix::io::Errno::SRCH) => ended(),
            Err(_) => {}
        }
        watched.map(Owner)
    }
}

/// The process a suite runs for, held by the pidfd [`watch_owner_as`] took.
pub(crate) struct Owner(
    #[cfg(target_os = "linux")] rustix::fd::OwnedFd,
    #[cfg(not(target_os = "linux"))] std::convert::Infallible,
);

impl Owner {
    /// Whether it has exited, so this process is ending with its suite: the
    /// watch kills the case first, and a wrapper that reported that kill as the
    /// case's own failure answered `101` where the watch answers `3`, whichever
    /// thread got there first (the lap of 28 Dec).
    pub(crate) fn gone(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            let mut fds = [rustix::event::PollFd::new(
                &self.0,
                rustix::event::PollFlags::IN,
            )];
            let now = rustix::time::Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            matches!(rustix::event::poll(&mut fds, Some(&now)), Ok(ready) if ready > 0)
        }
        #[cfg(not(target_os = "linux"))]
        match self.0 {}
    }
}

/// Say that `parent` is gone, end every listed suite group, and exit 3.
#[cfg(target_os = "linux")]
fn orphaned(verb: &str, parent: rustix::process::Pid) -> ! {
    let _ = std::io::Write::write_fmt(
        &mut crate::exec::stderr(),
        format_args!(
            "{verb}: parent {} is gone; could not look, ending this run and its suites\n",
            parent.as_raw_nonzero()
        ),
    );
    let live = LIVE_SUITES.lock().map_or_default(|live| live.clone());
    // NEXTEST LEADS A GROUP PER TEST, so the TERM it answers by ending them all
    // comes first, as in a bounded suite run (`capture::drive`); the KILL follows within the grace.
    // EACH EXIT IS ITS LEADER'S PIDFD READING READY, awaited on one runtime
    // within the grace — never a thread per suite parked on `waitid`.
    let exits: Vec<rustix::fd::OwnedFd> = live
        .iter()
        .filter_map(|leader| {
            let pid = rustix::process::Pid::from_raw(i32::try_from(*leader).ok()?)?;
            rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()).ok()
        })
        .collect();
    for leader in &live {
        terminate_group(*leader);
    }
    if let Ok(runtime) = batten_ambient::runtime::shared() {
        runtime.block_on(async {
            let exits: Vec<_> = exits
                .into_iter()
                .filter_map(|exit| compio::runtime::fd::PollFd::new(exit).ok())
                .collect();
            let _ = batten_ambient::clock::within(ORPHAN_GRACE, async {
                for exit in &exits {
                    let _ = exit.read_ready().await;
                }
            })
            .await;
        });
    }
    for leader in &live {
        kill_group(*leader);
        sweep_group(*leader);
    }
    // AN ORPHANED LAND ENDS ITS LAP CGROUP before it exits (9 Dec).
    crate::exec::end_own_lap_cgroup();
    std::process::exit(crate::ExitCode::Internal.code())
}

// ---------------------------------------------------------------------------
// Running a suite.
// ---------------------------------------------------------------------------

/// The staged tree's own cargo target directory, and it is NOT the repository's.
///
/// Kept under `target/` so one `cargo clean` still reaches it and `.gitignore`
/// already covers it, but its own directory so the two builds cannot meet.
const SUITE_TARGET: &str = "target/mutate-cargo";

/// The mutation runners' own build directory under the owner's cache root
/// (CLOUD-2907): persistent, so incremental across mutants and laps, and never
/// the shared build root a HEAD build reads.
const MUTANT_BUILD_DIR: &str = "mutate-build";

/// The environment every suite run carries.
///
/// # The target directory is the sweep's own, and sharing it was a defect
///
/// This used to be `root/target` — the repository's own — so the ~400 dependency
/// crates were reused and only this workspace's units recompiled against the
/// staged manifest. The economy was real. What it bought with it was a second
/// source tree writing `batten`'s artifacts into the directory a developer's own
/// `cargo nextest run` reads, and cargo then handed those artifacts back as
/// fresh: measured here, a `mise run test:filter` in the real tree printed
/// `Compiling batten`, linked a library whose debug info named
/// the mutated copy's `policy.rs` under `target/mutate/`, and evaluated an engine that
/// projected `input.tree.missing` as an array while the source on disk projected
/// a map. Two hours went into a projection defect that did not exist.
///
/// The staged tree carries whatever mutation was applied last, so a sweep killed
/// mid-row leaves DELIBERATELY CORRUPTED engine bytes in that cache — every later
/// local run in this tree then verifies code nobody wrote, at exit 0 and with a
/// reassuring `Compiling` line above it. That is a gate switched off by its own
/// tooling, which is the class this repository exists to refuse.
///
/// **Cleanup cannot fix it and that is why the directory moves.** A sweep is
/// killed by `SIGKILL` and by a reclaimed container, neither of which runs a
/// restore; the only property that holds under both is that the two builds never
/// shared a cache in the first place. The dependency crates are rebuilt once into
/// the sweep's own directory and cached there across every later sweep, so the
/// recurring cost is the same and only the first run pays.
///
/// `BATTEN_TEST_SCRATCH_LANE` is the neighbouring hazard rather than a mitigation
/// of this one, and reading it as one is how the sharing survived review: the
/// suites resolve their fixtures under `CARGO_TARGET_TMPDIR`, so without a lane a
/// sweep and a concurrent local `cargo test` would resolve the same scratch
/// PATHS. That says nothing about the artifact cache above it.
fn suite_env(env: &batten_ambient::host::HostEnv, root: &Path) -> Vec<(String, String)> {
    vec![
        (
            String::from("CARGO_TARGET_DIR"),
            root.join(SUITE_TARGET).to_string_lossy().into_owned(),
        ),
        // ITS OWN BUILD DIRECTORY, PERSISTENT AND INCREMENTAL (CLOUD-2907). A
        // mutant is foreign workspace source whose units carry HEAD's names, so
        // in the shared build root a later HEAD build could read a mutant's
        // `batten` as fresh. Isolated by construction instead of by a marker
        // every other builder would have to honour. Under the OWNER's cache root
        // (CLOUD-3018), so it survives the lap: each mutant recompiles only the
        // mutated crate and its dependents, and the dependencies compile once.
        (
            String::from("CARGO_BUILD_BUILD_DIR"),
            crate::lap_tree::cache_root(env, root)
                .join(MUTANT_BUILD_DIR)
                .to_string_lossy()
                .into_owned(),
        ),
        (
            String::from("BATTEN_TEST_SCRATCH_LANE"),
            String::from("mutate"),
        ),
        // THE PROFILE EVERY NEXTEST CONFIG HAS, for both runners that run
        // nextest (the declared Cargo arm and cargo-mutants). An inherited
        // `NEXTEST_PROFILE` (this repository's `[env]` set `ci` under CI until
        // CLOUD-2588; a consumer's still may) names a profile the staged tree
        // may not declare, a fixture's or a consumer's, and nextest then exits
        // before selecting a case, which is how every declared Cargo row once
        // read `suite-did-not-run` in CI alone. A profile
        // the staged tree DOES declare is kept by [`nextest_env`], for its
        // setup scripts; its verdict settings are overridden by
        // [`NEXTEST_VERDICT_FLAGS`] (CLOUD-2466 item 9).
        (String::from("NEXTEST_PROFILE"), String::from("default")),
    ]
}

/// Where a consumer's suite reads a mutated source from instead of the staged
/// tree, declared by three variables together (CLOUD-2253):
///
/// - `MUTANT_PRESETS` ([`presets_dir`]): a module under it is mutated in a copy
///   under [`Overlay::dir`], and the staged tree keeps the original;
/// - `MUTANT_OVERLAY_ENV`: the variable that names [`Overlay::dir`] to the suite;
/// - `MUTANT_OVERLAY_FEATURES`: the cargo features a suite is built with so it
///   reads that copy;
/// - `MUTANT_OVERLAY_ROOTS`, optional: further directories, space-separated,
///   whose sources the suite reads through the overlay at their repository
///   path (`<dir>/<source>`), for an embedded source outside the presets (the
///   engine-default library, CLOUD-2253).
///
/// FOR A SOURCE A BUILD EMBEDS. A file the crate `include_str!`s is a build
/// input, so mutating it in the staged tree recompiled the crate twice per row
/// (the mutation, then its restore): measured on #1276, ~41 s a row, nearly all
/// build. The overlay leaves the build's inputs untouched, so the suite built
/// once runs every row, against exactly the mutated bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlay {
    root: String,
    /// [`Overlay::path_of`]'s further roots, `MUTANT_OVERLAY_ROOTS`.
    roots: Vec<String>,
    env: String,
    features: String,
    dir: PathBuf,
}

impl Overlay {
    /// The overlay the environment declares for the tree at `root`, or `None`
    /// where any of the three variables is unset or blank.
    #[must_use]
    pub fn declared(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<Self> {
        Self::declared_with(
            root,
            |name| overlay_var(cache, name),
            declared_mutate(cache).as_ref(),
        )
    }

    /// [`Overlay::declared_by`], with the committed `[mutate]` table standing
    /// in for each unset variable: `presets` for `MUTANT_PRESETS`,
    /// `overlay_env` and `overlay_features` for theirs. Read only from the
    /// environment, a route that set none of them (a bare `mutate sweep`) or
    /// only some (the `mutant-sweep` row) had no overlay, so every preset row
    /// was mutated in place and rebuilt the crate: ~55 s a row.
    fn declared_with(
        root: &Path,
        var: impl Fn(&str) -> Option<String>,
        committed: Option<&crate::config_model::Mutate>,
    ) -> Option<Self> {
        Self::declared_by(root, |name| {
            var(name).or_else(|| {
                let table = committed?;
                match name {
                    "MUTANT_PRESETS" => table.presets.clone(),
                    "MUTANT_OVERLAY_ENV" => table.overlay_env.clone(),
                    "MUTANT_OVERLAY_FEATURES" => table.overlay_features.clone(),
                    _ => None,
                }
            })
        })
    }

    /// [`Overlay::declared`] over the variables `var` answers: each trimmed of
    /// space and a trailing `/`, and a blank one unset.
    fn declared_by(root: &Path, var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let read = |name: &str| {
            var(name)
                .map(|value| value.trim().trim_end_matches('/').to_owned())
                .filter(|value| !value.is_empty())
        };
        Some(Self {
            root: read("MUTANT_PRESETS")?,
            roots: var("MUTANT_OVERLAY_ROOTS")
                .unwrap_or_default()
                .split_whitespace()
                .map(|root| root.trim_end_matches('/').to_owned())
                .filter(|root| !root.is_empty())
                .collect(),
            env: read("MUTANT_OVERLAY_ENV")?,
            features: read("MUTANT_OVERLAY_FEATURES")?,
            dir: target_dir(root).join("mutate-overlay"),
        })
    }

    /// The `--features` a cargo invocation carries for this overlay.
    fn feature_args(&self) -> Vec<String> {
        vec![String::from("--features"), self.features.clone()]
    }

    /// Name `copy`, a path [`Overlay::path_of`] answered, as the one module this
    /// row mutated ([`crate::preset::OVERLAY_TARGET`]). A reader of that module
    /// whose copy will not read then refuses rather than judging the embedded
    /// text (CLOUD-2839).
    ///
    /// # Errors
    ///
    /// The marker cannot be written.
    fn mark(&self, files: &dyn crate::fsio::files::Files, copy: &Path) -> Result<()> {
        let relative = copy.strip_prefix(&self.dir).unwrap_or(copy);
        files
            .replace_at(
                self.dir.join(crate::preset::OVERLAY_TARGET),
                relative.to_string_lossy().into_owned(),
            )
            .context("mutate: could not name the overlay's target")
    }

    /// Whether a suite left its receipt beside `copy`, so its run read the
    /// mutation (CLOUD-2839).
    fn read(files: &dyn crate::fsio::files::Files, copy: &Path) -> bool {
        let mut receipt = copy.as_os_str().to_owned();
        receipt.push(crate::preset::OVERLAY_READ);
        files.is_file(Path::new(&receipt))
    }

    /// Where the mutated copy of `source` is written, or `None` for a source
    /// outside [`Overlay::root`] and every further root, which is mutated in
    /// place. A preset's copy is at its path under the presets root, as
    /// `PresetModule::text` spells it; a further root's at its whole repository
    /// path, as `preset::library_text` does.
    #[must_use]
    pub fn path_of(&self, source: &str) -> Option<PathBuf> {
        let under = |root: &str| {
            source
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('/'))
                .filter(|rest| !rest.is_empty())
        };
        under(&self.root)
            .map(|rest| self.dir.join(rest))
            .or_else(|| {
                self.roots
                    .iter()
                    .any(|root| under(root).is_some())
                    .then(|| self.dir.join(source))
            })
    }
}

/// Run `body` with a run whose environment states `vars` alone, so every
/// overlay and job-cost reader answers from them and nothing the host holds.
#[cfg(test)]
fn with_overlay_vars<T>(
    vars: &[(&'static str, &'static str)],
    body: impl FnOnce(&crate::run_cache::ParseCache) -> T,
) -> T {
    let env = vars.iter().fold(
        batten_ambient::host::HostEnv::default().sealed(),
        |env, &(name, value)| env.set(name, value),
    );
    body(&crate::run_cache::ParseCache::off().with_host_env(env))
}

/// One overlay variable: the thread's scoped set where a test declared one,
/// else the environment.
fn overlay_var(cache: &crate::run_cache::ParseCache, name: &str) -> Option<String> {
    cache.env().var(name)
}

/// The `--features` every cargo invocation of a sweep carries, so the build it
/// pays once is the one every row runs.
fn overlay_features(cache: &crate::run_cache::ParseCache, root: &Path) -> Vec<String> {
    Overlay::declared(cache, root)
        .as_ref()
        .map_or_else(Vec::new, Overlay::feature_args)
}

/// The environment a nextest run in `staged` carries: [`suite_env`], with the
/// inherited `NEXTEST_PROFILE` kept where `staged` declares that profile
/// ([`declared_profile`]).
///
/// [`spawn_as`] scrubs every OTHER inherited `NEXTEST_*` variable from a child
/// this env reaches, because it names nextest's profile ([`scrubbed`]).
fn nextest_env(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    staged: &Path,
) -> Vec<(String, String)> {
    let mut env = suite_env(&cache.env(), root);
    env.push(trusted_staged(
        staged,
        cache.env().var("MISE_TRUSTED_CONFIG_PATHS"),
    ));
    if let Some(overlay) = Overlay::declared(cache, root) {
        env.push((overlay.env, overlay.dir.to_string_lossy().into_owned()));
    }
    if let Some(profile) =
        declared_profile(cache.files(), staged, cache.env().var("NEXTEST_PROFILE"))
        && let Some((_, value)) = env.iter_mut().find(|(key, _)| key == "NEXTEST_PROFILE")
    {
        *value = profile;
    }
    env
}

/// `MISE_TRUSTED_CONFIG_PATHS` with `staged` added to whatever was inherited.
///
/// THE STAGED TREE IS A COPY OF THIS CHECKOUT'S OWN CONFIG, so trusting it adds
/// no trust the checkout lacks. Without it, a case that resolves a pinned tool
/// with `mise which` from the staged root read the copy as untrusted, failed
/// before it ran, and three `hk-fix-selection.pkl` rows read `case-already-red`
/// on every sweep in a fresh container (#1276).
fn trusted_staged(staged: &Path, inherited: Option<String>) -> (String, String) {
    let staged = staged.to_string_lossy();
    let value = match inherited.filter(|paths| !paths.is_empty()) {
        Some(paths) => format!("{paths}:{staged}"),
        None => staged.into_owned(),
    };
    (String::from("MISE_TRUSTED_CONFIG_PATHS"), value)
}

/// `profile` where `staged`'s `.config/nextest.toml` declares `[profile.<it>]`,
/// else `None`: an undeclared profile stops nextest before it selects a case.
///
/// READ FROM THE STAGED COPY, never the live tree, which is what the reverted
/// 035fd4ea variant got wrong: the staged tree is the one nextest runs in.
fn declared_profile(
    files: &dyn crate::fsio::files::Files,
    staged: &Path,
    profile: Option<String>,
) -> Option<String> {
    let profile = profile.filter(|name| !name.trim().is_empty())?;
    let text = files
        .source_text_at(staged.join(".config/nextest.toml"))
        .ok()?;
    let config: toml::Table = text.parse().ok()?;
    config
        .get("profile")
        .and_then(toml::Value::as_table)
        .is_some_and(|profiles| profiles.contains_key(&profile))
        .then_some(profile)
}

/// The inherited variables to remove from a child whose `env` names nextest's
/// profile: every `NEXTEST_*` the env does not set itself (CLOUD-2466 item 9).
/// `NEXTEST_RETRIES`, `NEXTEST_STATUS_LEVEL` and the rest otherwise reach the
/// run, and a verdict with them. Nothing, for an env that names no profile.
fn scrubbed(inherited: impl IntoIterator<Item = String>, env: &[(String, String)]) -> Vec<String> {
    if !env.iter().any(|(key, _)| key == "NEXTEST_PROFILE") {
        return Vec::new();
    }
    inherited
        .into_iter()
        .filter(|key| key.starts_with("NEXTEST_") && !env.iter().any(|(set, _)| set == key))
        .collect()
}

/// The supervising lap's counter variables, which a journaled case never
/// inherits ([`case_scrubbed`]).
pub const CASE_UNSUPERVISED: [&str; 2] = [crate::step::TASK_PID, crate::lap_counts::STEP];

/// [`scrubbed`], and every [`CASE_UNSUPERVISED`] variable: a case is no stage.
/// INHERITED, THEY COUNTED A TEST'S OWN SWEEP AS THE LAP'S (#1276, 10 Dec):
/// `schema::tests`' 105-mutant `judge_all` case ran in process under
/// `test:cargo` and wrote `receipts 105 reused 103 mutants 2` over the stage's
/// own keys, which 17 cut laps then recorded as `test:cargo`'s row.
fn case_scrubbed(inherited: std::vec::IntoIter<String>, env: &[(String, String)]) -> Vec<String> {
    let inherited: Vec<String> = inherited.collect();
    let mut out = scrubbed(inherited.clone(), env);
    out.extend(
        inherited
            .into_iter()
            .filter(|key| CASE_UNSUPERVISED.contains(&key.as_str())),
    );
    out
}

/// The prefixes of the variables a suite run never inherits ([`suite_scrubbed`]).
pub const SUITE_SCRUBBED: [&str; 2] = ["NEXTEST_", "MUTANT_"];

/// The inherited variables to remove from a suite run, WHETHER OR NOT `env`
/// names a profile: every `NEXTEST_*` and `MUTANT_*` the env does not set
/// itself. The schema's reach and judge runs name their profile by argument,
/// so [`scrubbed`] left `mutant:rust`'s `NEXTEST_PROFILE=mutants` on them, and
/// on every case they ran: a case driving nextest over a fixture asked for the
/// sweep's own `batten-cover` profile there (#1276), and an inherited
/// `NEXTEST_RETRIES` turns a kill into a miss. A test body that runs a task
/// removes the same set ([`SUITE_SCRUBBED`]).
///
/// AND THE MUTANT SWITCH ITSELF ([`schema::ACTIVE`]), unless the run sets it
/// (CLOUD-2789). A sweep run as a case under another sweep's judge inherited
/// that judge's `BATTEN_MUTANT`, so its own unmutated baseline ran with a
/// switch on: `mutate_schema`'s control case read its judge-only red case as
/// baseline-red, and every mutant it reached went unjudged.
#[must_use]
pub fn suite_scrubbed(
    inherited: impl IntoIterator<Item = String>,
    env: &[(String, String)],
) -> Vec<String> {
    inherited
        .into_iter()
        // NOR THE SUPERVISOR'S COUNTERS (#1276, 11 Dec): a seed's suite inherited
        // `BATTEN_TASK_PID`, and the 105-mutant unit case wrote its own sweep's
        // counts as the lap's `ledger -:seed` row.
        .filter(|key| {
            key == schema::ACTIVE
                || CASE_UNSUPERVISED.contains(&key.as_str())
                || SUITE_SCRUBBED.iter().any(|prefix| key.starts_with(prefix))
        })
        .filter(|key| !env.iter().any(|(set, _)| set == key))
        .collect()
}

/// How far a run got, in the order `judge_row` must read it — every state but
/// `Reported` is a could-not-look, and each names a different cause.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// The runner printed no summary, so it never ran the suite (CLOUD-1910).
    #[default]
    Silent,
    /// The runner never started: its spawn failed, so there was no output to
    /// read a summary from (#1276: this read `Silent`, naming a summary that
    /// was never possible).
    Unspawned,
    /// The runner reported its cases; `selected` and `ok` are readable.
    Reported,
    /// The harness reported the named case ERRORED, or emitted an error and no
    /// line for any case at all (CLOUD-2160). Above `Silent` and `Reported`: a
    /// run that could not load its subject selects nothing and may print no
    /// summary, so read later it would be blamed on the filter or the runner —
    /// and read as a status, it would be a kill.
    Errored,
    /// Killed at its bound rather than reaching an exit (CLOUD-1860). Above all
    /// of them, because a killed run selects nothing and that is a fact about
    /// the clock, never about the filter.
    TimedOut,
}

impl Reach {
    /// The reach a reader's two observations give: errored outranks ran.
    const fn of(ran: bool, errored: bool) -> Self {
        match (errored, ran) {
            (true, _) => Reach::Errored,
            (false, true) => Reach::Reported,
            (false, false) => Reach::Silent,
        }
    }
}

/// How many cases the run selected, whether it passed, and how far it got.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Selection {
    selected: usize,
    ok: bool,
    reach: Reach,
}

/// Run a gate's suite filtered to `want`, inside the staged tree.
/// Run one declared [`crate::arm::Arm`], which is the harness's unit of work
/// (CLOUD-1714).
///
/// The adapter is one line of destructuring because `spawn` already takes
/// exactly what an arm carries: an arm's `argv` is program-then-arguments, and
/// splitting it here is what keeps the declaration a table rather than four
/// positional parameters at every call site. An arm with an EMPTY argv names no
/// program, which is a could-not-look rather than a run of nothing.
/// **THE BOUND IS THE CALLER'S AND TRAVELS BESIDE THE ARM, not inside it.**
///
/// Two changes met here: CLOUD-1714 made this module an INSTANCE of the declared
/// arm harness, and CLOUD-1860 bounded a suite by what it must do so a timeout is
/// never read as a filter fault. Both are kept.
///
/// The duration is a parameter rather than an `Arm` field, which is the same
/// division `spawn`'s own header states one level down: how long a child may take
/// is the CALLER's question, and `arm::Arm` describes what to run — where, what,
/// and under which environment — for every instance of the harness. Putting one
/// instance's clock into the shared type would make the generic harness carry a
/// concern only `mutate` has, which is the drift the extraction removed.
fn spawn_arm(
    host_env: &batten_ambient::host::HostEnv,
    arm: &crate::arm::Arm,
    env: &[(String, String)],
    bound: std::time::Duration,
) -> Result<Ran> {
    let (program, args) = arm
        .argv
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("mutate: arm {} names no program.", arm.id))?;
    spawn(
        host_env,
        &arm.cwd,
        Program::Suite(program),
        args,
        env,
        bound,
    )
}

/// Run a gate's suite against the staged tree, filtered to `want` where its
/// harness can filter, and read the named case's own verdict back.
///
/// **A RUNNER THAT WILL NOT SPAWN IS THIS ROW'S `suite-did-not-run`, NOT THE
/// SWEEP'S ABORT** (CLOUD-2160). The native harnesses come from the `PATH` the
/// invoking task provides, exactly as `sed` and `cargo` do, so one missing
/// program used to end the whole sweep with an error naming nothing about the
/// gates it never reached.
fn run_row_suite(
    run_suite: &crate::mutate::schema::RunSuite,
    cache: &crate::run_cache::ParseCache,
    staged: &Staged,
    root: &Path,
    suite: &Suite,
    row: &Row,
    prebuilt: Option<&Prebuilt>,
) -> Selection {
    let want = row.want.as_str();
    let dir = staged.dir();
    // IN PROCESS, ONE MODULE AND ONE RULE (CLOUD-3136): the library's own
    // `policy` path over the staged tree, never a whole-tree `policy test`
    // spawned per mutant (8.2 s each).
    if let Suite::Policy { path } = suite {
        // AN EMBEDDED SOURCE IS MUTATED IN THE OVERLAY: its copy is read and
        // receipted, as `preset::read_overlay` does, so the sweep sees it judged.
        let copy = mutated_copy(cache, root, row, prebuilt);
        let mutated = copy.as_deref().map(|copy| (row.source.as_str(), copy));
        return policy_selection(&crate::policy::policy_rule_verdict(
            cache, dir, path, want, mutated,
        ));
    }
    let cargo = matches!(suite, Suite::Cargo { .. });
    // No recorded build means the one build failed: nothing to run against, and
    // a rebuild here is the per-row cost [`Prebuilt`] exists to rule out.
    if cargo && prebuilt.is_none() {
        return Selection::default();
    }
    // The recorded binaries, unless they embed this row's subject outside the
    // overlay — then only a rebuild sees the mutation ([`Prebuilt`]).
    let overlaid =
        row_overlay(cache, root, row, prebuilt).is_some_and(|o| o.path_of(&row.source).is_some());
    let reuse = prebuilt.filter(|built| cargo && (overlaid || !built.embeds(&row.source)));
    let env = nextest_env(cache, root, dir);
    // Where a `JUnit` report lands for the one arm whose verdict is a file
    // rather than a stream. Beside the captures, never inside the tree under
    // judgement.
    let junit = cache.env().temp_dir().join(format!(
        "batten-mutate-junit-{}-{}.xml",
        std::process::id(),
        CAPTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = cache.files().remove_file_at(&junit);
    // A REUSE AFTER A REBUILD REBUILDS CLEAN FIRST. The previous rebuild wrote
    // its mutant into the very binaries the record names; the staged tree is
    // restored (or carries only this row's unembedded mutation), so one build
    // here puts back binaries that see no other row's mutant.
    let dirty = reuse.is_some_and(|built| built.dirty.get());
    if owes_build(cargo, reuse.is_some(), dirty) {
        // AN EMBEDDED SUBJECT ONLY: BUILT UNDER THE BUILD BOUND FIRST, THEN TIMED
        // (review of #962). A mutated embedded source must be recompiled, and
        // paying that inside the per-case bound is how a slow compile reads as
        // `suite-did-not-run`. A build that fails here is left for the timed run
        // to report.
        let _ = run_suite
            .reach()
            .build_tests(dir, &overlay_features(cache, root), &env);
    }
    if let Some(built) = prebuilt.filter(|_| cargo) {
        built.dirty.set(reuse.is_none());
    }
    if let Suite::Tofu { path } = suite {
        // INITIALISED UNDER THE BUILD BOUND FIRST, THEN TIMED (CLOUD-2190). The
        // staged tree carries tracked files only, and `.terraform/` never is, so
        // a module calling a module or needing a provider errored `Module not
        // installed` on every row — could-not-look over a whole consumer.
        // `-backend=false` because `tofu test` never reads the backend, and a
        // remote one would ask for credentials. The staged tree persists, so
        // later inits find `.terraform/` in place. A failed init is left for the
        // timed run to report.
        let module = dir.join(tofu_module(path).0);
        let init = ["init", "-backend=false", "-input=false", "-no-color"].map(String::from);
        let _ = spawn(
            &cache.env(),
            &module,
            Program::Suite("tofu"),
            &init,
            &env,
            build_bound(&cache.env()),
        );
    }
    // THE DECLARED SUITE'S OWN BINARY, read off the recorded `cargo metadata`,
    // so a case of the same name in another target is never selected.
    let binary = prebuilt
        .filter(|_| cargo)
        .and_then(|built| suite_binary(cache.files(), &built.metadata, dir, suite.path()));
    let config = harness_config(cache.files(), root, dir);
    let (cwd, mut argv) = invocation(
        dir,
        suite,
        want,
        binary.as_deref(),
        &junit,
        config.as_deref(),
    );
    if let Some(built) = reuse {
        argv.extend(built.reuse_args());
    } else if cargo {
        argv.extend(overlay_features(cache, root));
    }
    // DECLARED AS AN ARM (CLOUD-1714), which is what makes this module an
    // INSTANCE of the harness rather than a second copy of it. The arm carries
    // what it takes to run the thing once — where, what, and under which
    // environment — and `arm::Outcome` carries the distinction the
    // `selected == 0` reading already draws: a suite that selected no case has
    // not passed, it has not been looked at.
    let arm = crate::arm::Arm {
        id: format!("{}:{want}", argv.first().map_or("", String::as_str)),
        cwd,
        argv,
        stdin: None,
        env: env.iter().cloned().collect(),
    };
    let Ok(ran) = spawn_arm(&cache.env(), &arm, &env, suite_bound(cache, suite)) else {
        return Selection {
            reach: Reach::Unspawned,
            ..Selection::default()
        };
    };
    let selection = selection_of(cache, &ran, suite, want, dir, &junit);
    let _ = cache.files().remove_file_at(&junit);
    selection
}

/// What a finished suite run `ran` selected, read by the suite's own reader,
/// and [`ended_at_bound`] where its bound ended it (CLOUD-1860): the half of
/// [`run_row_suite`] after the spawn, a function of the run alone, so the bound's
/// branch is reached in process (CLOUD-2904).
fn selection_of(
    cache: &crate::run_cache::ParseCache,
    ran: &Ran,
    suite: &Suite,
    want: &str,
    dir: &Path,
    junit: &Path,
) -> Selection {
    let selection = match suite {
        Suite::Cargo { .. } => Selection {
            selected: libtest_lines(&ran.output) + nextest_lines(&ran.output),
            ok: ran.passed() && !ran.output.contains("error: could not compile"),
            reach: Reach::of(libtest_ran(&ran.output) || nextest_ran(&ran.output), false),
        },
        Suite::Tofu { .. } => tofu_verdict(&ran.output, want),
        Suite::Kyverno { .. } => kyverno_verdict(&ran.output, want),
        Suite::Policy { .. } => Selection::default(),
        Suite::Conftest { path } => conftest_verdict(
            &ran.output,
            want,
            &lines_of(cache.files(), dir, path).unwrap_or_default(),
        ),
        Suite::Pytest { .. } => {
            pytest_verdict(&cache.files().source_text_at(junit).unwrap_or_default())
        }
    };
    if ran.outcome == Outcome::TimedOut {
        if let Some(stopped) = stopped_at(&ran.output) {
            let _ = advance!(
                cache,
                cache.stderr(),
                "mutate sweep: {want} timed out at `{stopped}`"
            );
        }
        return ended_at_bound(selection);
    }
    selection
}

/// A suite's selection once its bound ended it: whatever it printed before,
/// it reached [`Reach::TimedOut`], which outranks every other reach.
fn ended_at_bound(selection: Selection) -> Selection {
    Selection {
        reach: Reach::TimedOut,
        ..selection
    }
}

/// The words cargo and nextest open a status line with.
const STATUS_WORDS: &[&str] = &[
    "Compiling",
    "Blocking",
    "Finished",
    "Running",
    "Starting",
    "SETUP",
    "START",
    "SLOW",
    "PASS",
    "FAIL",
    "TIMEOUT",
    "LEAK",
];

/// Where a suite killed at its bound had got to: the first five words of a
/// status line cargo or nextest printed, so `Compiling <crate>`, `SETUP` or
/// `SLOW [> Ns] <case>` (CLOUD-2206). A POINTER, NEVER THE OUTPUT: a timeout
/// used to say only `suite-timed-out`, measured on #1258 where one CI shard's
/// first row hit 900s while the same case ran in 0.5s locally, and nothing told
/// a cold compile from a hung case.
///
/// A STUCK CASE OUTRANKS A LATER LINE: nextest runs cases in parallel, so the
/// `PASS` of a sibling can follow the `SLOW` of the case that hung. A case is
/// stuck where nextest killed it (`TIMEOUT`), or where it was marked `SLOW`
/// and never finished after. With none, the last status line says where the
/// run was.
fn stopped_at(output: &str) -> Option<String> {
    let lines: Vec<Vec<&str>> = output.lines().map(uncounted).collect();
    let mut finished = std::collections::HashSet::new();
    for words in lines.iter().rev() {
        match words.first().copied() {
            Some("PASS" | "FAIL" | "LEAK") => {
                finished.insert(case_of(words));
            }
            Some("TIMEOUT") => return Some(pointer(words)),
            Some("SLOW") if !finished.contains(&case_of(words)) => return Some(pointer(words)),
            _ => {}
        }
    }
    lines
        .iter()
        .rev()
        .find(|words| {
            words
                .first()
                .is_some_and(|word| STATUS_WORDS.contains(word))
        })
        .map(|words| pointer(words))
}

/// A status line's words without nextest's `(k/n)` progress counter, which
/// 0.9.152 prints after the bracketed duration and right-aligns to its total's
/// width, so `( 1/12)` is two words and only the raw line can match it
/// (CLOUD-2992). Every word is borrowed from `line`.
pub(crate) fn uncounted(line: &str) -> Vec<&str> {
    let counter = line.find("] (").and_then(|close| {
        let open = close + 2;
        let rest = &line[open + 1..];
        let end = rest.find(')')?;
        let inner = &rest[..end];
        let counted = inner.contains('/')
            && inner
                .chars()
                .all(|c| c == ' ' || c == '/' || c.is_ascii_digit());
        counted.then_some((open, open + 1 + end + 1))
    });
    match counter {
        Some((from, to)) => line[..from]
            .split_whitespace()
            .chain(line[to..].split_whitespace())
            .collect(),
        None => line.split_whitespace().collect(),
    }
}

/// The case a nextest status line names: the two words after its bracketed
/// duration, `<binary> <case>`.
fn case_of<'a>(words: &[&'a str]) -> Vec<&'a str> {
    words
        .iter()
        .skip_while(|word| !word.ends_with(']'))
        .skip(1)
        .take(2)
        .copied()
        .collect()
}

/// A status line's first five words.
fn pointer(words: &[&str]) -> String {
    words.iter().take(5).copied().collect::<Vec<_>>().join(" ")
}

/// Where nextest reads its own configuration, relative to the tree it runs in.
const NEXTEST_CONFIG: &str = ".config/nextest.toml";

/// The unmutated nextest config a Cargo suite in `dir` runs under, where the
/// row being judged mutated `dir`'s copy (#1276): `root`'s own, the bytes the
/// staged copy was taken from. `None` where the two agree, or either is absent,
/// and nextest reads `dir`'s as it always has.
///
/// THE HARNESS IS NOT THE SUBJECT. A row in `.config/nextest.toml` mutates the
/// file the suite's harness reads before it selects a case, so a mutation that
/// breaks its syntax or its profile stopped nextest with nothing run, and the
/// row read could-not-look; one that loosens it changed which cases ran and how
/// they were judged. The case still reads the mutated file as data, which is
/// what the row is about.
fn harness_config(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    dir: &Path,
) -> Option<PathBuf> {
    let original = root.join(NEXTEST_CONFIG);
    // Both must be readable, then compared chunk by chunk (CLOUD-3134).
    let staged = dir.join(NEXTEST_CONFIG);
    drop(files.open_at(&staged).ok()?);
    drop(files.open_at(&original).ok()?);
    (!files.same_contents_at(&staged, &original)).then_some(original)
}

/// Where each harness runs and what it is handed: the working directory and
/// the argv, program first. `config` is the nextest config a Cargo suite runs
/// under instead of the staged tree's ([`harness_config`]).
fn invocation(
    dir: &Path,
    suite: &Suite,
    want: &str,
    binary: Option<&str>,
    junit: &Path,
    config: Option<&Path>,
) -> (PathBuf, Vec<String>) {
    let argv = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    match suite {
        // NO `--test`, for `Suite::declared`'s reason: nothing in the declared
        // path names a cargo target. Every test target is built and each
        // filters `want` for itself, so the case runs wherever it was compiled
        // to and a layout change cannot silently deselect it.
        //
        // The compile is shared across targets, so the cost of the ones that
        // match nothing is their startup. A target selecting no case is not a
        // pass either: `selected` stays 0 and the caller reports
        // `names-no-case`, which is a could-not-look.
        //
        // UNDER NEXTEST, AS CARGO-MUTANTS ALREADY RUNS (CLOUD-1746). Plain
        // `cargo test` skips a repository's nextest setup scripts, and a suite
        // whose cases depend on what one exports then reds unmutated: measured
        // 2026-10-16, a `one_pr.rs` case passed under nextest and failed in the
        // staged tree for want of the variable its setup script sets, so the row
        // read `case-already-red`. `test(<want>)` matches by containment, the
        // filter libtest applied; `--no-tests=pass` leaves an empty selection
        // to `names-no-case` rather than to nextest's own error.
        //
        // ANCHORED, AND SCOPED TO THE SUITE'S BINARY. `test(<want>)` matched by
        // containment across every binary, so a sibling whose name merely
        // CONTAINS the case's was selected beside it and its redness credited
        // to the row: `a_worktree_spawn_is_refused` also ran `…_in_auto`. The
        // case now matches as a whole name or the last `::` segments of one,
        // in the declared suite's binary only, and the caller requires exactly
        // one ([`judge_row`]).
        Suite::Cargo { .. } => {
            let case = format!("test(/(^|::){}$/)", regex::escape(want));
            let filter =
                binary.map_or_else(|| case.clone(), |id| format!("binary_id(={id}) & {case}"));
            let mut words = vec![
                "cargo",
                "nextest",
                "run",
                "--no-fail-fast",
                "--no-tests=pass",
                "--color=never",
            ];
            let config = config.map(|path| path.to_string_lossy().into_owned());
            if let Some(config) = &config {
                words.extend(["--config-file", config]);
            }
            words.extend(NEXTEST_VERDICT_FLAGS);
            words.extend(["-E", &filter]);
            (dir.to_path_buf(), argv(&words))
        }
        // `tofu test` runs in the module's root, and a test file lives there or
        // in its `tests/` directory — so the root is read off the path and
        // `-filter` names the file relative to it. `-filter` selects a FILE,
        // never a run, so the run is picked out of the output.
        Suite::Tofu { path } => {
            let (module, file) = tofu_module(path);
            let filter = format!("-filter={file}");
            (dir.join(module), argv(&["tofu", "test", "-json", &filter]))
        }
        Suite::Kyverno { path } => (
            dir.to_path_buf(),
            argv(&[
                "kyverno",
                "test",
                &parent_of(path),
                "-o",
                "json",
                "--detailed-results",
                "-t",
                want,
            ]),
        ),
        Suite::Conftest { path } => (
            dir.to_path_buf(),
            argv(&["conftest", "verify", "-p", &parent_of(path), "-o", "json"]),
        ),
        // Judged in process by `run_suite` before any arm is built (CLOUD-3136).
        Suite::Policy { .. } => (dir.to_path_buf(), Vec::new()),
        Suite::Pytest { path } => {
            let report = format!("--junitxml={}", junit.display());
            (
                dir.to_path_buf(),
                argv(&["pytest", path, "-k", want, &report]),
            )
        }
    }
}

/// The directory a suite file sits in, as a repo-relative argument: `.` for a
/// file at the root.
fn parent_of(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .filter(|parent| !parent.is_empty())
        .unwrap_or_else(|| String::from("."))
}

/// A `*.tftest.hcl` path split into the module root `tofu test` runs in and the
/// file as `-filter` names it from there. A file under a directory called
/// `tests` belongs to that directory's parent — `tofu test`'s own default test
/// directory — and any other file to the directory it sits in.
fn tofu_module(path: &str) -> (PathBuf, String) {
    let file = Path::new(path);
    let name = file
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let Some(parent) = file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return (PathBuf::new(), name);
    };
    if parent.file_name().is_some_and(|dir| dir == "tests") {
        let module = parent.parent().map_or_default(Path::to_path_buf);
        return (module, format!("tests/{name}"));
    }
    (parent.to_path_buf(), name)
}

/// Case result lines in a libtest run.
///
/// `test <name> ... ok` / `... FAILED`, which is what libtest prints per
/// selected case. Counted rather than read off the summary line, so a run that
/// died before the summary is zero cases rather than an unreadable number.
fn libtest_lines(output: &str) -> usize {
    output
        .lines()
        .filter(|line| line.starts_with("test ") && line.contains(" ... "))
        .count()
}

/// Whether a libtest run printed a summary. Every test target prints one, even
/// one that filters out every case, so its absence means nothing ran.
fn libtest_ran(output: &str) -> bool {
    output.lines().any(|line| line.contains("test result: "))
}

/// The cases a nextest run selected, one per case whatever its attempts or
/// outcome: every attempt [`crate::replay::attempts`] reads (`SIGTERM` among
/// the results, which [`wait_bounded`] itself sends a timed-out runner),
/// counted by distinct case, so a retried case is one.
fn nextest_lines(output: &str) -> usize {
    crate::replay::attempts(output)
        .map(|(_, case)| case)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// Whether a nextest run printed its summary, which it does for an empty
/// selection under `--no-tests=pass` too; absent, nothing ran.
fn nextest_ran(output: &str) -> bool {
    output.lines().any(crate::replay::summary)
}

/// The named `run`'s verdict out of `tofu test -json`'s machine-readable lines.
///
/// Measured against `tofu` 1.13.1 (the recorded fixtures): each run reports a
/// `test_run` line carrying `pass`, `fail` or `error`, and a module that does not
/// parse prints an error `diagnostic` and NO `test_run` line at all — so that
/// shape is the errored one, and reading it as a failure would call every
/// parse-breaking mutation caught. The `version` line opens every run, so it is
/// what says the harness started.
fn tofu_verdict(output: &str, want: &str) -> Selection {
    let mut status = None;
    let mut any_run = false;
    let mut diagnosed = false;
    let mut ran = false;
    for line in output.lines() {
        let Ok(value) = batten_facts::json::from_str::<batten_facts::json::Value>(line) else {
            continue;
        };
        match value
            .get("type")
            .and_then(batten_facts::json::Value::as_str)
        {
            Some("version" | "test_summary") => ran = true,
            Some("test_run") => {
                ran = true;
                any_run = true;
                let run = &value["test_run"];
                if run["run"].as_str() == Some(want)
                    && let Some(found) = run["status"].as_str()
                {
                    status = Some(found.to_owned());
                }
            }
            Some("diagnostic") => {
                diagnosed |= value["diagnostic"]["severity"].as_str() == Some("error");
            }
            _ => {}
        }
    }
    let (selected, ok, errored) = match status.as_deref() {
        Some("pass") => (1, true, false),
        Some("fail") => (1, false, false),
        Some("error") => (0, false, true),
        _ => (0, false, diagnosed && !any_run),
    };
    Selection {
        selected,
        ok,
        reach: Reach::of(ran, errored),
    }
}

/// The first JSON array in a harness's output, which both `kyverno test` and
/// `conftest verify` print among lines of prose.
fn json_array(output: &str) -> Option<Vec<batten_facts::json::Value>> {
    let start = output
        .match_indices('\n')
        .map(|(at, _)| at + 1)
        .chain(std::iter::once(0))
        .filter(|at| output[*at..].starts_with('['))
        .min()?;
    batten_facts::json::Deserializer::from_str(&output[start..])
        .into_iter::<Vec<batten_facts::json::Value>>()
        .next()?
        .ok()
}

/// The named test case's verdict out of `kyverno test -o json --detailed-results`.
///
/// `want` is the `-t` selector, `policy=…,rule=…,resource=…`, matched exactly
/// against the result's `POLICY`, `RULE` and resource name. Measured against
/// kyverno 1.19.1: `RESULT` is the TEST's verdict (`Pass` where the policy did
/// what the test wants), and a policy that will not load prints an `ERROR:` line
/// and then reports the case `Fail` with reason `Not found` — so a load error is
/// the errored shape whatever the case line says.
///
/// **A GENERATING CASE IS SELECTED BY ITS TRIGGER AND REPORTED BY WHAT IT
/// GENERATED** (CLOUD-2252). `-t` filters a `GeneratingPolicy` case by the
/// resource that triggers it (a Namespace), while each result's `RESOURCE` is a
/// generated object, so no selector names both. Measured against kyverno
/// 1.19.1, the two are told apart by the RECORDING, never by a failed match
/// (CLOUD-2264): a generated object's `RESOURCE` carries no group, version or
/// kind (`/tenant-quota`), a validated one's does (`v1/Pod/default/labelled`).
/// Generated results are pooled, because `-t` has already narrowed them to the
/// named trigger's case (measured with two Namespace triggers: selecting one
/// never reports the other's objects); validated results must match the
/// selector's resource exactly. A selector that matches neither names no case,
/// so a typo is could-not-look rather than a verdict about other resources.
///
/// **THE CASE'S VERDICT IS A FUNCTION OF THE SET** ([`case_verdict`]): any
/// error, else any fail, else all pass. The previous ladder fell back to the
/// first verdict, so `[pass, fail, skip]` read pass.
fn kyverno_verdict(output: &str, want: &str) -> Selection {
    let field = |key: &str| {
        want.split(',')
            .filter_map(|part| part.split_once('='))
            .find(|(name, _)| name.trim() == key)
            .map(|(_, value)| value.trim().to_owned())
    };
    let (policy, rule, resource) = (field("policy"), field("rule"), field("resource"));
    let load_error = output
        .lines()
        .any(|line| line.trim_start().starts_with("ERROR:"));
    let results = json_array(output);
    let suffix = resource.as_ref().map(|want| format!("/{want}"));
    let status = results.as_ref().and_then(|results| {
        let case = results.iter().filter(|result| {
            result["POLICY"].as_str() == policy.as_deref()
                && result["RULE"].as_str() == rule.as_deref()
        });
        let (generated, validated): (
            Vec<&batten_facts::json::Value>,
            Vec<&batten_facts::json::Value>,
        ) = case.partition(|result| {
            result["RESOURCE"]
                .as_str()
                .is_some_and(|got| got.starts_with('/'))
        });
        let chosen = if generated.is_empty() {
            validated
                .into_iter()
                .filter(|result| {
                    let got = result["RESOURCE"].as_str();
                    got.is_some_and(|got| {
                        resource.as_deref() == Some(got)
                            || suffix.as_deref().is_some_and(|tail| got.ends_with(tail))
                    })
                })
                .collect()
        } else {
            generated
        };
        // A selected result with no readable verdict is an error, never dropped:
        // dropping it would let its siblings' passes decide the case.
        case_verdict(chosen.iter().copied().map(result_verdict))
    });
    let errored = load_error || status == Some("error");
    let selected = usize::from(matches!(status, Some("pass" | "fail")));
    Selection {
        selected,
        ok: status == Some("pass"),
        reach: Reach::of(
            results.is_some() || output.contains("Test Summary:"),
            errored,
        ),
    }
}

/// One result's verdict token, `error` when it carries none to read: a dropped
/// result would let its siblings' passes decide the case.
fn result_verdict(result: &batten_facts::json::Value) -> &str {
    result["RESULT"].as_str().unwrap_or("error")
}

/// One case's verdict from its results' verdicts, by precedence and never by
/// order (CLOUD-2264): any `error`, else any `fail`, else `pass` when every one
/// passed. Only `skip` or `warn` verdicts, or none, are no verdict.
fn case_verdict<'a>(verdicts: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    let (mut any, mut error, mut fail, mut every_pass) = (false, false, false, true);
    for v in verdicts {
        any = true;
        if v.eq_ignore_ascii_case("error") {
            error = true;
        } else if v.eq_ignore_ascii_case("fail") {
            fail = true;
        }
        every_pass &= v.eq_ignore_ascii_case("pass");
    }
    if error {
        Some("error")
    } else if fail {
        Some("fail")
    } else if any && every_pass {
        Some("pass")
    } else {
        None
    }
}

/// The named `test_` rule's verdict out of `conftest verify -o json`.
///
/// **A FAIL IS READ FROM THE OUTPUT, AND A PASS CANNOT BE.** Measured against
/// conftest 0.71.1: a failing test is a `failures` entry whose `msg` names it
/// (`data.<package>.<rule>`), and a passing one is an anonymous `"successes": 1`
/// in every output format conftest offers — JSON, TAP, `JUnit` and table alike. So
/// the case's EXISTENCE is read from the declared suite file, a rule defined at
/// column zero under exactly that name, and its verdict from whether the output
/// names it failed. A run that cannot load a policy prints no results at all,
/// only an `Error:` line, and that is the errored shape.
fn conftest_verdict(output: &str, want: &str, suite: &[String]) -> Selection {
    let Some(results) = json_array(output) else {
        return Selection {
            reach: Reach::of(false, output.contains("Error:")),
            ..Selection::default()
        };
    };
    let failed = results.iter().any(|result| {
        result["failures"].as_array().is_some_and(|failures| {
            failures.iter().any(|failure| {
                failure["msg"]
                    .as_str()
                    .is_some_and(|msg| msg.rsplit('.').next() == Some(want))
            })
        })
    });
    let defined = suite.iter().any(|line| {
        line.strip_prefix(want)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '{', '(', '[']))
    });
    Selection {
        selected: usize::from(defined || failed),
        ok: defined && !failed,
        reach: Reach::Reported,
    }
}

/// Where the overlay holds a row's mutated source, for a source it reaches.
fn mutated_copy(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Row,
    prebuilt: Option<&Prebuilt>,
) -> Option<PathBuf> {
    row_overlay(cache, root, row, prebuilt).and_then(|overlay| overlay.path_of(&row.source))
}

/// The `test_` rules the module at `path` under `dir` declares, in its order.
fn policy_cases(files: &dyn crate::fsio::files::Files, dir: &Path, path: &str) -> Vec<String> {
    lines_of(files, dir, path)
        .unwrap_or_default()
        .iter()
        .filter(|line| line.starts_with("test_"))
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

/// The cases of the module at `path` that a survivor does turn red, spaced:
/// [`catching`] over the mutant still staged at `dir`, or in its overlay
/// `copy`.
fn caught_by(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    path: &str,
    row: &Row,
    copy: Option<&Path>,
) -> String {
    let mutated = copy.map(|copy| (row.source.as_str(), copy));
    catching(&policy_cases(cache.files(), dir, path), |rule| {
        crate::policy::policy_rule_verdict(cache, dir, path, rule, mutated)
    })
    .join(" ")
}

/// The module whose own cases can say which of them catches this mutant: that
/// of a survivor judged by one. Nothing else owes the hint.
fn hinting_module<'a>(verdict: &Verdict, suite: Option<&'a Suite>) -> Option<&'a str> {
    if let (Verdict::Survived { .. }, Some(Suite::Policy { path })) = (verdict, suite) {
        Some(path)
    } else {
        None
    }
}

/// The recorded verdict that answers a row without judging it. A survivor its
/// module's own cases judged is none: it is judged again, in process, so its
/// line can say which of them catches it.
fn replayable<'a>(
    recorded: &'a std::collections::HashMap<String, Verdict>,
    key: &str,
    suite: Option<&Suite>,
) -> Option<&'a Verdict> {
    recorded
        .get(key)
        .filter(|verdict| hinting_module(verdict, suite).is_none())
}

/// Which of a module's cases a surviving mutant does turn red, as `judge`
/// answers for each: the row named the wrong one of these. Empty where no case
/// observes the mutant, so the module owes one.
fn catching(cases: &[String], mut judge: impl FnMut(&str) -> Result<Option<bool>>) -> Vec<String> {
    cases
        .iter()
        .filter(|case| matches!(judge(case), Ok(Some(false))))
        .cloned()
        .collect()
}

/// A `policy:` row's verdict from its one rule, read in process (CLOUD-3136):
/// a rule that answered is one selected case, ok when it held; a rule the
/// module does not declare names no case; a load fault errored, never
/// a pass.
fn policy_selection(verdict: &Result<Option<bool>>) -> Selection {
    match verdict {
        Ok(Some(held)) => Selection {
            selected: 1,
            ok: *held,
            reach: Reach::Reported,
        },
        Ok(None) => Selection {
            reach: Reach::Reported,
            ..Selection::default()
        },
        Err(_) => Selection {
            reach: Reach::Errored,
            ..Selection::default()
        },
    }
}

/// The selected cases' verdict out of pytest's `JUnit` report.
///
/// `-k` already narrowed the run to `want`, so every `<testcase>` is a selected
/// case, except one pytest skipped. Measured against pytest 9.1.1: a failing case
/// carries `<failure>`, and a collection or fixture error carries `<error>` —
/// for a module that will not import, on a `<testcase>` named after the module
/// rather than any test in it — so any `<error>` is the errored shape.
fn pytest_verdict(report: &str) -> Selection {
    let cases: Vec<&str> = report
        .split("<testcase")
        .skip(1)
        .map(|case| case.split("</testcase>").next().unwrap_or(case))
        .collect();
    let errored = cases.iter().any(|case| case.contains("<error"));
    let run: Vec<&&str> = cases
        .iter()
        .filter(|case| !case.contains("<skipped") && !case.contains("<error"))
        .collect();
    Selection {
        selected: run.len(),
        ok: !run.iter().any(|case| case.contains("<failure")),
        reach: Reach::of(report.contains("<testsuite"), errored),
    }
}

/// How many cases a suite declares in total — for pytest, the one arm whose
/// `want` is a substring filter. The others match `want` exactly; a Cargo row's
/// filter is an exact name in its suite's binary, so its bound is "exactly one
/// selected" ([`judge_row`]), never a count of `#[test]` lines in one file
/// that its selection, spanning the binary, would not match.
fn total_cases(files: &dyn crate::fsio::files::Files, root: &Path, suite: &Suite) -> usize {
    let Some(lines) = lines_of(files, root, suite.path()) else {
        return 0;
    };
    let marker = match suite {
        Suite::Pytest { .. } => "def test_",
        Suite::Cargo { .. }
        | Suite::Tofu { .. }
        | Suite::Kyverno { .. }
        | Suite::Conftest { .. }
        | Suite::Policy { .. } => return 0,
    };
    lines
        .iter()
        .filter(|line| line.trim_start().starts_with(marker))
        .count()
}

// ---------------------------------------------------------------------------
// The sweep.
// ---------------------------------------------------------------------------

/// Apply one row's script to its source inside the staged tree, in process
/// ([`substitute`], CLOUD-2255): no `sed`, so nothing can hang or differ between
/// a GNU and a BSD host (CLOUD-282, CLOUD-2246).
///
/// `None` when it applied, else `unappliable-mutation`: a source that does not
/// read, or a script outside the one-substitution subset.
fn apply(
    files: &dyn crate::fsio::files::Files,
    staged: &Staged,
    overlay: Option<&Overlay>,
    row: &Row,
) -> Result<Option<Verdict>> {
    let path = staged.dir().join(&row.source);
    let Ok(before) = files.source_text_at(&path) else {
        return Ok(Some(Verdict::UnappliableMutation));
    };
    let Some(after) = substitute(&before, &row.script) else {
        return Ok(Some(Verdict::UnappliableMutation));
    };
    // Into the overlay for a source a build embeds, so the staged tree, the
    // build's input, never moves ([`Overlay`]).
    let copy = overlay.and_then(|overlay| Some((overlay, overlay.path_of(&row.source)?)));
    let target = copy.as_ref().map_or(path, |(_, copy)| copy.clone());
    if let Some(dir) = target.parent() {
        files
            .create_dir_all_at(dir)
            .with_context(|| format!("mutate: could not create {}", dir.display()))?;
    }
    files
        .replace_at(&target, after)
        .with_context(|| format!("mutate: could not write the mutated {}", row.source))?;
    match copy {
        Some((overlay, copy)) => overlay.mark(files, &copy)?,
        None => staged.index(&row.source)?,
    }
    Ok(None)
}

/// One row's `s<d>re<d>rep<d>` applied to `text` the way `sed` applies it: the
/// first match on each line, with sed's basic-regex escapes and its `&`
/// (CLOUD-2255).
///
/// IN-PROCESS, NO `sed`. The rows' grammar was sed's because `sed` ran them,
/// spawned once per row; the subset every committed row uses is one
/// substitution with no flags and no address, which the `regex` crate states
/// exactly. Anything outside it (an address, a second command, a flag, a
/// backreference in the pattern) is `None`, refused as unappliable rather than
/// approximated.
#[must_use]
pub fn substitute(text: &str, script: &str) -> Option<String> {
    let mut chars = script.chars();
    if chars.next()? != 's' {
        return None;
    }
    let delimiter = chars.next()?;
    let rest: String = chars.collect();
    let fields = split_unescaped(&rest, delimiter);
    let [pattern, replacement, flags] = fields.as_slice() else {
        return None;
    };
    if !flags.is_empty() {
        return None;
    }
    let pattern = regex::Regex::new(&basic_to_rust(pattern, delimiter)?).ok()?;
    let replacement = sed_replacement(replacement);
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (body, end) = line
            .strip_suffix('\n')
            .map_or((line, ""), |body| (body, "\n"));
        out.push_str(&pattern.replacen(body, 1, replacement.as_str()));
        out.push_str(end);
    }
    Some(out)
}

/// `text` split on each `delimiter` not preceded by a backslash, the escapes
/// kept for the field's own reader.
fn split_unescaped(text: &str, delimiter: char) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut escaped = false;
    for c in text.chars() {
        if !escaped && c == delimiter {
            fields.push(String::new());
            continue;
        }
        escaped = !escaped && c == '\\';
        if let Some(field) = fields.last_mut() {
            field.push(c);
        }
    }
    fields
}

/// A sed basic regular expression as the `regex` crate spells it: `\(` `\)`
/// `\{` `\}` `\|` `\+` `\?` are the operators and their bare forms literal, the
/// reverse of the crate's; an escaped delimiter is the literal delimiter.
fn basic_to_rust(pattern: &str, delimiter: char) -> Option<String> {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    // `^` anchors only first (or first in a group) and `$` only last: anywhere
    // else a basic regex reads them as themselves (`version=$(awk`, `"\[^"`).
    let mut at_start = true;
    // A BRACKET EXPRESSION IS ITS OWN GRAMMAR: a leading `^` negates it and a
    // leading `]` is a member, so `"[^"]*"` is "a quoted run" in sed and must
    // not become `[\^"]` (the `rust-base-undeclared` row, inert on #1276).
    let mut in_bracket = false;
    while let Some(c) = chars.next() {
        let starting = std::mem::replace(&mut at_start, false);
        if in_bracket {
            match c {
                ']' => {
                    in_bracket = false;
                    out.push(']');
                }
                '[' if chars.peek() == Some(&':') => {
                    out.push('[');
                    for d in chars.by_ref() {
                        out.push(d);
                        if d == ']' {
                            break;
                        }
                    }
                }
                '\\' => match chars.next()? {
                    'n' => out.push_str("\\n"),
                    't' => out.push_str("\\t"),
                    other => out.push_str(&regex::escape(&other.to_string())),
                },
                // A range's dash stays live; every other class operator the
                // regex crate has (`&&`, `~~`, a nested `[`) is a literal here.
                '-' => out.push('-'),
                other => out.push_str(&regex::escape(&other.to_string())),
            }
            continue;
        }
        match c {
            '[' => {
                in_bracket = true;
                out.push('[');
                if chars.peek() == Some(&'^') {
                    chars.next();
                    out.push('^');
                }
                if chars.peek() == Some(&']') {
                    chars.next();
                    out.push_str("\\]");
                }
            }
            '^' if !starting => out.push_str("\\^"),
            '$' if chars.peek().is_some() => out.push_str("\\$"),
            '\\' => match chars.next()? {
                '(' => {
                    out.push('(');
                    at_start = true;
                }
                op @ (')' | '{' | '}' | '|' | '+' | '?') => out.push(op),
                'n' => out.push_str("\\n"),
                't' => out.push_str("\\t"),
                'x' => out.push_str("\\x"),
                digit if digit.is_ascii_digit() => return None,
                other if other == delimiter => out.push_str(&regex::escape(&other.to_string())),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            },
            '(' | ')' | '{' | '}' | '|' | '+' | '?' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    Some(out)
}

/// A sed replacement as `regex` spells one: `&` is the whole match and `\&` a
/// literal ampersand, `\1`…`\9` a group, `$` literal. Any other escaped
/// character, the delimiter included, is that character, so the delimiter is
/// not an input here.
fn sed_replacement(replacement: &str) -> String {
    let mut out = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        match c {
            '&' => out.push_str("${0}"),
            '$' => out.push_str("$$"),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('x') => {
                    let hex: String = chars.by_ref().take(2).collect();
                    match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        Some('$') => out.push_str("$$"),
                        Some(byte) => out.push(byte),
                        None => {
                            out.push('x');
                            out.push_str(&hex);
                        }
                    }
                }
                Some(digit) if digit.is_ascii_digit() => {
                    out.push_str("${");
                    out.push(digit);
                    out.push('}');
                }
                Some('$') => out.push_str("$$"),
                // An escaped delimiter, `&` or `\` is itself, as is any other.
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
    out
}

/// Whether the mutation changed anything, and whether it changed anything but a
/// declaration line.
///
/// **A row's pattern is a string that must also appear ON the declaration line**
/// — so a pattern spelled literally matches its own row, the file changes, the
/// gate's behaviour is untouched, and the mutation SURVIVES every run while
/// reading as enforced coverage. Measured: `board-write-record`'s
/// `overlap-frozen-at-write-time` had done exactly that for its whole life.
fn diff_shape(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    staged: &Staged,
    overlay: Option<&Overlay>,
    source: &str,
) -> (bool, usize) {
    let before = files.source_text_at(root.join(source)).unwrap_or_default();
    let mutated = overlay
        .and_then(|overlay| overlay.path_of(source))
        .unwrap_or_else(|| staged.dir().join(source));
    let after = files.source_text_at(mutated).unwrap_or_default();
    if before == after {
        return (false, 0);
    }
    (true, code_lines_changed(&before, &after))
}

/// The lines a mutation changed that are not a declaration line.
///
/// **Every opener in [`OPENERS`], not `#` alone.** The guard once skipped only
/// `#MUTANT…` lines, so a Rust row (`//MUTANT …`) whose unanchored pattern
/// matched nothing but its own declaration counted that rewrite as a code change
/// — exactly the self-match this guard exists to refuse, in the half of the
/// tree it did not look at.
///
/// **COUNTED AS A MULTISET, NOT A SET.** A line is changed by the number of
/// copies it gained or lost, never by whether its text appears somewhere in the
/// other version. Judged by membership, a mutation whose old and new lines both
/// recur elsewhere in the file counted zero code lines and was refused as a
/// self-match: `toolchain-probe-blind` swaps one `return Toolchain::…;` for
/// another and `missing-receipt-route-dropped` blanks a list entry, and every
/// one of those lines occurs elsewhere in its file (CLOUD-2067).
fn code_lines_changed(before: &str, after: &str) -> usize {
    let mut net: BTreeMap<&str, isize> = BTreeMap::new();
    for line in before.lines() {
        *net.entry(line).or_default() += 1;
    }
    for line in after.lines() {
        *net.entry(line).or_default() -= 1;
    }
    net.into_iter()
        .filter(|(line, _)| strip_marker(line.trim_start(), "MUTANT").is_none())
        .map(|(_, copies)| copies.unsigned_abs())
        .sum()
}

/// The refusal a row earns from its mutation's shape alone, read in memory
/// before anything is staged or run (#1276): a script that will not apply, a
/// mutation that changes nothing, or one that changes only declaration lines.
/// Each proves nothing whatever the suite says, so a clean run spent first
/// bought nothing — and where the case filter was also wrong, it named that
/// lesser defect instead. `None` where the mutation changes code, and the row
/// goes on to be judged. The staged [`apply`] and [`diff_shape`] stay the
/// verdict's word for the bytes the suite actually runs against.
fn unproving(files: &dyn crate::fsio::files::Files, root: &Path, row: &Row) -> Option<Verdict> {
    let Ok(before) = files.source_text_at(root.join(&row.source)) else {
        return Some(Verdict::UnappliableMutation);
    };
    let Some(after) = substitute(&before, &row.script) else {
        return Some(Verdict::UnappliableMutation);
    };
    if before == after {
        return Some(Verdict::InertMutation);
    }
    (code_lines_changed(&before, &after) == 0).then_some(Verdict::SelfMutatingRow)
}

/// Whether [`run_row_suite`] builds before it runs: only a cargo suite, and only
/// where the recorded binaries are not reused or a rebuild left them dirty.
/// Apart so a case can reach it: what a build spent on another runner's suite
/// changes is time and the uplifted binaries, never a verdict a case can read.
const fn owes_build(cargo: bool, reused: bool, dirty: bool) -> bool {
    cargo && (!reused || dirty)
}

/// Whether a row is judged by its module's own test tier rather than its
/// declared suite: [`judge_by_module`]'s conditions short of running it, a
/// `.rego` row naming its own `test_` rule ([`declares_own_case`]) in a module
/// the committed config registers as a policy row. Such a row never runs its
/// suite, so its key and its touch set leave the suite out (#1276). A config
/// that does not resolve registers nothing, and the suite stays in both.
fn judged_by_module(cache: &crate::run_cache::ParseCache, root: &Path, row: &Row) -> bool {
    declares_own_case(cache.files(), root, row)
        && registered_modules(cache, root).contains(&row.source)
}

/// A case index's key: the absolute root, the directory and the extension.
type CaseKey = (PathBuf, String, &'static str);

/// A directory's case index: each file by path, with the case names it defines.
type CaseIndex = Vec<(String, Vec<String>)>;

/// What one run's mutation sweep reads once per root and asks for every row
/// (CLOUD-2904 AU30): the registered policy modules, the engine source digest
/// and each directory's case index. Carried by the run's parse cache
/// ([`crate::run_cache::ParseCache::memo`]), never a process slot: kept for
/// the process, a second run over the same root after the tree changed keyed
/// its rows by the first run's tree.
#[derive(Debug, Default)]
pub struct SweepMemo {
    /// [`registered_modules`]' answers, by absolute root.
    modules: std::sync::Mutex<BTreeMap<PathBuf, std::collections::BTreeSet<String>>>,
    /// [`engine_source`]'s digests, by absolute root.
    sources: std::sync::Mutex<BTreeMap<PathBuf, String>>,
    /// [`case_index`]'s answers, by [`CaseKey`].
    cases: std::sync::Mutex<BTreeMap<CaseKey, CaseIndex>>,
}

impl SweepMemo {
    /// A memo that has read nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            modules: std::sync::Mutex::new(BTreeMap::new()),
            sources: std::sync::Mutex::new(BTreeMap::new()),
            cases: std::sync::Mutex::new(BTreeMap::new()),
        }
    }
}

/// The modules the committed config registers as policy rows, read once per
/// run per root: every row of a sweep asks.
fn registered_modules(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
) -> std::collections::BTreeSet<String> {
    let index = &cache.memo::<crate::mutate::SweepMemo>().modules;
    // KEYED BY THE ABSOLUTE ROOT: a sweep passes `.`, and two in one process
    // from two directories shared one entry (#1276).
    let key = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    if let Some(found) = index.lock().ok().and_then(|held| held.get(&key).cloned()) {
        return found;
    }
    let modules: std::collections::BTreeSet<String> =
        crate::resolve::resolve(cache, root, &crate::resolve::Overrides::default()).map_or_default(
            |config| {
                config
                    .rules
                    .iter()
                    .filter(|rule| rule.kind == crate::config_model::RuleKind::Policy)
                    .filter_map(|rule| rule.module.clone())
                    .collect()
            },
        );
    if let Ok(mut held) = index.lock() {
        held.insert(key, modules.clone());
    }
    modules
}

/// Judge one row.
fn judge_row(
    run_suite: &crate::mutate::schema::RunSuite,
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    staged: &mut Staged,
    gate: &Gate,
    row: &Row,
    prebuilt: Option<&Prebuilt>,
) -> Result<Verdict> {
    if let Some(why) = row.want.strip_prefix("\u{0}malformed:") {
        return Ok(Verdict::MalformedRow {
            why: why.to_owned(),
        });
    }
    if let Some(refused) = unproving(cache.files(), root, row) {
        return Ok(refused);
    }
    // The previous row's subject first — it may be a DIFFERENT gate's file, and
    // this row's suite may compose over it.
    staged.restore(root)?;
    staged.stage_subject(root, &row.source)?;
    // The previous row's mutated copy goes with its subject: a clean run must
    // read the embedded module.
    if let Some(overlay) = Overlay::declared(cache, root) {
        let _ = cache.files().remove_dir_all(&overlay.dir);
    }
    // The overlay this row is mutated in, or none where a test target embeds
    // its source past the overlay ([`row_overlay`]).
    let overlay = row_overlay(cache, root, row, prebuilt);
    if declares_own_case(cache.files(), root, row)
        && let Some(verdict) = judge_by_module(cache, root, staged, row)?
    {
        return Ok(verdict);
    }
    // The suite declared above the row in its OWN source, never merely the
    // gate's first: a preset gate is several modules, and a module may name
    // several suites (CLOUD-2193). A declaration no runner recognizes is named.
    let Some(suite) = gate.suite_for(row) else {
        return Ok(Verdict::NoSuite {
            suite: row
                .suite
                .clone()
                .unwrap_or_else(|| String::from(UNDECLARED)),
        });
    };

    // THE CASE MUST BE GREEN BEFORE IT IS MUTATED. "Red under mutation" is only
    // evidence if the row was green without it: a case that CANNOT pass — an
    // assertion that never holds, a fixture that never builds — is red either
    // way, and every mutation aimed at it reads as caught. Costs one extra
    // filtered run per row, which is what an anti-vacuity term is worth.
    //
    // ONCE PER CASE AND UNMUTATED TREE (CLOUD-2253): the restore above and the
    // emptied overlay leave every row's control the same run, so a case many
    // rows name is not re-run per row. Only a run that reported is kept; a
    // could-not-look is the next row's to retry, as it was.
    let control = control_key(cache.files(), root, staged, suite, row);
    let clean = if let Some(held) = staged.controls.get(&control) {
        *held
    } else {
        let ran = run_row_suite(run_suite, cache, staged, root, suite, row, prebuilt);
        if kept(&ran) {
            staged.controls.insert(control, ran);
        }
        ran
    };
    // AND HOW FAR THE RUN GOT IS READ BEFORE EITHER (CLOUD-1860, CLOUD-2160),
    // for the same reason one rung up: a killed or errored run selects no case
    // and exits non-zero, so it satisfies both tests below while meaning
    // neither. Reported as `names-no-case` it sent the reader to repair a
    // declaration that was already correct, and that is how the whole Rust half
    // of this mechanism read as coverage.
    if let Some(unlooked) = unreported(cache, &clean, suite, row) {
        return Ok(unlooked);
    }
    // "Named no case" is read BEFORE the status, because a filter matching
    // nothing is itself a non-zero exit on both runners — and reporting that as
    // "already red" would name the wrong defect to whoever has to fix it.
    if clean.selected == 0 {
        return Ok(Verdict::NamesNoCase {
            want: row.want.clone(),
        });
    }
    if !clean.ok {
        return Ok(Verdict::CaseAlreadyRed {
            want: row.want.clone(),
        });
    }
    // The other side of `names-no-case`: a filter matching EVERY case is the
    // same vacuity, because the row stops naming a case and redness under
    // mutation can then come from anywhere in the suite.
    //
    // A CARGO ROW NAMES EXACTLY ONE CASE. Its filter is an exact name in the
    // suite's binary ([`invocation`]), so a second selected case is another
    // module's case of the same name, and redness could come from it.
    let total = total_cases(cache.files(), root, suite);
    let wide = match suite {
        Suite::Cargo { .. } => clean.selected > 1,
        _ => total > 1 && clean.selected >= total,
    };
    if wide {
        return Ok(Verdict::FilterNamesEveryCase {
            want: row.want.clone(),
        });
    }

    if let Some(refused) = apply(cache.files(), staged, overlay.as_ref(), row)? {
        return Ok(refused);
    }
    let (changed, code_lines) =
        diff_shape(cache.files(), root, staged, overlay.as_ref(), &row.source);
    if !changed {
        return Ok(Verdict::InertMutation);
    }
    if code_lines == 0 {
        return Ok(Verdict::SelfMutatingRow);
    }

    let mutated = run_row_suite(run_suite, cache, staged, root, suite, row, prebuilt);
    // THE SAME GUARD, AND HERE IT IS THE DANGEROUS DIRECTION. The clean run's
    // timeout costs a could-not-look reported under the wrong name; this one
    // would be read as evidence. A killed run exits non-zero, so without this
    // test `mutated.ok` is false and the row reports `Caught` — the sweep
    // asserting a mutation was caught by a suite that never ran a case. A
    // mutation that breaks the parse is the same forged pass (CLOUD-2160): only
    // the named case's own failure kills a mutant. Fail-closed is not enough
    // when the failure mode is a forged pass.
    if let Some(unlooked) = unreported(cache, &mutated, suite, row) {
        return Ok(unlooked);
    }
    if mutated.selected == 0 {
        return Ok(Verdict::NamesNoCase {
            want: row.want.clone(),
        });
    }
    // WHICH SOURCE THE RUN JUDGED, read before EITHER verdict (CLOUD-2839). A
    // suite that never read the overlay's copy ran the unmutated module: green
    // is no survivor, and red (its reader refusing an unreadable copy) is no
    // catch. Only a receipt beside the copy says the mutation was judged.
    if let Some(copy) = overlay.as_ref().and_then(|o| o.path_of(&row.source))
        && !Overlay::read(cache.files(), &copy)
    {
        return Ok(Verdict::OverlayUnread {
            want: row.want.clone(),
        });
    }
    if mutated.ok {
        return Ok(Verdict::Survived {
            want: row.want.clone(),
        });
    }
    Ok(Verdict::Caught)
}

/// Whether a control run is kept for the next row naming its case: only one
/// that reported cases. A could-not-look is the next row's to retry.
fn kept(run: &Selection) -> bool {
    run.reach == Reach::Reported
}

/// The key of a row's unmutated control run (CLOUD-2253): its suite and case,
/// over the tree it runs against. That tree is the staged one with every
/// subject restored, so it is [`Staged::tree`] and the subject's bytes as
/// restored from `root`, which a change under the sweep is keyed by too.
fn control_key(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    staged: &Staged,
    suite: &Suite,
    row: &Row,
) -> String {
    // THE SUBJECT'S DIGEST STREAMED (CLOUD-3134): an unreadable source digests
    // as the empty file, as the whole read's default did.
    let mut subject = blake3::Hasher::new();
    if let Ok(source) = files.open_at(root.join(&row.source)) {
        drop(crate::stream::pump(source, &mut [&mut subject]));
    }
    let subject = subject.finalize();
    let mut key = blake3::Hasher::new();
    for field in [
        staged.tree.as_bytes(),
        format!("{suite:?}").as_bytes(),
        row.want.as_bytes(),
        row.source.as_bytes(),
        subject.as_bytes(),
    ] {
        key.update(field);
        key.update(&[0]);
    }
    key.finalize().to_hex().to_string()
}

/// Whether a `.rego` row's case is a `test_` rule the mutated module itself
/// declares (CLOUD-2255): an exact name in the module's own text, never a guess
/// at which suite a name belongs to.
fn declares_own_case(files: &dyn crate::fsio::files::Files, root: &Path, row: &Row) -> bool {
    has_extension(&row.source, "rego")
        && lines_of(files, root, &row.source).is_some_and(|lines| {
            let rule = format!("test_{} ", row.want);
            lines.iter().any(|line| line.starts_with(&rule))
        })
}

/// A row judged by its module's own test tier, in process ([`crate::policy::case`]),
/// with the same three-step discipline as a suite: green before the mutation,
/// a change that touches code, red after it. A fault is could-not-look, never a
/// catch: a mutation that breaks the module's parse is not one its case caught.
///
/// `None` when the module is no registered row's (a preset's module is loaded
/// another way), so the row falls to its declared suite rather than reading as
/// naming no case.
fn judge_by_module(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    staged: &mut Staged,
    row: &Row,
) -> Result<Option<Verdict>> {
    let want = row.want.clone();
    match crate::policy::case(cache, staged.dir(), root, &row.source, &row.want) {
        Ok(Some(true)) => {}
        Ok(Some(false)) => return Ok(Some(Verdict::CaseAlreadyRed { want })),
        Ok(None) => return Ok(None),
        Err(error) => {
            return Ok(Some(Verdict::SuiteDidNotRun {
                want,
                cause: first_line(&error),
            }));
        }
    }
    // IN PLACE: this tier reads the staged file itself and builds nothing.
    if let Some(refused) = apply(cache.files(), staged, None, row)? {
        return Ok(Some(refused));
    }
    let (changed, code_lines) = diff_shape(cache.files(), root, staged, None, &row.source);
    if !changed {
        return Ok(Some(Verdict::InertMutation));
    }
    if code_lines == 0 {
        return Ok(Some(Verdict::SelfMutatingRow));
    }
    Ok(Some(
        match crate::policy::case(cache, staged.dir(), root, &row.source, &row.want) {
            Ok(Some(false)) => Verdict::Caught,
            Ok(Some(true)) => Verdict::Survived { want },
            Ok(None) => Verdict::NamesNoCase { want },
            Err(error) => Verdict::SuiteDidNotRun {
                want,
                cause: first_line(&error),
            },
        },
    ))
}

/// An error's whole chain, cut at its first newline: a verdict line's cause.
fn first_line(error: &anyhow::Error) -> String {
    format!("{error:#}")
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The could-not-look a run's reach names, or `None` where it reported cases.
fn unreported(
    cache: &crate::run_cache::ParseCache,
    run: &Selection,
    suite: &Suite,
    row: &Row,
) -> Option<Verdict> {
    let want = row.want.clone();
    match run.reach {
        Reach::TimedOut => Some(Verdict::SuiteTimedOut {
            seconds: suite_bound(cache, suite).as_secs(),
        }),
        Reach::Errored => Some(Verdict::CaseErrored { want }),
        Reach::Silent => Some(Verdict::SuiteDidNotRun {
            want,
            cause: "the runner printed no summary".to_owned(),
        }),
        Reach::Unspawned => Some(Verdict::SuiteDidNotRun {
            want: row.want.clone(),
            cause: "the runner did not start".to_owned(),
        }),
        Reach::Reported => None,
    }
}

/// Where the sweep records each row it saw caught, under its work directory.
///
/// CARGO-MUTANTS' `--iterate`, FOR THE DECLARED RUNNER (CLOUD-2253). Measured on
/// #1132: 173 changed rows at ~47s each, past the two-hour limit every time, and
/// a killed sweep kept nothing, so every lap paid the whole set again. A row
/// recorded caught under the same key is skipped, so a killed sweep resumes and
/// an unchanged row is never re-run. Like `--iterate` it is a heuristic: the key
/// is the row, its source and its suite, so a change elsewhere in what the case
/// exercises does not invalidate it. CI starts with no record, which keeps the
/// full sweep the confirmation.
const CAUGHT_RECORD: &str = "rows.tsv";

/// Where a sweep's verdict records live: the repository's STATE directory,
/// never the build root (#1276).
///
/// **A RECORD IN `target/` IS SCRATCH.** The collector takes `target/mutate`
/// whole as an idle staged copy (`collect.rs`'s `STAGED`), so the caught rows a
/// killed lap had recorded — 292 of 351 on #1276 — survived the crash and were
/// then deleted by the next lap's collection, and the sweep judged all of them
/// again. The state directory is what the schema's own verdict journal already
/// uses. Falls back to the build root only where no state directory resolves.
fn record_dir(env: &batten_ambient::host::HostEnv, root: &Path) -> PathBuf {
    crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, root))
        .map_or_else(|_| target_dir(root), |state| state.join("mutate"))
}

/// A row's key: its script, the bytes it mutates, and its suite's CODE, the
/// non-comment remainder [`crate::git::without_comments`] reads, so a comment
/// edit to the suite keeps the row it already saw caught. The source is keyed
/// whole: its rows are comments in it.
fn row_key(cache: &crate::run_cache::ParseCache, root: &Path, gate: &Gate, row: &Row) -> String {
    use sha2::Digest as _;
    /// The hasher as a pump sink.
    struct Fed<'h>(&'h mut sha2::Sha256);
    impl std::io::Write for Fed<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // ONE HASHER FED AS EACH PART ARRIVES (CLOUD-3134): the source streams in,
    // never held whole, and the digest is the same bytes in the same order.
    let mut material = sha2::Sha256::new();
    material.update(row.script.as_bytes());
    material.update([0]);
    if let Ok(source) = cache.files().open_at(root.join(&row.source)) {
        drop(crate::stream::pump(source, &mut [&mut Fed(&mut material)]));
    }
    material.update([0]);
    // AND THE CODE THE SUITE RUNS (#1276, lap 22): a verdict, caught or
    // survived alike, is reused only while nothing it depends on can have
    // changed, and the engine a case compiles is one of those. Left out, a
    // `SURVIVED` recorded once was replayed `(recorded) 0s` after the engine
    // changed, `mutant-sweep` stayed red, and `mutant-changed` (the reach run)
    // never ran behind it. The tree's source digest until a case's own reach
    // record can narrow it; a digest that cannot be taken keys nothing reused.
    material.update(
        engine_source(
            cache.files(),
            &cache.env(),
            cache.memo::<crate::mutate::SweepMemo>(),
            root,
        )
        .as_bytes(),
    );
    material.update([0]);
    if let Some(suite) = gate
        .suite_for(row)
        .filter(|_| !judged_by_module(cache, root, row))
    {
        let path = suite.path();
        let text = cache
            .files()
            .source_text_at(root.join(path))
            .unwrap_or_default();
        material.update(crate::git::without_comments(path, &text).into_bytes());
        // AND EVERY FILE ITS CASE CAN LIVE IN (#1276): a case weakened in a
        // sibling module must not keep the catch recorded against the suite.
        for path in case_files(
            cache.files(),
            cache.memo::<crate::mutate::SweepMemo>(),
            root,
            suite,
            &row.want,
        ) {
            let text = cache
                .files()
                .source_text_at(root.join(&path))
                .unwrap_or_default();
            material.update([0]);
            material.update(path.as_bytes());
            material.update([0]);
            material.update(crate::git::without_comments(&path, &text).into_bytes());
        }
    }
    crate::digest::hex(&material.finalize())
}

/// The source digest of the code at `root` ([`crate::engine::digest`]), taken
/// once per root a run keys rows over. A tree that tracks no engine source
/// has no code a verdict could depend on, so it keys as `-`.
fn engine_source(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    memo: &SweepMemo,
    root: &Path,
) -> String {
    let taken = &memo.sources;
    // KEYED BY THE ABSOLUTE ROOT, as `registered_modules` is.
    let key = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    if let Some(held) = taken.lock().ok().and_then(|held| held.get(&key).cloned()) {
        return held;
    }
    match crate::engine::digest(files, env, root) {
        Ok(digest) => {
            if let Ok(mut held) = taken.lock() {
                held.insert(key, digest.clone());
            }
            digest
        }
        Err(_) => String::from("-"),
    }
}

/// The run a sweep's builds are made in: `cache`'s, its environment naming the
/// source the rewritten copy is made from ([`crate::build_identity::BUILD_SOURCE`])
/// where `root`'s authority pins its engine by source. Any other pin names no
/// tree, and its run is `cache`'s unchanged.
///
/// THE TREE'S OWN DIGEST, NEVER THE PIN'S: a stale pin refuses the sweep's cases
/// as it refuses the checkout's.
///
/// # Errors
///
/// The tree's engine inputs cannot be read ([`crate::engine::digest`]).
pub fn naming_its_source(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
) -> Result<crate::run_cache::ParseCache> {
    use crate::engine::PinExt as _;
    let pinned_by_source = crate::engine::pin_text(root, &crate::resolve::Overrides::default())
        .and_then(|text| crate::engine::declared(&text))
        .is_some_and(|pin| matches!(pin.kind(), crate::engine::PinKind::Source(_)));
    if !pinned_by_source {
        return Ok(cache.clone());
    }
    let env = cache.env().into_owned();
    let digest = crate::engine::digest(cache.files(), &env, root)?;
    Ok(cache
        .clone()
        .with_host_env(env.set(crate::build_identity::BUILD_SOURCE, digest)))
}

/// The files other than `suite`'s own that define a case `want` selects
/// (#1276), sorted.
///
/// A suite's runner selects a case wherever it compiled or loaded, not in the
/// declared file alone: `cargo test -- <want>` matches every function whose
/// name carries `want` across the targets under the suite's directory, and
/// `conftest verify -p <dir>` loads every module there. So a case moved into a
/// sibling (`tests/<dir>/main.rs` declaring a module of cases) is still the
/// row's evidence, and reading the declared path alone let a change weakening
/// it touch no gate and keep its recorded catch. The other runners name their
/// case in the declared file itself, and answer none.
///
/// A function NAMED like the case is enough, so a name the filter does not in
/// fact select (another module's path prefix) widens; it never narrows.
fn case_files(
    files: &dyn crate::fsio::files::Files,
    memo: &SweepMemo,
    root: &Path,
    suite: &Suite,
    want: &str,
) -> Vec<String> {
    // libtest's filter is a substring of the case's path; a `test_` rule is
    // named exactly.
    let (extension, wanted, exact) = match suite {
        Suite::Cargo { .. } => (
            "rs",
            want.rsplit("::").next().unwrap_or(want).to_owned(),
            false,
        ),
        Suite::Conftest { .. } => ("rego", format!("test_{want}"), true),
        Suite::Policy { .. } => ("rego", want.to_owned(), true),
        Suite::Tofu { .. } | Suite::Kyverno { .. } | Suite::Pytest { .. } => return Vec::new(),
    };
    if wanted.is_empty() {
        return Vec::new();
    }
    let selects = |name: &String| {
        if exact {
            *name == wanted
        } else {
            name.contains(&wanted)
        }
    };
    let own = suite.path();
    let dir = own.rsplit_once('/').map_or("", |(dir, _)| dir);
    case_index(files, memo, root, dir, extension)
        .iter()
        .filter(|(path, names)| path != own && names.iter().any(selects))
        .map(|(path, _)| path.clone())
        .collect()
}

/// The case names each `extension` file under `dir` defines, by path, read once
/// per run: a sweep keys every row and a narrowing walks every gate, and
/// both ask the same directory each time.
fn case_index(
    files: &dyn crate::fsio::files::Files,
    memo: &SweepMemo,
    root: &Path,
    dir: &str,
    extension: &'static str,
) -> Vec<(String, Vec<String>)> {
    // KEYED BY THE ABSOLUTE ROOT, as `registered_modules` is.
    let key = (
        std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()),
        dir.to_owned(),
        extension,
    );
    let index = &memo.cases;
    if let Some(found) = index.lock().ok().and_then(|held| held.get(&key).cloned()) {
        return found;
    }
    let mut found = Vec::new();
    // A suite at the root walks the root's own files alone: recursing there
    // would read the build directory and every other tree in the checkout.
    collect_files(files, root, dir, extension, !dir.is_empty(), &mut found);
    found.sort();
    let built: Vec<(String, Vec<String>)> = found
        .into_iter()
        .filter_map(|path| {
            let text = files.source_text_at(root.join(&path)).ok()?;
            Some((path, case_names(&text, extension)))
        })
        .collect();
    if let Ok(mut held) = index.lock() {
        held.insert(key, built.clone());
    }
    built
}

/// Every `extension` file under `dir`, repo-relative, recursing where `deep`.
/// A hidden directory and a `target` directory are never entered.
fn collect_files(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    dir: &str,
    extension: &str,
    deep: bool,
    into: &mut Vec<String>,
) {
    let Ok(names) = files.list(&root.join(dir)) else {
        return;
    };
    for name in names {
        let path = if dir.is_empty() {
            name.clone()
        } else {
            format!("{dir}/{name}")
        };
        // The entry's OWN kind, a link never followed into another tree.
        let Ok(meta) = files.symlink_meta(&root.join(&path)) else {
            continue;
        };
        if meta.kind == crate::fsio::files::Kind::Dir {
            if deep && !name.starts_with('.') && name != "target" {
                collect_files(files, root, &path, extension, deep, into);
            }
        } else if has_extension(&path, extension) {
            into.push(path);
        }
    }
}

/// The case names a file defines: a Rust `fn`'s name, or a Rego `test_` rule's.
fn case_names(text: &str, extension: &str) -> Vec<String> {
    let ident = |rest: &str| -> String {
        rest.chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    };
    text.lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let name = if extension == "rego" {
                line.starts_with("test_").then(|| ident(line))
            } else {
                line.split_once("fn ").map(|(_, rest)| ident(rest))
            }?;
            (!name.is_empty()).then_some(name)
        })
        .collect()
}

/// The keys recorded caught; an unreadable record is an empty one. A line is a
/// bare key (a change's pass, or a row recorded before #1276) or a row's
/// `key<TAB>verdict` ([`record_row`]); only `caught` answers here.
fn recorded_caught(
    stores: &dyn batten_facts::unit_store::Stores,
    record: &Path,
) -> std::collections::HashSet<String> {
    recorded_rows(stores, record)
        .into_iter()
        .filter(|(_, verdict)| *verdict == Verdict::Caught)
        .map(|(key, _)| key)
        .collect()
}

/// Every row verdict recorded, the latest per key: `caught`, or `survived`
/// with the case it wanted. A bare key is a caught one.
fn recorded_rows(
    stores: &dyn batten_facts::unit_store::Stores,
    record: &Path,
) -> std::collections::HashMap<String, Verdict> {
    let text: String = row_store(stores, record, false)
        .and_then(|units| units.scan(batten_facts::unit_store::MUTATE_ROW).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|row| String::from_utf8_lossy(&row.value).into_owned())
        .collect();
    parsed_rows(&text)
}

/// The unit store the row record `record` names lives in (CLOUD-2979): the
/// `mutate_row` table of the store in its directory, one row per row key, so
/// a later verdict for a key replaces the earlier as its later line did. A
/// read never makes one.
fn row_store(
    stores: &dyn batten_facts::unit_store::Stores,
    record: &Path,
    create: bool,
) -> Option<std::sync::Arc<batten_facts::unit_store::Units>> {
    let store = record.parent()?.join(batten_facts::unit_store::REACH_FILE);
    if !create && !stores.is_file(&store) {
        return None;
    }
    stores.open(&store).ok()
}

/// The row verdicts a record's text holds, one `<key>\t<verdict>` line each.
fn parsed_rows(text: &str) -> std::collections::HashMap<String, Verdict> {
    text.lines()
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let key = columns.next().filter(|key| !key.is_empty())?;
            let verdict = match (columns.next(), columns.next()) {
                (None | Some("caught"), _) => Verdict::Caught,
                (Some("survived"), Some(want)) => Verdict::Survived {
                    want: want.to_owned(),
                },
                _ => return None,
            };
            Some((key.to_owned(), verdict))
        })
        .collect()
}

/// The row verdicts a sweep reads: the state directory's record, over the one a
/// sweep wrote into `work` before #1276 moved it, so a record left there is
/// read once more rather than judged again. A key in both answers as the state
/// directory has it.
fn rows_recorded_for(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    record: &Path,
    work: &Path,
) -> std::collections::HashMap<String, Verdict> {
    let mut rows = parsed_rows(
        &files
            .source_text_at(work.join(CAUGHT_RECORD))
            .unwrap_or_default(),
    );
    rows.extend(recorded_rows(stores, record));
    rows
}

/// The finding a recorded verdict stands for, or none for a caught row.
fn recorded_finding(name: &str, gate: &Gate, row: &Row, verdict: &Verdict) -> Option<Finding> {
    verdict.is_finding().then(|| Finding {
        gate: name.to_owned(),
        slug: Some(row.slug.clone()),
        verdict: verdict.clone(),
        owner: gate.owner.clone(),
    })
}

/// Append one caught key, whole-line so a torn tail never fuses two keys. Best
/// effort: a key not recorded is a row run again.
fn record_caught(stores: &dyn batten_facts::unit_store::Stores, record: &Path, key: &str) {
    record_row(stores, record, key, &Verdict::Caught);
}

/// Append a row's verdict under its key, when it is one the key decides:
/// `caught` or `survived`. A could-not-look verdict (a timeout, a suite that
/// did not run) says nothing about the row and is judged again.
fn record_row(
    stores: &dyn batten_facts::unit_store::Stores,
    record: &Path,
    key: &str,
    verdict: &Verdict,
) {
    let line = match verdict {
        Verdict::Caught => format!("{key}\tcaught\n"),
        Verdict::Survived { want } if !want.contains(['\t', '\n']) => {
            format!("{key}\tsurvived\t{want}\n")
        }
        _ => return,
    };
    if let Some(units) = row_store(stores, record, true) {
        let _ = units.put(
            batten_facts::unit_store::MUTATE_ROW,
            key.as_bytes(),
            line.as_bytes(),
            "-",
        );
    }
}

/// Where a sweep records a change it saw pass whole: `target/mutate-passed.tsv`,
/// BESIDE [`work_dir`] AND NOT IN IT, because the work directory is the staged
/// repository itself, and a file there sits in the tree every suite runs in.
///
/// A WHOLE-CHANGE ANSWER, FOR `mutant:changed`'s LAPS (CLOUD-2588). Measured on
/// #1209: every `land` lap re-ran the diff's mutants, about 33 minutes, when
/// only a rebase had moved. A change recorded passing under the same key is
/// answered without running either half. It is [`CAUGHT_RECORD`]'s heuristic
/// widened to the change, and it is NOT cargo-mutants' `--iterate`, which
/// skips by mutant name and was refused on CLOUD-1746: the key here is the
/// change's content, so a mutant whose code moved is a key that moved.
///
/// WHAT IT DOES NOT SEE, AND WHY THAT IS SAFE. Outside the key: code beyond the
/// patch that a source's own test target compiles (a changed `lib.rs` is judged
/// by every unit test in the crate), inherited `NEXTEST_*` settings, the
/// cargo-mutants pin and the engine binary, and a non-UTF-8 path's base side.
/// Each can move a verdict under an unchanged key, as with [`row_key`]. So the
/// record never answers under `$CI` ([`ChangePass::of`]): the required
/// `mutants (k)` shards judge every pull-request head whole, and a local
/// answer only spares a lap's re-run. CLOUD-2591 owns keying those inputs.
const PASSED_RECORD: &str = "mutate-passed.tsv";

/// The directory a sweep stages its copy in, runs its tools under and keeps
/// [`CAUGHT_RECORD`] in.
#[must_use]
pub fn work_dir(root: &Path) -> PathBuf {
    target_dir(root).join("mutate")
}

/// The build root every sweep path sits under: [`work_dir`], and beside it the
/// state that must stay outside the staged tree ([`PASSED_RECORD`]).
fn target_dir(root: &Path) -> PathBuf {
    root.join("target")
}

/// The environment a sweep's scope is read from, beside the tree: which runner
/// judges, which sources it owns, and which shard of them this run is.
const PASS_ENV: [&str; 3] = [RUNNER, RUNNERS, SHARD];

/// One change a sweep is about to judge, keyed so a whole passing result is
/// recorded once and answered after (CLOUD-2588).
#[derive(Debug)]
pub struct ChangePass {
    inputs: ChangeInputs,
    key: String,
}

/// What a [`ChangePass`] key is computed over, kept so the key can be taken
/// again once the sweep ends.
#[derive(Debug)]
struct ChangeInputs {
    /// The run's environment, which places the pass record.
    env: batten_ambient::host::HostEnv,
    root: PathBuf,
    base: String,
    /// The changed paths, sorted and unique, as the change's set holds them.
    paths: Vec<String>,
    names: Vec<String>,
    command: Vec<String>,
}

impl ChangePass {
    /// The pass of `change`, the base and paths a sweep narrowed against, and
    /// of `names`, the gates it narrowed to; `None` where there is no change in
    /// hand, its patch cannot be written, or [`crate::step::bypassed`] holds (a
    /// non-empty `$CI`, or the step cache's own bypass), and the sweep then
    /// runs as it always did.
    ///
    /// NOT UNDER CI, AND IT IS THE STRUCTURAL HALF OF [`PASSED_RECORD`]'s
    /// SAFETY: a runner that keeps its workspace between runs (self-hosted, or a
    /// cached `target/`) would otherwise answer a confirmation from a record.
    #[must_use]
    pub fn of(
        cache: &crate::run_cache::ParseCache,
        root: &Path,
        change: Option<&(String, std::collections::BTreeSet<String>)>,
        names: &[String],
        command: &[String],
    ) -> Option<Self> {
        if crate::step::bypassed(cache) {
            return None;
        }
        let (base, changed) = change?;
        let inputs = ChangeInputs {
            env: cache.env().into_owned(),
            root: root.to_path_buf(),
            base: base.clone(),
            paths: changed.iter().cloned().collect(),
            names: names.to_vec(),
            command: command.to_vec(),
        };
        let key = inputs.key(cache)?;
        Some(Self { inputs, key })
    }

    /// Whether this change already passed whole under the same key.
    #[must_use]
    pub fn passed(&self, stores: &dyn batten_facts::unit_store::Stores) -> bool {
        recorded_caught(stores, &self.inputs.record_path()).contains(&self.key)
    }

    /// Record this change as passing whole, ONLY WHERE THE TREE STILL KEYS AS
    /// IT DID WHEN THE SWEEP BEGAN: an edit made while it ran (a backgrounded
    /// lap is half an hour) was never judged, so its key is not this one. Best
    /// effort, as [`record_caught`] is: a key not recorded is a change run again.
    pub fn record(&self, cache: &crate::run_cache::ParseCache) {
        if self.inputs.key(cache).as_deref() != Some(self.key.as_str()) {
            return;
        }
        record_caught(cache.stores(), &self.inputs.record_path(), &self.key);
    }
}

impl ChangeInputs {
    /// Where the pass record lives: [`PASSED_RECORD`] in [`record_dir`], the
    /// state directory, so a target cleanup does not take it (#1276).
    fn record_path(&self) -> PathBuf {
        record_dir(&self.env, &self.root).join(PASSED_RECORD)
    }

    /// The key of the tree as it stands now.
    ///
    /// THE KEY IS CONTENT, NEVER A COMMIT ID, so a rebase that moves nothing in
    /// the change hits. Its material, each part prefixed with its length, so two
    /// different scopes cannot serialise to the same bytes:
    ///
    /// - who judges: [`PASS_ENV`]'s values, trimmed as the verb reads them, and
    ///   `command`, the `[mutate] command` the registry carries;
    /// - the change: for each changed path, whether it is absent (a deleted
    ///   file and one emptied to nothing write the same patch, and are two
    ///   trees), then the hunks [`in_diff_patch`] writes for it WITH THEIR
    ///   `@@` LINE NUMBERS COLLAPSED, so a base that added lines above the
    ///   change, most rebases onto a busy trunk, keys alike while the context
    ///   lines still place the change; or, where no patch can be written
    ///   (non-UTF-8 working bytes), the path and a digest of those bytes;
    /// - what judges it: each narrowed gate's name and its rows' [`row_key`]s,
    ///   which carry the bytes of the sources a declared row mutates and the
    ///   code of the suites it runs against.
    ///
    /// So a base that moved a suite's code under an unchanged patch is a key
    /// that moved.
    fn key(&self, cache: &crate::run_cache::ParseCache) -> Option<String> {
        // `env` only places the record; the key reads the run it is handed.
        let Self {
            env: _,
            root,
            base,
            paths,
            names,
            command,
        } = self;
        let mut material = Vec::new();
        let mut put = |part: &[u8]| {
            material.extend_from_slice(&part.len().to_le_bytes());
            material.extend_from_slice(part);
        };
        for name in PASS_ENV {
            put(cache.env().var(name).unwrap_or_default().trim().as_bytes());
        }
        for word in command {
            put(word.as_bytes());
        }
        for path in paths {
            // EACH PATH'S OWN HUNKS, OR ITS BYTES. A non-UTF-8 working file,
            // which `in_diff_patch` would read as empty, is keyed by its bytes,
            // so one binary file neither disables the record nor goes unkeyed.
            // Any other patch that cannot be written (a base that will not
            // open) is `None`: no record, a full run. A binary base side
            // reads as empty, so its text successor keys as a whole-file add.
            let read = cache
                .files()
                .open(&root.join(path))
                .and_then(crate::fsio::stream::whole_bytes_of);
            let absent = read
                .as_ref()
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
            let bytes = read.unwrap_or_default();
            if std::str::from_utf8(&bytes).is_ok() {
                put(&[u8::from(absent)]);
                let patch = in_diff_patch(
                    cache.files(),
                    &cache.env(),
                    root,
                    base,
                    std::slice::from_ref(path),
                )
                .ok()?;
                for line in patch.lines() {
                    put(if line.starts_with("@@") { "@@" } else { line }.as_bytes());
                }
            } else {
                put(path.as_bytes());
                put(crate::digest::sha256_hex(&bytes).as_bytes());
            }
        }
        for name in names {
            put(name.as_bytes());
            if let Some(gate) = resolve(cache, root, name) {
                for row in &gate.rows {
                    put(row_key(cache, root, &gate, row).as_bytes());
                }
            }
        }
        Some(crate::digest::sha256_hex(&material))
    }
}

/// Where `batten mutate cargo` records a run it saw pass whole, beside
/// [`PASSED_RECORD`] in [`record_dir`] (CLOUD-2253).
const CARGO_PASSED_RECORD: &str = "mutate-cargo-passed.tsv";

/// The environment a `mutate cargo` run's scope and judging are read from:
/// whose sources, which shard, which phase, the whole tree or a change, and
/// the nextest profile every case runs under.
const CARGO_PASS_ENV: [&str; 5] = [RUNNERS, SHARD, schema::PHASE, WHOLE_TREE, "NEXTEST_PROFILE"];

/// One `batten mutate cargo` run, keyed so a whole passing run is recorded once
/// and answered after (CLOUD-2253, the stage audit's C7): a land lap's rerun
/// over an unchanged tree listed, synced, snapshotted and digested it again,
/// then re-ran the reach recorder over every case to find each one sealed.
///
/// THE KEY IS THE WHOLE TREE, NEVER THE PATCH ALONE: a mutant's verdict
/// depends on every case that can reach it, and a case can live anywhere in
/// the workspace, so a moved test anywhere is a key that moved. It is also the
/// running engine's bytes, so a sweep fixed in between judges again. So this
/// answers only a lap over the very tree a pass was seen on, and never under
/// `$CI` ([`crate::step::bypassed`]), [`ChangePass`]'s reason.
#[derive(Debug)]
pub struct CargoPass {
    root: PathBuf,
    diff: Option<PathBuf>,
    key: String,
    /// The run's environment and scheme the key was read under, so
    /// [`CargoPass::record`] re-keys the tree under the same run's settings.
    env: batten_ambient::host::HostEnv,
    scheme: u32,
    /// The run's filesystem, holding the tree and the patch.
    files: std::sync::Arc<dyn crate::fsio::files::Files>,
}

impl CargoPass {
    /// The pass of a run over `root` judging the change `diff` holds, or the
    /// whole workspace where it is `None`; `None` under [`crate::step::bypassed`]
    /// or where a part of the key cannot be read, and the run goes on as before.
    #[must_use]
    pub fn of(
        cache: &crate::run_cache::ParseCache,
        root: &Path,
        diff: Option<&Path>,
    ) -> Option<Self> {
        if crate::step::bypassed(cache) {
            return None;
        }
        let env = cache.env().into_owned();
        let scheme = crate::step::scheme(cache);
        let key = cargo_pass_key(cache.files(), root, diff, scheme, &|name| env.var(name))?;
        Some(Self {
            root: root.to_path_buf(),
            diff: diff.map(Path::to_path_buf),
            key,
            env,
            scheme,
            files: cache.shared_files(),
        })
    }

    /// Whether a run under the same key already passed whole.
    #[must_use]
    pub fn passed(&self, stores: &dyn batten_facts::unit_store::Stores) -> bool {
        recorded_caught(
            stores,
            &record_dir(&self.env, &self.root).join(CARGO_PASSED_RECORD),
        )
        .contains(&self.key)
    }

    /// Record this run as passing whole, ONLY WHERE THE TREE STILL KEYS AS IT
    /// DID WHEN THE RUN BEGAN: an edit made while it ran was never judged.
    pub fn record(&self, stores: &dyn batten_facts::unit_store::Stores) {
        let now = cargo_pass_key(
            &*self.files,
            &self.root,
            self.diff.as_deref(),
            self.scheme,
            &|name| self.env.var(name),
        );
        if now.as_deref() == Some(self.key.as_str()) {
            record_caught(
                stores,
                &record_dir(&self.env, &self.root).join(CARGO_PASSED_RECORD),
                &self.key,
            );
        }
    }
}

/// A [`CargoPass`] key: each part prefixed with its length, so two different
/// scopes cannot serialise to the same bytes. Its material: [`CARGO_PASS_ENV`]'s
/// values as `env` answers them, trimmed; the change's patch where there is
/// one; the [`schema::tree_digest`] of `root`, every file but its build output
/// and history; and the receipt `scheme` ([`crate::step::SCHEME`]), never the
/// judging binary (CLOUD-3033). `None` where the patch or the tree cannot be
/// read.
fn cargo_pass_key(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    diff: Option<&Path>,
    scheme: u32,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut material = Vec::new();
    let mut put = |part: &[u8]| {
        material.extend_from_slice(&part.len().to_le_bytes());
        material.extend_from_slice(part);
    };
    for name in CARGO_PASS_ENV {
        put(env(name).unwrap_or_default().trim().as_bytes());
    }
    match diff {
        Some(diff) => {
            put(b"change");
            put(&files.source_bytes(diff).ok()?);
        }
        None => put(b"workspace"),
    }
    put(schema::tree_digest(files, root).ok()?.as_bytes());
    put(&scheme.to_le_bytes());
    Some(blake3::hash(&material).to_hex().to_string())
}

/// The one suite build every Cargo row runs against, written by
/// [`build_if_owed`].
///
/// **A ROW NEVER ASKS CARGO TO BUILD.** The rows of this runner are
/// Rego, Pkl and manifests, and a mutation of one changes no Rust, so a row that
/// recompiles is paying for nothing. Leaving that to cargo's freshness check was
/// a convention, and one `rerun-if-changed` naming a missing path broke it
/// silently: every row rebuilt the library, 75s where the row took 1-6s. Each row
/// instead hands nextest the binaries this build recorded, so a rebuild cannot
/// happen whatever the fingerprint says.
///
/// **EXCEPT A SUBJECT THE BUILD EMBEDS**, which reused binaries would judge
/// unmutated. Which subjects those are is READ, from the dep-info and build
/// script output cargo wrote, never listed by hand; the preset overlay covers the
/// ones it can, and the rest rebuild, row by row, because only a rebuild sees the
/// mutation.
struct Prebuilt {
    /// nextest's `binaries-only` list, as `--binaries-metadata` reads it.
    binaries: PathBuf,
    /// `cargo metadata`'s answer, as `--cargo-metadata` reads it.
    metadata: PathBuf,
    /// Staged-tree paths the build read, and directories a build script watches.
    embedded: Vec<String>,
    /// The paths an INTEGRATION TEST target's own dep-info lists: a source a
    /// test `include_str!`s directly, past the overlay the library reads.
    test_embedded: Vec<String>,
    /// Whether a row since the last clean build rebuilt the suite. A rebuild
    /// writes the binaries at the SAME uplifted paths the record names, so after
    /// an embedded row's mutated run they hold that row's mutant, and a later row
    /// reusing them would be judged against it. Set by every rebuild, cleared by
    /// the clean rebuild [`run_row_suite`] owes before the next reuse.
    dirty: std::cell::Cell<bool>,
}

impl Prebuilt {
    /// Whether a mutation of `source` is invisible to the recorded binaries.
    fn embeds(&self, source: &str) -> bool {
        covers(&self.embedded, source)
    }

    /// Whether a test target embeds `source` itself, so a mutated copy in the
    /// overlay is invisible to it and only an in-place mutation and a rebuild
    /// reach it.
    fn tests_embed(&self, source: &str) -> bool {
        covers(&self.test_embedded, source)
    }

    /// The arguments that make a nextest run use the recorded binaries.
    fn reuse_args(&self) -> [String; 4] {
        [
            String::from("--binaries-metadata"),
            self.binaries.to_string_lossy().into_owned(),
            String::from("--cargo-metadata"),
            self.metadata.to_string_lossy().into_owned(),
        ]
    }
}

/// The nextest binary id of the target that compiles `suite`, read off the
/// recorded `cargo metadata` (`metadata`), whose source paths are `staged`'s.
///
/// A target's root file is the suite itself (`tests/toy.rs`), or a `main.rs`,
/// `lib.rs` or `mod.rs` whose directory holds it (`tests/it/mutate.rs` in the
/// `it` target, `src/x.rs` in the library): the deepest such directory wins.
/// `None` where nothing matches, and the filter then runs unscoped.
fn suite_binary(
    files: &dyn crate::fsio::files::Files,
    metadata: &Path,
    staged: &Path,
    suite: &str,
) -> Option<String> {
    // PARSED AS IT ARRIVES (CLOUD-3134): `cargo metadata` runs to megabytes.
    let doc: batten_facts::json::Value =
        batten_facts::json::from_reader(std::io::BufReader::new(files.open_at(metadata).ok()?))
            .ok()?;
    let canonical = crate::git::canonical(staged);
    let suite = Path::new(suite);
    let mut best: Option<(usize, String)> = None;
    for package in doc["packages"].as_array()? {
        let Some(name) = package["name"].as_str() else {
            continue;
        };
        for target in package["targets"].as_array().into_iter().flatten() {
            let (Some(src), Some(target_name)) =
                (target["src_path"].as_str(), target["name"].as_str())
            else {
                continue;
            };
            let src = Path::new(src);
            let Some(src) = src
                .strip_prefix(&canonical)
                .or_else(|_| src.strip_prefix(staged))
                .ok()
            else {
                continue;
            };
            let kind = |want: &str| {
                target["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some(want)))
            };
            let id = if kind("lib") || kind("proc-macro") {
                name.to_owned()
            } else if kind("test") {
                format!("{name}::{target_name}")
            } else if kind("bin") {
                format!("{name}::bin/{target_name}")
            } else {
                continue;
            };
            let depth = if src == suite {
                usize::MAX
            } else {
                let root_file = matches!(
                    src.file_name().and_then(|file| file.to_str()),
                    Some("main.rs" | "lib.rs" | "mod.rs")
                );
                match src.parent() {
                    Some(dir) if root_file && suite.starts_with(dir) => dir.components().count(),
                    _ => continue,
                }
            };
            if best.as_ref().is_none_or(|(deepest, _)| depth > *deepest) {
                best = Some((depth, id));
            }
        }
    }
    best.map(|(_, id)| id)
}

/// Whether `source` is one of `paths`, or under a directory among them.
fn covers(paths: &[String], source: &str) -> bool {
    paths.iter().any(|path| {
        source == path
            || source
                .strip_prefix(path.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The overlay a row's mutation is written to: [`Overlay::declared`], except
/// where an integration test target embeds the row's source itself (#1276's
/// mutation-tier audit). The overlay reaches only the readers built to consult
/// it; a test that `include_str!`s the source holds the unmutated bytes, so the
/// row would read SURVIVED over a mutation its case never saw. Such a row is
/// mutated in place, and the embeds check then rebuilds.
fn row_overlay(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Row,
    prebuilt: Option<&Prebuilt>,
) -> Option<Overlay> {
    Overlay::declared(cache, root)
        .filter(|_| !prebuilt.is_some_and(|built| built.tests_embed(&row.source)))
}

/// Where [`Prebuilt`]'s documents live: beside the binaries they describe.
fn prebuilt_dir(root: &Path) -> PathBuf {
    root.join(SUITE_TARGET).join("mutate-reuse")
}

/// Every staged-tree path cargo recorded reading, and every directory a build
/// script asked to be rerun over, under the BUILD directory `target` (cargo's
/// `build.build-dir`, where dep-info and build-script output live).
///
/// Dep-info lists each input as its own `path:` line; a build script's
/// `rerun-if-changed` is in its `output`. Both are read wholesale: a stale file
/// left by an older build can only name MORE paths, which rebuilds a row that
/// did not need it — never the other way round.
///
/// `crates` narrows the read to the dep-info of those crate names (a `.d`
/// file is `<crate>-<hash>.d`) and skips build scripts: the test targets'
/// own inputs, for [`Prebuilt::tests_embed`]. `None` reads everything.
fn embedded_paths(
    files: &dyn crate::fsio::files::Files,
    target: &Path,
    staged: &Path,
    crates: Option<&std::collections::BTreeSet<String>>,
) -> Vec<String> {
    let mut found = std::collections::BTreeSet::new();
    // Cargo writes absolute paths canonically.
    let staged = crate::git::canonical(staged);
    // RELATIVE TO THE WORKSPACE ROOT, AND UNNORMALISED: rustc runs there and
    // writes `include_str!`'s path as it resolved it — measured,
    // `tests/../mise-tasks/toy.sh` — so a path is anchored on the staged tree and
    // its `..` folded before it is compared with a row's subject.
    let relative = |path: &str| {
        let mut resolved = PathBuf::new();
        for part in staged.join(path.trim()).components() {
            match part {
                std::path::Component::ParentDir => {
                    resolved.pop();
                }
                std::path::Component::CurDir => {}
                other => resolved.push(other),
            }
        }
        resolved
            .strip_prefix(&staged)
            .ok()
            .map(|rest| rest.to_string_lossy().into_owned())
            .filter(|rest| !rest.is_empty())
    };
    // BOTH OF CARGO'S LAYOUTS (CLOUD-3018): cargo 1.100 writes a fresh
    // profile's dep-info as `build/<package>/<hash>/out/<name>-<hash>.d`, with
    // no `deps/`, so a build read only there named no input it compiled.
    let debug = target.join("debug");
    let mut infos: Vec<PathBuf> = files
        .read_dir_at(debug.join("deps"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    for package in files
        .read_dir_at(debug.join("build"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for unit in files
            .read_dir_at(package.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            infos.extend(
                files
                    .read_dir_at(unit.path().join("out"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path()),
            );
        }
    }
    for path in infos {
        if path.extension().is_none_or(|ext| ext != "d") {
            continue;
        }
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned());
        let name = stem
            .as_deref()
            .and_then(|stem| stem.rsplit_once('-'))
            .map(|(name, _)| name);
        if crates.is_some_and(|crates| !name.is_some_and(|name| crates.contains(name))) {
            continue;
        }
        // DEP-INFO FOLDED AS IT STREAMS (CLOUD-3134).
        let _ = files.fold_lines_at(&path, (), |(), line| {
            if let Some(input) = line.strip_suffix(':') {
                found.extend(relative(&input.replace("\\ ", " ")));
            }
            std::ops::ControlFlow::Continue(())
        });
    }
    let build = target.join("debug").join("build");
    let scripts = if crates.is_none() {
        files
            .read_dir_at(&build)
            .into_iter()
            .flatten()
            .flatten()
            .collect()
    } else {
        Vec::new()
    };
    for entry in scripts {
        let _ = files.fold_lines_at(entry.path().join("output"), (), |(), line| {
            let watched = line
                .strip_prefix("cargo:rerun-if-changed=")
                .or_else(|| line.strip_prefix("cargo::rerun-if-changed="));
            found.extend(watched.and_then(relative));
            std::ops::ControlFlow::Continue(())
        });
    }
    found.into_iter().collect()
}

/// The crate names of every integration test target the recorded `cargo
/// metadata` lists, as rustc names their dep-info (`-` read as `_`).
fn test_crates(
    files: &dyn crate::fsio::files::Files,
    metadata: &Path,
) -> std::collections::BTreeSet<String> {
    let doc: batten_facts::json::Value = files
        .open_at(metadata)
        .ok()
        .and_then(|stream| batten_facts::json::from_reader(std::io::BufReader::new(stream)).ok())
        .unwrap_or_default();
    doc["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|package| package["targets"].as_array().into_iter().flatten())
        .filter(|target| {
            target["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("test")))
        })
        .filter_map(|target| target["name"].as_str())
        .map(|name| name.replace('-', "_"))
        .collect()
}

/// Whether a sweep over `names` owes the cargo build ([`build_if_owed`]): a
/// row the registry declares, not recorded caught, that runs under a cargo
/// suite.
fn build_owed(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    names: &[String],
    registry: &Registry,
    caught: &std::collections::HashSet<String>,
) -> bool {
    names
        .iter()
        .filter_map(|name| resolve(cache, root, name))
        .any(|gate| {
            gate.rows.iter().any(|row| {
                registry.declares(row)
                    && !caught.contains(&row_key(cache, root, &gate, row))
                    && matches!(gate.suite_for(row), Some(Suite::Cargo { .. }))
            })
        })
}

/// BUILD ONCE, BEFORE ANY ROW IS TIMED (CLOUD-1910), and record the build so no
/// row repeats it ([`Prebuilt`]). Best effort: a build that fails answers `None`,
/// and every Cargo row then reports `suite-did-not-run` without spawning, which
/// is the honest verdict. NOT AT ALL when every Cargo row is already recorded
/// caught (CLOUD-2253): the build is minutes and no row would use it.
///
/// SAID ON `progress` WHEN IT BUILDS: the build is minutes, so a sweep that
/// paid it says so, and a sweep that skipped it is told apart by its silence.
fn build_if_owed(
    (run_suite, cache): (
        &crate::mutate::schema::RunSuite,
        &crate::run_cache::ParseCache,
    ),
    root: &Path,
    names: &[String],
    registry: &Registry,
    caught: &std::collections::HashSet<String>,
    staged: &Staged,
    progress: &mut dyn std::io::Write,
) -> Option<Prebuilt> {
    let owed = build_owed(cache, root, names, registry, caught);
    // A record from an earlier sweep describes binaries this one may not have.
    let dir = prebuilt_dir(root);
    let _ = cache.files().remove_dir_all(&dir);
    if !owed {
        return None;
    }
    let _ = advance!(
        cache,
        progress,
        "mutate sweep: building the cargo suites the rows run under"
    );
    cache.files().create_dir_all_at(&dir).ok()?;
    let prebuilt = Prebuilt {
        binaries: dir.join("binaries.json"),
        metadata: dir.join("cargo-metadata.json"),
        embedded: Vec::new(),
        test_embedded: Vec::new(),
        dirty: std::cell::Cell::new(false),
    };
    let (binaries, metadata) = run_suite.reach().prebuilt(
        staged.dir(),
        &overlay_features(cache, root),
        &nextest_env(cache, root, staged.dir()),
    )?;
    let files = cache.files();
    files.replace_at(&prebuilt.binaries, &binaries).ok()?;
    files.replace_at(&prebuilt.metadata, &metadata).ok()?;
    // THE BUILD DIRECTORY, where cargo writes dep-info and build-script output
    // (#1276): `suite_env` puts intermediates in the checkout's `target`, and
    // only uplifts in `SUITE_TARGET`. Read from the uplift directory, no `.d`
    // was found, every subject read as unembedded, and an embedded subject's
    // mutation survived on reused binaries.
    // And since CLOUD-2907 that is the runners' own build directory, which
    // `suite_env` names `CARGO_BUILD_BUILD_DIR`: reading `root/target` again
    // found no `.d`, and an embedded subject's mutation survived (#1276).
    let build_dir = crate::lap_tree::cache_root(&cache.env(), root).join(MUTANT_BUILD_DIR);
    Some(with_embedded(
        cache.files(),
        prebuilt,
        &build_dir,
        staged.dir(),
    ))
}

/// `prebuilt` with what the build under `target` embeds of `staged`: every
/// input its dep-info and build scripts name, and apart from them the inputs
/// of its integration test targets alone, as the recorded `cargo metadata`
/// lists them.
fn with_embedded(
    files: &dyn crate::fsio::files::Files,
    prebuilt: Prebuilt,
    target: &Path,
    staged: &Path,
) -> Prebuilt {
    Prebuilt {
        embedded: embedded_paths(files, target, staged, None),
        test_embedded: embedded_paths(
            files,
            target,
            staged,
            Some(&test_crates(files, &prebuilt.metadata)),
        ),
        ..prebuilt
    }
}

/// Sweep the enforced set.
///
/// # Errors
///
/// A tree that cannot be staged is could-not-look (→ exit `3`).
pub fn sweep(
    run_suite: &crate::mutate::schema::RunSuite,
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    names: &[String],
    work: PathBuf,
) -> Result<Sweep> {
    sweep_owned(
        run_suite,
        cache,
        root,
        names,
        work,
        &Registry::default(),
        &mut std::io::sink(),
    )
}

/// [`sweep`], judging only the rows the declared runner owns under `registry`;
/// a row another runner owns is that runner's ([`run_registered`]).
///
/// `progress` gets the row count before any row runs, then one line per row
/// with its verdict and wall time (CLOUD-2253): a sweep that printed nothing
/// for two hours could not be told apart from a hung one, nor its cost read.
///
/// # Errors
///
/// [`sweep`]'s.
pub fn sweep_owned(
    run_suite: &crate::mutate::schema::RunSuite,
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    names: &[String],
    work: PathBuf,
    registry: &Registry,
    progress: &mut dyn std::io::Write,
) -> Result<Sweep> {
    sweep_shard(
        (run_suite, cache),
        root,
        names,
        work,
        registry,
        None,
        progress,
    )
}

/// The gate-level finding that stops every row of `gate` before any runs, if
/// there is one.
fn gate_stopped(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    gate: &Gate,
) -> Option<Verdict> {
    // EVERY suite the gate's rows run under must be declared, runnable and
    // present, not only the first: a later module's declaration naming a
    // missing file is as much a could-not-look as the first one's. Checked
    // before any row, so a gate that fails here invokes no runner at all.
    let unrunnable = gate
        .unrunnable
        .clone()
        .or_else(|| gate.suite.is_none().then(|| String::from(UNDECLARED)))
        .or_else(|| {
            gate.suites()
                .into_iter()
                .find(|suite| !files.is_file(&root.join(suite.path())))
                .map(|missing| missing.path().to_owned())
        });
    if let Some(suite) = unrunnable {
        return Some(Verdict::NoSuite { suite });
    }
    // THE ANTI-VACUITY TERM, AND IT IS THE WHOLE DESIGN. A listed gate with
    // no declaration is a failure, not a skip. Without this the sweep
    // reports success over a set it never touched.
    gate.rows.is_empty().then_some(Verdict::NoMutantDeclared)
}

/// Every row of `runnable` a registered runner owns, as `runner-owned`.
///
/// REFUSED, NEVER PASSED OVER: a row another runner owns is never read by it,
/// and filtering it out in silence is how 868 hand-written Rust rows read as
/// coverage (CLOUD-2253).
fn runner_owned(registry: &Registry, runnable: &[(&String, Gate)]) -> Vec<Finding> {
    runnable
        .iter()
        .flat_map(|(name, gate)| {
            gate.rows
                .iter()
                .filter(|row| !registry.declares(row))
                .filter_map(move |row| {
                    let owner = registry.owner(&row.source).ok()?;
                    Some(Finding {
                        gate: (*name).clone(),
                        slug: Some(row.slug.clone()),
                        verdict: Verdict::RunnerOwned { runner: owner.id() },
                        owner: gate.owner.clone(),
                    })
                })
        })
        .collect()
}

/// One shard's rows of one gate, as [`sweep_shard`] numbers them.
type ShardRow<'a> = (&'a String, &'a Gate, &'a Row);

/// `mine` less the rows that run under nextest where `cargo nextest` does not
/// answer, and the findings that say so.
///
/// PROBED ONCE FOR A CONSUMER WITHOUT NEXTEST (CLOUD-2466 item 4), before
/// anything is staged. Those rows are not judged; the rest are. A row its own
/// module judges in process needs no nextest.
///
/// EACH UNJUDGED ROW IS NAMED (CLOUD-3129). One aggregate `runner-absent`
/// hid which declarations went unjudged: three of `report-only`'s four rows
/// read as enforced while the sweep never applied them.
fn without_absent_nextest<'a>(
    files: &dyn crate::fsio::files::Files,
    run_suite: &crate::mutate::schema::RunSuite,
    root: &Path,
    mine: Vec<ShardRow<'a>>,
) -> (Vec<ShardRow<'a>>, Vec<Finding>) {
    let runs_nextest = |(_, gate, row): &ShardRow<'_>| {
        !declares_own_case(files, root, row)
            && matches!(gate.suite_for(row), Some(Suite::Cargo { .. }))
    };
    let absent = mine.iter().any(runs_nextest) && !run_suite.reach().runner_answers(root);
    if !absent {
        return (mine, Vec::new());
    }
    let (dropped, kept): (Vec<_>, Vec<_>) = mine.into_iter().partition(runs_nextest);
    let unjudged = absent_runner_findings(
        dropped
            .iter()
            .map(|(name, gate, row)| (name.as_str(), row.slug.as_str(), gate.owner.clone())),
    );
    (kept, unjudged)
}

/// The [`NEXTEST`] `runner-absent`, then one `runner-absent` per row `dropped`
/// names as `(gate, slug, owner)`, so each unjudged declaration is reported.
fn absent_runner_findings<'a>(
    dropped: impl IntoIterator<Item = (&'a str, &'a str, Option<String>)>,
) -> Vec<Finding> {
    std::iter::once(runner_absent(NEXTEST))
        .chain(dropped.into_iter().map(|(gate, slug, owner)| Finding {
            gate: gate.to_owned(),
            slug: Some(slug.to_owned()),
            verdict: Verdict::RunnerAbsent,
            owner,
        }))
        .collect()
}

/// Every row verdict recorded for `work` and in `record`, none when
/// `bypassed`, and the keys of those recorded caught.
fn recorded_and_caught(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    record: &Path,
    work: &Path,
    bypassed: bool,
) -> (
    std::collections::HashMap<String, Verdict>,
    std::collections::HashSet<String>,
) {
    let recorded = if bypassed {
        std::collections::HashMap::new()
    } else {
        rows_recorded_for(files, stores, record, work)
    };
    let caught = recorded
        .iter()
        .filter(|(_, verdict)| **verdict == Verdict::Caught)
        .map(|(key, _)| key.clone())
        .collect();
    (recorded, caught)
}

/// The gates of `shard`'s slice of `names` that can run, and a finding for
/// each the slice reports that cannot: no such gate, or one [`gate_stopped`]
/// stops before any row.
fn gates_of_shard<'a>(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    names: &'a [String],
    shard: Option<(usize, usize)>,
) -> (Vec<Finding>, Vec<(&'a String, Gate)>) {
    // SORTED, so every shard numbers the same gates and rows in the same order
    // whatever order its caller listed them in.
    let mut findings = Vec::new();
    let mut runnable = Vec::new();
    for (name, reports) in by_shard(names, shard) {
        let (verdict, owner) = match resolve(cache, root, name) {
            None => (Verdict::NoSuchGate, None),
            Some(gate) => {
                let Some(verdict) = gate_stopped(cache.files(), root, &gate) else {
                    runnable.push((name, gate));
                    continue;
                };
                (verdict, gate.owner.clone())
            }
        };
        // A GATE-LEVEL finding is reported by the one shard `by_shard` gives
        // the gate, so a sharded run reports it once.
        if reports {
            findings.push(Finding {
                gate: name.clone(),
                slug: None,
                verdict,
                owner,
            });
        }
    }
    (findings, runnable)
}

/// The shard's declared rows, numbered across the runnable gates in sorted
/// order, so one numbering partitions the rows between the shards.
fn rows_of_shard<'a>(
    registry: &Registry,
    runnable: &'a [(&'a String, Gate)],
    shard: Option<(usize, usize)>,
) -> Vec<(&'a String, &'a Gate, &'a Row)> {
    runnable
        .iter()
        .flat_map(|(name, gate)| {
            gate.rows
                .iter()
                .filter(|row| registry.declares(row))
                .map(move |row| (*name, gate, row))
        })
        .enumerate()
        .filter(|(number, _)| shard_owns_row(*number, shard))
        .map(|(_, row)| row)
        .collect()
}

/// [`sweep_owned`] over one parsed `$MUTANT_SHARD`'s slice ([`shard_parsed`]):
/// the declared rows [`shard_owns_row`] gives it, and the gate-level findings
/// of the gates `by_shard` gives it. `None` is every row and every gate.
///
/// # Errors
///
/// [`sweep`]'s.
pub fn sweep_shard(
    (run_suite, cache): (
        &crate::mutate::schema::RunSuite,
        &crate::run_cache::ParseCache,
    ),
    root: &Path,
    names: &[String],
    work: PathBuf,
    registry: &Registry,
    shard: Option<(usize, usize)>,
    progress: &mut dyn std::io::Write,
) -> Result<Sweep> {
    let stores = cache.stores();
    let (mut findings, runnable) = gates_of_shard(cache, root, names, shard);
    findings.extend(runner_owned(registry, &runnable));
    let mine = rows_of_shard(registry, &runnable, shard);
    let (mine, nextest_absent) = without_absent_nextest(cache.files(), run_suite, root, mine);
    // The gates holding a row of this shard's: only they can owe it a build.
    let mut holding: Vec<String> = mine.iter().map(|(name, _, _)| (*name).clone()).collect();
    holding.dedup();
    // Disjoint from the gates reported above, which are never runnable.
    let gates = findings.len() + holding.len();
    findings.extend(nextest_absent);
    let total = mine.len();
    let _ = advance!(
        cache,
        progress,
        "mutate sweep: {total} row(s) across {gates} gate(s)"
    );
    if mine.is_empty() {
        // Nothing to judge, so nothing to stage or build.
        return Ok(Sweep {
            findings,
            declared: 0,
            recorded: 0,
            gates,
        });
    }
    // NOT UNDER CI (#1276), for `ChangePass::of`'s reason: a runner that keeps
    // its workspace would otherwise answer a confirmation from a record. Nothing
    // is replayed and nothing is recorded, so the run judges every row itself.
    let bypassed = crate::step::bypassed(cache);
    let record = record_dir(&cache.env(), root).join(CAUGHT_RECORD);
    let (recorded, caught) = recorded_and_caught(cache.files(), stores, &record, &work, bypassed);
    let mut staged = Staged::new(cache.shared_files(), &cache.env(), root, work)?;
    let prebuilt = build_if_owed(
        (run_suite, cache),
        root,
        &holding,
        registry,
        &caught,
        &staged,
        progress,
    );
    let mut declared = 0;
    let mut replayed = 0;
    for (name, gate, row) in mine {
        declared += 1;
        let key = row_key(cache, root, gate, row);
        if let Some(verdict) = replayable(&recorded, &key, gate.suite_for(row)) {
            replayed += 1;
            let _ = advance!(
                cache,
                progress,
                "mutate sweep: row {declared}/{total} {name} {} {verdict} (recorded) 0s",
                row.slug
            );
            findings.extend(recorded_finding(name, gate, row, verdict));
            continue;
        }
        let started = cache.clock().mark();
        let verdict = judge_row(
            run_suite,
            cache,
            root,
            &mut staged,
            gate,
            row,
            prebuilt.as_ref(),
        )?;
        if !bypassed {
            record_row(stores, &record, &key, &verdict);
        }
        if let Some(path) = hinting_module(&verdict, gate.suite_for(row)) {
            let copy = mutated_copy(cache, root, row, prebuilt.as_ref());
            let red = caught_by(cache, staged.dir(), path, row, copy.as_deref());
            let _ = advance!(
                cache,
                progress,
                "mutate sweep: caught-by {name} {} {red}",
                row.slug
            );
        }
        let _ = advance!(
            cache,
            progress,
            "mutate sweep: row {declared}/{total} {name} {} {verdict} {}s",
            row.slug,
            started.elapsed().as_secs()
        );
        if verdict.is_finding() {
            findings.push(Finding {
                gate: name.clone(),
                slug: Some(row.slug.clone()),
                verdict,
                owner: gate.owner.clone(),
            });
        }
    }
    staged.restore(root)?;
    Ok(Sweep {
        findings,
        declared,
        recorded: replayed,
        gates,
    })
}

// ---------------------------------------------------------------------------
// The census.
// ---------------------------------------------------------------------------

/// What the census decided about one subject.
///
/// `#[non_exhaustive]` for [`Census`]'s reason: CLOUD-2250's `InertMutation`
/// was a breaking `enum_variant_added`, and marking it now is what stops the
/// next verdict costing the same.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CensusVerdict {
    /// A gate in the tree that is neither declared nor exempt.
    Uncovered,
    /// An exemption with no issue key or no reason.
    ExemptUnfiled,
    /// Declared and exempt at once, so the exemption's reason is a dead letter.
    DeclaredAndExempt,
    /// Exempt while still declaring rows, so the rows read as covered and no
    /// sweep ever applies them: the exemption is stale, or the gate owes a sweep.
    ExemptWithRows,
    /// A name in the enforced set resolving to no gate at all.
    NamesNoSubject,
    /// A declared row whose script, applied to its own file, changes nothing:
    /// it proves nothing, and a sweep would only say so once it reached it.
    InertMutation,
    /// A declared row that is not three `|`-separated fields, or whose case
    /// field is not one case (a marker glued into it, CLOUD-2586), so no
    /// script and case can be read from it.
    MalformedRow,
    /// A declared row whose script is outside the one-substitution subset the
    /// runner applies ([`substitute`]), so it can never be applied.
    UnappliableMutation,
    /// A subject declaring rows in a source a registered runner owns, which
    /// that runner judges without reading them ([`Verdict::RunnerOwned`]).
    RunnerOwned,
}

impl fmt::Display for CensusVerdict {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = match self {
            CensusVerdict::Uncovered => "uncovered",
            CensusVerdict::ExemptUnfiled => "exempt-unfiled",
            CensusVerdict::DeclaredAndExempt => "declared-and-exempt",
            CensusVerdict::ExemptWithRows => "exempt-with-rows",
            CensusVerdict::NamesNoSubject => "names-no-subject",
            CensusVerdict::InertMutation => "inert-mutation",
            CensusVerdict::MalformedRow => "malformed-row",
            CensusVerdict::UnappliableMutation => "unappliable-mutation",
            CensusVerdict::RunnerOwned => "runner-owned",
        };
        out.write_str(word)
    }
}

/// What a census run answered.
///
/// `#[non_exhaustive]` for [`crate::doctor::SessionReport`]'s reason: a report
/// type gaining a field is the most ordinary change it has, and must not be a
/// breaking one.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Census {
    /// Pointer and verdict, in subject order.
    pub findings: Vec<(String, CensusVerdict)>,
    /// How many subjects were censused.
    pub subjects: usize,
}

/// Whether a `mise-tasks/` program describes itself as a gate.
///
/// **Derived from the program's own `#MISE description`, never a second list.**
/// `mise-tasks/` holds programs that refuse and programs that measure, launch,
/// record or report, and only the first kind owes a mutation. That is the same
/// string `mise tasks` shows a human, so a task cannot quietly leave the census
/// by being renamed — it would have to stop describing itself as a gate, which
/// is a visible edit to the line every reader sees.
fn is_gate(lines: &[String]) -> bool {
    let Some(description) = lines.iter().find_map(|line| {
        line.strip_prefix("#MISE description=\"")
            .and_then(|rest| rest.strip_suffix('"'))
    }) else {
        return false;
    };
    description.starts_with("Gate") || description.contains("hook body")
}

/// Every gate the tree carries, by name.
///
/// `policy/*.rego` is in scope unconditionally: a module has no `#MISE` line and
/// every module in this tree is a policy that decides, so there is nothing to
/// discriminate. Presets are in scope for the same reason, and because a runner
/// blind to them is blind to the one predicate class a `[[pattern]]` row cannot
/// reach (CLOUD-934).
///
/// With a committed `[mutate]` table, a DECLARATION ARM joins them (CLOUD-2010).
#[must_use]
pub fn subjects(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    table: Option<&crate::config_model::Mutate>,
) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    if let Ok(files) = cache.files().list(&root.join("mise-tasks")) {
        for file in files {
            let Some(name) = file.strip_suffix(".sh") else {
                continue;
            };
            let path = format!("mise-tasks/{file}");
            if lines_of(cache.files(), root, &path).is_some_and(|lines| is_gate(&lines)) {
                found.insert(name.to_owned(), path);
            }
        }
    }
    if let Ok(files) = cache.files().list(&root.join("policy")) {
        for file in files {
            if let Some(name) = file.strip_suffix(".rego") {
                found.insert(name.to_owned(), format!("policy/{file}"));
            }
        }
    }
    if let Some(presets) = presets_dir(cache)
        && let Ok(names) = cache.files().list(&root.join(&presets))
    {
        for name in names {
            if !cache.files().is_dir(&root.join(&presets).join(&name)) {
                continue;
            }
            if !sources_for(cache, root, &name).is_empty() {
                found.insert(name.clone(), format!("{presets}/{name}"));
            }
        }
    }
    // INLINE TASKS, OPT-IN BY DECLARATION (CLOUD-1909): most of
    // the manifest's tasks run, build or report and owe nothing, so
    // a block is a subject only once it declares something — and then it is held
    // to the set, so a row nobody sweeps reads `uncovered` rather than covered.
    if let Some((manifest, lines)) = task_manifest(cache)
        .and_then(|manifest| Some((manifest.clone(), lines_of(cache.files(), root, &manifest)?)))
    {
        for task in task_names(&lines) {
            let declares = task_block(&lines, &task).is_some_and(|block| {
                !rows_in(&block, &manifest).is_empty()
                    || [SUITE, OWNER, EXEMPT]
                        .iter()
                        .any(|marker| declared(&block, marker).is_some())
            });
            if declares {
                found.insert(format!("{TASK_PREFIX}{task}"), manifest.clone());
            }
        }
    }
    if let Some(table) = table {
        declaring_files(cache.files(), &cache.env(), root, table, &mut found);
    }
    found
}

/// THE DECLARATION ARM (CLOUD-2010): every tracked file — narrowed by
/// `[mutate].scope` when set — that carries a `MUTANT`, `MUTANT-SUITE` or
/// `MUTANT-EXEMPT` line at column zero and is no other arm's subject, keyed by
/// its path, which is the file arm's name for it.
///
/// **ON THE INLINE-TASK ARM'S TERMS, AND ONLY UNDER A TABLE.** A
/// consumer's gates live wherever its tree keeps them — `.tf`, YAML, `.rego`,
/// `.py` — so no directory list can find them, and a file that declares rows is
/// exactly one that owes a sweep. Held to the set like those arms: a declaring
/// file no gate entry covers reads `uncovered`. Off without a table, so a
/// census that declares none is unchanged.
fn declaring_files(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    table: &crate::config_model::Mutate,
    found: &mut BTreeMap<String, String>,
) {
    let scope = crate::path_set::PathSet::scope(&table.scope).ok();
    let claimed: Vec<String> = found.values().cloned().collect();
    for path in crate::git::tracked_paths(env, root).unwrap_or_default() {
        if !table.scope.is_empty() && !scope.as_ref().is_some_and(|set| set.contains(&path)) {
            continue;
        }
        if claimed
            .iter()
            .any(|subject| *subject == path || path.starts_with(&format!("{subject}/")))
        {
            continue;
        }
        let declaring = lines_of(files, root, &path).is_some_and(|lines| {
            lines.iter().any(|line| {
                [ROW, SUITE, EXEMPT]
                    .iter()
                    .any(|marker| strip_marker(line, marker).is_some())
            })
        });
        if declaring {
            found.insert(path.clone(), path);
        }
    }
}

/// Whether an exemption is filed: an issue key and a reason, separated.
///
/// **An exemption is a filed row, and that is the whole difference between this
/// and a `TODO`.** Three ways to be unfiled: a key that is not a tracker key, a
/// blank reason, and no separator at all.
fn exemption_is_filed(row: &str) -> bool {
    let Some((key, why)) = row.split_once('|') else {
        return false;
    };
    if why.trim().is_empty() {
        return false;
    }
    let Some(number) = key.strip_prefix("CLOUD-") else {
        return false;
    };
    !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit())
}

/// Census the tree against the enforced set, in both directions.
///
/// The reason an exemption gives is READ but never echoed: the verdict names the
/// row's defect, and the prose is in the file the pointer points at
/// (non-negotiable rule 4).
#[must_use]
pub fn census(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    names: &[String],
    table: Option<&crate::config_model::Mutate>,
    registry: &Registry,
) -> Census {
    let subjects = subjects(cache, root, table);
    let mut findings = Vec::new();
    // A ROW NO RUNNER WILL EVER READ (CLOUD-2253): a subject declaring rows in a
    // source a registered runner owns. Reported whatever the set says, because
    // neither declaring nor exempting it makes the row run.
    // Every gate the census knows, discovered or named in the set: a `.rs` path
    // named as a gate is no discovered subject, and is exactly where a Rust row
    // would be declared.
    let known: std::collections::BTreeSet<&String> = subjects.keys().chain(names.iter()).collect();
    for name in known {
        for source in sources_for(cache, root, name) {
            let owned = registry
                .owner(&source)
                .is_ok_and(|owner| owner != RunnerKind::Declared)
                && lines_of(cache.files(), root, &source)
                    .is_some_and(|lines| !rows_in(&lines, &source).is_empty());
            if owned {
                findings.push((source, CensusVerdict::RunnerOwned));
            }
        }
    }
    for (name, path) in &subjects {
        let in_set = names.iter().any(|declared| declared == name);
        // Through the block for a `task-` gate (CLOUD-1909): an exemption written
        // in one task's table is not a statement about any other task.
        let declaring: Vec<(String, Vec<String>)> = sources_for(cache, root, name)
            .into_iter()
            .filter_map(|source| {
                let lines = declaring_lines(cache, root, name, &source)?;
                Some((source, lines))
            })
            .collect();
        let exempt = declaring
            .iter()
            .find_map(|(_, lines)| declared(lines, EXEMPT));
        // AN EXEMPTION OVER ROWS: the rows are a promise of coverage and the
        // exemption says no sweep will keep it, so one of them is false.
        let has_rows = declaring
            .iter()
            .any(|(source, lines)| !rows_in(lines, source).is_empty());
        match exempt {
            Some(row) if !exemption_is_filed(&row) => {
                findings.push((path.clone(), CensusVerdict::ExemptUnfiled));
            }
            Some(_) if has_rows => {
                findings.push((path.clone(), CensusVerdict::ExemptWithRows));
            }
            Some(_) if in_set => {
                findings.push((path.clone(), CensusVerdict::DeclaredAndExempt));
            }
            None if !in_set => findings.push((path.clone(), CensusVerdict::Uncovered)),
            // A filed exemption outside the set is a closed census, and so is a
            // declared gate with no exemption. Both are the answer this gate
            // exists to allow.
            Some(_) | None => {}
        }
    }
    // THE REVERSE DIRECTION. The sweep already answers `no-such-gate` for a name
    // that resolves to nothing, but only when somebody runs it — and it is
    // deliberately off the landing path, so a rename that stranded a name could
    // sit unread. This is the cheap half and it runs wherever this gate does.
    for name in names {
        if sources_for(cache, root, name).is_empty() {
            findings.push((name.clone(), CensusVerdict::NamesNoSubject));
        }
    }
    findings.extend(inert_rows(cache, root, &subjects));
    Census {
        findings,
        subjects: subjects.len(),
    }
}

/// Every declared row, in every censused subject, whose script leaves its own
/// file byte-identical, as `path:line slug` (CLOUD-2250).
///
/// REFUSED WHEN THE ROW IS WRITTEN, NOT WHEN A SWEEP REACHES IT. The sweep
/// reports `inert-mutation` only for the gates it runs, and `mutant:changed`
/// runs only the ones a branch touched, so a row that rustfmt re-indented or a
/// refactor removed the line of sat dead on `main` until somebody happened to
/// sweep its module: three were, and #1132 re-anchored ten more by hand. The
/// census runs on every change, and [`substitute`] is the sweep's own
/// application, in process, so this costs a read and a regex per row.
///
/// THE OTHER TWO DEAD SHAPES TOO, which the full declared sweep measured in its
/// first 155 rows: a row split into four fields by a literal `|`, and a script
/// outside the one-substitution subset (a sed address block left from before
/// CLOUD-2255). Neither can ever apply, both are decidable from the text, and
/// the sweep named each only after an hour of building.
fn inert_rows(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    subjects: &BTreeMap<String, String>,
) -> Vec<(String, CensusVerdict)> {
    let mut found = Vec::new();
    for name in subjects.keys() {
        for source in sources_for(cache, root, name) {
            let Ok(text) = cache.files().source_text_at(root.join(&source)) else {
                continue;
            };
            // ONE READ PER SOURCE: the declaring lines are sliced from the
            // text this already holds rather than read again.
            let Some(lines) = declaring_in(
                cache,
                name,
                &source,
                text.lines().map(str::to_owned).collect(),
            ) else {
                continue;
            };
            for row in rows_in(&lines, &source) {
                let row = match row {
                    Ok(row) => row,
                    Err((head, _)) => {
                        let at = row_line(&text, &head);
                        found.push((format!("{source}:{at} {head}"), CensusVerdict::MalformedRow));
                        continue;
                    }
                };
                let verdict = match substitute(&text, &row.script) {
                    None => CensusVerdict::UnappliableMutation,
                    Some(after) if code_lines_changed(&text, &after) == 0 => {
                        CensusVerdict::InertMutation
                    }
                    Some(_) => continue,
                };
                found.push((
                    format!("{source}:{} {}", row_line(&text, &row.slug), row.slug),
                    verdict,
                ));
            }
        }
    }
    found
}

/// The 1-based line of `slug`'s row in `text`, or `0` where none declares it.
/// A malformed row with no `|` at all is its whole body.
fn row_line(text: &str, slug: &str) -> usize {
    let head = format!("{slug}|");
    text.lines()
        .position(|line| {
            strip_marker(line, ROW).is_some_and(|body| body.starts_with(&head) || body == slug)
        })
        .map_or(0, |index| index + 1)
}

/// What one cargo-mutants job costs, as the repository declares it: the
/// `MUTANT_JOB_DISK_MB` and `MUTANT_JOB_MEMORY_MB` a copy's build was measured
/// to take. A property of THIS tree's build, so it is declared beside the task
/// that runs it; the machine's side is measured at run time by [`Machine::probe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobCost {
    /// Megabytes one copy and its target directory reach.
    pub disk_mb: u64,
    /// Megabytes one copy's build peaks at.
    pub memory_mb: u64,
}

impl JobCost {
    /// The declared cost, from the environment.
    ///
    /// # Errors
    ///
    /// Either variable absent or not a whole number of megabytes: a job count
    /// sized against a guessed cost is the hardcoding this replaces.
    pub fn declared(cache: &crate::run_cache::ParseCache) -> Result<Self> {
        Ok(Self {
            disk_mb: Self::declared_disk_mb(cache)?,
            memory_mb: declared_mb(cache, "MUTANT_JOB_MEMORY_MB")?,
        })
    }

    /// The declared disk cost alone, which is all a hand-back's room check
    /// reads: requiring the memory half too refused a run for a variable it
    /// never used.
    ///
    /// # Errors
    ///
    /// `MUTANT_JOB_DISK_MB` absent or not a whole number: a usage error.
    pub fn declared_disk_mb(cache: &crate::run_cache::ParseCache) -> Result<u64> {
        declared_mb(cache, "MUTANT_JOB_DISK_MB")
    }

    /// The declared peak of one judged case's process tree,
    /// `MUTANT_JUDGE_MEMORY_MB`, which [`judging_jobs`] divides available
    /// memory by.
    ///
    /// # Errors
    ///
    /// `MUTANT_JUDGE_MEMORY_MB` absent or not a whole number: a usage error.
    pub fn declared_judge_mb(cache: &crate::run_cache::ParseCache) -> Result<u64> {
        declared_mb(cache, "MUTANT_JUDGE_MEMORY_MB")
    }
}

/// A declared megabyte count from the environment variable `name`, refused as
/// a usage error when absent or not a whole number, as the sibling variables
/// of `mutate cargo` are. Read through [`overlay_var`], the module's one
/// environment seam, so a unit case can declare it without `set_var`.
fn declared_mb(cache: &crate::run_cache::ParseCache, name: &str) -> Result<u64> {
    let raw = overlay_var(cache, name)
        .ok_or_else(|| crate::error::UsageError::raise(format!("`{name}` is not declared")))?;
    raw.trim().parse().map_err(|_| {
        crate::error::UsageError::raise(format!("`{name}` is not a whole number of megabytes"))
    })
}

/// What this machine has left for jobs, measured where they will run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    /// Cores this process may use (cgroup quota included).
    pub cores: usize,
    /// Free megabytes on the volume the copies are made in, above the
    /// collector's floor.
    pub disk_headroom_mb: u64,
    /// Megabytes available to this process: `MemAvailable`, or the cgroup's
    /// remaining limit where that is smaller.
    pub memory_mb: u64,
}

impl Machine {
    /// Measure the machine. Copies go to the temp directory (cargo-mutants'
    /// own default), so that is the volume whose headroom counts.
    ///
    /// # Errors
    ///
    /// The temp volume's free space cannot be read.
    pub fn probe(host_env: &batten_ambient::host::HostEnv, floor_mb: u64) -> Result<Self> {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let free_mb = crate::prune::sampler(host_env, host_env.temp_dir(), None)?()?;
        let meminfo = crate::fsio::stream::whole_text("/proc/meminfo").unwrap_or_default();
        let available = mem_available_mb(&meminfo);
        let own = crate::fsio::stream::whole_text("/proc/self/cgroup").unwrap_or_default();
        let cgroup = cgroup_remaining_mb(Path::new("/sys/fs/cgroup"), &own);
        let memory_mb = match (available, cgroup) {
            (Some(a), Some(c)) => a.min(c),
            (Some(a), None) => a,
            (None, Some(c)) => c,
            (None, None) => u64::MAX,
        };
        Ok(Self {
            cores,
            disk_headroom_mb: free_mb.saturating_sub(floor_mb),
            memory_mb,
        })
    }
}

/// `MemAvailable` from a `/proc/meminfo` body, in megabytes.
fn mem_available_mb(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let kb = line
            .strip_prefix("MemAvailable:")?
            .trim()
            .strip_suffix("kB")?;
        kb.trim().parse::<u64>().ok().map(|kb| kb / 1024)
    })
}

/// What remains of the tightest memory limit on this process's own cgroup
/// path, in megabytes, v2 then v1; `None` where no level along it holds a
/// readable, bounded limit. `root` is the cgroup mount and `own` the body of
/// `/proc/self/cgroup`.
///
/// THE PROCESS'S OWN CGROUP AND EVERY ANCESTOR, NEVER THE MOUNT'S ROOT ALONE
/// (CLOUD-2253): a container's limit sits on a nested group
/// (`memory:/process_api/…`, 14,338 MB on a 16 GB host), and the root reads
/// unbounded, so a sweep sized itself to the host and was killed (137).
///
/// RECLAIMABLE CACHE IS NOT USED: a level's usage counts the page cache its
/// builds left, 10 GB of 10.9 GB measured, which the kernel drops before it
/// kills, so its file pages count as remaining ([`cgroup_level_mb`]).
fn cgroup_remaining_mb(root: &Path, own: &str) -> Option<u64> {
    let mut leaves: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for line in own.lines() {
        let mut parts = line.splitn(3, ':');
        let (Some(_), Some(controllers), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = path.trim().trim_start_matches('/');
        if controllers.is_empty() {
            leaves.push((root.to_path_buf(), root.join(path), true));
        } else if controllers.split(',').any(|name| name == "memory") {
            let base = root.join("memory");
            leaves.push((base.clone(), base.join(path), false));
        }
    }
    leaves
        .iter()
        .flat_map(|(base, leaf, v2)| {
            leaf.ancestors()
                .take_while(move |dir| dir.starts_with(base))
                .filter_map(move |dir| cgroup_level_mb(dir, *v2))
        })
        .min()
}

/// What remains of one cgroup level's memory limit, in megabytes: its limit
/// less its usage, its file pages, active and inactive, counted as free;
/// `None` where it has no readable, bounded limit.
///
/// ACTIVE FILE PAGES TOO: counted as used, a host with 15,049 MB available
/// read 5,577 MB and judged on one worker, since a build's page cache is
/// mostly active, and the kernel reclaims it before it kills.
fn cgroup_level_mb(dir: &Path, v2: bool) -> Option<u64> {
    let read = |name: &str| -> Option<String> {
        crate::fsio::stream::whole_text(dir.join(name))
            .ok()
            .map(|text| text.trim().to_owned())
    };
    let (limit, usage, file) = if v2 {
        (
            "memory.max",
            "memory.current",
            ["inactive_file", "active_file"],
        )
    } else {
        (
            "memory.limit_in_bytes",
            "memory.usage_in_bytes",
            ["total_inactive_file", "total_active_file"],
        )
    };
    let limit: u64 = read(limit)?.parse().ok()?;
    let usage: u64 = read(usage)?.parse().ok()?;
    let stat = read("memory.stat").unwrap_or_default();
    let cache: u64 = stat
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(name, _)| file.contains(name))
        .filter_map(|(_, value)| value.trim().parse::<u64>().ok())
        .sum();
    // v1 spells "unbounded" as a page-rounded i64::MAX; anything past a
    // petabyte is that, not a limit.
    (limit < 1 << 50).then(|| limit.saturating_sub(usage.saturating_sub(cache)) / (1024 * 1024))
}

/// Write the change since `base` that cargo-mutants owns to `diff`, as the
/// patch `--in-diff` reads, and answer how many sources it holds. `None`, and
/// nothing written, when no source the registry gives cargo-mutants changed.
///
/// # Errors
///
/// No `base` to compare against, or a patch that cannot be written.
pub fn write_change(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    registry: &Registry,
    base: &str,
    diff: &Path,
) -> Result<Option<usize>> {
    let Some(delta) = crate::git::base_delta(env, root, base, &[String::from("**")], false)? else {
        bail!("mutate cargo: no {base} to compare against");
    };
    let changed: std::collections::BTreeSet<String> =
        delta.added.into_iter().chain(delta.edited).collect();
    let sources = owned_changes(files, root, &changed, registry, RunnerKind::CargoMutants);
    if sources.is_empty() {
        return Ok(None);
    }
    let patch = in_diff_patch(files, env, root, base, &sources)?;
    if let Some(dir) = diff.parent() {
        files
            .create_dir_all_at(dir)
            .with_context(|| format!("mutate cargo: create {}", dir.display()))?;
    }
    files
        .replace_at(diff, patch)
        .with_context(|| format!("mutate cargo: write {}", diff.display()))?;
    Ok(Some(sources.len()))
}

/// Whether the change since `base` touches a test file cargo-mutants' runner
/// owns: a `tests/` path. Such a change edits no mutable line, so an
/// `--in-diff` listing names none of the mutants it reaches (CLOUD-3043 G2);
/// the caller lists the whole workspace instead, and the schema re-judges
/// only the mutants whose reaching cases moved, reusing every other verdict.
///
/// # Errors
///
/// `base` does not resolve.
pub fn changed_tests(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    registry: &Registry,
    base: &str,
) -> Result<bool> {
    let Some(delta) = crate::git::base_delta(env, root, base, &[String::from("**")], false)? else {
        bail!("mutate cargo: no {base} to compare against");
    };
    let changed: std::collections::BTreeSet<String> =
        delta.added.into_iter().chain(delta.edited).collect();
    Ok(
        owned_changes(files, root, &changed, registry, RunnerKind::CargoMutants)
            .iter()
            .any(|path| path.starts_with("tests/") || path.contains("/tests/")),
    )
}

/// Every mutant cargo-mutants makes of `diff`, or of the whole workspace where
/// there is none, as `--list --json` names them: its own generator, so the
/// schema judges exactly the set it would.
///
/// # Errors
///
/// `runner` cannot be spawned, refuses, or prints no listing.
pub fn list_mutants(
    run_suite: &crate::mutate::schema::RunSuite,
    root: &Path,
    runner: &Path,
    diff: Option<&Path>,
) -> Result<Vec<schema::Listed>> {
    let printed = run_suite.reach().list(runner, root, diff)?;
    schema::listing(&printed).map(within_selection)
}

/// cargo-mutants' genre for a deleted struct-literal field.
const STRUCT_FIELD: &str = "StructField";

/// `listed`, less every field deletion outside the selection (CLOUD-2904).
///
/// cargo-mutants 27.1.0 applies none of its filters (`--in-diff`, `--re`,
/// `--exclude-re`, config `exclude_re`) to the `StructField` genre, so a
/// selection of one function also listed every field deletion in its file:
/// 13 of 19 over `--re rewrite_through_pin` in `lib.rs`, each judged against a
/// suite that never meant to cover it. The selection is the set of functions
/// the other genres were chosen from, per file; a field deletion counts only
/// inside one of them.
fn within_selection(listed: Vec<schema::Listed>) -> Vec<schema::Listed> {
    let selected: std::collections::BTreeSet<(String, String)> = listed
        .iter()
        .filter(|mutant| mutant.genre != STRUCT_FIELD)
        .filter_map(|mutant| {
            let function = mutant.function.as_ref()?;
            Some((mutant.file.clone(), function.function_name.clone()))
        })
        .collect();
    listed
        .into_iter()
        .filter(|mutant| {
            mutant.genre != STRUCT_FIELD
                || mutant.function.as_ref().is_some_and(|function| {
                    selected.contains(&(mutant.file.clone(), function.function_name.clone()))
                })
        })
        .collect()
}

/// cargo-mutants' argv for a listing over the change in `listed`, or over
/// every package of the workspace where there is none (CLOUD-2849), then
/// `rest`; a hand-back's run passes its `own` diff ([`target_diff`]) as well,
/// which replaces `listed` as the `--in-diff` but never the package scope.
/// BUILT HERE AND NOWHERE ELSE (`mutation_markers`), so the listing the schema
/// judges and the run that judges what it hands back read one scope the one
/// way: a whole-tree hand-back runs under `--workspace` as its listing did
/// (CLOUD-2911), or a consumer whose root is a package, or that declares
/// `default-members`, would have its member crates' hand-backs left out of
/// cargo-mutants' own package choice and come back `error`.
fn cargo_mutants_argv(
    (listed, own): (Option<&Path>, Option<&Path>),
    rest: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut args = vec![String::from("mutants")];
    if listed.is_none() {
        args.push(String::from("--workspace"));
    }
    if let Some(diff) = own.or(listed) {
        args.extend([
            String::from("--in-diff"),
            diff.to_string_lossy().into_owned(),
        ]);
    }
    args.extend(rest);
    args
}

/// The regex cargo-mutants' `--re` matches exactly `name` with: anchored, and
/// every character the `regex` crate gives a meaning escaped (its own
/// `regex::escape` set).
#[must_use]
pub fn exactly(name: &str) -> String {
    let mut pattern = String::from("^");
    for c in name.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('$');
    pattern
}

/// Run cargo-mutants IN PLACE in `tree` over the one mutant named `name`,
/// from the listing over `listed` (`None` for the whole workspace), in that
/// listing's package scope and from `own`, [`target_diff`]'s for it: no copy and no
/// baseline, since the schema's reach run proved the unmutated suite on this
/// source; its tests narrowed to the nextest filterset `filter` when one is
/// given; its outcome files under `output`; and `cargo`, each passed on to
/// every cargo invocation as one `--cargo-arg`.
/// AN ARGV, NEVER A HARNESS, like [`cargo_mutants`]: the verdict is read back
/// by the caller.
///
/// # Errors
///
/// A `runner` that cannot be spawned.
pub fn cargo_mutant_in_place(
    host_env: &batten_ambient::host::HostEnv,
    (tree, runner): (&Path, &Path),
    (listed, own): (Option<&Path>, &Path),
    (name, filter): (&str, Option<&str>),
    (timeout, output): (std::time::Duration, &Path),
    cargo: &[String],
) -> Result<Outcome> {
    let args = cargo_mutants_argv(
        (listed, Some(own)),
        in_place_rest((name, filter), timeout, output, cargo),
    );
    let runner = runner.to_string_lossy();
    let ran = spawn_as(
        host_env,
        tree,
        Program::Command(&runner),
        &args,
        &[],
        runner_bound(host_env),
        Said::Streamed,
    )?;
    Ok(ran.outcome)
}

/// A unified diff of `file` that changes nothing and spans only its line
/// `line` (1-based) of `source`: as a hand-back's `--in-diff`, it lists the
/// mutants that touch that one line, and `--re` keeps the target among them.
/// `None` where `source` has no such line.
///
/// THE TARGET'S OWN LINE, NEVER ITS FILE OR THE BRANCH'S DIFF (CLOUD-2911):
/// cargo-mutants 27.1.0 applies neither `--re` nor `--exclude-re` to
/// field-deletion mutants, so a run over the branch's diff judged every
/// `delete field` mutant of it (lap 27: twelve extras a hand-back), and one
/// narrowed by `--file` still judged every one of the target's file. Measured
/// on `lease.rs` at bae4f5ddf: `--file` with the target's `--re` listed 19
/// field deletions, and this diff listed the target alone. Each extra was
/// built and run under the target's narrow filter, printed MISSED, and could
/// spend the target's bound. `--in-diff` keeps a mutant whose span touches a
/// changed line, so the line a mutant starts on is enough to keep a mutant
/// that spans several lines.
#[must_use]
pub fn target_diff(file: &str, source: &str, line: usize) -> Option<String> {
    let text = source.lines().nth(line.checked_sub(1)?)?;
    Some(format!(
        "diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n\
         @@ -{line},1 +{line},1 @@\n-{text}\n+{text}\n"
    ))
}

/// The arguments after `cargo_mutants_argv`'s own for one in-place run over
/// `name`, its tests narrowed to `filter` when one is given. The run's
/// `--in-diff` is [`target_diff`]'s, which already scopes it to the target's
/// file and line.
///
/// ALWAYS UNDER NEXTEST (CLOUD-2253): the filter is nextest's `-E`, and a
/// repository whose cargo-mutants defaults to `cargo test` handed it to
/// `cargo test`, which exits 1 on the unknown argument, and cargo-mutants
/// read that failed test run as the mutant CAUGHT. Every mutant is judged
/// under nextest ([`nextest_absent`] is asked first), so this one is too.
fn in_place_rest(
    (name, filter): (&str, Option<&str>),
    timeout: std::time::Duration,
    output: &Path,
    cargo: &[String],
) -> Vec<String> {
    let mut rest: Vec<String> = [
        "--in-place",
        "--test-tool",
        "nextest",
        "--baseline",
        "skip",
        "--test-workspace",
        "true",
        "--timeout",
    ]
    .map(String::from)
    .to_vec();
    rest.push(timeout.as_secs().max(1).to_string());
    rest.extend([
        String::from("--output"),
        output.to_string_lossy().into_owned(),
        String::from("--re"),
        exactly(name),
    ]);
    for arg in cargo {
        rest.extend([String::from("--cargo-arg"), arg.clone()]);
    }
    if let Some(filter) = filter {
        rest.extend([
            String::from("--"),
            String::from("-E"),
            filter.to_owned(),
            String::from("--no-tests=pass"),
        ]);
    }
    rest
}

/// cargo-mutants' exit read onto the house contract (§6): 0 every mutant
/// caught, 1 its usage error, 2 a missed mutant; 3 a timeout, 4 a failed
/// baseline, a signal or the bound decided nothing, so could not look.
#[must_use]
pub const fn cargo_exit(outcome: Outcome) -> crate::exit::ExitCode {
    use crate::exit::ExitCode;
    match outcome {
        Outcome::Passed => ExitCode::Success,
        Outcome::Failed(Some(1)) => ExitCode::Usage,
        Outcome::Failed(Some(2)) => ExitCode::Violation,
        Outcome::Failed(_) | Outcome::TimedOut => ExitCode::Internal,
    }
}

/// How a schema sweep's judging is spread: its workers, and how many cases
/// each one's nextest runs at once (`--test-threads`); `None` leaves that to
/// nextest, which runs one a core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judges {
    /// The judging workers, each a nextest run at a time.
    pub workers: usize,
    /// Each worker's concurrent cases.
    pub threads: Option<usize>,
}

/// How a schema sweep judges on `machine` when one running case's process
/// tree peaks at `case_mb`: as many cases at once as cores and available
/// memory both hold, on a worker a core but one, each worker's nextest
/// holding its share. `None` WHEN NOT EVEN ONE CASE FITS, as [`job_count`]
/// refuses: a run that can only be killed is could-not-look.
///
/// MEMORY BOUNDS IT, NEVER THE CORES ALONE (CLOUD-2253). It was a worker a core
/// but one, and each worker's nextest ran a case a core: twelve cases at once
/// on four cores, and on a 16 GB host with no swap the land's `mutate cargo`
/// was killed (137) with no other suite running. A worker builds nothing (the
/// schema is one build), so its cost is the cases it runs.
#[must_use]
pub fn judging_jobs(machine: Machine, case_mb: u64) -> Option<Judges> {
    let cores = machine.cores.max(1);
    let fit = usize::try_from(machine.memory_mb.checked_div(case_mb).unwrap_or(u64::MAX))
        .unwrap_or(usize::MAX);
    let slots = cores.min(fit);
    if slots == 0 {
        return None;
    }
    let workers = cores.saturating_sub(1).clamp(1, slots);
    Some(Judges {
        workers,
        threads: Some((slots / workers).max(1)),
    })
}

/// How many cargo-mutants jobs this machine holds (`--jobs`).
///
/// A job per core at most, and as many as disk and memory each have room for.
/// NOT HALF THE CORES: a mutant's build is the incremental rebuild of the one
/// crate it mutates, which is mostly serial (a lap measured 4.1 h of build to
/// 1.0 h of test), so one job leaves cores idle; the memory term is what keeps
/// parallel builds from oversubscribing.
///
/// `None` WHEN NOT EVEN ONE FITS (CLOUD-2882), never a forced one: a build
/// with no room for its target can only fail, and on #1276 a full disk failed
/// hand-back builds that were then recorded unviable. Refused, the caller says
/// so and judges nothing, which is could-not-look rather than a verdict.
#[must_use]
pub fn job_count(machine: Machine, cost: JobCost) -> Option<usize> {
    let fit = |have: u64, need: u64| {
        usize::try_from(have.checked_div(need).unwrap_or(u64::MAX)).unwrap_or(usize::MAX)
    };
    let jobs = machine
        .cores
        .max(1)
        .min(fit(machine.disk_headroom_mb, cost.disk_mb))
        .min(fit(machine.memory_mb, cost.memory_mb));
    (jobs > 0).then_some(jobs)
}

/// The headroom above `floor_mb` on the volume holding `at`, when it is too
/// small for one job of `disk_mb`; `None` when the job fits.
///
/// # Errors
///
/// The volume's free space cannot be read.
pub fn disk_short(
    host_env: &batten_ambient::host::HostEnv,
    at: &Path,
    disk_mb: u64,
    floor_mb: u64,
) -> Result<Option<u64>> {
    let free_mb = crate::prune::sampler(host_env, at.to_path_buf(), None)?()?;
    let headroom = free_mb.saturating_sub(floor_mb);
    let one = Machine {
        cores: 1,
        disk_headroom_mb: headroom,
        memory_mb: u64::MAX,
    };
    let cost = JobCost {
        disk_mb,
        memory_mb: 0,
    };
    Ok(job_count(one, cost).is_none().then_some(headroom))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// THE RUNNER REGISTRY IS READ FROM THE RUN'S ENVIRONMENT (AU30): a run
    /// declaring a registry gets it, and a run declaring none gets the empty
    /// one, whatever the process's own environment holds. Fails by: the read
    /// put back on the process slot, where neither run's declaration is set.
    #[test]
    fn the_runner_registry_is_the_runs_own() {
        let run = |env: batten_ambient::host::HostEnv| {
            crate::run_cache::ParseCache::off().with_host_env(env)
        };
        let declared =
            run(batten_ambient::host::HostEnv::default().set(RUNNERS, "cargo-mutants=src/*.rs"));
        assert_eq!(
            Registry::from_env(&declared).expect("parses"),
            Registry::parse("cargo-mutants=src/*.rs").expect("parses")
        );
        let undeclared = run(batten_ambient::host::HostEnv::default().unset(RUNNERS));
        assert_eq!(
            Registry::from_env(&undeclared).expect("parses"),
            Registry::default()
        );
    }

    /// Every declared runner row in this repository, one
    /// `ROW\t<path>\t<slug>\t<script>` line each, for `mise run
    /// fixtures:sed-oracle` to run real `sed` over (CLOUD-3135). The rows come
    /// from [`rows_of`], the census's own parser; the task never re-parses a
    /// source. Rust sources are cargo-mutants', so they are left out, as the
    /// declared runner leaves them.
    #[test]
    #[ignore = "run by `mise run fixtures:sed-oracle`, never in the suite"]
    fn dump_declared_rows() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("the workspace root");
        let mut out = crate::exec::stdout().lock();
        for path in crate::git::tracked_paths(&batten_ambient::host::HostEnv::default(), root)
            .expect("the tracked tree")
        {
            let rust = Path::new(&path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
            if path.starts_with("crates/") && rust {
                continue;
            }
            for row in rows_of(&batten_fsio::disk::Disk, root, &path) {
                writeln!(out, "ROW\t{path}\t{}\t{}", row.slug, row.script).expect("a row");
            }
        }
    }

    /// `--gate` SWEEPS ONLY THE NAMED GATES, AND REFUSES ONE THE SET LACKS
    /// (CLOUD-2904). Fails by: the selector ignored (every gate swept), a gate
    /// left in that was not named, the set's order lost, or an unknown name
    /// swept as nothing and read as a pass.
    #[test]
    fn a_gate_selector_narrows_the_set_and_refuses_a_name_it_lacks() -> Result<()> {
        let set = || ["a", "tracker-hygiene", "b"].map(String::from).to_vec();
        assert_eq!(
            selected_gates(set(), &[])?,
            set(),
            "no selector, the whole set"
        );
        assert_eq!(
            selected_gates(set(), &[String::from("tracker-hygiene")])?,
            ["tracker-hygiene"]
        );
        assert_eq!(
            selected_gates(set(), &[String::from("b"), String::from("a")])?,
            ["a", "b"],
            "the set's order"
        );
        let refused = selected_gates(set(), &[String::from("nope")])
            .err()
            .map_or_default(|why| why.to_string());
        assert!(refused.contains("`nope`"), "{refused}");
        Ok(())
    }

    /// EACH ROW NEXTEST COULD NOT JUDGE IS NAMED (CLOUD-3129). Fails by: the
    /// dropped rows folding back into the one aggregate `runner-absent`, so a
    /// gate whose rows never ran reads as enforced.
    #[test]
    fn a_row_nextest_could_not_judge_is_named() {
        let found = absent_runner_findings([
            ("report-only", "report-group-unfiltered", None),
            (
                "report-only",
                "report-no-lap-unread",
                Some(String::from("CLOUD-1")),
            ),
        ]);
        let named: Vec<(&str, Option<&str>)> = found
            .iter()
            .map(|finding| (finding.gate.as_str(), finding.slug.as_deref()))
            .collect();
        assert_eq!(
            named,
            [
                (NEXTEST, None),
                ("report-only", Some("report-group-unfiltered")),
                ("report-only", Some("report-no-lap-unread")),
            ]
        );
        assert!(
            found
                .iter()
                .all(|finding| finding.verdict == Verdict::RunnerAbsent)
        );
        assert_eq!(found[2].owner.as_deref(), Some("CLOUD-1"));
    }

    /// A SELECTION OVER ONE FUNCTION LISTS NO FIELD DELETION FROM ANOTHER
    /// (CLOUD-2904): cargo-mutants lists every `StructField` mutant of a file
    /// whatever was selected, so the listing keeps one only inside a function
    /// the other genres were selected from, in the same file.
    ///
    /// Fails by: the escaped field deletion kept, the selected function's own
    /// dropped, or one in another file of the same name kept.
    #[test]
    fn a_selection_over_one_function_lists_no_field_deletion_from_another() {
        let mutant = |genre: &str, file: &str, function: &str| {
            batten_facts::json::from_value::<schema::Listed>(batten_facts::json::json!({
                "name": format!("{file}: {genre} in {function}"),
                "file": file,
                "package": "p",
                "genre": genre,
                "replacement": "",
                "span": {"start": {"line": 1, "column": 1}, "end": {"line": 1, "column": 2}},
                "function": {"function_name": function, "return_type": ""},
            }))
            .expect("a listed mutant")
        };
        let kept = within_selection(vec![
            mutant("BinaryOperator", "a.rs", "chosen"),
            mutant(STRUCT_FIELD, "a.rs", "chosen"),
            mutant(STRUCT_FIELD, "a.rs", "elsewhere"),
            mutant(STRUCT_FIELD, "b.rs", "chosen"),
        ]);
        let names: Vec<&str> = kept.iter().map(|mutant| mutant.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "a.rs: BinaryOperator in chosen",
                "a.rs: StructField in chosen"
            ]
        );
    }

    /// A `policy:` SUITE IS THE MODULE'S OWN `test_` RULES (CLOUD-2904): the
    /// prefix names it and only a `.rego` path takes it, a bare `.rego` stays
    /// conftest's.
    ///
    /// Fails by: the prefix ignored, or a non-`.rego` path taken.
    #[test]
    fn a_policy_suite_judges_the_rule_the_row_names() {
        assert_eq!(
            Suite::declared("policy:p/m.rego"),
            Some(Suite::Policy {
                path: "p/m.rego".to_owned()
            })
        );
        assert_eq!(Suite::declared("policy:p/m.rs"), None);
        assert_eq!(
            Suite::declared("p/test_a.py"),
            Some(Suite::Pytest {
                path: "p/test_a.py".to_owned()
            })
        );
        assert_eq!(
            Suite::declared("p/a_test.py"),
            Some(Suite::Pytest {
                path: "p/a_test.py".to_owned()
            })
        );
        assert_eq!(Suite::declared("p/a.py"), None, "a py file no runner takes");
        assert_eq!(Suite::declared("p/a.txt"), None, "a path no runner takes");
        assert_eq!(
            Suite::declared("p/m.rego"),
            Some(Suite::Conftest {
                path: "p/m.rego".to_owned()
            })
        );
        assert_eq!(
            Suite::Policy {
                path: "p/m.rego".to_owned()
            }
            .path(),
            "p/m.rego"
        );
    }

    /// A module's mutant: `limit` was 3, the edit made it 4. `test_limit`
    /// observes it; `test_named` does not.
    const MUTANT: &str = "package batten.fixture\n\
                          import rego.v1\n\
                          limit := 4\n\
                          name := \"fixture\"\n\
                          test_named if { name == \"fixture\" }\n\
                          test_limit if { limit == 3 }\n";

    /// [`MUTANT`], compiled at `p/m.rego`.
    fn mutant() -> crate::policy::Bundle {
        crate::policy::compile(
            "fixture",
            &[("p/m.rego".to_owned(), MUTANT.to_owned())],
            &batten_facts::json::json!({}),
        )
        .unwrap()
    }

    /// [`MUTANT`] judged by one of its rules, in process.
    fn judged(rule: &str) -> Selection {
        policy_selection(&Ok(crate::policy::test_rule(
            &mutant(),
            "{}",
            "p/m.rego",
            rule,
        )))
    }

    /// A SURVIVOR'S LINE NAMES THE CASES THAT DO CATCH IT: a row naming the
    /// wrong case of a module reads as a gap in its cover until the right one
    /// is named (30 Dec: 112 rows named the module's first case).
    ///
    /// Fails by: a green case named as catching, a helper rule read as a case,
    /// or a case that could not be judged counted as one that caught.
    #[test]
    fn a_survivor_names_the_modules_cases_that_catch_it() {
        use crate::fsio::files::Files as _;
        let memory = batten_fsio::memory::Memory::default();
        let root = memory.scratch("survivor-cases");
        memory.create_dir_all(&root.join("p")).unwrap();
        memory
            .replace(&root.join("p/m.rego"), MUTANT.as_bytes())
            .unwrap();
        let cases = policy_cases(&memory, &root, "p/m.rego");
        assert_eq!(cases, ["test_named", "test_limit"]);

        let bundle = mutant();
        assert_eq!(
            catching(&cases, |rule| Ok(crate::policy::test_rule(
                &bundle, "{}", "p/m.rego", rule
            ))),
            ["test_limit"]
        );
        assert!(catching(&cases, |_| anyhow::bail!("no config")).is_empty());
        assert!(catching(&cases, |_| Ok(None)).is_empty());
    }

    /// ONLY A SURVIVOR A MODULE JUDGED OWES THE HINT, and it owes it every
    /// time: one answered from the record printed none (2 Jan).
    ///
    /// Fails by: a caught row judged again for nothing, a survivor of a Rust
    /// suite asked of a module, or a module's survivor answered from the record.
    #[test]
    fn only_a_survivor_its_module_judged_owes_the_hint() {
        let path = || String::from("p/m.rego");
        let survived = Verdict::Survived {
            want: String::from("test_named"),
        };
        let module = Suite::Policy { path: path() };
        assert_eq!(hinting_module(&survived, Some(&module)), Some("p/m.rego"));
        assert_eq!(hinting_module(&Verdict::Caught, Some(&module)), None);
        let rust = Suite::Cargo { path: path() };
        assert_eq!(hinting_module(&survived, Some(&rust)), None);
        assert_eq!(hinting_module(&survived, None), None);

        let recorded = [
            (String::from("lived"), survived.clone()),
            (String::from("died"), Verdict::Caught),
        ]
        .into();
        assert_eq!(replayable(&recorded, "lived", Some(&module)), None);
        assert_eq!(
            replayable(&recorded, "died", Some(&module)),
            Some(&Verdict::Caught)
        );
        assert_eq!(
            replayable(&recorded, "lived", Some(&rust)),
            Some(&survived),
            "a Rust suite's survivor is answered from the record"
        );
        assert_eq!(replayable(&recorded, "unrecorded", Some(&module)), None);
    }

    /// A `policy:` ROW IS JUDGED IN PROCESS, ONE RULE OF ONE MODULE
    /// (CLOUD-3136): the rule that observes the mutant kills it. NO CHILD CAN
    /// DECIDE IT, by type: `policy::test_rule` is handed a compiled bundle and
    /// no run, and every spawn needs one. A rule the module does not declare
    /// names no case; a load fault errored, never a pass.
    ///
    /// Fails by: a red rule read as ok, an absent rule selected, or a load
    /// fault read as reported.
    #[test]
    fn a_policy_suite_judges_one_rule_in_process() {
        let caught = judged("test_limit");
        assert_eq!(
            (caught.selected, caught.ok, caught.reach),
            (1, false, Reach::Reported),
            "the observing rule kills the mutant"
        );
        let absent = judged("test_absent");
        assert_eq!((absent.selected, absent.reach), (0, Reach::Reported));
        // A LIBRARY row (bundle 4's gap): the staged library text, compiled
        // alone, is caught by its own rule.
        let library =
            "package batten.library\nimport rego.v1\nreads := 4\ntest_reads if { reads == 3 }\n";
        let module = crate::policy::LIBRARY[0].0;
        assert!(crate::policy::is_library(module));
        let caught = policy_selection(&Ok(crate::policy::test_library_rule(
            module,
            library,
            "test_reads",
        )));
        assert_eq!((caught.selected, caught.ok), (1, false));
        assert_eq!(
            crate::policy::test_library_rule(module, library, "test_absent"),
            None
        );
        let faulted = policy_selection(&Err(anyhow::anyhow!("no config")));
        assert_eq!(
            (faulted.selected, faulted.ok, faulted.reach),
            (0, false, Reach::Errored)
        );
    }

    /// A PRESET ROW IS JUDGED FROM ITS STAGED DIRECTORY (CLOUD-3136): the
    /// binary embeds the preset, so only the staged text sees the mutant.
    ///
    /// Fails by: the embedded preset judged in place of the staged one.
    #[test]
    fn a_policy_suite_judges_a_preset_row_from_its_staged_directory() {
        let root = crate::scratch::scratch("preset-suite");
        let dir = root.join(crate::policy::PRESET_ROOT).join("fixture");
        std::fs::create_dir_all(&dir).unwrap();
        let module_text = |limit: u8| {
            format!(
                "package batten.fixture\nimport rego.v1\nlimit := {limit}\ntest_limit if {{ limit == 3 }}\n"
            )
        };
        // The staged tree holds the clean module; the sweep writes the mutant
        // to an overlay copy, as it does for every embedded source.
        std::fs::write(dir.join("a.rego"), module_text(3)).unwrap();
        std::fs::write(
            dir.join("b.rego"),
            "package batten.fixture\nimport rego.v1\ntest_other if { limit == 3 }\n",
        )
        .unwrap();
        let copy = root.join("overlay-a.rego");
        std::fs::write(&copy, module_text(4)).unwrap();
        let mut receipt = copy.as_os_str().to_owned();
        receipt.push(crate::preset::OVERLAY_READ);
        let module = format!("{}fixture/a.rego", crate::policy::PRESET_ROOT);
        let verdict = |rule, mutated| {
            policy_selection(&crate::policy::policy_rule_verdict(
                &crate::run_cache::ParseCache::off(),
                &root,
                &module,
                rule,
                mutated,
            ))
        };
        // ONE COMPILE, under the trophy's 10 ms: the staged module is clean, so
        // a judge reading it in place of the copy reads the row as passing.
        let unread = Path::new(&receipt).exists();
        let caught = verdict("test_limit", Some((module.as_str(), copy.as_path())));
        let receipted = Path::new(&receipt).exists();
        let _ = std::fs::remove_dir_all(&root);
        assert!(!unread, "no receipt before the copy is read");
        assert_eq!(
            (caught.selected, caught.ok),
            (1, false),
            "the overlay copy is judged, not the staged module"
        );
        assert!(receipted, "reading the copy leaves the sweep's receipt");
    }

    /// A ROW WHOSE RULE DOES NOT OBSERVE THE MUTATION SURVIVES (CLOUD-3136):
    /// the named rule still holds, so the row is one selected, ok case.
    ///
    /// Fails by: a green rule read as a kill.
    #[test]
    fn a_policy_suite_row_its_rule_does_not_observe_survives() {
        let survived = judged("test_named");
        assert_eq!(
            (survived.selected, survived.ok, survived.reach),
            (1, true, Reach::Reported)
        );
    }

    /// A sweep line reaches the supervisor the run names (AU30): written
    /// through [`advance!`] under a task id stated only on the run's
    /// environment, it lands in that task's `sig` field, and a run naming no
    /// task advances none. The record sits in the git directory of the
    /// repository the run stands in (task 58), the case's own.
    ///
    /// Fails by: the supervisor read from the process's environment, which
    /// names no such task, so the line never reaches the record.
    #[test]
    fn a_sweep_line_reaches_the_supervisor_the_run_names() {
        use batten_ambient::host::HostEnv;
        use batten_facts::lap_probe::TASK_PID;
        use std::io::Write as _;
        const TASK: &str = "4000002905";
        let repo = crate::fixture_root::fixture_root("a_sweep_line_reaches_the_supervisor");
        std::fs::write(repo.join("a"), "a").unwrap();
        crate::gitwrite::commit_paths(&repo, &["a".to_owned()], "fixture").unwrap();
        let git_dir = crate::git::store_git_dir(&HostEnv::default(), &repo).unwrap();
        crate::task::register(
            &batten_fsio::disk::Disk,
            &git_dir,
            "probe",
            TASK,
            "mutant:changed",
            1,
        );
        let say = |env: HostEnv, line: &str| {
            let cache = crate::run_cache::ParseCache::off()
                .with_host_env(env)
                .with_cwd(&repo)
                .unwrap();
            let mut out = Vec::new();
            advance!(&cache, &mut out, "mutate sweep: {line}").unwrap();
            out
        };
        let unnamed = say(HostEnv::default().unset(TASK_PID), "unnamed");
        let after_unnamed =
            crate::task::read_field(&batten_fsio::disk::Disk, &git_dir, TASK, "sig");
        let named = say(HostEnv::default().set(TASK_PID, TASK), "named");
        let after_named = crate::task::read_field(&batten_fsio::disk::Disk, &git_dir, TASK, "sig");
        assert_eq!(unnamed, b"mutate sweep: unnamed\n");
        assert_eq!(named, b"mutate sweep: named\n");
        assert_eq!(
            after_unnamed.as_deref(),
            Some(""),
            "a run naming no task advanced one"
        );
        assert_eq!(after_named.as_deref(), Some("mutate sweep: named"));
    }

    /// EVERY SWEEP LINE SAYS THE STEP ADVANCED (CLOUD-2789): a census of the
    /// sweep's own sources, so a stage that reports to the log through any
    /// writer but [`advance!`] is refused here rather than found as a lap
    /// cancelled while it was still working (add313832: 204 declared rows over
    /// 9,754 s, none of them seen by the self-stall arm).
    ///
    /// Two shapes are refused, in the production half of each file: a write
    /// whose format opens `mutate sweep` or `mutate schema`, and a `"{}"`
    /// write of one of the functions that build such a line.
    ///
    /// Fails by: any of those lines written with `write!`/`writeln!`, which
    /// leaves the stamp the stall arm reads where it was.
    #[test]
    fn every_sweep_line_says_the_step_advanced() {
        let literal =
            regex::Regex::new(r#"write(?:ln)?!\(\s*[^,]+,\s*"mutate (?:schema|sweep)"#).unwrap();
        let built = regex::Regex::new(
            r#"write(?:ln)?!\(\s*[^,]+,\s*"\{\}",\s*(?:untraced_line|reach_starts_line|control_red_lines|stable_line|[\w.]*hang_line|tally\.line)\("#,
        )
        .unwrap();
        for (name, source) in [
            ("mutate.rs", include_str!("mutate.rs")),
            ("mutate/schema.rs", include_str!("mutate/schema.rs")),
        ] {
            let production = source
                .find("\nmod tests {")
                .map_or(source, |cut| &source[..cut]);
            let unsaid: Vec<usize> = literal
                .find_iter(production)
                .chain(built.find_iter(production))
                .map(|found| production[..found.start()].lines().count() + 1)
                .collect();
            assert!(
                unsaid.is_empty(),
                "{name}: a sweep line written without advance! at line(s) {unsaid:?}"
            );
        }
    }

    /// A `mutate cargo` pass key moves with every input a verdict hangs on and
    /// with nothing else (CLOUD-2253, C7).
    ///
    /// Fails by: a test file outside the patch left out of the key, so a lap
    /// that deleted the case killing a mutant answers from the record; the
    /// patch, the shard, the engine or the build output's absence ignored; or
    /// a build under `target/` moving the key so no lap ever hits.
    #[test]
    fn a_cargo_pass_key_moves_with_the_tree_the_patch_the_scope_and_the_engine() {
        let files = batten_fsio::memory::Memory::new();
        let root = files.scratch("mutate-cargo-pass-key");
        let write = |at: &Path, text: &str| {
            files.create_dir_all_at(at.parent().unwrap()).unwrap();
            files.write_at(at, text).unwrap();
        };
        write(&root.join("src/lib.rs"), "pub fn one() -> u8 { 1 }\n");
        write(&root.join("tests/it.rs"), "#[test] fn t() {}\n");
        // OUTSIDE THE TREE, where the sweep writes it, so the patch is keyed
        // as itself and not as one more file of the tree.
        let diff = files
            .scratch("mutate-cargo-pass-key-diff")
            .join("change.diff");
        write(&diff, "+pub fn one() -> u8 { 1 }\n");
        let none = |_: &str| None;
        let shard = |name: &str| (name == SHARD).then(|| String::from("1/2"));
        let key = |scheme: u32, env: &dyn Fn(&str) -> Option<String>| {
            cargo_pass_key(&files, &root, Some(&diff), scheme, env).unwrap()
        };
        let first = key(1, &none);
        assert_eq!(first, key(1, &none), "the same inputs key alike");
        write(&root.join("target/debug/out"), "built");
        assert_eq!(first, key(1, &none), "build output is not an input");
        assert_ne!(first, key(1, &shard), "the shard is an input");
        // NO ENGINE (CLOUD-3033): only the scheme stands for how it judges.
        assert_ne!(first, key(2, &none), "the scheme is an input");
        let whole = cargo_pass_key(&files, &root, None, 1, &none).unwrap();
        assert_ne!(first, whole, "a change and the workspace are two scopes");
        write(&diff, "+pub fn one() -> u8 { 2 }\n");
        let moved_patch = key(1, &none);
        assert_ne!(first, moved_patch, "the patch is an input");
        write(&root.join("tests/it.rs"), "");
        assert_ne!(
            moved_patch,
            key(1, &none),
            "a case outside the patch is an input"
        );
    }

    #[cfg(test)]
    /// A kept run's stderr is shown nowhere; a captured or streamed one's is.
    ///
    /// Fails by: a kept run echoing its output again, the volume that had `hk`
    /// killed for memory on #1276, or a captured run going silent.
    #[test]
    fn only_a_kept_run_is_shown_nowhere() {
        assert_eq!(Said::Kept.stderr_echo(), Echo::Quiet);
        assert_eq!(Said::Captured.stderr_echo(), Echo::Shown);
        assert_eq!(Said::Streamed.stderr_echo(), Echo::Shown);
    }

    /// A SWEEP SCRUBS WHAT ITS RUN HANDS ITS CHILD, NOT WHAT THE PROCESS
    /// HOLDS (CLOUD-2904 AU30): the inherited names are the run's environment,
    /// stated names included, and none the process slot alone states.
    ///
    /// Fails by: `inherited` reading the process slot, so a run's scrub list
    /// carried another run's names and missed its own.
    #[test]
    fn the_inherited_names_are_the_runs_own() {
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("NEXTEST_PROFILE", "run");
        let names = inherited(&run);
        assert_eq!(names, vec!["NEXTEST_PROFILE".to_owned()]);
    }

    /// A SWEEP'S BOUNDS ARE THE RUN'S (27 Dec, CLOUD-2904 AU30): the runner and
    /// build timeouts are read from the environment the run hands in, whatever
    /// the process's environment states.
    ///
    /// Fails by: `runner_bound` or `build_bound` reading the process slot — the
    /// run's stated bound is then the process's.
    #[test]
    fn a_sweeps_bounds_are_read_from_the_runs_environment() {
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("BATTEN_MUTATE_RUNNER_TIMEOUT", "7")
            .set("BATTEN_MUTATE_BUILD_TIMEOUT", "11");
        let (runner, build) = (runner_bound(&run), build_bound(&run));
        assert_eq!(runner, std::time::Duration::from_secs(7));
        assert_eq!(build, std::time::Duration::from_secs(11));
    }

    /// The staged copy is trusted, beside whatever the caller already trusted.
    ///
    /// Fails by: the staged root dropped, or an inherited list replaced.
    #[test]
    fn the_staged_copy_is_trusted_beside_what_was_inherited() {
        let staged = Path::new("/repo/target/mutate");
        assert_eq!(
            trusted_staged(staged, None).1,
            "/repo/target/mutate".to_owned()
        );
        assert_eq!(
            trusted_staged(staged, Some(String::from("/a"))).1,
            "/a:/repo/target/mutate".to_owned()
        );
        assert_eq!(
            trusted_staged(staged, Some(String::new())).1,
            "/repo/target/mutate"
        );
    }

    /// A quiet stream reaches its file alone; a shown one also reaches stderr.
    ///
    /// Fails by: stdout echoed again, which put every mutant's diff in the gate
    /// log, or stderr hidden, which left a long build showing nothing.
    #[test]
    fn only_a_shown_stream_reaches_stderr() {
        let path = crate::scratch::scratch("sinks").join("sink");
        let file = || fs::File::create(&path).unwrap(); // stream: a test's sink
        assert_eq!(sinks_of(file(), Echo::Quiet).len(), 1);
        assert_eq!(sinks_of(file(), Echo::Shown).len(), 2);
        let _removed = fs::remove_file(&path);
    }

    const COST: JobCost = JobCost {
        disk_mb: 2_000,
        memory_mb: 3_000,
    };

    fn machine(cores: usize, disk_headroom_mb: u64, memory_mb: u64) -> Machine {
        Machine {
            cores,
            disk_headroom_mb,
            memory_mb,
        }
    }

    /// Fails by: the cores divided, or any term ignored.
    #[test]
    fn the_scarcest_resource_sizes_the_jobs() {
        assert_eq!(job_count(machine(8, 100_000, 100_000), COST), Some(8));
        assert_eq!(job_count(machine(8, 6_000, 100_000), COST), Some(3));
        assert_eq!(job_count(machine(8, 100_000, 6_000), COST), Some(2));
        assert_eq!(job_count(machine(8, 2_000, 3_000), COST), Some(1));
    }

    /// A machine without room for one job is refused, never forced one
    /// (CLOUD-2882): on #1276 a forced build on a full disk recorded mutants
    /// unviable.
    ///
    /// Fails by: a forced job on a disk or memory one megabyte short, zero
    /// cores read as zero jobs, or a zero cost dividing by zero.
    #[test]
    fn a_starved_machine_is_refused_a_job() {
        assert_eq!(job_count(machine(1, 0, 0), COST), None);
        assert_eq!(job_count(machine(4, 1_999, 100_000), COST), None);
        assert_eq!(job_count(machine(4, 100_000, 2_999), COST), None);
        assert_eq!(job_count(machine(0, 100_000, 100_000), COST), Some(1));
        let free = JobCost {
            disk_mb: 0,
            memory_mb: 0,
        };
        assert_eq!(job_count(machine(6, 0, 0), free), Some(6));
    }

    /// Fails by: a volume with room read as short, or one without room read
    /// as fitting, or the floor not taken from the headroom.
    #[test]
    fn a_disk_too_small_for_one_job_is_short() {
        let here = std::env::temp_dir();
        assert_eq!(
            disk_short(
                &batten_ambient::host::HostEnv::default().sealed(),
                &here,
                0,
                0
            )
            .unwrap(),
            None
        );
        assert!(
            disk_short(
                &batten_ambient::host::HostEnv::default().sealed(),
                &here,
                u64::MAX,
                0
            )
            .unwrap()
            .is_some()
        );
        assert_eq!(
            disk_short(
                &batten_ambient::host::HostEnv::default().sealed(),
                &here,
                1,
                u64::MAX
            )
            .unwrap(),
            Some(0)
        );
    }

    /// Fails by: a source outside the root, or the root itself, given an overlay
    /// path, or the path not mirroring the source under the root.
    #[test]
    fn an_overlay_mirrors_only_the_sources_under_its_root() {
        let overlay = Overlay {
            root: String::from("crates/x/presets"),
            roots: Vec::new(),
            env: String::from("X_OVERLAY"),
            features: String::from("overlay"),
            dir: PathBuf::from("/t/mutate-overlay"),
        };
        assert_eq!(
            overlay.path_of("crates/x/presets/git/a.rego"),
            Some(PathBuf::from("/t/mutate-overlay/git/a.rego"))
        );
        assert_eq!(overlay.path_of("crates/x/presetsy/a.rego"), None);
        assert_eq!(overlay.path_of("crates/x/presets"), None);
        assert_eq!(overlay.path_of("policy/a.rego"), None);
        // A FURTHER ROOT'S COPY IS AT ITS WHOLE REPOSITORY PATH (CLOUD-2253),
        // the spelling `preset::library_text` reads.
        let overlay = Overlay {
            roots: vec![String::from("crates/x/library")],
            ..overlay
        };
        assert_eq!(
            overlay.path_of("crates/x/library/r.rego"),
            Some(PathBuf::from("/t/mutate-overlay/crates/x/library/r.rego"))
        );
        assert_eq!(
            overlay.path_of("crates/x/presets/git/a.rego"),
            Some(PathBuf::from("/t/mutate-overlay/git/a.rego"))
        );
        assert_eq!(overlay.path_of("crates/x/libraryz/r.rego"), None);
        assert_eq!(overlay.path_of("crates/x/library"), None);
    }

    /// Fails by: a pytest suite counted as declaring no case, so a filter that
    /// selects every one of them is never refused as naming every case.
    #[test]
    fn a_pytest_suite_counts_its_cases() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("mutate-pytest-total");
        memory.create_dir_all_at(root.join("tests")).unwrap();
        memory.write_at(
            root.join("tests/test_gate.py"),
            "def test_one():\n    pass\n\n    def test_nested():\n        pass\n\ndef helper():\n    pass\n",
        )
        .unwrap();
        let suite = Suite::Pytest {
            path: String::from("tests/test_gate.py"),
        };
        assert_eq!(total_cases(&memory, &root, &suite), 2);
    }

    /// Fails by: a missed mutant read as anything but a violation, or a timeout
    /// or failed baseline read as a verdict.
    #[test]
    fn cargo_mutants_exits_read_onto_the_contract() {
        use crate::exit::ExitCode;
        assert_eq!(cargo_exit(Outcome::Passed), ExitCode::Success);
        assert_eq!(cargo_exit(Outcome::Failed(Some(1))), ExitCode::Usage);
        assert_eq!(cargo_exit(Outcome::Failed(Some(2))), ExitCode::Violation);
        for undecided in [
            Outcome::Failed(Some(3)),
            Outcome::Failed(Some(4)),
            Outcome::Failed(None),
            Outcome::TimedOut,
        ] {
            assert_eq!(cargo_exit(undecided), ExitCode::Internal, "{undecided:?}");
        }
    }

    /// Fails by: a diff written, or a count answered, for a change
    /// cargo-mutants owns no source of; or an owned change left unwritten.
    #[test]
    fn only_a_change_cargo_mutants_owns_is_written() {
        let root = fixture("cargo-run-unowned");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(&root, "src/a.rs", "fn a() {}\n");
        put(&root, "notes.txt", "one\n");
        crate::gitwrite::commit_paths(
            &root,
            &[String::from("src/a.rs"), String::from("notes.txt")],
            "base",
        )
        .expect("commit");
        put(&root, "notes.txt", "two\n");
        let registry = Registry::parse("cargo-mutants=src/*.rs").expect("parses");
        let diff = root.join("state").join("change.diff");
        assert_eq!(
            write_change(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root,
                &registry,
                "HEAD",
                &diff
            )
            .expect("judged"),
            None
        );
        assert!(!diff.exists(), "no diff is written for nothing to run");
        put(&root, "src/a.rs", "fn a() { b() }\n");
        assert_eq!(
            write_change(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &root,
                &registry,
                "HEAD",
                &diff
            )
            .expect("judged"),
            Some(1)
        );
        let written = crate::fsio::stream::source_text(&diff).expect("written");
        assert!(
            written.contains("src/a.rs") && written.contains("+fn a() { b() }"),
            "{written}"
        );
    }

    /// A sweep judges on a core each but one, and never more cases at once
    /// than available memory holds at one case's declared peak (CLOUD-2253).
    ///
    /// Fails by: the count read off the cores alone, which ran three workers
    /// of four cases each into a 16 GB host's OOM kill (137); a worker's
    /// nextest left a case a core; or a host where no case fits judged
    /// anyway, where its run could only be killed.
    #[test]
    fn a_sweep_judges_as_many_cases_as_cores_and_memory_both_hold() {
        let on = |cores, memory_mb| Machine {
            cores,
            disk_headroom_mb: 0,
            memory_mb,
        };
        let judges = |workers, threads| {
            Some(Judges {
                workers,
                threads: Some(threads),
            })
        };
        let ample = 64_000;
        assert_eq!(judging_jobs(on(4, ample), 1_000), judges(3, 1));
        assert_eq!(judging_jobs(on(2, ample), 1_000), judges(1, 2));
        assert_eq!(judging_jobs(on(1, ample), 1_000), judges(1, 1));
        assert_eq!(judging_jobs(on(0, ample), 1_000), judges(1, 1));
        assert_eq!(judging_jobs(on(16, ample), 1_000), judges(15, 1));
        // MEMORY, NOT CORES: 9 GB at 4 GB a case holds two of four cores' cases.
        assert_eq!(judging_jobs(on(4, 9_000), 4_000), judges(2, 1));
        assert_eq!(judging_jobs(on(16, 9_000), 4_000), judges(2, 1));
        assert_eq!(judging_jobs(on(4, 4_000), 4_000), judges(1, 1));
        assert_eq!(judging_jobs(on(4, 3_999), 4_000), None);
        // EVERY CASE AT ONCE STAYS INSIDE MEMORY, threads included.
        for (cores, memory_mb, case_mb) in
            [(4, 16_000, 1_500), (32, 20_000, 900), (3, 10_000, 3_000)]
        {
            let Judges { workers, threads } =
                judging_jobs(on(cores, memory_mb), case_mb).expect("one fits");
            let at_once = workers * threads.expect("bounded");
            assert!(
                at_once as u64 * case_mb <= memory_mb,
                "{cores} {memory_mb} {case_mb}"
            );
            assert!(at_once <= cores.max(1), "{cores} {memory_mb} {case_mb}");
        }
    }

    /// A handed-back mutant is selected by its whole name and nothing else.
    #[test]
    fn a_name_is_matched_whole_and_literally() {
        assert_eq!(
            exactly("src/a.rs:3:5: replace a -> u8 with 0"),
            "^src/a\\.rs:3:5: replace a \\-> u8 with 0$"
        );
        assert_eq!(exactly("a|b(c)"), "^a\\|b\\(c\\)$");
    }

    /// An in-place run names its target, its bound and its filter, the filter
    /// only when there is one, and no `--file`: its `--in-diff` is the
    /// target's own line ([`target_diff`]).
    ///
    /// Fails by: a `--file` added back (which widens the run to every field
    /// deletion of the file), the filter passed without its `--`, the
    /// target's name or bound misplaced, or the test tool left to the
    /// repository, under which `cargo test` refused `-E` as a kill.
    #[test]
    fn an_in_place_run_names_its_target_and_no_file() {
        let output = Path::new("/o");
        let bound = std::time::Duration::from_secs(9);
        let name = "crates/a/src/b.rs:3:5: delete field x from struct C expression in d";
        let cargo = [String::from("--target-dir"), String::from("/t")];
        let rest = in_place_rest((name, Some("test(=t)")), bound, output, &cargo);
        assert!(!rest.iter().any(|arg| arg == "--file"), "{rest:?}");
        // NEXTEST, WHATEVER THE REPOSITORY'S DEFAULT: the filter is its `-E`.
        let at = rest.iter().position(|arg| arg == "--test-tool").unwrap();
        assert_eq!(rest[at + 1], "nextest");
        assert_eq!(
            rest[rest.len() - 4..],
            ["--", "-E", "test(=t)", "--no-tests=pass"]
        );
        let at = rest.iter().position(|arg| arg == "--re").unwrap();
        assert_eq!(rest[at + 1], exactly(name));
        let at = rest.iter().position(|arg| arg == "--timeout").unwrap();
        assert_eq!(rest[at + 1], "9");
        // EACH CARGO ARGUMENT ITS OWN `--cargo-arg`, ahead of the filter's `--`.
        let at = rest.iter().position(|arg| arg == "--target-dir").unwrap();
        assert_eq!(rest[at - 1], "--cargo-arg");
        assert_eq!(rest[at + 1..at + 3], ["--cargo-arg", "/t"]);
        assert!(at < rest.iter().position(|arg| arg == "--").unwrap());
        let bare = in_place_rest((": no path", None), bound, output, &[]);
        assert!(!bare.iter().any(|arg| arg == "--"), "{bare:?}");
        assert!(!bare.iter().any(|arg| arg == "--cargo-arg"), "{bare:?}");
    }

    /// A hand-back's run reads its listing's package scope and its own diff:
    /// a whole-tree hand-back runs under `--workspace` from its own line, one
    /// over a change from its own line in the change's scope, and a listing
    /// is unchanged (CLOUD-2849, CLOUD-2911).
    ///
    /// Fails by: a whole-tree hand-back run without `--workspace` (9675af017,
    /// where cargo-mutants' own package choice left a consumer's member
    /// crates out), the change's diff run in place of the target's, or a
    /// `--workspace` added to a run over a change.
    #[test]
    fn a_handback_runs_in_its_listings_scope_from_its_own_line() {
        let (change, own) = (Path::new("/c.diff"), Path::new("/t.diff"));
        let rest = || [String::from("--re"), String::from("^x$")];
        assert_eq!(
            cargo_mutants_argv((None, Some(own)), rest()),
            [
                "mutants",
                "--workspace",
                "--in-diff",
                "/t.diff",
                "--re",
                "^x$"
            ]
        );
        assert_eq!(
            cargo_mutants_argv((Some(change), Some(own)), rest()),
            ["mutants", "--in-diff", "/t.diff", "--re", "^x$"]
        );
        assert_eq!(
            cargo_mutants_argv((None, None), rest()),
            ["mutants", "--workspace", "--re", "^x$"]
        );
        assert_eq!(
            cargo_mutants_argv((Some(change), None), rest()),
            ["mutants", "--in-diff", "/c.diff", "--re", "^x$"]
        );
    }

    /// A target's diff changes nothing and spans its one line, under the
    /// file's own path; a line the source does not hold has none.
    ///
    /// Fails by: the hunk off by one (a 0-based `nth`), spanning more than
    /// the line, naming another line's text, or a line 0 or past the end
    /// answered with a diff cargo-mutants would refuse or misread.
    #[test]
    fn a_targets_diff_spans_its_own_line_alone() {
        let source = "fn f() {\n    let c = C { x: 1, y: 2 };\n    let d = C { x: 3, y: 4 };\n}\n";
        assert_eq!(
            target_diff("crates/a/src/b.rs", source, 2).as_deref(),
            Some(
                "diff --git a/crates/a/src/b.rs b/crates/a/src/b.rs\n\
                 --- a/crates/a/src/b.rs\n+++ b/crates/a/src/b.rs\n\
                 @@ -2,1 +2,1 @@\n\
                 -    let c = C { x: 1, y: 2 };\n\
                 +    let c = C { x: 1, y: 2 };\n"
            )
        );
        assert_eq!(target_diff("b.rs", source, 0), None);
        assert_eq!(target_diff("b.rs", source, 5), None);
        assert!(target_diff("b.rs", source, 4).is_some_and(|diff| diff.ends_with("-}\n+}\n")));
    }

    /// Fails by: the first field read, kilobytes reported as megabytes.
    #[test]
    fn available_memory_is_read_in_megabytes() {
        let meminfo =
            "MemTotal:       16384000 kB\nMemFree:  100 kB\nMemAvailable:    8192000 kB\n";
        assert_eq!(mem_available_mb(meminfo), Some(8_000));
        assert_eq!(mem_available_mb("MemTotal: 1 kB\n"), None);
    }

    /// Fails by: usage ignored, v1 not read, or v1's unbounded limit taken as
    /// one; the mount's root read in place of the process's own nested group,
    /// whose 14,338 MB limit a 16 GB host's sweep then ran past (137); an
    /// ancestor's tighter limit ignored; or reclaimable cache, inactive or
    /// active, counted as used.
    #[test]
    fn the_cgroup_limit_is_what_remains_of_it() {
        let v2 = crate::scratch::scratch("mutate-cgroup-v2");
        std::fs::write(v2.join("memory.max"), format!("{}\n", 10u64 << 30)).unwrap();
        std::fs::write(v2.join("memory.current"), format!("{}\n", 4u64 << 30)).unwrap();
        assert_eq!(cgroup_remaining_mb(&v2, "0::/\n"), Some(6 * 1024));
        // INACTIVE CACHE IS FREE: 3 GB of the 4 used is reclaimable.
        std::fs::write(
            v2.join("memory.stat"),
            format!("anon 1\ninactive_file {}\n", 3u64 << 30),
        )
        .unwrap();
        assert_eq!(cgroup_remaining_mb(&v2, "0::/\n"), Some(9 * 1024));
        // THE OWN GROUP, NESTED, AND THE TIGHTEST LEVEL ALONG IT.
        let nested = v2.join("outer/inner");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("memory.max"), format!("{}", 2u64 << 30)).unwrap();
        std::fs::write(nested.join("memory.current"), format!("{}", 1u64 << 30)).unwrap();
        assert_eq!(cgroup_remaining_mb(&v2, "0::/outer/inner\n"), Some(1024));
        std::fs::write(v2.join("outer/memory.max"), "max").unwrap();
        assert_eq!(cgroup_remaining_mb(&v2, "0::/outer/inner\n"), Some(1024));

        let v1 = crate::scratch::scratch("mutate-cgroup-v1");
        let own = v1.join("memory/process_api/bash");
        std::fs::create_dir_all(&own).unwrap();
        let unbounded = "9223372036854771712";
        std::fs::write(v1.join("memory/memory.limit_in_bytes"), unbounded).unwrap();
        std::fs::write(
            v1.join("memory/memory.usage_in_bytes"),
            (1u64 << 30).to_string(),
        )
        .unwrap();
        let path = "9:pids:/x\n4:memory:/process_api/bash\n0::/\n";
        assert_eq!(
            cgroup_remaining_mb(&v1, path),
            None,
            "only the root, unbounded"
        );
        std::fs::write(own.join("memory.limit_in_bytes"), (14u64 << 30).to_string()).unwrap();
        std::fs::write(own.join("memory.usage_in_bytes"), (11u64 << 30).to_string()).unwrap();
        std::fs::write(
            own.join("memory.stat"),
            format!("cache 1\ntotal_inactive_file {}\n", 4u64 << 30),
        )
        .unwrap();
        assert_eq!(
            cgroup_remaining_mb(&v1, path),
            Some(7 * 1024),
            "the nested limit"
        );
        // ACTIVE FILE PAGES ARE RECLAIMED TOO: 4 GB inactive and 5 GB active.
        std::fs::write(
            own.join("memory.stat"),
            format!(
                "total_inactive_file {}\ntotal_active_file {}\n",
                4u64 << 30,
                5u64 << 30
            ),
        )
        .unwrap();
        assert_eq!(
            cgroup_remaining_mb(&v1, path),
            Some(12 * 1024),
            "every file page"
        );
        assert_eq!(
            cgroup_remaining_mb(&v1, "4:memory:/\n"),
            None,
            "the root alone"
        );
        std::fs::write(v2.join("memory.max"), (1_u64 << 50).to_string()).unwrap();
        assert_eq!(cgroup_remaining_mb(&v2, "0::/\n"), None);
    }

    /// Fails by: the first status line reported instead of the last, or a
    /// non-status line (a case's own output) taken for one, or the whole line
    /// reported rather than a pointer to it (CLOUD-2206).
    /// Fails by: nextest 0.9.152's `(k/n)` counter, or its padded `( 3/12)`
    /// form, read as the binary so the pointer drops the case (CLOUD-2992).
    #[test]
    fn a_counted_status_line_still_names_its_case() {
        assert_eq!(
            stopped_at("        TIMEOUT [  60.000s] (1/2) fix tests::pins\n").as_deref(),
            Some("TIMEOUT [ 60.000s] fix tests::pins")
        );
        let slow = "        SLOW [> 60.000s] (1/2) fix tests::pins\n";
        assert_eq!(
            stopped_at(&format!(
                "{slow}        PASS [   0.004s] (2/2) fix tests::runs\n"
            ))
            .as_deref(),
            Some("SLOW [> 60.000s] fix tests::pins")
        );
        assert_eq!(
            stopped_at(&format!(
                "{slow}        PASS [  70.000s] (1/2) fix tests::pins\n        \
                 START [         ] (2/2) fix tests::runs\n"
            ))
            .as_deref(),
            Some("START [ ] fix tests::runs")
        );
        assert_eq!(
            stopped_at("        TIMEOUT [  60.000s] ( 3/12) fix tests::pins\n").as_deref(),
            Some("TIMEOUT [ 60.000s] fix tests::pins")
        );
    }

    #[test]
    fn a_timed_out_suite_names_where_it_stopped() {
        let output = "   Compiling batten v0.0.217 (/w)\n    Finished `test` profile\n        \
                      SLOW [> 890.000s] batten::it preapprove::a_case and more words\n\
                      a case's own stderr line\n";
        assert_eq!(
            stopped_at(output).as_deref(),
            Some("SLOW [> 890.000s] batten::it preapprove::a_case")
        );
        assert_eq!(stopped_at("no status here\n"), None);
        // A sibling's later `PASS` does not hide the case that hung.
        let parallel = "        SLOW [> 890.000s] batten::it hung::case\n        \
                        PASS [   0.400s] batten::it quick::case\n";
        assert_eq!(
            stopped_at(parallel).as_deref(),
            Some("SLOW [> 890.000s] batten::it hung::case")
        );
        assert_eq!(
            stopped_at("   Compiling a v1\n        START [ 1/1] x::y\n").as_deref(),
            Some("START [ 1/1] x::y")
        );
        // A case marked slow that then finished is not where the run stopped.
        let finished = "        SLOW [> 60.000s] it a::case\n        \
                        PASS [  70.000s] it a::case\n        \
                        START [ 2/2] it b::case\n";
        assert_eq!(
            stopped_at(finished).as_deref(),
            Some("START [ 2/2] it b::case")
        );
        // A case nextest killed is where the run stopped, whatever follows it.
        let killed = "        TIMEOUT [ 120.000s] it a::case\n        \
                      PASS [   0.100s] it b::case\n";
        assert_eq!(
            stopped_at(killed).as_deref(),
            Some("TIMEOUT [ 120.000s] it a::case")
        );
    }

    /// Fails by: an inherited `NEXTEST_*` variable left on a nextest child, so
    /// `NEXTEST_RETRIES` reads a killing case's flaky pass as a survivor; one the
    /// env sets itself removed; or a child that names no profile (the consumer's
    /// own `command` runner) scrubbed.
    #[test]
    fn an_env_naming_nextest_scrubs_every_inherited_nextest_variable() {
        let inherited = [
            "NEXTEST_RETRIES",
            "NEXTEST_PROFILE",
            "PATH",
            "NEXTEST_STATUS_LEVEL",
        ]
        .map(String::from);
        let env = suite_env(
            &batten_ambient::host::HostEnv::default(),
            Path::new("/repo"),
        );
        assert_eq!(
            scrubbed(inherited.clone(), &env),
            ["NEXTEST_RETRIES", "NEXTEST_STATUS_LEVEL"]
        );
        assert!(scrubbed(inherited.clone(), &[]).is_empty());
        assert!(
            scrubbed(inherited, &[(String::from("PATH"), String::from("/bin"))]).is_empty(),
            "an env setting only PATH names no profile, so nothing is scrubbed"
        );
    }

    /// A SUITE RUN INHERITS NO `NEXTEST_*` OR `MUTANT_*` (U1), though its env
    /// names no profile: the schema names its profile by argument.
    ///
    /// NOR THE SUPERVISOR'S COUNTERS (#1276, 10–11 Dec): a lap's stage that
    /// seeds inline counts its own cases alone, because the seed's suite never
    /// inherits `BATTEN_TASK_PID` or `BATTEN_STEP` to write the stage's row.
    ///
    /// Fails by: `mutant:rust`'s `NEXTEST_PROFILE` or `NEXTEST_RETRIES` left on
    /// a reach or judge run, a `MUTANT_*` reaching the cases, a counter
    /// variable reaching them, one the env sets itself removed, or an
    /// unrelated variable removed.
    #[test]
    fn a_suite_run_inherits_no_nextest_or_mutant_variable() {
        let inherited = [
            "NEXTEST_PROFILE",
            "NEXTEST_RETRIES",
            "MUTANT_JOB_DISK_MB",
            "PATH",
            "BATTEN_MUTANT_RECORD",
            "TMPDIR",
            schema::ACTIVE,
            crate::step::TASK_PID,
            crate::lap_counts::STEP,
        ]
        .map(String::from);
        assert_eq!(
            suite_scrubbed(inherited.clone(), &[]),
            [
                "NEXTEST_PROFILE",
                "NEXTEST_RETRIES",
                "MUTANT_JOB_DISK_MB",
                schema::ACTIVE,
                crate::step::TASK_PID,
                crate::lap_counts::STEP,
            ]
        );
        let env = [
            (String::from("NEXTEST_RETRIES"), String::from("0")),
            (String::from(schema::ACTIVE), String::from("none")),
        ];
        assert_eq!(
            suite_scrubbed(inherited, &env),
            [
                "NEXTEST_PROFILE",
                "MUTANT_JOB_DISK_MB",
                crate::step::TASK_PID,
                crate::lap_counts::STEP,
            ]
        );
    }

    /// WHAT THE CHILD RECEIVES, NOT ONLY THE PLAN (CLOUD-2904): a profile a
    /// case states in scope, as `mutant:rust` exports it, never reaches a
    /// scrubbed child. The cases above read the plan as data; the toy sweep
    /// run in process still handed its reach list `NEXTEST_PROFILE=mutants`
    /// and nextest refused a tree with no such profile (G1, G2, G3, B17).
    ///
    /// Fails by: a step between the plan and the spawn putting a scoped name
    /// back after the plan removed it.
    // PROCESS-BOUNDARY: the subject is the environment a real child receives.
    #[cfg(unix)]
    #[test]
    fn a_scoped_profile_never_reaches_a_scrubbed_child() {
        // OPEN AND SEALED (AU14): the in-process door seals its scope, and
        // under a cleared environment `std`'s `env_remove` drops the name
        // from the builder's map instead of recording its removal.
        for sealed in [false, true] {
            let mut scope = batten_ambient::host::HostEnv::default()
                .set("NEXTEST_PROFILE", "mutants")
                .set(
                    "PATH",
                    batten_ambient::host::var("PATH").unwrap_or_default(),
                );
            if sealed {
                scope = scope.sealed();
            }
            let ran = spawn_scrubbed(
                (&scope, Path::new("/")),
                Program::Command("env"),
                &[],
                &[],
                runner_bound(&batten_ambient::host::HostEnv::default()),
                Said::Captured,
                suite_scrubbed,
            )
            .expect("run env");
            assert!(ran.passed(), "{}", ran.output);
            assert!(
                !ran.stdout
                    .lines()
                    .any(|line| line.starts_with("NEXTEST_PROFILE=")),
                "sealed={sealed}: the scoped profile reached the child: {}",
                ran.stdout
            );
        }
    }

    /// A SEED'S OR SWEEP'S SUITE NEVER SEES ITS SUPERVISOR'S COUNTERS (#1276,
    /// 11 Dec): the command a suite runs removes `BATTEN_TASK_PID` and
    /// `BATTEN_STEP` it inherited, sets its owner, and leaves the rest.
    ///
    /// IN PROCESS (CLOUD-2904): the case ran a seed over a toy crate whose
    /// case recorded what it saw, 2.7 s; the built command is the decision.
    ///
    /// Fails by: a suite spawned with the counter variables, so whatever it
    /// runs writes the lap's row, or a variable it did not inherit touched.
    #[test]
    fn a_suites_command_drops_its_supervisors_counters() {
        let inherited = [crate::step::TASK_PID, crate::lap_counts::STEP, "PATH"]
            .map(String::from)
            .to_vec();
        let plan = suite_plan(&[(String::from("A"), String::from("1"))], inherited);
        assert_eq!(
            plan.removed,
            [crate::step::TASK_PID, crate::lap_counts::STEP],
            "the counters removed, `PATH` kept"
        );
        assert_eq!(
            plan.set,
            [
                (String::from("A"), String::from("1")),
                (SUITE_OWNER.to_owned(), std::process::id().to_string())
            ]
        );
    }

    /// Fails by: cargo-mutants, which runs as itself, reported absent, or a
    /// `command` runner whose program does not resolve read as resolvable.
    #[test]
    fn only_a_command_runner_is_probed() {
        let cargo_mutants = Registry::parse("cargo-mutants=**/*.rs").expect("parses");
        assert!(absent_runners(&cargo_mutants, |_| false).is_empty());
        let command = Registry::parse("command=**/*.rs")
            .and_then(|registry| registry.with_command(&[String::from("./mutscore.sh")]))
            .expect("parses");
        assert!(absent_runners(&command, |_| true).is_empty());
        assert_eq!(absent_runners(&command, |_| false), ["command"]);
        let missing = Registry::parse("command=**/*.rs")
            .and_then(|registry| {
                registry.with_command(&[String::from("no-such-mutation-runner-anywhere")])
            })
            .expect("parses");
        assert_eq!(
            unresolvable(
                &crate::run_cache::ParseCache::off(),
                Path::new("/"),
                &missing
            )
            .len(),
            1
        );
    }

    /// An overlay needs all three variables, each trimmed, and names its
    /// features to cargo.
    #[test]
    fn an_overlay_is_declared_only_by_all_three_variables() {
        let vars = |presets: &str| {
            let presets = presets.to_owned();
            move |name: &str| match name {
                "MUTANT_PRESETS" => Some(presets.clone()),
                "MUTANT_OVERLAY_ENV" => Some(String::from(" BATTEN_PRESET_OVERLAY ")),
                "MUTANT_OVERLAY_FEATURES" => Some(String::from("preset-overlay")),
                _ => None,
            }
        };
        let root = Path::new("/r");
        let overlay = Overlay::declared_by(root, vars("crates/x/presets/")).expect("declared");
        assert_eq!(overlay.root, "crates/x/presets");
        assert_eq!(overlay.env, "BATTEN_PRESET_OVERLAY");
        assert_eq!(overlay.feature_args(), ["--features", "preset-overlay"]);
        assert!(overlay.roots.is_empty(), "further roots are optional");
        let further = Overlay::declared_by(root, |name| match name {
            "MUTANT_OVERLAY_ROOTS" => Some(String::from(" crates/x/library/  crates/y ")),
            _ => vars("crates/x/presets")(name),
        })
        .expect("declared");
        assert_eq!(further.roots, ["crates/x/library", "crates/y"]);
        assert!(
            Overlay::declared_by(root, vars("  ")).is_none(),
            "a blank one is unset"
        );
        assert!(Overlay::declared_by(root, |_| None).is_none());
    }

    /// THE SWEEP NAMES ITS TARGET AS THE READER SPELLS IT (CLOUD-2839 §2(c)):
    /// the `.target` `mark` writes holds the copy's path relative to the
    /// overlay, the exact string `read_overlay` compares, so a reader of the
    /// marked module whose copy is absent refuses instead of judging the
    /// embedded text.
    ///
    /// Fails by: `mark` writing nothing (cargo-mutants' `Ok(())`), or the two
    /// sides ever spelling the path differently.
    #[test]
    fn the_sweep_names_its_target_as_the_reader_spells_it() {
        let dir = fixture("overlay-mark").join("mutate-overlay");
        fs::create_dir_all(&dir).expect("the overlay directory");
        let overlay = Overlay {
            root: String::from("crates/x/presets"),
            roots: Vec::new(),
            env: String::from("BATTEN_PRESET_OVERLAY"),
            features: String::from("preset-overlay"),
            dir: dir.clone(),
        };
        let copy = overlay
            .path_of("crates/x/presets/demo/a.rego")
            .expect("a source under the root has a copy");
        overlay
            .mark(&crate::fsio::disk::Disk, &copy)
            .expect("mark names the target");
        let named = crate::fsio::stream::source_text(dir.join(crate::preset::OVERLAY_TARGET))
            .expect("mark writes `.target`");
        assert_eq!(named.trim(), "demo/a.rego");
        assert!(
            matches!(
                crate::preset::read_overlay(Some(&dir), "demo/a.rego"),
                crate::preset::Overlaid::Unreadable(_)
            ),
            "the marked module's absent copy is refused, never the embedded text"
        );
    }

    /// The listing asks cargo-mutants for exactly the change's mutants as
    /// JSON, reads what it prints, and refuses a runner that failed.
    ///
    /// Fails by: an empty listing, a refusal read as a listing, or an argv
    /// other than `mutants --in-diff <diff> --list --json`.
    #[test]
    fn the_listing_asks_for_the_changes_mutants_and_refuses_a_failed_runner() {
        // The stand-in runner is a `#!/bin/sh` script, which only a unix host
        // executes; the case compiles everywhere and asserts there.
        if !cfg!(unix) {
            return;
        }
        let root = fixture("list-mutants");
        let listed = "[{\"name\":\"m\",\"file\":\"src/lib.rs\",\"package\":\"p\",\
                      \"genre\":\"FnValue\",\"replacement\":\"true\",\"span\":{\"start\":\
                      {\"line\":1,\"column\":2},\"end\":{\"line\":3,\"column\":4}},\
                      \"function\":null}]";
        let runner = |name: &str, exit: u8| {
            put(
                &root,
                name,
                &format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" > args\nprintf '%s' '{listed}'\nexit {exit}\n"
                ),
            );
            let path = root.join(name);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
            }
            path
        };
        let diff = root.join("change.diff");
        let got = list_mutants(
            &crate::mutate::schema::RunSuite::default(),
            &root,
            &runner("lists", 0),
            Some(&diff),
        )
        .expect("listed");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "m");
        assert_eq!(
            crate::fsio::stream::source_text(root.join("args")).expect("args"),
            format!("mutants\n--in-diff\n{}\n--list\n--json\n", diff.display())
        );
        assert!(
            list_mutants(
                &crate::mutate::schema::RunSuite::default(),
                &root,
                &runner("refuses", 1),
                Some(&diff)
            )
            .is_err()
        );
        // THE WHOLE WORKSPACE (CLOUD-2849): no diff is `--workspace`, never an
        // `--in-diff` with nothing after it.
        list_mutants(
            &crate::mutate::schema::RunSuite::default(),
            &root,
            &runner("whole", 0),
            None,
        )
        .expect("listed");
        assert_eq!(
            crate::fsio::stream::source_text(root.join("args")).expect("args"),
            "mutants\n--workspace\n--list\n--json\n"
        );
    }

    /// The overlay the environment declares reaches every sweep's cargo
    /// invocation as its features, and an undeclared one adds none.
    ///
    /// Fails by: `Overlay::declared` answering `None` whatever is set, or
    /// `overlay_features` answering empty or a blank feature.
    /// A staged nextest config that differs from the checkout's is the row's
    /// subject, so the Cargo suite is handed the checkout's with
    /// `--config-file`; one that agrees, or is absent, adds nothing (#1276).
    /// Fails by: the suite run under the config the row is mutating.
    #[test]
    fn a_mutated_nextest_config_is_not_the_harness() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("harness-config-root");
        let dir = memory.scratch("harness-config-staged");
        let suite = Suite::Cargo {
            path: String::from("tests/a.rs"),
        };
        let junit = Path::new("junit.xml");
        let argv_with = |config: Option<PathBuf>| {
            invocation(&dir, &suite, "a", None, junit, config.as_deref()).1
        };
        assert_eq!(
            harness_config(&memory, &root, &dir),
            None,
            "no config at all"
        );
        memory.put(&root, NEXTEST_CONFIG, "[profile.default]\n");
        memory.put(&dir, NEXTEST_CONFIG, "[profile.default]\n");
        assert_eq!(
            harness_config(&memory, &root, &dir),
            None,
            "an unmutated copy"
        );
        assert!(!argv_with(None).contains(&String::from("--config-file")));
        memory.put(&dir, NEXTEST_CONFIG, "[profile.default\n");
        let config = harness_config(&memory, &root, &dir);
        assert_eq!(config, Some(root.join(NEXTEST_CONFIG)), "the checkout's");
        let argv = argv_with(config);
        let at = argv
            .iter()
            .position(|word| word == "--config-file")
            .expect("the config is named");
        assert_eq!(
            argv.get(at + 1).map(String::as_str),
            Some(root.join(NEXTEST_CONFIG).to_string_lossy().as_ref())
        );
    }

    /// Fails by: a hand-back's room check sized against anything but the
    /// declared `MUTANT_JOB_DISK_MB` (`declared_disk_mb -> Ok(1)` admitted every
    /// build to any disk), or an absent or fractional count admitted.
    #[test]
    fn a_job_cost_is_the_declared_megabytes() {
        let declared = [
            ("MUTANT_JOB_DISK_MB", " 6200 "),
            ("MUTANT_JOB_MEMORY_MB", "4000"),
        ];
        assert_eq!(
            with_overlay_vars(&declared, JobCost::declared_disk_mb).expect("declared"),
            6200
        );
        let cost = with_overlay_vars(&declared, JobCost::declared).expect("declared");
        assert_eq!((cost.disk_mb, cost.memory_mb), (6200, 4000));
        assert!(with_overlay_vars(&[], JobCost::declared_disk_mb).is_err());
        assert!(
            with_overlay_vars(&[("MUTANT_JOB_DISK_MB", "6.2")], JobCost::declared_disk_mb).is_err()
        );
    }

    /// Fails by: a judged case's peak read as anything but the declared
    /// `MUTANT_JUDGE_MEMORY_MB` (bootstrap shard 0/8 at 34c6e4d1f survived
    /// `declared_judge_mb -> Ok(0)` and `Ok(1)`, either of which sizes the
    /// judging workers to the whole machine), or an absent count admitted.
    #[test]
    fn a_judged_case_costs_its_declared_megabytes() {
        let declared = [("MUTANT_JUDGE_MEMORY_MB", " 2400 ")];
        assert_eq!(
            with_overlay_vars(&declared, JobCost::declared_judge_mb).expect("declared"),
            2400
        );
        assert!(with_overlay_vars(&[], JobCost::declared_judge_mb).is_err());
        assert!(
            with_overlay_vars(
                &[("MUTANT_JOB_MEMORY_MB", "2400")],
                JobCost::declared_judge_mb
            )
            .is_err(),
            "the job's memory is not the judged case's"
        );
    }

    #[test]
    fn a_declared_overlay_names_its_features_to_every_invocation() {
        let root = Path::new("/r");
        let declared = [
            ("MUTANT_PRESETS", "crates/x/presets"),
            ("MUTANT_OVERLAY_ENV", "BATTEN_PRESET_OVERLAY"),
            ("MUTANT_OVERLAY_FEATURES", "preset-overlay"),
        ];
        let (overlay, features) = with_overlay_vars(&declared, |cache| {
            (
                Overlay::declared(cache, root),
                overlay_features(cache, root),
            )
        });
        assert_eq!(
            overlay.map(|overlay| overlay.root),
            Some(String::from("crates/x/presets"))
        );
        assert_eq!(features, ["--features", "preset-overlay"]);
        assert!(with_overlay_vars(&[], |cache| overlay_features(cache, root)).is_empty());
    }

    /// `[mutate]` with `presets` and, where `overlay` holds, the overlay's
    /// variable and features.
    fn committed_mutate(overlay: bool) -> crate::config_model::Mutate {
        crate::config_model::Mutate {
            presets: Some(String::from("crates/x/presets")),
            overlay_env: overlay.then(|| String::from("BATTEN_PRESET_OVERLAY")),
            overlay_features: overlay.then(|| String::from("preset-overlay")),
            ..crate::config_model::Mutate::default()
        }
    }

    /// THE COMMITTED PRESETS KEY DECLARES THE OVERLAY'S ROOT: a route setting
    /// only the overlay's variable and features gets the overlay from
    /// `[mutate].presets`, and without either there is none. Fails by: the
    /// fallback dropped, which mutated every preset row in place (~55 s a row).
    #[test]
    fn the_committed_presets_key_declares_the_overlay_root() {
        let root = Path::new("/r");
        let wired = |name: &str| match name {
            "MUTANT_OVERLAY_ENV" => Some(String::from("BATTEN_PRESET_OVERLAY")),
            "MUTANT_OVERLAY_FEATURES" => Some(String::from("preset-overlay")),
            _ => None,
        };
        let presets_only = committed_mutate(false);
        assert_eq!(
            Overlay::declared_with(root, wired, Some(&presets_only)).map(|overlay| overlay.root),
            Some(String::from("crates/x/presets"))
        );
        assert_eq!(Overlay::declared_with(root, wired, None), None);
        let env = |name: &str| {
            (name == "MUTANT_PRESETS")
                .then(|| String::from("crates/env/presets"))
                .or_else(|| wired(name))
        };
        assert_eq!(
            Overlay::declared_with(root, env, Some(&presets_only)).map(|overlay| overlay.root),
            Some(String::from("crates/env/presets")),
            "the environment outranks the committed key"
        );
    }

    /// A BARE SWEEP GETS THE OVERLAY FROM `[mutate]` ALONE: with no variable
    /// set, the committed `overlay_env` and `overlay_features` declare it, and
    /// without them there is none. Fails by: either key left unread, which left
    /// a bare `mutate sweep` mutating every preset row in place (~60 s a row).
    #[test]
    fn a_bare_sweep_takes_the_overlay_from_the_committed_table() {
        let root = Path::new("/r");
        let bare = |_: &str| None;
        let overlay = Overlay::declared_with(root, bare, Some(&committed_mutate(true)))
            .expect("the committed table declares the overlay");
        assert_eq!(
            (
                overlay.root.as_str(),
                overlay.env.as_str(),
                overlay.features.as_str()
            ),
            (
                "crates/x/presets",
                "BATTEN_PRESET_OVERLAY",
                "preset-overlay"
            )
        );
        assert_eq!(
            Overlay::declared_with(root, bare, Some(&committed_mutate(false))),
            None,
            "presets alone is no overlay"
        );
    }

    /// Fails by: an inherited profile kept that the staged tree does not
    /// declare (nextest then exits before selecting a case), a declared one
    /// dropped (its setup scripts never run), or the live tree read in place of
    /// the staged copy.
    #[test]
    fn a_declared_profile_is_kept_and_an_undeclared_one_is_not() {
        let memory = batten_fsio::memory::Memory::new();
        let staged = memory.scratch("declared-profile");
        memory.put(
            &staged,
            ".config/nextest.toml",
            "[profile.ci]\nretries = 3\n\n[profile.ci.junit]\npath = \"j.xml\"\n",
        );
        let kept = |profile: &str| declared_profile(&memory, &staged, Some(profile.to_owned()));
        assert_eq!(kept("ci"), Some(String::from("ci")));
        assert_eq!(kept("narrow"), None);
        assert_eq!(kept(" "), None);
        assert_eq!(declared_profile(&memory, &staged, None), None);
        assert_eq!(
            declared_profile(
                &memory,
                Path::new("/no/such/tree"),
                Some(String::from("ci"))
            ),
            None
        );
    }

    /// Fails by: the pinned profile dropped or changed, so an inherited
    /// `NEXTEST_PROFILE` the staged tree does not declare reaches nextest and
    /// every declared Cargo row reads `suite-did-not-run`.
    #[test]
    fn every_runner_runs_the_default_nextest_profile() {
        let env = suite_env(
            &batten_ambient::host::HostEnv::default(),
            Path::new("/repo"),
        );
        assert_eq!(
            env.iter()
                .find(|(key, _)| key == "NEXTEST_PROFILE")
                .map(|(_, value)| value.as_str()),
            Some("default"),
            "suite_env must pin NEXTEST_PROFILE=default: {env:?}"
        );
    }

    /// Fails by: a suite's drop keeping its own leader listed and unlisting
    /// every other, so an orphaned sweep signals a group that ended (its pid
    /// free for reuse) and spares one still running.
    #[test]
    fn a_dropped_suite_unlists_only_its_own_group() {
        let listed = |leader: u32| LIVE_SUITES.lock().unwrap().contains(&leader);
        let (mine, other) = (u32::MAX - 11, u32::MAX - 12);
        let first = LiveSuite::list(mine);
        let second = LiveSuite::list(other);
        assert!(listed(mine) && listed(other));
        drop(first);
        assert!(!listed(mine), "its own group is unlisted");
        assert!(listed(other), "another group stays listed");
        drop(second);
        assert!(!listed(other));
    }

    /// Every runner builds THE ONE PROFILE every lap build uses (CLOUD-2907),
    /// the nextest arm included, in the mutants' own build directory. Carries
    /// the build half of `main`'s
    /// `a_sources_build_is_exactly_the_targets_its_scope_runs`.
    ///
    /// Fails by: a profile override on either runner, which forks the flags
    /// from every other lap build and flips the profile between runners so
    /// each flip rebuilds the workspace crates.
    #[test]
    fn every_runner_builds_the_one_lap_profile_in_its_own_directory() {
        let cache = crate::run_cache::ParseCache::off();
        let suite = suite_env(
            &batten_ambient::host::HostEnv::default(),
            Path::new("/repo"),
        );
        let nextest = nextest_env(&cache, Path::new("/repo"), Path::new("/staged"));
        for env in [&suite, &nextest] {
            assert!(
                !env.iter().any(|(key, _)| key.starts_with("CARGO_PROFILE_")),
                "{env:?}"
            );
            let dir = env
                .iter()
                .find(|(key, _)| key == "CARGO_BUILD_BUILD_DIR")
                .map(|(_, value)| value.clone());
            assert_eq!(
                dir.map(PathBuf::from),
                Some(
                    crate::lap_tree::cache_root(
                        &batten_ambient::host::HostEnv::default(),
                        Path::new("/repo")
                    )
                    .join(MUTANT_BUILD_DIR)
                ),
                "{env:?}"
            );
        }
    }

    /// Fails by: a nextest run read as libtest, which counts no case and finds
    /// no summary, so every declared Cargo row reads `suite-did-not-run`.
    #[test]
    fn a_nextest_run_is_read_for_its_cases_and_its_summary() {
        let ran = "    Starting 2 tests across 1 binary\n        \
                   PASS [   0.004s] batten::it one_pr::a\n        \
                   FAIL [   0.010s] batten::it one_pr::b\n────────────\n     \
                   Summary [   0.012s] 2 tests run: 1 passed, 1 failed, 8 skipped\n";
        assert_eq!(nextest_lines(ran), 2);
        assert!(nextest_ran(ran));
        // Every terminal word counts, the one the sweep's own bound sends
        // included; a retried case is one case whatever its attempts; a
        // progress line does not count, nor the failure repeated after the
        // summary.
        let ended = "        LEAK [   0.120s] batten::it a\n  \
                     TRY 1 FAIL [   0.004s] batten::it b\n  \
                     TRY 2 FAIL [   0.004s] batten::it b\n     \
                     SIGTERM [  60.000s] batten::it c\n   \
                     LEAK-FAIL [   0.010s] batten::it d\n        \
                     SLOW [> 60.000s] batten::it e\n     \
                     Summary [  60.100s] 4 tests run: 1 passed, 3 failed\n   \
                     LEAK-FAIL [   0.010s] batten::it d\n";
        assert_eq!(nextest_lines(ended), 4);
        assert_eq!(
            nextest_lines("        PASS [   0.004s]\n"),
            0,
            "a result names a case"
        );
        // Each word judged alone, so one wrong reading cannot cancel another.
        assert_eq!(nextest_lines("        LEAK [   0.120s] batten::it a\n"), 1);
        assert_eq!(nextest_lines("        SLOW [> 60.000s] batten::it e\n"), 0);
        let empty = "    Starting 0 tests across 1 binary\n     \
                     Summary [   0.000s] 0 tests run: 0 passed, 9 skipped\n";
        assert_eq!(nextest_lines(empty), 0);
        assert!(nextest_ran(empty));
        assert!(!nextest_ran("error: could not compile `batten`\n"));
    }

    /// A selected result with no readable verdict outranks its passing
    /// siblings (CLOUD-2264), rather than vanishing from the set.
    #[test]
    fn a_result_with_no_verdict_is_an_error() {
        let results = [
            batten_facts::json::json!({"RESULT": "Pass"}),
            batten_facts::json::json!({"RESULT": null}),
        ];
        assert_eq!(
            case_verdict(results.iter().map(result_verdict)),
            Some("error")
        );
    }

    /// Fails by: a case field holding whitespace or a `MUTANT` marker read as a
    /// case (CLOUD-2586), the glued form a removed line break leaves; or a
    /// field-count refusal no longer saying its count.
    #[test]
    fn a_case_glued_to_the_next_directive_is_refused_at_parse() {
        let lines = vec![
            format!("//{ROW}spaced|s@a@b@|one_case//{SUITE}tests/x.rs"),
            format!("//{ROW}marked|s@a@b@|one_case//MUTANT-OWNER"),
            format!("//{ROW}split|s@a@b@|one|two"),
            format!("//{ROW}kept|s@a@b@|tests::one_case"),
            format!("//{ROW}named|s@a@b@|test_MUTANT_rows"),
        ];
        let read: Vec<std::result::Result<String, (String, String)>> = rows_in(&lines, "src/x.rs")
            .into_iter()
            .map(|row| row.map(|row| row.slug))
            .collect();
        let glued = String::from(NOT_ONE_CASE);
        assert_eq!(
            read,
            [
                Err((String::from("spaced"), glued.clone())),
                Err((String::from("marked"), glued)),
                Err((String::from("split"), String::from("4 fields, want 3"))),
                Ok(String::from("kept")),
                Ok(String::from("named")),
            ],
            "a case may say MUTANT; only a marker glued into it is refused"
        );
    }

    /// Fails by: a row judged under its source's first declaration rather than
    /// the nearest one above it (CLOUD-2193); a row above every declaration
    /// keeps the first, which is what a single-declaration source always had.
    #[test]
    fn a_row_is_judged_under_the_suite_above_it() {
        let lines = vec![
            format!("//{ROW}above|s@a@b@|w"),
            format!("//{SUITE}tests/first.rs"),
            format!("//{ROW}under-first|s@a@b@|w"),
            format!("//{SUITE}tests/second.rs"),
            format!("//{ROW}under-second|s@a@b@|w"),
        ];
        let rows: Vec<Row> = rows_in(&lines, "src/x.rs").into_iter().flatten().collect();
        let suites: Vec<Option<&str>> = rows.iter().map(|row| row.suite.as_deref()).collect();
        assert_eq!(
            suites,
            [
                Some("tests/first.rs"),
                Some("tests/first.rs"),
                Some("tests/second.rs")
            ]
        );
    }

    /// Fails by: a later declaration no runner recognizes costing the whole
    /// gate (`unrunnable`) instead of only the rows under it (CLOUD-2193).
    /// cargo-mutants' in-diff run over this change missed exactly that:
    /// `replace match guard index == 0 with true in resolve`.
    #[test]
    fn a_later_unrecognized_suite_costs_only_the_rows_under_it() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("mutate-later-suite");
        memory
            .create_dir_all_at(root.join("policy"))
            .unwrap_or_else(|e| panic!("mkdir: {e}"));
        memory
            .write_at(
                root.join("policy/probe.rego"),
                [
                    format!("#{SUITE}tests/it/a.rs"),
                    format!("#{ROW}one|s/x/y/|case_a"),
                    format!("#{SUITE}tests/it/b.unknown"),
                    format!("#{ROW}two|s/x/y/|case_b"),
                ]
                .join("\n"),
            )
            .unwrap_or_else(|e| panic!("write: {e}"));
        let Some(gate) = resolve(
            &crate::run_cache::ParseCache::off().with_files(memory.clone()),
            &root,
            "probe",
        ) else {
            panic!("the module resolves to a gate");
        };
        assert_eq!(gate.unrunnable, None, "the gate itself stays runnable");
        let suite_of = |slug: &str| {
            let Some(row) = gate.rows.iter().find(|row| row.slug == slug) else {
                panic!("row {slug} is declared");
            };
            gate.suite_for(row).map(|suite| suite.path().to_owned())
        };
        assert_eq!(suite_of("one").as_deref(), Some("tests/it/a.rs"));
        assert_eq!(suite_of("two"), None, "only the row under it has no suite");
    }

    fn row_from(source: &str) -> Row {
        Row {
            slug: String::from("s"),
            script: String::from("s@a@b@"),
            want: String::from("w"),
            source: source.to_owned(),
            suite: None,
            resolved: None,
        }
    }

    #[test]
    fn shards_partition_the_sorted_gates_and_refuse_a_malformed_value() {
        let names: Vec<String> = ["d", "a", "c", "b", "e"]
            .iter()
            .map(|n| (*n).to_owned())
            .collect();
        let slices: Vec<Vec<String>> = (0..2)
            .map(|k| shard_of(&names, &format!("{k}/2")).expect("a well-formed shard"))
            .collect();
        assert_eq!(slices[0], ["a", "c", "e"]);
        assert_eq!(slices[1], ["b", "d"]);
        assert_eq!(
            parse_shard(" 3/16 "),
            Some((3, 16)),
            "padding is not a part"
        );
        for bad in ["2/2", "0/0", "1", "x/2"] {
            assert!(shard_of(&names, bad).is_err(), "{bad} is not a shard");
        }
    }

    /// CLOUD-2533: a gate's rows are spread across the shards, not stacked on
    /// the one its name falls to. Fails by: a filter that hands every shard
    /// every row, or one shard all of them.
    #[test]
    fn a_large_gates_rows_spread_across_every_shard() {
        let slices: Vec<std::collections::BTreeSet<usize>> = (0..4)
            .map(|k| {
                (0..45)
                    .filter(|index| shard_owns_row(*index, Some((k, 4))))
                    .collect()
            })
            .collect();
        let union: std::collections::BTreeSet<usize> = slices.iter().flatten().copied().collect();
        assert_eq!(union, (0..45).collect(), "every row is some shard's");
        assert_eq!(
            slices
                .iter()
                .map(std::collections::BTreeSet::len)
                .sum::<usize>(),
            45,
            "and no row is two shards'"
        );
        assert!(slices.iter().all(|slice| slice.len() <= 12), "{slices:?}");
        assert!((0..45).all(|index| shard_owns_row(index, None)));
    }

    #[test]
    fn a_registered_glob_owns_its_sources_and_the_declared_runner_the_rest() {
        let registry = Registry::parse("cargo-mutants=crates/**/*.rs").expect("parses");
        assert_eq!(
            registry
                .owner("crates/app/src/drain.rs")
                .expect("one owner"),
            RunnerKind::CargoMutants
        );
        assert_eq!(
            registry.owner("policy/filed-here.rego").expect("one owner"),
            RunnerKind::Declared
        );
        assert!(!registry.declares(&row_from("crates/app/src/drain.rs")));
        assert!(registry.declares(&row_from("policy/filed-here.rego")));
        assert!(Registry::default().declares(&row_from("crates/app/src/drain.rs")));
    }

    /// The committed globs own what ships and the cases that test it: a crate's
    /// `src/`, its `build.rs` and its `tests/`, never `examples/` (no test target
    /// compiles it).
    #[test]
    fn the_committed_globs_own_what_ships() {
        let registry = Registry::parse(
            "cargo-mutants=crates/*/src/**/*.rs,crates/*/build.rs,crates/*/tests/**/*.rs",
        )
        .expect("parses");
        for owned in [
            "crates/app/src/lib.rs",
            "crates/app/src/policy/presets/x.rs",
            "crates/app/build.rs",
            "crates/app/tests/it/mutate.rs",
        ] {
            assert_eq!(
                registry.owner(owned).expect("one owner"),
                RunnerKind::CargoMutants,
                "{owned}"
            );
        }
        assert_eq!(
            registry
                .owner("crates/app/examples/hook-read-bench.rs")
                .expect("one owner"),
            RunnerKind::Declared
        );
    }

    /// Fails by: a set `$MUTANT_SHARD` read as unset, which sweeps every row on
    /// every shard, or a blank one read as a shard to refuse.
    #[test]
    fn a_blank_shard_is_no_shard_and_a_set_one_is_kept() {
        assert_eq!(shard_set(None), None);
        assert_eq!(shard_set(Some(String::from("  "))), None);
        assert_eq!(
            shard_set(Some(String::from("1/4"))),
            Some(String::from("1/4"))
        );
    }

    #[test]
    fn a_registry_naming_no_runner_or_giving_the_declared_one_globs_is_refused() {
        assert!(Registry::parse("mutmut=**/*.py").is_err());
        assert!(Registry::parse("declared=**/*.rego").is_err());
        assert!(Registry::parse("cargo-mutants").is_err());
    }

    #[test]
    fn a_source_two_runners_claim_has_no_owner() {
        let registry = Registry {
            owns: vec![
                (RunnerKind::CargoMutants, String::from("**/*.rs")),
                (RunnerKind::Declared, String::from("crates/**")),
            ],
            ..Registry::default()
        };
        assert!(registry.owner("crates/a/src/lib.rs").is_err());
        assert!(registry.declares(&row_from("crates/a/src/lib.rs")));
    }

    /// The sweep's cargo cache is not the repository's, and this is the gate on
    /// it rather than the doc comment above `suite_env`.
    ///
    /// Fails by: putting `root/target` back. That spelling is not a slower build,
    /// it is a WRONG one — the staged tree writes `batten`'s artifacts into the
    /// directory a developer's own `cargo nextest run` reads, and a sweep killed
    /// mid-row leaves the last mutation's bytes there to be linked and verified
    /// against. Asserted as a prefix relationship rather than a string
    /// inequality, so a sibling that merely differs in spelling (`target/../
    /// target`) cannot satisfy it either.
    #[test]
    fn the_sweeps_cargo_cache_is_never_the_repositorys_own() {
        let root = Path::new("/repo");
        let env = suite_env(&batten_ambient::host::HostEnv::default(), root);
        let target = env
            .iter()
            .find(|(key, _)| key == "CARGO_TARGET_DIR")
            .map(|(_, value)| PathBuf::from(value));
        let Some(target) = target else {
            panic!("the sweep declares a cargo target directory");
        };
        assert_ne!(
            target,
            root.join("target"),
            "sharing the repository's own target directory is how a staged \
             mutation gets linked into a developer's next local run"
        );
        assert!(
            target.starts_with(root.join("target")),
            "but it stays under `target/`, so one `cargo clean` reaches it and \
             `.gitignore` already covers it"
        );
    }

    /// Fails by: the guard reading only the `#` opener again. A Rust row whose
    /// pattern rewrote nothing but its own `//MUTANT` line would then count one
    /// changed code line and read as an applied mutation.
    #[test]
    fn a_rewritten_declaration_is_not_a_changed_code_line_under_any_opener() {
        let before = "//MUTANT a|s@x@y@|case\n    let x = 1;\n#MUTANT b|s@x@y@|case\n";
        let after = "//MUTANT a|s@y@y@|case\n    let x = 1;\n#MUTANT b|s@y@y@|case\n";
        assert_eq!(code_lines_changed(before, after), 0);
        let code = "//MUTANT a|s@x@y@|case\n    let y = 1;\n#MUTANT b|s@x@y@|case\n";
        assert_eq!(
            code_lines_changed(before, code),
            2,
            "the old and new code line"
        );
    }

    /// Fails by: judging a line changed only when its text appears nowhere in the
    /// other version. A swap between two lines that each recur elsewhere, or a
    /// duplicated line blanked where a blank already stands, then counts zero
    /// code lines and the row is refused as `self-mutating-row` — measured on two
    /// real rows (CLOUD-2067).
    #[test]
    fn a_changed_line_repeated_elsewhere_in_the_file_is_still_a_changed_code_line() {
        let before = "    return A;\n    return B;\n\n    return A;\n";
        let swapped = "    return A;\n    return B;\n\n    return B;\n";
        assert_eq!(
            code_lines_changed(before, swapped),
            2,
            "the old and new line, though each recurs elsewhere"
        );
        let blanked = "    return A;\n    return B;\n\n\n";
        assert_eq!(
            code_lines_changed(before, blanked),
            2,
            "a duplicated line blanked beside a blank that already stood"
        );
    }

    /// The file arm resolves a path-shaped name to that file and nothing else.
    ///
    /// Fails by: dropping the component check, which lets a name climb out of the
    /// root; or dropping the extension check, which lets a kebab gate name that
    /// happens to match a root file start resolving somewhere new.
    #[test]
    fn a_path_shaped_gate_name_resolves_to_that_file_and_stays_inside_the_root() {
        assert!(is_source_path("predicate.pkl"));
        assert!(is_source_path("nested/dir/predicate.pkl"));
        assert!(!is_source_path("fix-selection"));
        assert!(!is_source_path("../outside.pkl"));
        assert!(!is_source_path("/abs/predicate.pkl"));
        assert!(!is_source_path("nested/../predicate.pkl"));
        let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(
            sources_for(
                &crate::run_cache::ParseCache::off(),
                crate_root,
                "Cargo.toml"
            ),
            vec![String::from("Cargo.toml")]
        );
        assert!(
            sources_for(
                &crate::run_cache::ParseCache::off(),
                crate_root,
                "absent-file.toml"
            )
            .is_empty()
        );
    }

    #[test]
    fn a_row_is_exactly_three_fields() {
        let lines = vec![
            String::from("#MUTANT slug|s/a/b/|the_case"),
            String::from("#MUTANT bad|s/a|b/|extra|the_case"),
        ];
        let rows = rows_in(&lines, "policy/x.rego");
        assert!(rows[0].is_ok());
        assert_eq!(
            rows[1].as_ref().err().map(|(_, why)| why.as_str()),
            Some("5 fields, want 3")
        );
    }

    #[test]
    fn an_exempt_row_is_not_a_mutation_row() {
        // The marker carries a trailing space, so `#MUTANT-EXEMPT` and
        // `#MUTANT-SUITE` can never be read as declarations of a mutation.
        let lines = vec![
            String::from("#MUTANT-EXEMPT CLOUD-1|why"),
            String::from("#MUTANT-SUITE crates/app/tests/x.rs"),
        ];
        assert!(rows_in(&lines, "policy/x.rego").is_empty());
    }

    #[test]
    fn a_declared_rust_suite_carries_its_path_and_names_no_target() {
        // The path is carried to be READ — the existence check and the case
        // census both open it — and a target name is deliberately not derived
        // from it. A grouped suite lives at `tests/it/<x>.rs` and is a MODULE,
        // not a target called `<x>`, so a stem here would name nothing.
        let suite = Suite::declared("crates/app/tests/it/shell_retirement.rs");
        assert_eq!(
            suite,
            Some(Suite::Cargo {
                path: String::from("crates/app/tests/it/shell_retirement.rs"),
            })
        );
    }

    /// A preset gate is several modules, and each row runs under ITS OWN
    /// module's `#MUTANT-SUITE`, falling back to the gate's only where its
    /// module declares none.
    ///
    /// Fails by: `suite_for` returning `&self.suite` (the first declaration
    /// found, which is what `resolve` used to keep alone) — `b.rego`'s row then
    /// resolves to `a.rs`, and a second module's declaration decides nothing.
    #[test]
    fn each_preset_module_row_runs_under_its_own_declared_suite() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("mutate-own-suite");
        let presets = "presets";
        let dir = root.join(presets).join("probe");
        memory
            .create_dir_all_at(&dir)
            .unwrap_or_else(|e| panic!("mkdir: {e}"));
        for (file, text) in [
            (
                "a.rego",
                "#MUTANT-SUITE tests/it/a.rs\n#MUTANT one|s/x/y/|case_a\n",
            ),
            (
                "b.rego",
                "#MUTANT-SUITE tests/it/b.rs\n#MUTANT two|s/x/y/|case_b\n",
            ),
            ("c.rego", "#MUTANT three|s/x/y/|case_c\n"),
        ] {
            memory
                .write_at(dir.join(file), text)
                .unwrap_or_else(|e| panic!("write: {e}"));
        }
        let sources: Vec<String> = ["a.rego", "b.rego", "c.rego"]
            .map(|file| format!("{presets}/probe/{file}"))
            .to_vec();
        let Some(gate) = gate_of(
            &crate::run_cache::ParseCache::off().with_files(memory.clone()),
            &root,
            "probe",
            &sources,
        ) else {
            panic!("the preset's modules make a gate");
        };
        let suite_of = |slug: &str| {
            let Some(row) = gate.rows.iter().find(|row| row.slug == slug) else {
                panic!("row {slug} is declared");
            };
            gate.suite_for(row).map_or_default(Suite::path).to_owned()
        };
        assert_eq!(suite_of("one"), "tests/it/a.rs");
        assert_eq!(suite_of("two"), "tests/it/b.rs");
        assert_eq!(suite_of("three"), "tests/it/a.rs");
        let every: Vec<&str> = gate.suites().into_iter().map(Suite::path).collect();
        assert_eq!(every, vec!["tests/it/a.rs", "tests/it/b.rs"]);
    }

    /// Each native harness is chosen by the declared path's NAME, and nothing
    /// else resolves to one (CLOUD-2160).
    ///
    /// Fails by: a catch-all arm, which would hand a path no runner understands
    /// to whichever harness it named — and a guessed suite is a guessed verdict.
    #[test]
    fn each_native_harness_is_chosen_by_the_declared_name() {
        let declared = |path: &str| Suite::declared(path);
        let owned = String::from;
        assert_eq!(
            declared("infra/tests/limit.tftest.hcl"),
            Some(Suite::Tofu {
                path: owned("infra/tests/limit.tftest.hcl")
            })
        );
        assert_eq!(
            declared("policies/kyverno-test.yaml"),
            Some(Suite::Kyverno {
                path: owned("policies/kyverno-test.yaml")
            })
        );
        assert_eq!(
            declared("policy/limit_test.rego"),
            Some(Suite::Conftest {
                path: owned("policy/limit_test.rego")
            })
        );
        assert_eq!(
            declared("tests/test_limit.py"),
            Some(Suite::Pytest {
                path: owned("tests/test_limit.py")
            })
        );
        assert_eq!(
            declared("tests/limit_test.py"),
            Some(Suite::Pytest {
                path: owned("tests/limit_test.py")
            })
        );
    }

    #[test]
    fn a_suite_this_runner_cannot_run_is_refused_rather_than_guessed() {
        assert_eq!(Suite::declared("mise-tasks/land.sh"), None);
        assert_eq!(Suite::declared("policies/other.yaml"), None);
        assert_eq!(Suite::declared("scripts/helper.py"), None);
        assert_eq!(Suite::declared("infra/main.tf"), None);
    }

    /// Fails by: a hidden directory walked and a plain one skipped, so the case
    /// index reads `.git`-like trees and misses a nested module.
    #[test]
    fn a_deep_walk_skips_hidden_and_target_directories_only() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("mutate-collect");
        for file in [
            "tests/a.rs",
            "tests/sub/z.rs",
            "tests/.hidden/x.rs",
            "tests/target/y.rs",
            "tests/notes.md",
        ] {
            memory.put(&root, file, "fn x() {}\n");
        }
        let mut found = Vec::new();
        collect_files(&memory, &root, "tests", "rs", true, &mut found);
        found.sort();
        assert_eq!(found, ["tests/a.rs", "tests/sub/z.rs"]);
    }

    /// Fails by: a suite under a target's root directory not mapped to that
    /// target, or a tie in depth won by the later target rather than the first.
    #[test]
    fn a_suite_maps_to_the_first_deepest_target_root_holding_it() {
        let memory = batten_fsio::memory::Memory::new();
        let staged = memory.scratch("mutate-suite-binary");
        let src = |path: &str| format!("{}/{path}", staged.display());
        let target = |name: &str, kind: &str, path: &str| batten_facts::json::json!({"name": name, "kind": [kind], "src_path": src(path)});
        let doc = batten_facts::json::json!({"packages": [{
            "name": "p",
            "targets": [
                target("p", "lib", "src/lib.rs"),
                target("first", "test", "tests/it/main.rs"),
                target("second", "test", "tests/it/mod.rs"),
                target("toy", "test", "tests/toy.rs"),
            ],
        }]});
        let metadata = staged.join("metadata.json");
        memory.put(&staged, "metadata.json", &doc.to_string());
        let binary = |suite: &str| suite_binary(&memory, &metadata, &staged, suite);
        assert_eq!(binary("tests/it/mutate.rs").as_deref(), Some("p::first"));
        assert_eq!(binary("src/x.rs").as_deref(), Some("p"));
        assert_eq!(binary("tests/toy.rs").as_deref(), Some("p::toy"));
        assert_eq!(binary("benches/b.rs"), None);
    }

    /// The recorded output of one harness, its version line dropped.
    fn recorded(arm: &str, state: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mutate")
            .join(arm)
            .join(state);
        let text = crate::fsio::stream::source_text(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        text.split_once('\n')
            .map_or_default(|(_, rest)| rest.to_owned())
    }

    /// The three states each reader must tell apart, over the real tools'
    /// recorded output (CLOUD-2160): a pass, a failure of the named case, and a
    /// run that could not load its subject.
    ///
    /// Fails by: any reader taking the errored shape for a failure — the one
    /// confusion that turns every parse-breaking mutation into `caught`.
    #[test]
    fn each_reader_tells_a_pass_a_failure_and_an_errored_run_apart() {
        let conftest_suite: Vec<String> = [
            "package main",
            "test_limit_is_ten if {",
            "\tlimit == 10",
            "}",
        ]
        .map(String::from)
        .to_vec();
        let kyverno = "policy=require-team,rule=check-team,resource=labelled";
        let read = |arm: &str, state: &str| {
            let output = recorded(arm, state);
            match arm {
                "tofu" => tofu_verdict(&output, "limit_is_ten"),
                "kyverno" => kyverno_verdict(&output, kyverno),
                "conftest" => conftest_verdict(&output, "test_limit_is_ten", &conftest_suite),
                _ => pytest_verdict(&output),
            }
        };
        for arm in ["tofu", "kyverno", "conftest", "pytest"] {
            let pass = read(arm, "pass");
            assert!(
                pass.reach == Reach::Reported && pass.ok && pass.selected == 1,
                "{arm} pass: {pass:?}"
            );
            let fail = read(arm, "fail");
            assert!(
                fail.reach == Reach::Reported && !fail.ok && fail.selected == 1,
                "{arm} fail: {fail:?}"
            );
            let error = read(arm, "error");
            assert_eq!(error.reach, Reach::Errored, "{arm} error: {error:?}");
        }
    }

    /// The exactly-matched arms name ONE case, so a sibling's verdict is never
    /// read as the named one's.
    ///
    /// Fails by: a substring match, under which `name_is_set` — which passed in
    /// the recording — would be read for a want it merely contains.
    #[test]
    fn an_exact_arm_reads_only_the_case_it_names() {
        let output = recorded("tofu", "fail");
        assert!(tofu_verdict(&output, "name_is_set").ok);
        assert_eq!(tofu_verdict(&output, "name").selected, 0);
        let none: Vec<String> = Vec::new();
        let conftest = recorded("conftest", "fail");
        assert_eq!(conftest_verdict(&conftest, "test_limit", &none).selected, 0);
    }

    #[test]
    fn a_tofu_suite_runs_in_its_modules_root() {
        assert_eq!(
            tofu_module("infra/tests/limit.tftest.hcl"),
            (
                PathBuf::from("infra"),
                String::from("tests/limit.tftest.hcl")
            )
        );
        assert_eq!(
            tofu_module("infra/limit.tftest.hcl"),
            (PathBuf::from("infra"), String::from("limit.tftest.hcl"))
        );
        assert_eq!(
            tofu_module("limit.tftest.hcl"),
            (PathBuf::new(), String::from("limit.tftest.hcl"))
        );
    }

    #[test]
    fn the_extension_decides_and_the_directory_does_not() {
        // Non-negotiable rule 1 as an assertion, and it survives CLOUD-1267's
        // change with MORE force than before: a `.rs` suite resolves wherever it
        // sits, and now nothing about where it sits is read at all. A flat path
        // and a grouped one resolve to the same shape, which is what stopped the
        // core carrying either layout as a convention.
        assert_eq!(
            Suite::declared("somewhere/else/toy.rs"),
            Some(Suite::Cargo {
                path: String::from("somewhere/else/toy.rs"),
            })
        );
        assert_eq!(
            Suite::declared("deep/nested/group/toy.rs"),
            Some(Suite::Cargo {
                path: String::from("deep/nested/group/toy.rs"),
            })
        );
    }

    #[test]
    fn a_run_with_no_summary_did_not_run_rather_than_naming_no_case() {
        // CLOUD-1910: a contended build printed no case lines, the row was blamed
        // as naming no case, and a re-run on the same tree caught every row.
        assert!(!libtest_ran(
            "   Compiling batten v0.1.0\nerror: could not compile\n"
        ));
        assert!(libtest_ran(
            "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n"
        ));
        assert!(
            Verdict::SuiteDidNotRun {
                want: String::new(),
                cause: String::from("the runner printed no summary"),
            }
            .could_not_look()
        );
    }

    #[test]
    fn could_not_look_is_not_the_verdict_class() {
        // The acceptance in one assertion: a gate whose suite cannot be resolved
        // or run must stay distinguishable from a survivor, because one is exit
        // 3 and the other is exit 2.
        assert!(
            Verdict::NoSuite {
                suite: String::new()
            }
            .could_not_look()
        );
        assert!(
            Verdict::NamesNoCase {
                want: String::new()
            }
            .could_not_look()
        );
        assert!(
            !Verdict::Survived {
                want: String::new()
            }
            .could_not_look()
        );
        assert!(
            Verdict::CaseErrored {
                want: String::new()
            }
            .could_not_look()
        );
        assert!(
            Verdict::OverlayUnread {
                want: String::new()
            }
            .could_not_look()
        );
        assert!(!Verdict::NoMutantDeclared.could_not_look());
        assert!(!Verdict::Caught.is_finding());
    }

    #[test]
    fn an_unfiled_exemption_is_refused_three_ways() {
        assert!(exemption_is_filed("CLOUD-931|a stated reason"));
        assert!(!exemption_is_filed("later|a stated reason"));
        assert!(!exemption_is_filed("CLOUD-931|   "));
        assert!(!exemption_is_filed("CLOUD-931"));
    }

    #[test]
    fn a_gate_describes_itself_as_one() {
        let gate = vec![String::from("#MISE description=\"Gate: something\"")];
        let hook = vec![String::from("#MISE description=\"PreToolUse hook body\"")];
        let other = vec![String::from("#MISE description=\"Measure: something\"")];
        assert!(is_gate(&gate));
        assert!(is_gate(&hook));
        assert!(!is_gate(&other));
    }

    #[test]
    fn a_survivor_line_echoes_its_owner_and_decides_nothing() {
        let finding = Finding {
            gate: String::from("validator-verdict-clean"),
            slug: Some(String::from("verdict-unread")),
            verdict: Verdict::Survived {
                want: String::from("a_record_carrying_a_finding"),
            },
            owner: Some(String::from("CLOUD-1265|nothing writes a record")),
        };
        let line = finding.to_string();
        assert!(line.contains("SURVIVED"), "{line}");
        assert!(line.contains("CLOUD-1265"), "{line}");
        // The owner annotates; it does not clear the finding.
        assert!(finding.verdict.is_finding());
    }

    /// Fails by: a header test that admits a line missing either bracket, or a
    /// shell test (`[ -n "$x" ]`) at column zero, because one condition went
    /// unread.
    #[test]
    fn a_table_header_is_both_brackets_and_no_whitespace() {
        assert!(is_table_header("[tasks.verify]"));
        assert!(is_table_header("[tasks.\"build:release\"]  "));
        assert!(!is_table_header("[ -n \"$x\" ]"));
        assert!(!is_table_header("[tasks.verify"));
        assert!(!is_table_header("tasks.verify]"));
    }

    /// Fails by: the could-not-look count read as a constant, or as every
    /// finding.
    #[test]
    fn unlooked_counts_only_the_could_not_look_findings() {
        let finding = |verdict: Verdict| Finding {
            gate: String::from("g"),
            slug: None,
            verdict,
            owner: None,
        };
        let sweep = Sweep {
            findings: vec![
                finding(Verdict::NoSuite {
                    suite: String::new(),
                }),
                finding(Verdict::Survived {
                    want: String::new(),
                }),
                finding(Verdict::CaseErrored {
                    want: String::new(),
                }),
                finding(Verdict::NoMutantDeclared),
                finding(Verdict::RunnerOwned { runner: "r" }),
            ],
            declared: 3,
            recorded: 0,
            gates: 1,
        };
        assert_eq!(sweep.unlooked(), 2);
        // The gate-level count is its own class's, never a constant.
        assert_eq!(sweep.gate_level(), 2);
    }

    /// Fails by: a set declaration with no glob in it enrolling every name,
    /// where only the name it newly mentions joined.
    #[test]
    fn only_a_name_newly_written_into_the_authority_is_enrolled() {
        let root = fixture("enrolled-literal");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        let config = crate::config_model::CONFIG_FILE;
        put(
            &root,
            config,
            "version = 1\n\n[mutate]\ngates = [\"toy\"]\n",
        );
        crate::gitwrite::commit_paths(&root, &[config.to_owned()], "base").expect("commit");
        put(
            &root,
            config,
            "version = 1\n\n[mutate]\ngates = [\"toy\", \"other\"]\n",
        );
        let names = ["toy", "other", "third"].map(String::from);
        let changed = std::collections::BTreeSet::from([config.to_owned()]);
        assert_eq!(
            enrolled_since(
                &crate::run_cache::ParseCache::off(),
                &root,
                "HEAD",
                &names,
                &changed
            ),
            std::collections::BTreeSet::from([String::from("other")])
        );
    }

    /// Fails by: a file defining no case named like the row's counted as one
    /// of its case files, or the suite itself counted.
    #[test]
    fn a_rows_case_files_are_the_other_files_naming_its_case() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("case-files");
        memory.put(&root, "tests/it/a.rs", "fn wanted_case() {}\n");
        memory.put(&root, "tests/it/b.rs", "fn wanted_case_too() {}\n");
        memory.put(&root, "tests/it/c.rs", "fn unrelated() {}\n");
        memory.put(&root, "tests/it/sub/d.rs", "fn wanted_case() {}\n");
        let suite = Suite::Cargo {
            path: String::from("tests/it/a.rs"),
        };
        assert_eq!(
            case_files(
                &memory,
                &super::SweepMemo::new(),
                &root,
                &suite,
                "m::wanted_case"
            ),
            ["tests/it/b.rs", "tests/it/sub/d.rs"].map(String::from)
        );
    }

    /// A run's sweep memo is its own (CLOUD-2904 AU30): a run reading the
    /// tree after a case file was added sees it, while the run that read the
    /// tree before keeps its own answer for the rest of that run.
    ///
    /// Fails by: the case index kept anywhere but the run's memo — one slot
    /// shared by runs keys the later run's rows by the earlier run's tree.
    #[test]
    fn a_runs_case_index_is_its_own() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("case-files-own");
        memory.put(&root, "tests/it/a.rs", "fn wanted_case() {}\n");
        let suite = Suite::Cargo {
            path: String::from("tests/it/a.rs"),
        };
        let earlier = super::SweepMemo::new();
        assert!(case_files(&memory, &earlier, &root, &suite, "m::wanted_case").is_empty());
        memory.put(&root, "tests/it/b.rs", "fn wanted_case() {}\n");
        assert_eq!(
            case_files(
                &memory,
                &super::SweepMemo::new(),
                &root,
                &suite,
                "m::wanted_case"
            ),
            [String::from("tests/it/b.rs")],
            "a later run reads the tree it runs over"
        );
        assert!(
            case_files(&memory, &earlier, &root, &suite, "m::wanted_case").is_empty(),
            "the earlier run keeps its own reading"
        );
    }

    /// Fails by: a rego case's exact name match inverted, so the sibling
    /// defining only a LONGER rule (`test_deny_too`) is counted, and the one
    /// defining the exact rule is not.
    #[test]
    fn a_rego_case_lives_only_in_the_sibling_defining_its_exact_rule() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("case-files-rego");
        memory.put(&root, "policy/a_test.rego", "test_other if { true }\n");
        memory.put(&root, "policy/b_test.rego", "test_deny if { true }\n");
        memory.put(&root, "policy/c_test.rego", "test_deny_too if { true }\n");
        let suite = Suite::Conftest {
            path: String::from("policy/a_test.rego"),
        };
        assert_eq!(
            case_files(&memory, &super::SweepMemo::new(), &root, &suite, "deny"),
            [String::from("policy/b_test.rego")]
        );
    }

    /// Fails by: a shallow walk entering a directory, or a deep one entering a
    /// hidden or a `target` directory.
    #[test]
    fn a_shallow_walk_stays_put_and_a_deep_one_skips_hidden_and_target() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("collect-files");
        for path in [
            "a.rs",
            "sub/b.rs",
            ".hidden/c.rs",
            "target/d.rs",
            "sub/e.txt",
        ] {
            memory.put(&root, path, "fn f() {}\n");
        }
        let walk = |deep: bool| {
            let mut files = Vec::new();
            collect_files(&memory, &root, "", "rs", deep, &mut files);
            files.sort();
            files
        };
        assert_eq!(walk(false), ["a.rs"].map(String::from));
        assert_eq!(walk(true), ["a.rs", "sub/b.rs"].map(String::from));
    }

    /// Fails by: a target whose root file is not a `main.rs`, `lib.rs` or
    /// `mod.rs`, or whose directory does not hold the suite, taken as its
    /// binary; or a shallower match preferred over the deepest.
    #[test]
    fn a_suites_binary_is_the_deepest_root_file_above_it() {
        let memory = batten_fsio::memory::Memory::new();
        let staged = memory.scratch("suite-binary");
        let src = |path: &str| staged.join(path).display().to_string();
        let metadata = staged.join("metadata.json");
        let doc = batten_facts::json::json!({"packages": [{"name": "pkg", "targets": [
            {"name": "pkg", "kind": ["lib"], "src_path": src("src/lib.rs")},
            {"name": "tool", "kind": ["bin"], "src_path": src("src/a/main.rs")},
            {"name": "deep", "kind": ["test"], "src_path": src("src/a/b/c/deep.rs")},
            {"name": "aside", "kind": ["test"], "src_path": src("src/x/y/z/w/main.rs")},
        ]}]});
        memory
            .write_at(&metadata, doc.to_string())
            .expect("write the metadata");
        assert_eq!(
            suite_binary(&memory, &metadata, &staged, "src/a/b.rs").as_deref(),
            Some("pkg::bin/tool")
        );
    }

    /// Fails by: the row-defect count read as a constant, or as every finding.
    #[test]
    fn row_defects_counts_only_the_rows_that_prove_nothing() {
        let finding = |verdict: Verdict| Finding {
            gate: String::from("g"),
            slug: None,
            verdict,
            owner: None,
        };
        let sweep = Sweep {
            findings: vec![
                finding(Verdict::InertMutation),
                finding(Verdict::Caught),
                finding(Verdict::SelfMutatingRow),
                finding(Verdict::NoMutantDeclared),
            ],
            declared: 3,
            recorded: 0,
            gates: 1,
        };
        assert_eq!(sweep.row_defects(), 2);
    }

    /// Fails by: a root-level suite's directory read as empty, or any line
    /// that merely starts `test ` (the summary) or holds ` ... ` counted as a
    /// case.
    #[test]
    fn a_suites_directory_and_its_case_lines_are_read_exactly() {
        assert_eq!(parent_of("tests/it/x.bats"), "tests/it");
        assert_eq!(parent_of("x.bats"), ".");
        let run = "running 2 tests\ntest a::one ... ok\ntest a::two ... FAILED\n\
                   not a test ... ok\n\ntest result: FAILED. 1 passed; 1 failed\n";
        assert_eq!(libtest_lines(run), 2);
    }

    /// Fails by: a run that printed only its `version` line read as never
    /// started, or a `test_run` whose status is `error` read as reported.
    #[test]
    fn a_tofu_run_that_started_reports_and_an_errored_case_is_errored() {
        let version = r#"{"type":"version","tofu":"1.13.1"}"#;
        assert_eq!(
            tofu_verdict(version, "limit_is_ten"),
            Selection {
                selected: 0,
                ok: false,
                reach: Reach::Reported
            }
        );
        let errored = format!(
            "{version}\n{}",
            r#"{"type":"test_run","test_run":{"run":"limit_is_ten","status":"error"}}"#
        );
        assert_eq!(
            tofu_verdict(&errored, "limit_is_ten"),
            Selection {
                selected: 0,
                ok: false,
                reach: Reach::Errored
            }
        );
    }

    /// Fails by: the array's start taken anywhere but just after a newline.
    #[test]
    fn the_first_json_array_is_found_after_a_line_of_prose() {
        assert_eq!(
            json_array("Loading policies\n[1, 2]\ntrailing prose\n"),
            Some(vec![
                batten_facts::json::json!(1),
                batten_facts::json::json!(2)
            ])
        );
    }

    /// Fails by: a result matched on its policy OR its rule, an exact resource
    /// name refused, a load error that needs an errored status too, or a
    /// printed result set that needs the `Test Summary:` line as well.
    #[test]
    fn a_kyverno_case_is_its_policy_rule_and_resource_and_a_load_error_errors() {
        let want = "policy=p,rule=r,resource=labelled";
        let report =
            |results: &batten_facts::json::Value| format!("Applying policies\n{results}\n");
        let validated = report(&batten_facts::json::json!([
            {"POLICY": "p", "RULE": "other", "RESOURCE": "v1/Pod/default/labelled", "RESULT": "Fail"},
            {"POLICY": "p", "RULE": "r", "RESOURCE": "v1/Pod/default/labelled", "RESULT": "Pass"}
        ]));
        let passed = Selection {
            selected: 1,
            ok: true,
            reach: Reach::Reported,
        };
        assert_eq!(kyverno_verdict(&validated, want), passed);
        let exact = report(&batten_facts::json::json!([
            {"POLICY": "p", "RULE": "r", "RESOURCE": "labelled", "RESULT": "Pass"}
        ]));
        assert_eq!(kyverno_verdict(&exact, want), passed);
        let load_error = format!("ERROR: the policy will not load\n{exact}");
        assert_eq!(kyverno_verdict(&load_error, want).reach, Reach::Errored);
    }

    /// Fails by: a skipped case counted as selected.
    #[test]
    fn a_skipped_pytest_case_is_not_selected() {
        let report = r#"<testsuite name="pytest"><testcase name="test_a"><skipped message="off"/></testcase><testcase name="test_b"></testcase></testsuite>"#;
        assert_eq!(
            pytest_verdict(report),
            Selection {
                selected: 1,
                ok: true,
                reach: Reach::Reported
            }
        );
    }

    /// Fails by: a backreference passed through, an escaped delimiter kept
    /// escaped, or any other escape read as the literal delimiter.
    #[test]
    fn a_basic_regex_refuses_a_backreference_and_reads_an_escaped_delimiter_literally() {
        assert_eq!(basic_to_rust(r"a\1", '/'), None);
        assert_eq!(basic_to_rust(r"a\/b", '/').as_deref(), Some("a/b"));
        assert_eq!(basic_to_rust(r"a\@b", '@').as_deref(), Some("a@b"));
        assert_eq!(basic_to_rust(r"\w", '/').as_deref(), Some(r"\w"));
    }

    /// Fails by: a bracket's leading `^` read as a literal caret, a leading `]`
    /// read as the close, a class's own `]` read as the bracket's close, or a
    /// regex-crate class operator left live inside one.
    #[test]
    fn a_bracket_expression_negates_on_its_leading_caret() {
        assert_eq!(
            basic_to_rust(r#""[^"]*""#, '@').as_deref(),
            Some(r#""[^"]*""#)
        );
        assert_eq!(basic_to_rust(r"[]a]", '@').as_deref(), Some(r"[\]a]"));
        assert_eq!(basic_to_rust(r"[a&&b]", '@').as_deref(), Some(r"[a\&\&b]"));
        assert_eq!(basic_to_rust(r"[a-z]", '@').as_deref(), Some(r"[a-z]"));
        // A `[` member opens no class unless a `:` follows it: read as one, the
        // `b]` after it is swallowed as the class and the bracket never closes
        // (CLOUD-2789).
        assert_eq!(basic_to_rust(r"[a[b]c", '@').as_deref(), Some(r"[a\[b]c"));
        assert_eq!(
            basic_to_rust(r"[[:digit:]]x^", '@').as_deref(),
            Some(r"[[:digit:]]x\^")
        );
        // A member after a class is still inside the bracket, so it is
        // escaped there; closing the bracket at the class's own `]` would
        // leave the `.` bare.
        assert_eq!(
            basic_to_rust(r"[[:digit:].]", '@').as_deref(),
            Some(r"[[:digit:]\.]")
        );
        assert_eq!(
            substitute("k = \"v\", j\n", r#"s@= "[^"]*"@= ""@"#).as_deref(),
            Some("k = \"\", j\n")
        );
    }

    /// Fails by: an empty or non-numeric issue number accepted.
    #[test]
    fn an_exemption_key_is_cloud_and_digits_only() {
        assert!(exemption_is_filed("CLOUD-12|a stated reason"));
        assert!(!exemption_is_filed("CLOUD-|a stated reason"));
        assert!(!exemption_is_filed("CLOUD-12a|a stated reason"));
    }

    /// A fresh directory for one case under the crate's shared scratch root,
    /// which a later run reaps once this process is gone.
    fn fixture(name: &str) -> PathBuf {
        let root = crate::scratch::scratch(&format!("mutate-{name}"));
        assert!(root.is_dir(), "the fixture root");
        root
    }

    /// Fails by: a survivor not kept (judged again after a crash), a timeout
    /// kept (an environment's answer replayed as the row's), a record written
    /// back under `target/` where the collector takes it, or a pre-#1276 bare
    /// key no longer read as caught.
    #[test]
    fn a_row_verdict_the_key_decides_survives_in_the_state_dir() {
        let root = fixture("row-record");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let dir = record_dir(&run, &root);
        assert!(
            !dir.starts_with(target_dir(&root)),
            "{} is under the build root",
            dir.display()
        );
        assert!(
            dir.starts_with("/run/data"),
            "the record is under the run's state root: {}",
            dir.display()
        );
        let record = fixture("row-record-file").join(CAUGHT_RECORD);
        record_row(
            &batten_facts::unit_store::OnDisk,
            &record,
            "k-caught",
            &Verdict::Caught,
        );
        record_row(
            &batten_facts::unit_store::OnDisk,
            &record,
            "k-survived",
            &Verdict::Survived {
                want: String::from("case_a"),
            },
        );
        record_row(
            &batten_facts::unit_store::OnDisk,
            &record,
            "k-timeout",
            &Verdict::SuiteTimedOut { seconds: 9 },
        );
        let rows = recorded_rows(&batten_facts::unit_store::OnDisk, &record);
        assert!(!record.exists(), "a row per key, no record file");
        assert_eq!(rows.get("k-caught"), Some(&Verdict::Caught));
        assert_eq!(
            rows.get("k-survived"),
            Some(&Verdict::Survived {
                want: String::from("case_a")
            })
        );
        assert!(!rows.contains_key("k-timeout"), "a timeout is judged again");
        assert_eq!(
            recorded_caught(&batten_facts::unit_store::OnDisk, &record),
            ["k-caught"].map(String::from).into_iter().collect()
        );
    }

    /// Write `text` at `path` under `root`, its directories included.
    fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a file has a parent")).expect("dirs");
        fs::write(file, text).expect("write the fixture file");
    }

    /// Fails by: a module of another extension, or a rule the module does not
    /// spell exactly, read as the row's own case.
    #[test]
    fn a_rego_row_declares_its_own_case_only_by_an_exact_test_rule() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("own-case");
        let module = "package p\n\ntest_limit_is_ten if {\n\ttrue\n}\n";
        memory.put(&root, "policy/p.rego", module);
        memory.put(&root, "policy/p.txt", module);
        let row = |source: &str, want: &str| Row {
            want: want.to_owned(),
            ..row_from(source)
        };
        let owns = |source: &str, want: &str| declares_own_case(&memory, &root, &row(source, want));
        assert!(owns("policy/p.rego", "limit_is_ten"));
        assert!(!owns("policy/p.rego", "limit"));
        assert!(!owns("policy/p.txt", "limit_is_ten"));
        assert!(!owns("policy/absent.rego", "limit_is_ten"));
    }

    /// Fails by: an arm's candidate name taken without checking it resolves
    /// back to the path, so an absent task names a gate that is not there.
    #[test]
    fn a_subject_takes_an_arms_name_only_when_that_name_resolves_back_to_it() {
        let root = fixture("subject-name");
        put(&root, "policy/limit.rego", "package limit\n");
        assert_eq!(
            subject_name(
                &crate::run_cache::ParseCache::off(),
                &root,
                "policy/limit.rego"
            ),
            "limit"
        );
        assert_eq!(
            subject_name(
                &crate::run_cache::ParseCache::off(),
                &root,
                "mise-tasks/absent.sh"
            ),
            "mise-tasks/absent.sh"
        );
    }

    /// A sweep's task manifest and preset directory are the RUN'S (CLOUD-2904
    /// AU30): stated only on the run's environment, each names its arm; the
    /// preset directory loses its trailing slash as the process read did.
    /// Fails by: either read from the process's environment, where neither
    /// run's statement is set.
    #[test]
    fn the_declared_arms_are_read_from_the_runs_environment() {
        let env = batten_ambient::host::HostEnv::default()
            .set("MUTANT_TASKS", "au30/tasks.toml")
            .set("MUTANT_PRESETS", "au30/presets/");
        let cache = crate::run_cache::ParseCache::off().with_host_env(env);
        assert_eq!(task_manifest(&cache).as_deref(), Some("au30/tasks.toml"));
        assert_eq!(presets_dir(&cache).as_deref(), Some("au30/presets"));
    }

    /// Fails by: a program read as runnable whether or not a file answers.
    #[test]
    fn a_program_resolves_only_where_a_file_answers_to_it() {
        let root = fixture("resolves");
        put(&root, "bin/tool.sh", "#!/bin/sh\n");
        assert!(resolves(
            &crate::run_cache::ParseCache::off(),
            &root,
            "bin/tool.sh"
        ));
        assert!(!resolves(
            &crate::run_cache::ParseCache::off(),
            &root,
            "bin/absent.sh"
        ));
        assert!(!resolves(
            &crate::run_cache::ParseCache::off(),
            &root,
            "batten-no-program-is-called-this"
        ));
    }

    /// Fails by: the declaration arm reading outside its `scope` (or only
    /// outside it), or reading a path another arm's subject already claims,
    /// exactly or as a directory.
    #[test]
    fn the_declaration_arm_reads_only_its_scope_and_no_claimed_path() {
        let root = fixture("declaring-files");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        let declaring = format!("#{ROW}a|s/x/y/|case\n");
        let paths = [
            "in/decl.txt",
            "out/decl.txt",
            "claimed/inner.txt",
            "exact.txt",
        ];
        for path in paths {
            put(&root, path, &declaring);
        }
        crate::gitwrite::commit_paths(&root, &paths.map(String::from), "fixture").expect("commit");
        let table = |scope: &[&str]| crate::config_model::Mutate {
            gates: Vec::new(),
            scope: scope.iter().map(|glob| (*glob).to_owned()).collect(),
            ..crate::config_model::Mutate::default()
        };
        let env = batten_ambient::host::HostEnv::default();
        let mut scoped = BTreeMap::new();
        declaring_files(
            &batten_fsio::disk::Disk,
            &env,
            &root,
            &table(&["in/**"]),
            &mut scoped,
        );
        assert_eq!(
            scoped.keys().map(String::as_str).collect::<Vec<_>>(),
            ["in/decl.txt"]
        );
        let mut claimed = BTreeMap::from([
            (String::from("dir-gate"), String::from("claimed")),
            (String::from("file-gate"), String::from("exact.txt")),
        ]);
        declaring_files(
            &batten_fsio::disk::Disk,
            &env,
            &root,
            &table(&[]),
            &mut claimed,
        );
        assert_eq!(
            claimed.keys().map(String::as_str).collect::<Vec<_>>(),
            ["dir-gate", "file-gate", "in/decl.txt", "out/decl.txt"]
        );
    }

    /// Fails by: the build owed by a row the registered runner owns, or by a
    /// row already recorded caught. The staged directory is outside any cargo
    /// workspace, so the owed build fails at once rather than building one.
    /// A CONTROL IS KEYED BY ITS CASE AND THE UNMUTATED TREE, NEVER ITS ROW
    /// (CLOUD-2253): two rows naming one case over one tree share a control,
    /// and a different case, suite, tree or subject runs its own. Only a run
    /// that reported is kept.
    ///
    /// Fails by: every control sharing one key (a case judged on another's
    /// control), a row's own mutation in the key (the control re-run per row),
    /// or a could-not-look kept for the next row.
    #[test]
    fn a_control_is_keyed_by_its_case_and_tree_never_its_row() {
        let root = fixture("control-key");
        put(&root, "lib/r.rego", "limit := 10\n");
        put(&root, "lib/s.rego", "limit := 11\n");
        let staged = |tree: &str| Staged {
            dir: fixture("control-key-staged"),
            dirty: None,
            tree: tree.to_owned(),
            controls: std::collections::HashMap::new(),
            env: batten_ambient::host::HostEnv::default(),
            files: std::sync::Arc::new(crate::fsio::disk::Disk),
        };
        let suite = Suite::Cargo {
            path: String::from("tests/it/a.rs"),
        };
        let row = |slug: &str, want: &str, source: &str| Row {
            slug: slug.to_owned(),
            script: format!("s/10/{slug}/"),
            want: want.to_owned(),
            source: source.to_owned(),
            suite: None,
            resolved: None,
        };
        let one = staged("tree-1");
        let key = |staged: &Staged, suite: &Suite, row: &Row| {
            control_key(&batten_fsio::disk::Disk, &root, staged, suite, row)
        };
        let base = key(&one, &suite, &row("a", "case_a", "lib/r.rego"));
        assert_eq!(base, key(&one, &suite, &row("b", "case_a", "lib/r.rego")));
        assert_ne!(base, key(&one, &suite, &row("a", "case_b", "lib/r.rego")));
        assert_ne!(base, key(&one, &suite, &row("a", "case_a", "lib/s.rego")));
        assert_ne!(
            base,
            key(&staged("tree-2"), &suite, &row("a", "case_a", "lib/r.rego"))
        );
        let other = Suite::Cargo {
            path: String::from("tests/it/b.rs"),
        };
        assert_ne!(base, key(&one, &other, &row("a", "case_a", "lib/r.rego")));

        let reported = Selection {
            selected: 1,
            ok: true,
            reach: Reach::Reported,
        };
        assert!(kept(&reported));
        for reach in [
            Reach::TimedOut,
            Reach::Errored,
            Reach::Silent,
            Reach::Unspawned,
        ] {
            assert!(!kept(&Selection { reach, ..reported }), "{reach:?}");
        }
    }

    #[test]
    fn the_build_is_owed_only_by_a_declared_uncaught_cargo_row() {
        let root = fixture("build-owed");
        put(
            &root,
            "policy/probe.rego",
            &format!("#{SUITE}crates/k/tests/it/a.rs\n#{ROW}one|s/x/y/|case_a\n"),
        );
        let names = [String::from("probe")];
        let none = std::collections::HashSet::new();
        let elsewhere = Registry::parse("cargo-mutants=policy/*.rego").expect("parses");
        let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), &root, "probe") else {
            panic!("the module resolves to a gate");
        };
        let caught: std::collections::HashSet<String> = gate
            .rows
            .iter()
            .map(|row| row_key(&crate::run_cache::ParseCache::off(), &root, &gate, row))
            .collect();
        // THE DECISION, NEVER THE BUILD (CLOUD-2904): asked through
        // `build_if_owed`, the owed case built the cargo suites, 74 ms.
        assert!(
            !build_owed(
                &crate::run_cache::ParseCache::off(),
                &root,
                &names,
                &elsewhere,
                &none
            ),
            "a row the registered runner owns"
        );
        assert!(
            !build_owed(
                &crate::run_cache::ParseCache::off(),
                &root,
                &names,
                &Registry::default(),
                &caught
            ),
            "every row recorded caught"
        );
        assert!(build_owed(
            &crate::run_cache::ParseCache::off(),
            &root,
            &names,
            &Registry::default(),
            &none
        ));
    }

    /// Fails by: a row's caught key answered as a constant (`row_key` read as
    /// a fixed string), so a row whose script or whose gate's source changed
    /// keeps the catch recorded against what it was (CLOUD-2789).
    #[test]
    fn a_row_is_keyed_by_its_script_and_its_gate_source() {
        let root = fixture("row-key");
        let rego = format!("#{ROW}one|s/x/y/|case_a\n#{ROW}two|s/a/b/|case_b\n");
        put(&root, "policy/probe.rego", &rego);
        let keys = |root: &Path| -> Vec<String> {
            let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), root, "probe") else {
                panic!("the module resolves to a gate");
            };
            gate.rows
                .iter()
                .map(|row| row_key(&crate::run_cache::ParseCache::off(), root, &gate, row))
                .collect()
        };
        let before = keys(&root);
        assert_eq!(before.len(), 2, "premise: two rows");
        assert_ne!(before[0], before[1], "two scripts, two keys");
        put(
            &root,
            "policy/probe.rego",
            &format!("{rego}package edited\n"),
        );
        let after = keys(&root);
        assert_ne!(before[0], after[0], "the gate's source is keyed");
    }

    /// CLOUD-2533: one gate's rows are judged across the shards, each by one,
    /// and a gate-level finding is reported by one shard. Every row is recorded
    /// caught, so no suite runs. Fails by: a sweep that ignores its shard for
    /// rows or for gate-level findings, numbers the gates unsorted, numbers a
    /// stopped gate's rows, or sweeps a gate named twice twice.
    #[test]
    fn a_sharded_sweep_judges_each_row_and_reports_each_gate_once() {
        let root = fixture("sweep-shard");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        let rows = (0..5)
            .map(|row| format!("#{ROW}r{row}|s/x/y/|case_{row}\n"))
            .collect::<Vec<_>>()
            .concat();
        put(
            &root,
            "policy/probe.rego",
            &format!("#{SUITE}crates/k/tests/it/a.rs\n{rows}"),
        );
        put(&root, "crates/k/tests/it/a.rs", "\n");
        put(
            &root,
            "policy/mm-nosuite.rego",
            &format!("#{SUITE}crates/k/tests/it/absent.rs\n#{ROW}m0|s/x/y/|case_m\n"),
        );
        crate::gitwrite::commit_paths(
            &root,
            &[
                String::from("policy/probe.rego"),
                String::from("policy/mm-nosuite.rego"),
                String::from("crates/k/tests/it/a.rs"),
            ],
            "fixture",
        )
        .expect("commit");
        let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), &root, "probe") else {
            panic!("the module resolves to a gate");
        };
        let work = fixture("sweep-shard-work");
        let keys: Vec<String> = gate
            .rows
            .iter()
            .map(|row| row_key(&crate::run_cache::ParseCache::off(), &root, &gate, row))
            .collect();
        fs::write(work.join(CAUGHT_RECORD), keys.join("\n")).expect("record every row caught");
        let names = [
            "zz-missing",
            "probe",
            "bb-missing",
            "aa-missing",
            "mm-nosuite",
            "probe",
        ]
        .map(String::from);
        let mut judged = Vec::new();
        let mut reported = Vec::new();
        for k in 0..2 {
            let mut progress = Vec::new();
            let sweep = sweep_shard(
                (
                    &crate::mutate::schema::RunSuite::real(),
                    &crate::run_cache::ParseCache::off(),
                ),
                &root,
                &names,
                work.clone(),
                &Registry::default(),
                Some((k, 2)),
                &mut progress,
            )
            .expect("the sweep stages");
            let said = String::from_utf8(progress).expect("utf-8");
            judged.push(
                said.lines()
                    .filter_map(|line| line.split(" probe ").nth(1))
                    .filter_map(|rest| rest.split(' ').next())
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            );
            reported.push(
                sweep
                    .findings
                    .iter()
                    .map(|finding| finding.gate.clone())
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(
            judged,
            [vec!["r0", "r2", "r4"], vec!["r1", "r3"]],
            "each row once, numbered past the gate a missing suite stopped"
        );
        assert_eq!(
            reported,
            [
                vec![
                    String::from("aa-missing"),
                    String::from("mm-nosuite"),
                    String::from("zz-missing")
                ],
                vec![String::from("bb-missing")]
            ],
            "each gate-level finding once, by its sorted position"
        );
    }

    /// CLOUD-2533: a shard that owns no row stages nothing, so it pays no copy
    /// of the tree and no build. Fails by: the empty shard staged anyway.
    #[test]
    fn a_shard_owning_no_row_stages_nothing() {
        let root = fixture("sweep-empty-shard");
        let work = fixture("sweep-empty-shard-work");
        let sweep = sweep_shard(
            (
                &crate::mutate::schema::RunSuite::real(),
                &crate::run_cache::ParseCache::off(),
            ),
            &root,
            &[String::from("aa-missing")],
            work.clone(),
            &Registry::default(),
            Some((1, 2)),
            &mut std::io::sink(),
        )
        .expect("nothing to stage");
        assert!(sweep.findings.is_empty(), "shard 0 reports the gate");
        assert_eq!((sweep.declared, sweep.gates), (0, 0));
        assert!(!work.join(".git").exists(), "the tree was never staged");
    }

    /// Fails by: the staged copy left without a repository, a path the
    /// checkout stopped tracking left staged, or an unchanged tracked file
    /// cleared and copied again (its timestamp, an input set here, then moves).
    #[test]
    fn a_restaged_tree_drops_what_is_untracked_and_keeps_what_is_unchanged() {
        let root = fixture("restage");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(&root, "keep.txt", "kept\n");
        put(&root, "drop.txt", "dropped\n");
        crate::gitwrite::commit_paths(
            &root,
            &[String::from("keep.txt"), String::from("drop.txt")],
            "both",
        )
        .expect("commit");
        let work = fixture("restage-work");
        Staged::new(
            std::sync::Arc::new(crate::fsio::disk::Disk),
            &batten_ambient::host::HostEnv::default(),
            &root,
            work.clone(),
        )
        .expect("the first stage");
        assert!(
            work.join(".git").is_dir(),
            "the staged copy is a repository"
        );
        let set = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(work.join("keep.txt"))
            .expect("open the staged copy")
            .set_modified(set)
            .expect("set its timestamp");
        crate::gitwrite::commit_paths(&root, &[String::from("keep.txt")], "one").expect("commit");
        Staged::new(
            std::sync::Arc::new(crate::fsio::disk::Disk),
            &batten_ambient::host::HostEnv::default(),
            &root,
            work.clone(),
        )
        .expect("the second stage");
        assert!(
            !work.join("drop.txt").exists(),
            "a path no longer tracked is cleared"
        );
        let kept = fs::metadata(work.join("keep.txt"))
            .and_then(|meta| meta.modified())
            .expect("the kept file's timestamp");
        assert_eq!(kept, set, "an unchanged file is not rewritten");
    }

    /// Fails by: the mutation's shape answered as a constant: an untouched
    /// subject read as changed, or a changed one's code lines miscounted.
    #[test]
    fn a_diff_shape_reads_the_staged_subject_against_the_checkout() {
        let root = fixture("diff-shape");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(&root, "a.txt", "one\ntwo\nthree\n");
        crate::gitwrite::commit_paths(&root, &[String::from("a.txt")], "a").expect("commit");
        let staged = Staged::new(
            std::sync::Arc::new(crate::fsio::disk::Disk),
            &batten_ambient::host::HostEnv::default(),
            &root,
            fixture("diff-shape-work"),
        )
        .expect("stage");
        assert_eq!(
            diff_shape(&batten_fsio::disk::Disk, &root, &staged, None, "a.txt"),
            (false, 0)
        );
        put(staged.dir(), "a.txt", "one\nTWO\nTHREE\n");
        assert_eq!(
            diff_shape(&batten_fsio::disk::Disk, &root, &staged, None, "a.txt"),
            (true, 4)
        );
    }

    /// Fails by: an ordinary subdirectory skipped as though it were the build
    /// directory (the `target` test inverted), or a hidden or `target`
    /// directory entered.
    #[test]
    fn collecting_files_enters_every_directory_but_hidden_and_target() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("collect-files");
        for path in [
            "d/w.rs",
            "d/sub/x.rs",
            "d/target/y.rs",
            "d/.hidden/z.rs",
            "d/n.txt",
        ] {
            memory.put(&root, path, "");
        }
        let mut files = Vec::new();
        collect_files(&memory, &root, "d", "rs", true, &mut files);
        files.sort();
        assert_eq!(files, ["d/sub/x.rs", "d/w.rs"]);
    }

    /// Fails by: a pytest suite's case census answered as a constant, or a
    /// line that merely mentions a test function counted.
    #[test]
    fn a_pytest_suite_counts_its_test_functions() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("total-cases");
        memory.put(
            &root,
            "test_x.py",
            "def test_a():\n    pass\n\n    def test_nested():\n        pass\n\ndef helper():\n    test_a()\n\ndef test_b():\n    pass\n",
        );
        let pytest = Suite::Pytest {
            path: String::from("test_x.py"),
        };
        assert_eq!(total_cases(&memory, &root, &pytest), 3);
        let cargo = Suite::Cargo {
            path: String::from("test_x.py"),
        };
        assert_eq!(total_cases(&memory, &root, &cargo), 0);
    }

    /// Fails by: a test target that embeds nothing read as embedding every
    /// source, which mutates every row in place and rebuilds it.
    #[test]
    fn a_test_target_embeds_only_what_its_dep_info_lists() {
        let built = Prebuilt {
            binaries: PathBuf::new(),
            metadata: PathBuf::new(),
            embedded: Vec::new(),
            test_embedded: vec![String::from("mise-tasks")],
            dirty: std::cell::Cell::new(false),
        };
        assert!(built.tests_embed("mise-tasks/toy.sh"));
        assert!(!built.tests_embed("src/lib.rs"));
        assert!(!built.tests_embed("mise-tasks-other/toy.sh"));
    }

    /// Fails by: a build owed by another runner's suite, by reused binaries
    /// that are clean, or not owed by a cargo suite that reuses nothing or
    /// reuses dirty binaries.
    #[test]
    fn only_a_cargo_suite_without_clean_binaries_owes_a_build() {
        assert!(owes_build(true, false, false));
        assert!(owes_build(true, true, true));
        assert!(!owes_build(true, true, false));
        assert!(!owes_build(false, false, false));
        assert!(!owes_build(false, true, true));
    }

    /// Fails by: the recorded build credited with embedding nothing, or its
    /// test targets with nothing, so a mutation of a subject the build reads
    /// is judged on binaries that never saw it.
    #[test]
    fn a_recorded_build_embeds_what_its_dep_info_names() {
        let memory = batten_fsio::memory::Memory::new();
        let staged = memory.scratch("embedded-staged");
        let target = memory.scratch("embedded-target");
        let deps = target.join("debug/deps");
        memory.create_dir_all_at(&deps).unwrap();
        let at = crate::git::canonical(&staged);
        memory.put(
            &deps,
            "toy-0a.d",
            &format!("{}:\n", at.join("tests/../mise-tasks/toy.sh").display()),
        );
        memory.put(
            &deps,
            "libtoy-0b.d",
            &format!("{}:\n", at.join("src/lib.rs").display()),
        );
        let metadata = target.join("cargo-metadata.json");
        memory.put(
            &target,
            "cargo-metadata.json",
            r#"{"packages": [{"targets": [{"name": "toy", "kind": ["test"]}, {"name": "libtoy", "kind": ["lib"]}]}]}"#,
        );
        let built = with_embedded(
            &memory,
            Prebuilt {
                binaries: PathBuf::new(),
                metadata,
                embedded: Vec::new(),
                test_embedded: Vec::new(),
                dirty: std::cell::Cell::new(false),
            },
            &target,
            &staged,
        );
        assert_eq!(
            built.embedded,
            ["mise-tasks/toy.sh", "src/lib.rs"].map(String::from)
        );
        assert_eq!(built.test_embedded, ["mise-tasks/toy.sh"].map(String::from));
    }

    /// Fails by: the suite's binary id answered as nothing; a library target
    /// skipped (its kind test joined with `&&`); or a target whose root file
    /// does not hold the suite, or whose file is no root file, taken as its
    /// owner (the depth test joined with `||`).
    #[test]
    fn a_suites_binary_is_the_deepest_target_root_that_holds_it() {
        let memory = batten_fsio::memory::Memory::new();
        let staged = memory.scratch("suite-binary");
        let canonical = crate::git::canonical(&staged);
        let src = |path: &str| canonical.join(path).to_string_lossy().into_owned();
        let doc = batten_facts::json::json!({
            "packages": [{
                "name": "pkg",
                "targets": [
                    {"name": "pkg", "kind": ["lib"], "src_path": src("src/lib.rs")},
                    {"name": "it", "kind": ["test"], "src_path": src("tests/it/main.rs")},
                    {"name": "other", "kind": ["test"], "src_path": src("tests/other.rs")},
                    {"name": "tool", "kind": ["bin"], "src_path": src("tools/main.rs")},
                ],
            }],
        });
        let metadata = staged.join("metadata.json");
        memory
            .write_at(&metadata, doc.to_string())
            .expect("write the metadata");
        let binary = |suite: &str| suite_binary(&memory, &metadata, &staged, suite);
        assert_eq!(binary("src/x.rs").as_deref(), Some("pkg"));
        assert_eq!(binary("tests/it/mutate.rs").as_deref(), Some("pkg::it"));
        assert_eq!(binary("tests/other.rs").as_deref(), Some("pkg::other"));
        assert_eq!(binary("tools/x.rs").as_deref(), Some("pkg::bin/tool"));
        assert_eq!(binary("tests/flat.rs"), None);
    }

    /// Fails by: a declaring file's word counts gaining where they should
    /// fall (`+=` for `-=`), or a word mentioned exactly as often as at base
    /// read as enrolled (`>=` for `>`).
    #[test]
    fn a_gate_is_enrolled_only_when_its_name_is_mentioned_more_than_at_base() {
        let root = fixture("enrolled-since");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        let config = crate::config_model::CONFIG_FILE;
        put(&root, config, "alpha beta beta\n");
        crate::gitwrite::commit_paths(&root, &[String::from(config)], "base").expect("commit");
        put(&root, config, "alpha beta gamma\n");
        let names = ["alpha", "beta", "gamma", "delta"].map(String::from);
        let changed = std::collections::BTreeSet::from([String::from(config)]);
        assert_eq!(
            enrolled_since(
                &crate::run_cache::ParseCache::off(),
                &root,
                "HEAD",
                &names,
                &changed
            ),
            std::collections::BTreeSet::from([String::from("gamma")])
        );
    }

    /// Fails by: a shard outside `0 <= k < n` accepted, where `n = 0` divides
    /// by zero and `k >= n` judges a shard that does not exist; or a valid one
    /// refused.
    #[test]
    fn a_registered_run_refuses_a_shard_shard_parsed_never_yields() {
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("registered-shard-bounds");
        let changed = std::collections::BTreeSet::new();
        let run = |shard| {
            run_registered(
                &memory,
                &batten_ambient::host::HostEnv::open(),
                &root,
                &Registry::default(),
                &changed,
                RunnerKind::Declared,
                shard,
            )
        };
        assert!(run(Some((0, 1))).is_ok(), "0/1 is a shard");
        for bad in [(0, 0), (2, 2), (3, 2)] {
            assert!(run(Some(bad)).is_err(), "{bad:?} is not a shard");
        }
    }

    /// Fails by: a runner other than `command` spawning anything, or the owned
    /// sources miscounted.
    #[test]
    fn only_the_command_runner_runs_and_every_owned_source_is_counted() {
        let root = fixture("registered");
        put(&root, "elsewhere/x.rs", "fn f() {}\n");
        let changed = std::collections::BTreeSet::from([String::from("elsewhere/x.rs")]);
        let declared = run_registered(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::open(),
            &root,
            &Registry::default(),
            &changed,
            RunnerKind::Declared,
            None,
        )
        .expect("the declared runner returns at once");
        assert_eq!((declared.sources, declared.findings), (1, Vec::new()));
        let owned = Registry::parse("cargo-mutants=elsewhere/*.rs").expect("parses");
        let cargo_mutants = run_registered(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::open(),
            &root,
            &owned,
            &changed,
            RunnerKind::CargoMutants,
            Some((0, 1)),
        )
        .expect("cargo-mutants is never spawned here");
        assert_eq!(
            (cargo_mutants.sources, cargo_mutants.findings),
            (1, Vec::new())
        );
    }

    /// Fails by: the wait answering anything but the child's own status and
    /// `false`, or leaving the group the child led alive once it exits — the
    /// background job then holds the fifo this case reads to its end open past
    /// the deadline.
    ///
    /// Through the module's own [`spawn`], so no spawn site exists for the case
    /// alone. That spawn captures to files it reads at the exit, before a stray
    /// job could write, so the job is observed through a fifo instead: the suite
    /// opens its write end and the job inherits it, and the read reaches its end
    /// only once every writer — the job included — is gone.
    /// Fails by: a captured stream lost (the caller's parse reads nothing), or
    /// stdout and stderr crossed. The live half is [`super::pump_into`]'s and is
    /// asserted in `exec`'s pump case: a chunk reaches every sink before the
    /// next is read.
    #[test]
    fn a_captured_run_keeps_both_streams_while_pumping_them() {
        let dir = crate::scratch::scratch("mutate-said-captured");
        let bound = std::time::Duration::from_secs(60);
        let chatty = [
            String::from("-c"),
            // Past one pipe's 64 KiB on each stream: a wait-then-read deadlocks.
            String::from(
                "head -c 200000 /dev/zero | tr '\\0' o; echo; head -c 200000 /dev/zero | tr '\\0' e >&2",
            ),
        ];
        let ran = spawn(
            &batten_ambient::host::HostEnv::open(),
            &dir,
            Program::Suite("sh"),
            &chatty,
            &[],
            bound,
        )
        .expect("sh runs");
        assert_eq!(ran.outcome, Outcome::Passed, "the run is not deadlocked");
        assert_eq!(ran.stdout.trim_end().len(), 200_000);
        assert!(!ran.stdout.contains('e'));
        assert_eq!(ran.output.matches('e').count(), 200_000);
    }

    /// Fails by: a suite its bound ended keeping the reach its output gave
    /// (the `reach` override dropped), so a hang reads as a run that reported.
    #[test]
    fn a_suite_its_bound_ended_reached_timed_out() {
        let reported = Selection {
            selected: 3,
            ok: true,
            reach: Reach::Reported,
        };
        assert_eq!(
            ended_at_bound(reported),
            Selection {
                selected: 3,
                ok: true,
                reach: Reach::TimedOut,
            }
        );
    }

    /// A cargo run's selection counts BOTH runners' case lines, is green only
    /// where the run passed AND compiled, and is reported where EITHER runner
    /// printed its summary.
    ///
    /// Fails by: the two counts subtracted or multiplied, `ok` taking a failed
    /// run or a compile error as green, or a libtest-only run read as silent.
    #[test]
    fn a_cargo_selection_counts_both_runners_and_greens_only_a_compiled_pass() {
        let cache = crate::run_cache::ParseCache::off();
        let suite = Suite::Cargo {
            path: String::from("tests/toy.rs"),
        };
        let output = String::from(
            "test a ... ok\ntest b ... ok\ntest result: ok.\n        PASS [   0.004s] batten::it c\n",
        );
        let of = |outcome: Outcome, output: &str| {
            let ran = Ran {
                outcome,
                output: output.to_owned(),
                stdout: String::new(),
            };
            // The cargo arm reads no directory; any path but the cwd will do.
            selection_of(
                &cache,
                &ran,
                &suite,
                "a",
                Path::new("unread"),
                Path::new("junit.xml"),
            )
        };
        assert_eq!(
            of(Outcome::Passed, &output),
            Selection {
                selected: 3,
                ok: true,
                reach: Reach::Reported,
            }
        );
        assert!(!of(Outcome::Failed(Some(1)), &output).ok);
        let broken = format!("{output}error: could not compile `toy`\n");
        assert!(!of(Outcome::Passed, &broken).ok);
    }

    /// The bound ends a hung suite's WHOLE GROUP, a member it never started
    /// itself included, as `TimedOut`, and the row names the clock, never the filter (CLOUD-1860, CLOUD-2059):
    /// `mutate::a_suite_that_hangs_is_ended_by_the_sweeps_own_bound`'s
    /// assertions, in process (CLOUD-2904).
    ///
    /// Fails by: a run its bound ended answered with how the killed child
    /// exited rather than `TimedOut` (the `outcome` override dropped), a bound
    /// that kills the direct child alone (the member lives on), or a timed-out
    /// run reported as `names-no-case`, or as a
    /// verdict, rather than as the could-not-look `suite-timed-out`.
    /// The idle child `a_bound_ends_the_suites_whole_group_and_names_the_clock`
    /// spawns: it reads stdin until the parent closes it or a kill ends it.
    #[test]
    #[ignore = "a helper child, run only as a re-executed process"]
    fn an_idle_child_reads_stdin_to_its_end() {
        let _ = std::io::read_to_string(batten_ambient::stdio::stdin());
    }

    #[test]
    fn a_bound_ends_the_suites_whole_group_and_names_the_clock() {
        if !cfg!(unix) {
            return;
        }
        // DETERMINISTIC, NO SHELL, NO RETRY. The test leads the suite's group
        // itself, as `spawn_command` does, and joins its member before the
        // bound starts: `spawn` returns only after `exec`, so the group exists,
        // and the member is in it before `wait_bounded` arms its clock.
        // HELD ON AN EVENT, NOT A TIMER: each child is this test binary in
        // `an_idle_child_reads_stdin_to_its_end`, blocked on a stdin this test
        // keeps open, so only the kill can end it. No helper program is named
        // (CLOUD-3135): the door builds it from `Program::Engine`.
        let (leader_reads, _leader_in) = std::io::pipe().expect("a pipe the case holds");
        let exe = std::env::current_exe().expect("this test binary");
        let idle = [
            "mutate::tests::an_idle_child_reads_stdin_to_its_end",
            "--exact",
            "--ignored",
            "--quiet",
        ];
        let mut leader = batten_ambient::process::compio_command(
            &batten_ambient::process::Program::Engine(exe.clone()),
        );
        let _ = leader.args(idle);
        crate::exec::lead_group(&mut leader);
        let _ = leader.stdin(std::process::Stdio::from(leader_reads));
        let _ = leader.stdout(std::process::Stdio::null());
        let (runtime, leader) =
            crate::capture::spawned(|| leader.spawn()).expect("the idle child runs");
        let mut member =
            batten_ambient::process::command(&batten_ambient::process::Program::Engine(exe));
        member.args(idle);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(
            &mut member,
            i32::try_from(leader.id()).expect("a pid"),
        );
        let mut member = member
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("the member joins the suite's group");
        let _member_in = member.stdin.take();
        let (status, timed_out) = crate::capture::drive(
            &runtime,
            leader,
            None,
            crate::capture::Timing {
                bound: Some(std::time::Duration::from_millis(1)),
                term_grace: Some(TERMINATE_GRACE),
                drain: crate::exec::PIPE_DRAIN_TIMEOUT,
                end_group: true,
            },
            ((Vec::new(), Vec::new()), None),
        )
        .expect("the wait ends");
        assert!(timed_out, "{status:?}");
        // A member the kill missed blocks on its held stdin: the profile's own
        // bound fails the case, so this blocking reap is never a hang.
        let ended = member.wait().expect("the member is ours");
        assert!(!ended.success(), "{ended:?}");
        let ran = bounded(
            Ran {
                outcome: Outcome::Failed(None),
                output: String::new(),
                stdout: String::new(),
            },
            timed_out,
        );
        assert_eq!(ran.outcome, Outcome::TimedOut);
        let finished = Ran {
            outcome: Outcome::Passed,
            output: String::new(),
            stdout: String::new(),
        };
        assert_eq!(bounded(finished, false).outcome, Outcome::Passed);
        let dir = std::env::temp_dir();
        let row = Row {
            slug: String::from("toy"),
            script: String::new(),
            want: String::from("over_the_limit_is_refused"),
            source: String::from("tests/toy.rs"),
            suite: None,
            resolved: None,
        };
        let suite = Suite::Cargo {
            path: String::from("tests/toy.rs"),
        };
        // THE SWEEP'S OWN READING OF THE KILLED RUN: `run_suite`'s half after
        // the spawn, over the run the bound just ended, reaches `TimedOut`
        // whatever the suite printed before.
        let run = crate::run_cache::ParseCache::off();
        let report = dir.join("junit.xml");
        let selection = selection_of(&run, &ran, &suite, &row.want, &dir, &report);
        assert_eq!(selection.reach, Reach::TimedOut, "{selection:?}");
        let verdict =
            unreported(&run, &selection, &suite, &row).expect("a timed-out run reports no case");
        assert!(
            matches!(verdict, Verdict::SuiteTimedOut { .. }),
            "{verdict}"
        );
        assert!(
            verdict.could_not_look(),
            "a killed suite is could-not-look: {verdict}"
        );
        assert!(
            verdict.to_string().starts_with("suite-timed-out"),
            "{verdict}"
        );
    }

    #[test]
    fn a_suite_that_exits_is_answered_with_its_status_and_its_group_is_ended() {
        // Only unix has the group to end; elsewhere the wait is waited out.
        if !cfg!(unix) {
            return;
        }
        let dir = crate::scratch::scratch("mutate-suite-exits");
        let bound = std::time::Duration::from_secs(60);
        let made = spawn(
            &batten_ambient::host::HostEnv::open(),
            &dir,
            Program::Suite("mkfifo"),
            &[String::from("held")],
            &[],
            bound,
        )
        .expect("mkfifo runs");
        assert_eq!(made.outcome, Outcome::Passed, "{}", made.output);
        let fifo = dir.join("held");
        // TWO SIDES AT ONCE (`batten_ambient::thread::both`, CLOUD-3135):
        // opening a fifo's read end blocks until a writer opens it, which is
        // the suite on the other side.
        // The suite names its own pid and its job's, so a job that outlives the
        // group kill can be described rather than only waited out (CLOUD-2514).
        let (read, ran) = batten_ambient::thread::both(
            move || crate::fsio::stream::source_text(&fifo),
            || {
                spawn(
                    &batten_ambient::host::HostEnv::open(),
                    &dir,
                    Program::Suite("sh"),
                    &[
                        String::from("-c"),
                        String::from(
                            "echo $$ >leader; exec 3>held; (sleep 30; echo orphaned >&3) & echo $! >job; exit 3",
                        ),
                    ],
                    &[],
                    bound,
                )
            },
        );
        let ran = ran.expect("the wait answers");
        assert_eq!(ran.outcome, Outcome::Failed(Some(3)), "{}", ran.output);
        // AN EVENT, NOT A CLOCK (CLOUD-2789): the fifo reads to its end once
        // its last holder is gone, and a job the group kill missed writes
        // `orphaned` into it before it goes.
        assert_eq!(
            read.expect("read the fifo to its end"),
            "",
            "the job the suite left running outlived the group kill: {}",
            survivors(&dir)
        );
    }

    /// Fails by: the drain answering before the group end, or the group left
    /// standing while the drain waits on its EOF. The suite's job holds its
    /// stdout and would write `late` into it; only the group end closes the
    /// pipe without it, and that EOF is what `spawn` returns on (CLOUD-2789).
    #[test]
    fn a_grandchild_holding_the_pipe_is_ended_and_its_eof_drains_the_capture() {
        // Only unix has the group whose end delivers the EOF.
        if !cfg!(unix) {
            return;
        }
        let dir = crate::scratch::scratch("mutate-held-pipe");
        let ran = spawn(
            &batten_ambient::host::HostEnv::open(),
            &dir,
            Program::Suite("sh"),
            &[
                String::from("-c"),
                String::from("(sleep 30; echo late) & echo early"),
            ],
            &[],
            std::time::Duration::from_secs(60),
        )
        .expect("the wait answers");
        assert_eq!(ran.outcome, Outcome::Passed, "{}", ran.output);
        assert!(ran.output.contains("early"), "{}", ran.output);
        assert!(
            !ran.output.contains("late"),
            "the job holding the pipe outlived the group end: {}",
            ran.output
        );
    }

    /// Fails by: the sweep sending nothing. The suite leads a group holding a
    /// `sleep 30` and waits on it, so only a sweep of that group returns it
    /// before the sleep would.
    ///
    /// Driven directly, because the interleaving that leaves a member behind is
    /// Darwin's alone (CLOUD-2514): on Linux the first kill never misses one.
    #[test]
    fn a_sweep_ends_what_is_left_in_a_group() {
        // Only unix has the group to sweep.
        if !cfg!(unix) {
            return;
        }
        let dir = crate::scratch::scratch("mutate-sweep");
        let bound = std::time::Duration::from_secs(60);
        let made = spawn(
            &batten_ambient::host::HostEnv::open(),
            &dir,
            Program::Suite("mkfifo"),
            &[String::from("ready")],
            &[],
            bound,
        )
        .expect("mkfifo runs");
        assert_eq!(made.outcome, Outcome::Passed, "{}", made.output);
        let suite = dir.clone();
        let ready = dir.join("ready");
        // THE SUITE AND ITS SWEEPER AT ONCE (`batten_ambient::thread::both`,
        // CLOUD-3135). The fifo's open blocks until the suite writes, so the
        // read is the wait: an event, never a clock (CLOUD-2789).
        let (ran, ()) = batten_ambient::thread::both(
            move || {
                spawn(
                    &batten_ambient::host::HostEnv::open(),
                    &suite,
                    Program::Suite("sh"),
                    &[
                        String::from("-c"),
                        String::from("sleep 30 & echo $$ >ready; wait"),
                    ],
                    &[],
                    bound,
                )
            },
            move || {
                let leader: u32 = crate::fsio::stream::source_text(ready)
                    .expect("read the fifo")
                    .trim()
                    .parse()
                    .expect("a pid");
                sweep_group(leader);
            },
        );
        // An unswept suite waits its sleep out and passes, which the assertion
        // below refuses.
        let ran = ran.expect("the wait answers");
        assert_ne!(ran.outcome, Outcome::Passed, "{}", ran.output);
    }

    /// What a group kill left behind in `dir`'s suite: the leader's and the job's
    /// pids as the suite wrote them, whether the leader's group still answers a
    /// probe, and each survivor's pid, parent, group, state and name.
    ///
    /// It signals nothing. A failing case's job is `sleep 30` and ends on its own,
    /// while any pid read here may already have been reused by the time `kill`
    /// would run, so a cleanup could only trade a bounded leak for a stranger.
    fn survivors(dir: &std::path::Path) -> String {
        let read = |name: &str| {
            crate::fsio::stream::source_text(dir.join(name))
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let (leader, job) = (read("leader"), read("job"));
        // Through the module's own `spawn`, as the case's suites are, so the
        // probe and the listing compile on every target the case is built for.
        let kill = |args: &[&str]| {
            spawn(
                &batten_ambient::host::HostEnv::open(),
                dir,
                Program::Suite("kill"),
                &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
                &[],
                std::time::Duration::from_secs(10),
            )
            .map_or_else(
                |err| format!("kill: {err}"),
                |ran| format!("{:?}", ran.outcome),
            )
        };
        // An empty pid would ask `kill` about nothing, or every row about "".
        let named = |field: &str| !field.is_empty() && (field == leader || field == job);
        let group = if leader.is_empty() {
            String::from("no leader pid written")
        } else {
            kill(&["-0", "--", &format!("-{leader}")])
        };
        let rows = spawn(
            &batten_ambient::host::HostEnv::open(),
            dir,
            Program::Suite("ps"),
            &[
                String::from("-A"),
                String::from("-o"),
                String::from("pid=,ppid=,pgid=,stat=,comm="),
            ],
            &[],
            std::time::Duration::from_secs(10),
        )
        .map(|listed| {
            listed
                .output
                .lines()
                .filter(|line| line.split_whitespace().take(3).any(&named))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        let listing = rows.map_or_else(|err| format!("ps: {err}"), |rows| rows.join(" / "));
        format!("leader {leader}, job {job}, group probe {group}, ps [{listing}]")
    }

    /// Fails by: a module's own case not judged at all, or a mutation that
    /// changed its code read as inert or as rewriting only its own row. Over a
    /// one-rule fixture whose module declares its own row and the case it names.
    #[test]
    fn a_rego_row_is_judged_by_its_modules_own_case() {
        let root = fixture("own-module");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(
            &root,
            "batten.toml",
            "version = 1\n\n[[rule]]\nid = \"limit-probe\"\nkind = \"policy\"\n\
             scope = \"tree\"\nmodule = \"policy/limit.rego\"\nseverity = \"warn\"\n\
             no_fix_reason = \"this row exists to carry its module's own case\"\n\n\
             [[verdict]]\nid = \"the limit moved\"\ngloss = \"the limit is not ten\"\n\
             class = \"What this fixture's probe asserts, at the length explain answers with.\"\n\n\
             [[verdict.route]]\nid = \"read the limit\"\nkind = \"document\"\n\
             target = \"policy/limit.rego\"\n",
        );
        put(
            &root,
            "policy/limit.rego",
            &format!(
                "#{ROW}limit-moved|s/^limit := 10$/limit := 11/|limit_is_ten\n\
                 package batten\n\nrules contains \"limit-probe\"\n\nlimit := 10\n\n\
                 violation contains {{\n\t\"rule\": \"limit-probe\",\n\t\"verdict\": \"the limit moved\",\n\
                 }} if {{\n\tlimit != 10\n}}\n\n\
                 test_limit_is_ten if {{\n\tlimit == 10\n}}\n"
            ),
        );
        crate::gitwrite::commit_paths(
            &root,
            &[
                String::from("batten.toml"),
                String::from("policy/limit.rego"),
            ],
            "fixture",
        )
        .expect("commit");
        let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), &root, "limit") else {
            panic!("the module resolves to a gate");
        };
        let [row] = gate.rows.as_slice() else {
            panic!("the module declares exactly one row");
        };
        assert!(
            declares_own_case(&batten_fsio::disk::Disk, &root, row),
            "the row names its own case"
        );
        let mut staged = Staged::new(
            std::sync::Arc::new(crate::fsio::disk::Disk),
            &batten_ambient::host::HostEnv::default(),
            &root,
            fixture("own-module-work"),
        )
        .expect("stage");
        assert_eq!(
            judge_by_module(
                &crate::run_cache::ParseCache::off(),
                &root,
                &mut staged,
                row
            )
            .expect("the module judges"),
            Some(Verdict::Caught)
        );
    }

    /// A COULD-NOT-LOOK SAYS WHY (CLOUD-2986). 175 rows printed
    /// `suite-did-not-run` with the error that caused it discarded, so nobody
    /// could tell an engine pin from a parse fault. Over the `own-module` shape,
    /// staged, with the checkout's config then broken (the authority `case`
    /// reads): the verdict carries a non-empty cause. Fails by: an `Err(_)`
    /// arm that drops the error again.
    #[test]
    fn a_could_not_look_row_says_why() {
        let root = fixture("own-module-why");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(
            &root,
            "batten.toml",
            "version = 1\n\n[[rule]]\nid = \"limit-probe\"\nkind = \"policy\"\n\
             scope = \"tree\"\nmodule = \"policy/limit.rego\"\nseverity = \"warn\"\n\
             no_fix_reason = \"this row exists to carry its module's own case\"\n\n\
             [[verdict]]\nid = \"the limit moved\"\ngloss = \"the limit is not ten\"\n\
             class = \"What this fixture's probe asserts, at the length explain answers with.\"\n\n\
             [[verdict.route]]\nid = \"read the limit\"\nkind = \"document\"\n\
             target = \"policy/limit.rego\"\n",
        );
        put(
            &root,
            "policy/limit.rego",
            &format!(
                "#{ROW}limit-moved|s/^limit := 10$/limit := 11/|limit_is_ten\n\
                 package batten\n\nrules contains \"limit-probe\"\n\nlimit := 10\n\n\
                 violation contains {{\n\t\"rule\": \"limit-probe\",\n\t\"verdict\": \"the limit moved\",\n\
                 }} if {{\n\tlimit != 10\n}}\n\n\
                 test_limit_is_ten if {{\n\tlimit == 10\n}}\n"
            ),
        );
        crate::gitwrite::commit_paths(
            &root,
            &[
                String::from("batten.toml"),
                String::from("policy/limit.rego"),
            ],
            "fixture",
        )
        .expect("commit");
        let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), &root, "limit") else {
            panic!("the module resolves to a gate");
        };
        let [row] = gate.rows.as_slice() else {
            panic!("the module declares exactly one row");
        };
        let mut staged = Staged::new(
            std::sync::Arc::new(crate::fsio::disk::Disk),
            &batten_ambient::host::HostEnv::default(),
            &root,
            fixture("own-module-why-work"),
        )
        .expect("stage");
        put(&root, "batten.toml", "version = [\n");
        let Some(Verdict::SuiteDidNotRun { cause, .. }) = judge_by_module(
            &crate::run_cache::ParseCache::off(),
            &root,
            &mut staged,
            row,
        )
        .expect("the module judges") else {
            panic!("a config that does not resolve is could-not-look");
        };
        assert!(!cause.is_empty(), "the verdict says why");
        assert!(!cause.contains('\n'), "the cause is one line");
    }

    /// A ROW'S VERDICT IS KEYED ON THE CODE ITS SUITE RUNS (#1276, lap 22).
    /// Fails by: `row_key` leaving the engine source out, so a `SURVIVED`
    /// recorded before an engine fix is replayed after it, red or green alike.
    #[test]
    fn a_change_to_the_engine_source_moves_the_code_half_of_a_row_key() {
        let tree = |name: &str, code: &str| {
            let root = fixture(name);
            crate::gitwrite::init_on_main(&root).expect("a repository");
            put(&root, "crates/a/src/lib.rs", code);
            crate::gitwrite::commit_paths(&root, &[String::from("crates/a/src/lib.rs")], "code")
                .expect("commit");
            root
        };
        let one = engine_source(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &super::SweepMemo::new(),
            &tree("engine-source-one", "fn a() {}\n"),
        );
        let other = engine_source(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &super::SweepMemo::new(),
            &tree("engine-source-other", "fn a() { b() }\n"),
        );
        assert_ne!(one, other, "a code change moves the key");
        assert_eq!(
            one,
            engine_source(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &super::SweepMemo::new(),
                &tree("engine-source-again", "fn a() {}\n")
            ),
            "the same code keys the same"
        );
        let bare = fixture("engine-source-none");
        crate::gitwrite::init_on_main(&bare).expect("a repository");
        assert_eq!(
            engine_source(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &super::SweepMemo::new(),
                &bare
            ),
            "-",
            "a tree with no engine source"
        );
    }

    /// A sweep's builds name the tree they rewrite, by the tree's own digest,
    /// only where the authority pins its engine by source. Fails by: the copy's
    /// engine refusing the repository's config in every case that loads it.
    #[test]
    fn a_sweeps_builds_name_the_tree_they_rewrite() {
        let named = |name: &str, config: &str| {
            let root = fixture(name);
            crate::gitwrite::init_on_main(&root).expect("a repository");
            put(&root, "crates/a/src/lib.rs", "fn a() {}\n");
            put(&root, "batten.toml", config);
            crate::gitwrite::commit_paths(&root, &[String::from("crates/a/src/lib.rs")], "code")
                .expect("commit");
            // A LAP'S GATE STATES ITS OWN SOURCE, which its cases inherit.
            let env =
                batten_ambient::host::HostEnv::default().unset(crate::build_identity::BUILD_SOURCE);
            let run = naming_its_source(
                &crate::run_cache::ParseCache::off().with_host_env(env.clone()),
                &root,
            )
            .expect("the tree reads");
            let digest = crate::engine::digest(&batten_fsio::disk::Disk, &env, &root)
                .expect("the tree digests");
            (run.env().var(crate::build_identity::BUILD_SOURCE), digest)
        };
        let stale = "0".repeat(64);
        let (by_source, digest) = named(
            "names-source-pinned",
            &format!("version = 1\nengine = {{ source = \"{stale}\" }}\n"),
        );
        assert_eq!(by_source, Some(digest), "the tree's own digest");
        for (name, config) in [
            (
                "names-release-pinned",
                "version = 1\nengine = { release = \"v0.0.217\" }\n",
            ),
            ("names-unpinned", "version = 1\n"),
        ] {
            assert_eq!(named(name, config).0, None, "{name} names no source");
        }
    }

    /// AN OWN-CASE ROW'S DECLARED SUITE IS NEVER RUN, SO IT IS NEITHER ITS KEY
    /// NOR WHAT TOUCHES IT (#1276). The module declares a conftest suite above
    /// its row, and the row is judged by the module's own `test_` rule; a code
    /// change to that suite alone must keep the row's recorded verdict and
    /// sweep nothing. Fails by: the key and the touch set reading the suite
    /// whatever judges the row, so every edit to it re-ran rows it never judges.
    #[test]
    fn an_own_case_rows_suite_is_neither_its_key_nor_its_touch() {
        let root = fixture("own-module-suite");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(
            &root,
            "batten.toml",
            "version = 1\n\n[[rule]]\nid = \"limit-probe\"\nkind = \"policy\"\n\
             scope = \"tree\"\nmodule = \"policy/limit.rego\"\nseverity = \"warn\"\n\
             no_fix_reason = \"this row exists to carry its module's own case\"\n\n\
             [[verdict]]\nid = \"the limit moved\"\ngloss = \"the limit is not ten\"\n\
             class = \"What this fixture's probe asserts, at the length explain answers with.\"\n\n\
             [[verdict.route]]\nid = \"read the limit\"\nkind = \"document\"\n\
             target = \"policy/limit.rego\"\n",
        );
        put(
            &root,
            "policy/limit.rego",
            &format!(
                "#MUTANT-SUITE policy/suite/limit_test.rego\n\
                 #{ROW}limit-moved|s/^limit := 10$/limit := 11/|limit_is_ten\n\
                 package batten\n\nrules contains \"limit-probe\"\n\nlimit := 10\n\n\
                 violation contains {{\n\t\"rule\": \"limit-probe\",\n\t\"verdict\": \"the limit moved\",\n\
                 }} if {{\n\tlimit != 10\n}}\n\n\
                 test_limit_is_ten if {{\n\tlimit == 10\n}}\n"
            ),
        );
        let suite = "policy/suite/limit_test.rego";
        put(
            &root,
            suite,
            "package batten\n\ntest_other if {\n\ttrue\n}\n",
        );
        crate::gitwrite::commit_paths(
            &root,
            &[
                String::from("batten.toml"),
                String::from("policy/limit.rego"),
                String::from(suite),
            ],
            "fixture",
        )
        .expect("commit");
        let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), &root, "limit") else {
            panic!("the module resolves to a gate");
        };
        let [row] = gate.rows.as_slice() else {
            panic!("the module declares exactly one row");
        };
        assert_eq!(
            gate.suite_for(row).map(Suite::path),
            Some(suite),
            "the row declares the suite this case is about"
        );
        let key = row_key(&crate::run_cache::ParseCache::off(), &root, &gate, row);
        put(
            &root,
            suite,
            "package batten\n\ntest_other if {\n\tfalse\n}\n",
        );
        assert_eq!(
            row_key(&crate::run_cache::ParseCache::off(), &root, &gate, row),
            key,
            "the suite is not keyed"
        );
        let code_changed = std::collections::BTreeSet::from([String::from(suite)]);
        assert!(
            !changed_by(
                &crate::run_cache::ParseCache::off(),
                &root,
                &gate,
                "limit",
                &code_changed,
                &code_changed
            ),
            "the suite does not touch the gate"
        );
    }

    /// Fails by: a row read as judged by its module's own case on either half
    /// alone (the two joined by `||`), so a module declaring a `test_` rule
    /// that no policy row registers drops its suite from the row's key.
    #[test]
    fn an_unregistered_module_with_its_own_case_is_judged_by_its_suite() {
        let root = fixture("unregistered-own-case");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        put(&root, "batten.toml", "version = 1\n");
        put(
            &root,
            "policy/limit.rego",
            &format!(
                "#MUTANT-SUITE policy/suite/limit_test.rego\n\
                 #{ROW}limit-moved|s/^limit := 10$/limit := 11/|limit_is_ten\n\
                 package batten\n\nlimit := 10\n\n\
                 test_limit_is_ten if {{\n\tlimit == 10\n}}\n"
            ),
        );
        let suite = "policy/suite/limit_test.rego";
        put(
            &root,
            suite,
            "package batten\n\ntest_other if {\n\ttrue\n}\n",
        );
        crate::gitwrite::commit_paths(
            &root,
            &[
                String::from("batten.toml"),
                String::from("policy/limit.rego"),
                String::from(suite),
            ],
            "fixture",
        )
        .expect("commit");
        let Some(gate) = resolve(&crate::run_cache::ParseCache::off(), &root, "limit") else {
            panic!("the module resolves to a gate");
        };
        let [row] = gate.rows.as_slice() else {
            panic!("the module declares exactly one row");
        };
        assert!(
            declares_own_case(&batten_fsio::disk::Disk, &root, row),
            "premise: the case is its own"
        );
        assert!(!judged_by_module(
            &crate::run_cache::ParseCache::off(),
            &root,
            row
        ));
    }
    /// Fails by: no target answered for a suite the recorded metadata
    /// compiles, which runs every mutant's filter unscoped over the workspace.
    #[test]
    fn a_suite_names_the_deepest_target_whose_root_holds_it() {
        let memory = batten_fsio::memory::Memory::new();
        let staged = memory.scratch("mutate-suite-binary");
        let root = |path: &str| staged.join(path).to_string_lossy().into_owned();
        let metadata = staged.join("metadata.json");
        let doc = batten_facts::json::json!({"packages": [{
            "name": "toy",
            "targets": [
                {"name": "toy", "kind": ["lib"], "src_path": root("crates/toy/src/lib.rs")},
                {"name": "it", "kind": ["test"], "src_path": root("crates/toy/tests/it/main.rs")},
            ],
        }]});
        memory.write_at(&metadata, doc.to_string()).unwrap();
        assert_eq!(
            suite_binary(&memory, &metadata, &staged, "crates/toy/tests/it/mutate.rs").as_deref(),
            Some("toy::it")
        );
        assert_eq!(
            suite_binary(&memory, &metadata, &staged, "crates/toy/src/x.rs").as_deref(),
            Some("toy")
        );
    }
}

/// The sweep's row record (#1276).
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod record_row_tests {
    use super::{Verdict, record_row};

    /// Fails by: a survivor whose expectation holds a tab or a newline written
    /// whole, which tears the record into rows that were never judged.
    #[test]
    fn a_survivor_that_would_tear_the_record_is_not_written() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let record = cache.scratch("mutate-record-row").join("record");
        let survived = |want: &str| Verdict::Survived {
            want: want.to_owned(),
        };
        record_row(&cache, &record, "k1", &survived("a\tb"));
        record_row(&cache, &record, "k2", &survived("a\nb"));
        assert!(
            super::recorded_rows(&cache, &record).is_empty(),
            "nothing torn is written"
        );
        record_row(&cache, &record, "k3", &survived("ok"));
        record_row(&cache, &record, "k4", &Verdict::Caught);
        let rows = super::recorded_rows(&cache, &record);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows.get("k3"), Some(&survived("ok")));
        assert_eq!(rows.get("k4"), Some(&Verdict::Caught));
    }

    /// Fails by: a survivor read back as caught (it is never judged again) or
    /// a caught row as not (every caught row is judged on every sweep), or a
    /// bypassed sweep reading a record at all.
    #[test]
    fn only_a_caught_row_is_read_back_as_caught() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let dir = cache.scratch("mutate-recorded-and-caught");
        let record = dir.join("record");
        record_row(&cache, &record, "k1", &Verdict::Caught);
        record_row(
            &cache,
            &record,
            "k2",
            &Verdict::Survived {
                want: "ok".to_owned(),
            },
        );
        let (recorded, caught) =
            super::recorded_and_caught(cache.files(), &cache, &record, &dir, false);
        assert_eq!(recorded.len(), 2);
        assert_eq!(caught, std::collections::HashSet::from(["k1".to_owned()]));
        let (recorded, caught) =
            super::recorded_and_caught(cache.files(), &cache, &record, &dir, true);
        assert!(recorded.is_empty() && caught.is_empty());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod enrolled_tests {
    use super::*;

    /// Fails by: a name the base already mentioned as often counted as newly
    /// enrolled, which sweeps every gate a config change leaves alone.
    #[test]
    fn a_name_mentioned_as_often_at_base_is_not_enrolled() {
        let dir = crate::scratch::scratch("mutate-enrolled-since");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let config = crate::config_model::CONFIG_FILE;
        std::fs::write(dir.join(config), "gates = [\"kept\"]\n").unwrap();
        crate::gitwrite::commit_paths(&dir, &[config.to_owned()], "base").unwrap();
        std::fs::write(dir.join(config), "gates = [\"kept\", \"added\"]\n").unwrap();
        let names = ["kept".to_owned(), "added".to_owned()];
        let changed = std::iter::once(config.to_owned()).collect();
        assert_eq!(
            enrolled_since(
                &crate::run_cache::ParseCache::off(),
                &dir,
                "HEAD",
                &names,
                &changed
            ),
            std::iter::once("added".to_owned()).collect()
        );
    }

    /// Fails by: a newly written glob never consulted (`!globs.is_empty()`
    /// read as `globs.is_empty()`), so a gate the glob newly selects by its
    /// source is not enrolled although its name was never written.
    #[test]
    fn a_gate_a_new_glob_selects_is_enrolled_by_its_source() {
        let dir = crate::scratch::scratch("mutate-enrolled-glob");
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::create_dir_all(dir.join("mise-tasks")).unwrap();
        std::fs::write(dir.join("mise-tasks/toy.sh"), "#!/bin/sh\n").unwrap();
        let config = crate::config_model::CONFIG_FILE;
        std::fs::write(dir.join(config), "gates = []\n").unwrap();
        crate::gitwrite::commit_paths(&dir, &[config.to_owned()], "base").unwrap();
        std::fs::write(dir.join(config), "gates = [\"mise-tasks/*.sh\"]\n").unwrap();
        assert!(
            resolve(&crate::run_cache::ParseCache::off(), &dir, "toy").is_some(),
            "premise: the task resolves to a gate over its source"
        );
        // `other` is never written and the new glob selects no source of it:
        // enrolled only where the glob's mere presence is read as a match.
        let names = ["toy".to_owned(), "other".to_owned()];
        let changed = std::iter::once(config.to_owned()).collect();
        assert_eq!(
            enrolled_since(
                &crate::run_cache::ParseCache::off(),
                &dir,
                "HEAD",
                &names,
                &changed
            ),
            std::iter::once("toy".to_owned()).collect()
        );
    }

    /// Fails by: a newly written glob enrolling every name whatever its gate,
    /// where only a name whose gate's sources the glob matches joins; here no
    /// name resolves to a gate at all, so none does.
    #[test]
    fn a_new_glob_enrolls_no_name_whose_gate_it_does_not_reach() {
        let dir = crate::scratch::scratch("mutate-enrolled-glob-unreached");
        crate::gitwrite::init_on_main(&dir).unwrap();
        let config = crate::config_model::CONFIG_FILE;
        std::fs::write(dir.join(config), "gates = [\"kept\"]\n").unwrap();
        crate::gitwrite::commit_paths(&dir, &[config.to_owned()], "base").unwrap();
        std::fs::write(dir.join(config), "gates = [\"kept\", \"src/*.zz\"]\n").unwrap();
        let names = ["kept".to_owned()];
        let changed = std::iter::once(config.to_owned()).collect();
        assert!(
            enrolled_since(
                &crate::run_cache::ParseCache::off(),
                &dir,
                "HEAD",
                &names,
                &changed
            )
            .is_empty()
        );
    }
}
