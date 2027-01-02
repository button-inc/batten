//! The write half of the two out-of-tree verdict stores (CLOUD-1265).
//!
//! # Two landed readers had no writer, so two `deny` rows decided nothing
//!
//! [`crate::tools`] resolves `.git/batten-tools/<tool>@<version>@<digest>` and
//! [`crate::forge`] resolves `.git/batten-forge/<sha>`. Both shipped correct, and
//! both shipped with the only writer in the tree being a test — so
//! `validator-verdict-clean` and `forge-verdict-required`, two registered
//! `severity = "deny"` rows, resolved `null` on every real checkout and were
//! byte-identical to a clean tree on the decision surface. That is CLOUD-845's
//! dead gate, twice. Each row says so in `batten.toml` in its own words: *SILENT
//! UNTIL A PRODUCER WRITES.* This is that producer.
//!
//! # The run stays outside, and this module is why that costs nothing
//!
//! House style §5 makes `check` `read` and structurally incapable of spawning, so
//! the validator stays a command on PATH — §9's prior-art disposition. What moves
//! in here is not the run but the RECORDING of what it said: a `mise` task or a CI
//! step runs the tool, reduces its answer to `<name> <token>` lines, and pipes
//! them here. Nothing in this module spawns a VALIDATOR, and
//! `evaluator-io-check` stays the gate on that. The one child it can start is
//! `cargo metadata`, for a graph-reading family asked to `resolve` its own graph
//! (CLOUD-1991), and that goes through the placed `exec` adapter.
//!
//! # The caller cannot supply a digest, because there is no argument for one
//!
//! [`crate::tools::verdicts`] digests the subject itself, "because the digest is
//! what makes the record stale-by-construction and a caller that supplied one
//! could supply the wrong one". A producer taking `--digest` would hand that
//! guarantee straight back.
//!
//! So [`run_tool`] takes ONE argument — the row id — and reads the tool, its
//! pinned version and the input path out of the committed config. It then composes
//! the key with [`crate::tools::record_key`] over [`crate::tools::digest`] of the
//! bytes it read itself: the same two functions the reader calls, so writer and
//! reader compose one string in one place.
//!
//! The negative half falls out of the same shape for free: **a record for a tool
//! nobody declared is unspellable**, because the only way to name a key is to name
//! a row that already exists in `batten.toml`.
//!
//! # Stricter than the reader, in exactly one place and deliberately
//!
//! [`crate::forge::parse`] skips a line carrying no second field, because one torn
//! record is not evidence about the others and a family refused for one bad line
//! would go offline for a producer's transient failure. This refuses that line
//! instead: a producer emitting one has a bug, and the moment to say so is while
//! its author is watching rather than silently at read time.
//!
//! # Pointer-only
//!
//! Silent on success (§6). A failure names the row id, the path it could not read,
//! or the offending line's NUMBER — never a line's content, and never a byte of
//! the validator's report. [`crate::tools`]'s own header records why that boundary
//! is here rather than at the report: a validator's output is the likeliest place
//! in this family for a secret to appear.

use crate::fsio::files::FilesAt as _;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::error::UsageError;
use crate::exit::ExitCode;
use crate::facts::ToolQuery;
use crate::loader::resolve;
use crate::resolve::Overrides;
use crate::{forge, git, tools};
// The section's declaration lives with the model (CLOUD-2789).
use crate::config_check::record::safe_component;
#[cfg(test)]
use crate::config_check::record::validate;
#[cfg(test)]
use crate::config_model::RecordDeclared as Declared;

/// Read the verdict lines a producer piped in.
///
/// The whole of stdin, because a record is small by construction — a status token
/// and a finding name per line — and a producer that streams one is a producer
/// that has already decided to write a payload here.
fn verdict_lines(input: &mut crate::input::Input) -> Result<String> {
    input
        .read_to_string()
        .context("read the verdict from stdin")
}

/// Refuse a line the reader would silently skip.
///
/// The one place this half is stricter than [`crate::forge::parse`], and the
/// reason is in this module's header: the reader's tolerance protects a gate from
/// one torn record, and the writer's strictness tells a producer's author that
/// they emitted one.
///
/// The NUMBER, never the line — a validator's own output is what is being reduced
/// here, so echoing the offender back would put it in a diagnostic (rule 4).
fn validated(text: &str) -> Result<&str> {
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.split_whitespace().count() < 2 {
            return Err(UsageError::raise(format!(
                "the verdict's line {} carries a name with no token; a record line is `<name> <token>`",
                index + 1
            )));
        }
    }
    Ok(text)
}

/// Write one record, creating the store the reader never creates.
///
/// [`crate::tools::verdicts`] and [`crate::forge::verdicts`] only ever read, so
/// the directory is the producer's to make — which is also why an unwritable store
/// is an internal error here rather than a usage one: the caller named a row
/// correctly and the filesystem refused.
fn store(files: &dyn crate::fsio::files::Files, path: &Path, body: &str) -> Result<()> {
    store_as(files, path, body, crate::durable::Persist::Synced)
}

/// [`store`] at a chosen persistence tier.
fn store_as(
    files: &dyn crate::fsio::files::Files,
    path: &Path,
    body: &str,
    persist: crate::durable::Persist,
) -> Result<()> {
    if let Some(directory) = path.parent() {
        files
            .create_dir_all(directory)
            .with_context(|| format!("create the record store {}", directory.display()))?;
    }
    files
        .replace_as(path, body.as_bytes(), persist)
        .with_context(|| format!("write the record {}", path.display()))?;
    Ok(())
}

/// Every `[[rule.tools]]` row the resolved config declares.
///
/// Flattened across rules rather than read from one, matching
/// [`crate::rules`]'s own acquisition: which rule a tool row hangs under is the
/// config author's business, and an id is unique across the whole table because
/// `validate_tool_rows` already refuses a duplicate at load.
fn declared(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    overrides: &Overrides,
) -> Result<Vec<ToolQuery>> {
    let config = resolve::resolve(cache, root, overrides)?;
    Ok(config
        .rules
        .iter()
        .flat_map(|rule| rule.tools.iter().cloned())
        .collect())
}

/// Record a declared tool row's verdict.
///
/// # Errors
///
/// A [`UsageError`] when no `[[rule.tools]]` row carries `id`, when that row's
/// `input` cannot be read — so no key is composable, which is precisely the
/// could-not-look the reader keeps apart from a clean verdict — or when a piped
/// line carries no token. An internal error when the store cannot be written.
pub fn run_tool(
    cache: &crate::run_cache::ParseCache,
    input: &mut crate::input::Input,
    id: &str,
    overrides: &Overrides,
) -> Result<ExitCode> {
    let text = verdict_lines(input)?;
    store_tool(cache, cache.cwd(), id, &text, overrides)?;
    Ok(ExitCode::Success)
}

/// Record a declared tool row's verdict out of `key=value` measurement lines
/// (CLOUD-1991, retiring `[tasks.record-perf]`'s `awk` reduction).
///
/// `pick` is `<name-key>=<token-key>`: every stdin line that OPENS with
/// `<name-key>=` and carries both fields becomes the record line
/// `<name> <token>`, and every other line is skipped — a measurement's own
/// output shape, reduced by the writer rather than by a pipeline in front of
/// it. The keys are the caller's, so no producer's field names reach the core.
///
/// **Further token keys follow the first, comma-separated** (CLOUD-2730):
/// `<name-key>=<first>,<second>` also records `<name>/<second> <token>` for each
/// line that carries the second field. One record then holds two readings of
/// the same measurement, and the first key's lines are exactly what they were.
///
/// # Errors
///
/// A [`UsageError`] for a `pick` that is not two non-empty keys, and every
/// refusal [`run_tool`] makes. An internal error (could-not-look, exit `3`) when
/// no line reduces: an empty record would be a PRESENT record carrying no name,
/// which a module reads as a finding whose cause is the producer.
pub fn run_tool_picked(
    cache: &crate::run_cache::ParseCache,
    input: &mut crate::input::Input,
    id: &str,
    pick: &str,
    overrides: &Overrides,
) -> Result<ExitCode> {
    let Some((name, token)) = pick_keys(pick) else {
        return Err(UsageError::raise(format!(
            "record tool {id}: `--pick {pick}` is not `<name-key>=<token-key>`"
        )));
    };
    let text = picked(&verdict_lines(input)?, name, token);
    if text.is_empty() {
        return Err(anyhow::anyhow!(
            "record tool {id}: could not look: no line on stdin opens with `{name}=` and carries `{token}=`; nothing recorded"
        ));
    }
    store_tool(cache, cache.cwd(), id, &text, overrides)?;
    Ok(ExitCode::Success)
}

/// The two keys a `--pick <name-key>=<token-key>` names, or `None` where either
/// is empty — decided before stdin is read, so a malformed pick reads nothing.
fn pick_keys(pick: &str) -> Option<(&str, &str)> {
    pick.split_once('=')
        .filter(|(name, token)| !name.is_empty() && !token.is_empty())
}

/// The `<name> <token>` lines `pick` reduces `raw` to, in order.
///
/// A line counts only when it OPENS with `<name>=` — so a paired record
/// (`arm=… path=…`) is not taken for an absolute one — and carries a non-empty
/// value for both keys. A key given twice on one line reads its LAST value, the
/// reading the retired `awk` program made.
fn picked(raw: &str, name: &str, tokens: &str) -> String {
    let opener = format!("{name}=");
    let mut wanted = tokens.split(',').filter(|token| !token.is_empty());
    let token = wanted.next().unwrap_or_default();
    let further: Vec<&str> = wanted.collect();
    let mut reduced = String::new();
    for line in raw.lines().filter(|line| line.starts_with(&opener)) {
        let fields: Vec<(&str, &str)> = line
            .split_whitespace()
            .filter_map(|field| field.split_once('='))
            .collect();
        // A key given twice on one line reads its LAST value.
        let last = |key: &str| {
            fields
                .iter()
                .rev()
                .find(|(held, _)| *held == key)
                .map(|(_, field)| *field)
                .filter(|field| !field.is_empty())
        };
        let (Some(named), Some(value)) = (last(name), last(token)) else {
            continue;
        };
        reduced.push_str(named);
        reduced.push(' ');
        reduced.push_str(value);
        reduced.push('\n');
        for key in &further {
            if let Some(value) = last(key) {
                reduced.push_str(named);
                reduced.push('/');
                reduced.push_str(key);
                reduced.push(' ');
                reduced.push_str(value);
                reduced.push('\n');
            }
        }
    }
    reduced
}

// The reduction's mutation rows, each caught by the compiled case it names in
// the perf tier, which drives the real writer and reads the record back.

/// Record `text` under the declared tool row `id`: [`run_tool`]'s tail, shared with
/// [`run_tool_picked`] and with an in-process producer, so a verb that reduced a
/// tool's output itself (CLOUD-843's `sbom --record`) keys the record the same way
/// the piped doors do — one composition of the key, in one place.
///
/// # Errors
///
/// As [`run_tool`].
pub(crate) fn store_tool(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    id: &str,
    text: &str,
    overrides: &Overrides,
) -> Result<()> {
    let rows = declared(cache, root, overrides)?;
    let Some(row) = rows.into_iter().find(|row| row.id == id) else {
        return Err(UsageError::raise(format!(
            "no `[[rule.tools]]` row declares the id `{id}`, so there is no key to record under"
        )));
    };

    let root = git::worktree_root(root)?;
    let subject = Path::new(&root).join(&row.input);
    // COULD NOT LOOK, and it refuses rather than recording. A record composed
    // over bytes this producer never read would be a verdict about a file nobody
    // can identify, which is the one thing the digest in the key exists to make
    // impossible.
    let Ok(digested) = crate::tools::digest_file(cache.files(), &subject) else {
        return Err(UsageError::raise(format!(
            "cannot read `{}`, the input row `{id}` names, so no verdict can be keyed to it",
            row.input
        )));
    };

    let key = tools::record_key(&row, &digested);
    let git_dir = crate::git::store_git_dir(&cache.env(), cache.cwd())?;
    store(
        cache.files(),
        &tools::record_path(&git_dir, &key),
        validated(text)?,
    )
}

/// Run a declared tool row's `run` argv and record the exit code it answered
/// under the row's key (CLOUD-843, retiring `[tasks.record-verdicts]`' validator
/// arms).
///
/// **The exit code is the whole reduction**, `exit <n>`, and what it MEANS is the
/// consumer's module: the engine does not know which validator treats `1` as a
/// finding and which as a crash, and a vocabulary of `clean`/`error` spelled here
/// would be one consumer's reading built into every consumer's binary. The
/// tool's own report goes to the terminal through [`crate::exec::run_in`] and
/// never into the record (rule 4).
///
/// The key is composed over the bytes of the row's `input` as they stood when
/// the tool was started, with the same two functions [`run_tool`] and the reader
/// use.
///
/// **A question already answered `0` is not asked again** — see
/// [`already_clean`] — which is the step receipt the retired body kept, so a
/// `verify` that follows the hk steps over the same bytes pays nothing twice.
///
/// # Errors
///
/// A [`UsageError`] when no row declares `id`, when it declares no `run`, or when
/// its `input` will not read. Could-not-look — the argv would not start, or ended
/// without an exit code — records NOTHING and answers [`ExitCode::Internal`]: a
/// validator that never ran has no verdict, and recording one would be the
/// could-not-look-as-a-finding shape this family exists to keep apart.
pub fn run_validate(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    id: &str,
    overrides: &Overrides,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let rows = declared(cache, root, overrides)?;
    let Some(row) = rows.into_iter().find(|row| row.id == id) else {
        return Err(UsageError::raise(format!(
            "no `[[rule.tools]]` row declares the id `{id}`, so there is no key to record under"
        )));
    };
    if row.run.is_empty() {
        return Err(UsageError::raise(format!(
            "the `[[rule.tools]]` row `{id}` declares no `run` argv, so there is nothing to validate with"
        )));
    }
    let root = git::worktree_root(root)?;
    let Ok(digested) = crate::tools::digest_file(cache.files(), root.join(&row.input)) else {
        return Err(UsageError::raise(format!(
            "cannot read `{}`, the input row `{id}` names, so no verdict can be keyed to it",
            row.input
        )));
    };
    let key = tools::record_key(&row, &digested);
    let git_dir = crate::git::store_git_dir(&cache.env(), cache.cwd())?;
    let record = tools::record_path(&git_dir, &key);
    let receipt = git_dir.join(RECEIPTS).join(&key);
    let asked = tools::digest(row.run.join("\0").as_bytes());
    if already_clean(cache.files(), &record, &receipt, &asked) {
        writeln!(
            err,
            "record validate {id}: these bytes already answered 0 to this argv; not asked again"
        )?;
        return Ok(ExitCode::Success);
    }
    let code = match crate::exec::run_in(cache, &root, &row.run) {
        Ok(ExitCode::Success) => Some(0),
        Ok(_) => None,
        Err(error) => error
            .downcast_ref::<crate::error::Passthrough>()
            .map(|passthrough| passthrough.0),
    };
    let Some(code) = code else {
        writeln!(
            err,
            "batten: record validate {id}: could not look: the declared `run` did not start or gave no exit code"
        )?;
        return Ok(ExitCode::Internal);
    };
    // THE RECEIPT GOES FIRST AND COMES BACK LAST, `forge::conditional_get`'s
    // commit-point order: an interruption between the two writes leaves no
    // receipt, which costs one re-run and never replays a stale answer.
    if let Err(error) = cache.files().remove_file(&receipt)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error).context("remove a stale validate receipt");
    }
    store(cache.files(), &record, &format!("exit {code}\n"))?;
    if code == 0 {
        store(cache.files(), &receipt, &asked)?;
    }
    Ok(ExitCode::Success)
}

/// Where `record validate` keeps the argv each clean record was answered to,
/// under the git directory and beside — never inside — the tool store, so the
/// reader's keyed lookup can never mistake one for a verdict.
pub(crate) const RECEIPTS: &str = "batten-tools-asked";

/// Whether this exact question — these bytes, this tool at this version, this
/// argv — was already answered `0` (CLOUD-843, carrying CLOUD-1891's step
/// receipt out of `[tasks.record-verdicts]`).
///
/// **The retired receipt's two rules, kept.** It skipped a validator only when
/// the inputs it read were unchanged, and it wrote a receipt only over a CLEAN
/// store, because "a network flake reads the same as a bad config" and an error
/// held under a receipt "replays forever until an input moves". So a record
/// that is anything but `exit 0` is always asked again, and so is one whose
/// argv moved: the key carries the tool, its pinned version and the input's
/// digest, and the receipt carries the argv the key does not.
///
/// `0` here is not a verdict. What a code MEANS is the consumer's module; this
/// only declines to re-ask a question whose last answer was the process
/// convention for success, which is the one answer a flake cannot forge.
//
// THE RECEIPT'S DISCRIMINATION, over the compiled binary: skipping the check
// re-runs a validator whose inputs did not move, and an unkeyed argv replays an
// answer to a question nobody is asking.
fn already_clean(
    files: &dyn crate::fsio::files::Files,
    record: &Path,
    receipt: &Path,
    asked: &str,
) -> bool {
    let holds = |path: &Path, expected: &[u8]| {
        files
            .open(path)
            .is_ok_and(|stream| crate::fsio::stream::holds_of(stream, expected))
    };
    holds(record, b"exit 0\n") && holds(receipt, asked.as_bytes())
}

/// The forge's latest ANSWERED conclusion per check name, as `forge-verdict`
/// records spell them (CLOUD-1707, CLOUD-1965).
///
/// **Latest per name, by `checks green`'s own choice of it**: a re-run adds a
/// second run under the same name, and the reader folds a record into a map, so
/// the line that wins must be chosen here by recency rather than by listing
/// order. The choice is [`crate::checks_green::winner`] itself — `completed_at`
/// first, then `started_at`, then `id`, with a completed-but-unanswered twin
/// never burying a verdict it raced — rather than a second ordering beside it: a
/// key led by `started_at` picks the other run of an overlapping pair
/// (CLOUD-1662), and the record and `checks green` would then speak for one name
/// with two conclusions.
///
/// **Answered only, and membership is the caller's declared set**: a `skipped`
/// draft-era check, a `cancelled` fan-in and a pending run all judged nothing,
/// and recording any of them as a conclusion is how this producer twice wrote a
/// could-not-look as a verdict. The set is the one `checks green` reads, so the
/// two agree on what counts as an answer AND on which run is the latest.
//
// THE FORGE ARM'S DISCRIMINATION (CLOUD-843), each over the compiled binary and
// the fixture forge: an unanswered conclusion recorded as a grading
// (CLOUD-1965), a run other than `checks green`'s latest winning, a record
// written before the fan-in answers, and a spaced name mangled into the record.
#[must_use]
pub fn graded(runs: &[crate::checks_green::Run], answered: &[&str]) -> BTreeMap<String, String> {
    let owned: Vec<String> = answered.iter().map(|word| (*word).to_owned()).collect();
    let mut grouped: BTreeMap<&str, Vec<&crate::checks_green::Run>> = BTreeMap::new();
    for run in runs {
        grouped.entry(run.name.as_str()).or_default().push(run);
    }
    let mut latest: BTreeMap<&str, &crate::checks_green::Run> = BTreeMap::new();
    for (name, group) in grouped {
        if let Some(run) = crate::checks_green::winner(&group, &owned) {
            latest.insert(name, run);
        }
    }
    latest
        .into_iter()
        // Concluded first (CLOUD-2243): a conclusion on a run that has not
        // finished is not an answer, whatever the declared set holds.
        .filter(|(_, run)| run.completed() && answers(answered, &run.conclusion))
        .map(|(name, run)| (name.to_owned(), run.conclusion.clone()))
        .collect()
}

/// Whether `conclusion` is one of the declared answers.
fn answers(answered: &[&str], conclusion: &str) -> bool {
    answered.contains(&conclusion)
}

/// The record body [`graded`] conclusions spell, or `None` while the fan-in has
/// not answered — and how many names could not be spelled.
///
/// **The fan-in gates writing AT ALL.** It is the check every other required job
/// feeds, so until it has an answered conclusion the forge has not finished
/// judging the commit, and a partial record would be a record PRESENT without a
/// passing fan-in — which `forge-verdict-required` refuses, on local `verify` and
/// inside CI's own run alike. Absent is could-not-look, the correct reading for
/// both.
///
/// **A name with whitespace has no spelling here** and is dropped rather than
/// mangled: the record splits `<name> <token>` on the first whitespace run, so
/// `action (ubuntu-latest) success` would record the name `action`.
#[must_use]
pub fn forge_body(
    graded: &BTreeMap<String, String>,
    fanin: Option<&str>,
) -> Option<(String, usize)> {
    if let Some(fanin) = fanin
        && !graded.contains_key(fanin)
    {
        return None;
    }
    let mut body = String::new();
    let mut dropped = 0_usize;
    for (name, conclusion) in graded {
        if name.chars().any(char::is_whitespace) {
            dropped += 1;
            continue;
        }
        body.push_str(name);
        body.push(' ');
        body.push_str(conclusion);
        body.push('\n');
    }
    Some((body, dropped))
}

/// Record the forge's verdicts for one commit.
///
/// Piped `<check> <conclusion>` lines by default. With `fetch`, the check-runs
/// are read from the forge in process through [`crate::pr_watch::read`] — the
/// same paginated client `pr watch` and `land` read — reduced by [`graded`] over
/// `answered`, and gated on `fanin` by [`forge_body`] (CLOUD-843, retiring the
/// forge arm of `[tasks.record-verdicts]`).
///
/// # Errors
///
/// A [`UsageError`] when `reference` resolves to no commit, when a piped line
/// carries no token, or when `--fanin`/`--answered` are given without `--fetch`
/// or `--fetch` without `--answered`. An internal error when the store cannot be
/// written. A forge that could not be read is could-not-look: nothing is
/// recorded and the answer is [`ExitCode::Internal`].
pub fn run_forge(
    (cache, files, fixture): (
        &crate::run_cache::ParseCache,
        &dyn crate::fsio::files::Files,
        &crate::rest::RunForge,
    ),
    root: &Path,
    input: &mut crate::input::Input,
    reference: &str,
    fetch: Option<&Fetch>,
    _overrides: &Overrides,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    if let Some(fetch) = fetch {
        return run_forge_fetch(cache, files, fixture, root, reference, fetch, err);
    }
    let text = verdict_lines(input)?;
    // RESOLVED, never taken literally, because the reader keys on a sha and a
    // producer naturally holds a ref. Recording under the ref's own spelling would
    // put the record beside the key every reader composes rather than under it.
    let Some(sha) = git::resolve_ref(&cache.env(), root, reference)? else {
        return Err(UsageError::raise(format!(
            "`{reference}` resolves to no commit, so there is no sha to key this verdict to"
        )));
    };

    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    store(
        files,
        &forge::record_path(&git_dir, &sha),
        validated(&text)?,
    )?;
    Ok(ExitCode::Success)
}

/// What `record forge --fetch` reads the forge with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    /// The check whose answered conclusion gates writing at all, if any.
    pub fanin: Option<String>,
    /// The conclusions that constitute an answer.
    pub answered: Vec<String>,
}

/// Hold `record forge`'s three flags to one of its two shapes.
///
/// # Errors
///
/// A [`UsageError`] for a qualifier without `--fetch`, a `--fetch` with no
/// `--answered` set — every conclusion would then be a non-answer and the record
/// could never be written — or an empty `--fanin`, which names no check.
fn forge_fetch(
    fetch: bool,
    fanin: Option<String>,
    answered: Option<&str>,
) -> Result<Option<Fetch>> {
    if !fetch {
        if fanin.is_some() || answered.is_some() {
            return Err(UsageError::raise(String::from(
                "record forge: `--fanin` and `--answered` qualify a `--fetch` reading; a piped verdict was already reduced",
            )));
        }
        return Ok(None);
    }
    let answered: Vec<String> = answered
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    if answered.is_empty() {
        return Err(UsageError::raise(String::from(
            "record forge --fetch: `--answered` names no conclusion, so no check-run could ever count as graded",
        )));
    }
    if fanin.as_deref().is_some_and(|name| name.trim().is_empty()) {
        return Err(UsageError::raise(String::from(
            "record forge --fetch: `--fanin` is empty, so it names no check to gate on",
        )));
    }
    Ok(Some(Fetch { fanin, answered }))
}

/// `record forge --fetch`: read the commit's check-runs from the forge and
/// record their answered conclusions, gated on the fan-in.
fn run_forge_fetch(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    fixture: &crate::rest::RunForge,
    root: &Path,
    reference: &str,
    fetch: &Fetch,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(sha) = git::resolve_ref(&cache.env(), root, reference)? else {
        return Err(UsageError::raise(format!(
            "`{reference}` resolves to no commit, so there is no sha to key this verdict to"
        )));
    };
    let Some(repo) = crate::race::repo_slug(cache, root) else {
        writeln!(
            err,
            "batten: record forge: could not look: no forge remote names the repository"
        )?;
        return Ok(ExitCode::Internal);
    };
    let config = crate::pr_watch::Config {
        sha: sha.clone(),
        repo,
        interval: crate::pr_watch::DEFAULT_INTERVAL,
        progress: None,
    };
    let Some(answer) = crate::pr_watch::read(fixture, &config, None) else {
        writeln!(
            err,
            "batten: record forge: could not look: the forge did not answer for the check-runs"
        )?;
        return Ok(ExitCode::Internal);
    };
    // A COMMIT THE FORGE HAS NEVER SEEN HAS NO CHECK-RUNS, which is an answer:
    // the endpoint's 422 is "no commit found for SHA". It is the ordinary state
    // of a head `land` has just replayed onto a moved trunk and not yet pushed,
    // and the retired body read it as nothing graded. Calling it could-not-look
    // made every replayed lap's `verify` die of the environment (measured
    // 2026-10-01). Every other refusal still is could-not-look.
    //
    // WHICH STATUSES SAY SO IS THE CONSUMER'S, IN `[forge] nothing_graded`
    // (CLOUD-2080), never a constant here: a status read as "nothing graded" is
    // a refusal turned into a clean answer, so widening the set is a weakening
    // `trust.rs` reports and `config lint` puts to the recorded question.
    if fixture.nothing_graded(answer.status) {
        writeln!(
            err,
            "record forge: the forge has no such commit yet, so nothing is graded; nothing recorded"
        )?;
        return Ok(ExitCode::Success);
    }
    if !answer.is_reading() {
        writeln!(
            err,
            "batten: record forge: could not look: the forge answered status {} for the check-runs",
            answer.status
        )?;
        return Ok(ExitCode::Internal);
    }
    let runs = crate::pr_watch::runs_from_body(&answer.body);
    // A MANUFACTURED FAN-IN RED IS NO ANSWER (CLOUD-2317 against CLOUD-1831): a
    // draft's `final` fails because every job it needs skipped, and recording it
    // as a verdict made `forge check red` refuse every head pushed as a draft,
    // the push the workflow asks for early and often. Nothing recorded is
    // could-not-look, which is what a draft's run is about the code.
    if let Some(fanin) = fetch.fanin.as_deref()
        && crate::checks_green::fanin_failure_manufactured(&runs, &fetch.answered, fanin)
    {
        writeln!(
            err,
            "record forge: the fan-in failed only because its siblings did not answer (a draft or cancelled run); nothing recorded"
        )?;
        return Ok(ExitCode::Success);
    }
    let answered: Vec<&str> = fetch.answered.iter().map(String::as_str).collect();
    let conclusions = graded(&runs, &answered);
    let Some((body, dropped)) = forge_body(&conclusions, fetch.fanin.as_deref()) else {
        writeln!(
            err,
            "record forge: the fan-in has no answered conclusion yet; nothing recorded"
        )?;
        return Ok(ExitCode::Success);
    };
    // A COUNT, never the names (rule 4), so the limit stays visible.
    if let Some(note) = dropped_note(dropped) {
        writeln!(err, "{note}")?;
    }
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    store(files, &forge::record_path(&git_dir, &sha), &body)?;
    Ok(ExitCode::Success)
}

/// The line naming how many check-run names a forge record could not spell, or
/// `None` when none were dropped. A COUNT, never the names (rule 4).
fn dropped_note(dropped: usize) -> Option<String> {
    (dropped > 0).then(|| {
        format!(
            "record forge: {dropped} check-run name(s) carry whitespace and have no spelling in a forge record; dropped"
        )
    })
}

/// Whether a tracked path is a bats suite the corpus carries: under `tests/`,
/// with the `bats` extension in any case.
///
/// `extension`, not `ends_with(".bats")`: the string comparison is
/// case-sensitive where a file name is not everywhere, and a `FOO.BATS` the
/// runner would run is one this corpus would then never carry.
fn is_bats_suite(path: &str) -> bool {
    path.starts_with("tests/")
        && Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("bats"))
}

/// The nextest profile a run used, from `NEXTEST_PROFILE`'s value: an unset or
/// empty one is the `default` profile.
fn profile_or_default(named: Option<String>) -> String {
    named
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "default".to_owned())
}

/// Derive the per-suite cost corpus and print it, or write it (CLOUD-352).
///
/// The one `record` leaf whose store is a COMMITTED file rather than the
/// out-of-tree record tree, and the reason is the reader: the others are read by
/// a gate, this one by a person deciding whether the suite they are about to add
/// a case to is expensive. A record nobody opens answers nothing.
///
/// # Errors
///
/// A [`UsageError`] when the report is absent, unreadable, carries no suite, or
/// names a suite this tree does not track — see [`crate::suites::derive`], where
/// all four are could-not-look and none is an empty corpus. An internal error
/// when the corpus cannot be written.
pub fn run_suites(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    write: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    // THE WORKTREE'S OWN ROOT, never the shared repository's: the suites, the
    // report and the flag's bound are this tree's files. Under a lap, whose
    // tree is a linked worktree, the shared root read the checkout's report, so
    // the step judged another run's timings or found none (CLOUD-2904).
    let root = git::worktree_root(root)?;
    let root = Path::new(&root);
    // THE TRACKED SET FROM GIT, never a directory walk: an untracked scratch file
    // beside the suites is not something the corpus should have to carry, and a
    // walk would put it there.
    let tracked: std::collections::BTreeSet<String> =
        crate::git::tracked_paths(&cache.env(), root)?
            .into_iter()
            .filter(|path| is_bats_suite(path))
            .collect();
    // TWO RUNNERS, ONE VERB (CLOUD-2059). The bats report is read where the tree
    // still TRACKS a bats suite — a consumer with a bats lane keeps exactly what
    // it had — and nextest's own JUnit report otherwise, for the profile the run
    // used. Keyed on the lane, never on a report file existing: a retired lane
    // leaves its last report in `target/` indefinitely, and measured here it
    // shadowed every nextest reading behind a "stale report" refusal. The
    // per-module table is printed, never written: it is a measurement an author
    // reads on the row it is posted to, and `--write`'s committed corpus is the
    // bats lane's contract alone.
    if tracked.is_empty() {
        let profile = profile_or_default(cache.env().var("NEXTEST_PROFILE"));
        let (rows, text) = crate::suites::derive_nextest(files, root, &profile)?;
        write!(out, "{text}")?;
        if write {
            writeln!(
                err,
                "record suites: {} module(s) printed; a nextest table is not written to the tree",
                rows.len()
            )?;
        }
        return flag_ratchet(files, root, &profile, write, err);
    }
    let (rows, text) = crate::suites::derive(files, root, &tracked)?;
    if !write {
        write!(out, "{text}")?;
        return Ok(ExitCode::Success);
    }
    // `store` rather than a second write path, and it is the same helper the
    // other three leaves use: one place that creates the directory and reports
    // which write failed. The corpus lives in the tree rather than under
    // `$GIT_DIR`, and that is the only thing this leaf does differently.
    store(files, &crate::suites::corpus_path(root), &text)?;
    writeln!(
        err,
        "record suites: {} suite(s), written to {}",
        rows.len(),
        crate::suites::CORPUS
    )?;
    Ok(ExitCode::Success)
}

/// THE RATCHET ON THE FLAG. nextest flags a case slow at its profile's
/// `slow-timeout` period; the count of flagged cases may fall and never rise.
///
/// The committed count is [`crate::suites::FLAGGED`]. A run flagging more is a
/// violation (`2`), `--write` included, so the tool never raises its own bound; a
/// run flagging fewer is lowered into the file under `--write`. An absent file is
/// no ratchet yet, and `--write` establishes it; `policy/nextest-slow.rego`
/// refuses a tree that drops it once committed.
fn flag_ratchet(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    profile: &str,
    write: bool,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    const CONFIG: &str = ".config/nextest.toml";
    let path = root.join(crate::suites::FLAGGED);
    let committed = files
        .source_text(&path)
        .ok()
        .and_then(|text| text.trim().parse::<usize>().ok());
    // NO RATCHET AND NOTHING TO ESTABLISH: the table above is the whole answer.
    if committed.is_none() && !write {
        return Ok(ExitCode::Success);
    }
    let config = files.source_text(&root.join(CONFIG)).unwrap_or_default();
    let Some(period) = crate::suites::slow_period(&config, profile) else {
        return Err(UsageError::raise(format!(
            "record suites: {CONFIG} declares no slow-timeout period for profile `{profile}` \
             in a unit this reads (ms, s, m), so nothing says which cases are flagged."
        )));
    };
    let relative = format!(
        "{}/{profile}/{}",
        crate::suites::NEXTEST_REPORT_DIR,
        crate::suites::NEXTEST_REPORT_FILE
    );
    let report = files
        .source_text(&root.join(&relative))
        .with_context(|| format!("record suites: read {relative}"))?;
    let now = crate::suites::flagged(&report, period);
    // STDERR, so the printed table stays the bytes its readers compare.
    writeln!(
        err,
        "record suites: {now} case(s) flagged slow (>= {period}s)"
    )?;
    match committed {
        Some(bound) if now > bound => {
            writeln!(
                err,
                "record suites: {now} case(s) flagged slow, above the {bound} committed at {}",
                crate::suites::FLAGGED
            )?;
            Ok(ExitCode::Violation)
        }
        Some(bound) if write && now < bound => {
            store(files, &path, &format!("{now}\n"))?;
            writeln!(
                err,
                "record suites: flagged {bound} -> {now}, written to {}",
                crate::suites::FLAGGED
            )?;
            Ok(ExitCode::Success)
        }
        None if write => {
            store(files, &path, &format!("{now}\n"))?;
            writeln!(
                err,
                "record suites: {now} flagged, ratchet established at {}",
                crate::suites::FLAGGED
            )?;
            Ok(ExitCode::Success)
        }
        _ => Ok(ExitCode::Success),
    }
}

/// Dispatch the `record` verbs.
///
/// # Errors
///
/// Whatever the chosen sub-verb returns: a [`UsageError`] for an id or ref that
/// resolves to nothing, an unreadable subject, or a malformed verdict line, and
/// an internal error when the store cannot be written.
pub fn run(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    command: crate::cli::RecordCommand,
    overrides: &Overrides,
    input: &mut crate::input::Input,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let (stores, files) = (cache.stores(), cache.files());
    match command {
        crate::cli::RecordCommand::Suites { write } => {
            run_suites(cache, files, cache.cwd(), write, out, err)
        }
        crate::cli::RecordCommand::Tool { id } => run_tool(cache, input, &id, overrides),
        crate::cli::RecordCommand::ToolPicked { id, pick } => {
            run_tool_picked(cache, input, &id, &pick, overrides)
        }
        crate::cli::RecordCommand::Validate { id } => {
            run_validate(cache, cache.cwd(), &id, overrides, err)
        }
        crate::cli::RecordCommand::Forge {
            reference,
            fetch,
            fanin,
            answered,
        } => {
            let fetch = forge_fetch(fetch, fanin, answered.as_deref())?;
            run_forge(
                (cache, cache.files(), fixture),
                cache.cwd(),
                input,
                &reference,
                fetch.as_ref(),
                overrides,
                err,
            )
        }
        crate::cli::RecordCommand::Plan { replace } => {
            run_plan(cache, stores, files, cache.cwd(), input, replace, out)
        }
        crate::cli::RecordCommand::Closes => run_closes(cache, cache.cwd(), input, overrides),
        crate::cli::RecordCommand::Named { family } => {
            run_named(cache, stores, files, input, &family)
        }
        crate::cli::RecordCommand::Derive { family, inputs } => {
            run_derive(cache, input, &family, &inputs, overrides, out)
        }
        crate::cli::RecordCommand::Keyed { family, key } => {
            run_keyed(cache, cache.files(), cache.cwd(), input, &family, &key)
        }
        crate::cli::RecordCommand::Journal { family } => {
            run_journal(cache, cache.cwd(), input, &family)
        }
        crate::cli::RecordCommand::Show { family, key } => {
            run_keyed_show(cache, cache.files(), cache.cwd(), &family, &key, out)
        }
        crate::cli::RecordCommand::Fold { family } => {
            run_journal_show(cache, cache.cwd(), &family, out)
        }
        crate::cli::RecordCommand::Query { id, inputs } => {
            crate::forge_query::run(cache, fixture, &id, &inputs, overrides, err)
        }
        crate::cli::RecordCommand::Probe {
            family,
            inputs,
            command,
        } => run_probe(cache, input, &family, &inputs, &command, overrides, out),
        // `record decide` writes here and then DECIDES, which needs the check
        // runner and the output mode this dispatcher is not handed; the binary's
        // own dispatch takes the arm before it reaches this one.
        crate::cli::RecordCommand::Decide { .. } => Err(UsageError::raise(
            "record decide: reached without its decision; it is dispatched by the binary",
        )),
        crate::cli::RecordCommand::Divergence {
            ci_workflow,
            land_workflow,
            since,
            max_pages,
        } => crate::ci_signal::run_divergence(
            (cache, cache.stores(), cache.files(), fixture),
            ci_workflow.as_deref(),
            land_workflow.as_deref(),
            since.as_deref(),
            max_pages.as_deref(),
            out,
            err,
        ),
        crate::cli::RecordCommand::Nonverdict {
            window,
            required_checks,
            exclude_jobs,
            verdict_steps,
        } => crate::ci_signal::run_nonverdict(
            (cache, cache.stores(), cache.files(), fixture),
            window.as_deref(),
            &required_checks,
            &exclude_jobs,
            &verdict_steps,
            out,
            err,
        ),
        // DISPATCHED BY THE CRATE ROOT (`crate::run`), never here: reaching
        // their modules from `record` held them in the largest cycle.
        crate::cli::RecordCommand::Census { .. }
        | crate::cli::RecordCommand::Release { .. }
        | crate::cli::RecordCommand::Attestation { .. } => {
            writeln!(
                err,
                "record: this leaf is dispatched by the crate root, not by `record::run`"
            )?;
            Ok(ExitCode::Internal)
        }
    }
}

/// Record which rows this branch's pull request body closes.
///
/// # Errors
///
/// A [`UsageError`] when the body is empty — an unread body is could-not-look and
/// must not be recorded as "closes nothing" — when the pattern registry declares
/// no key grammar, or when there is no branch to key on. An internal error when
/// the store cannot be written.
pub fn run_closes(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    overrides: &Overrides,
) -> Result<ExitCode> {
    let body = verdict_lines(input)?;
    if body.trim().is_empty() {
        return Err(UsageError::raise(
            "record closes: the body is empty, and an unread body is not a body that closes nothing"
                .to_owned(),
        ));
    }

    let config = resolve::resolve(cache, root, overrides)?;
    let grammar = crate::ready::Grammar::resolve(&config.patterns)?;
    let keys: Vec<String> = grammar
        .keys_closed_in(&body)
        .into_iter()
        .map(|key| key.to_string())
        .collect();

    // ZERO IS A COUNT, and rendering it that way is the whole three-valued read
    // this record exists to preserve: `closes 0` says the body was READ and closes
    // nothing, where an absent record says nobody looked. The reader distinguishes
    // them, so the producer must not collapse them.
    let body = if keys.is_empty() {
        "closes 0\n".to_owned()
    } else {
        format!("closes {}:{}\n", keys.len(), keys.join(","))
    };

    let git_dir = crate::git::store_git_dir(&cache.env(), root).map_err(|_| {
        UsageError::raise(
            "record closes: not a git repository, so there is nothing to key on".to_owned(),
        )
    })?;
    let Ok(Some(branch)) = git::current_branch(&cache.env(), root) else {
        return Err(UsageError::raise(
            "record closes: a detached HEAD has no branch to key the body on".to_owned(),
        ));
    };
    // PARTITIONED BY THE CLAIM, exactly as the reader partitions (CLOUD-1300),
    // and `pr-closes` is the record that defect was MEASURED on: after #810
    // merged and its branch was reset onto the new trunk, this file still named
    // that PR's keys and `issue file same`'s exemption was evaluated against
    // them. A writer that skipped the partition while the reader applied it
    // would be the same staleness with an extra step — the reader would look
    // under the partitioned name, find nothing, and refuse where it used to
    // wrongly exempt.
    let claim = claim_of(cache.stores(), cache.files(), &git_dir, &branch);
    store(
        cache.files(),
        &crate::recorder::record_path(&git_dir, "pr-closes", &branch, claim.as_deref()),
        &body,
    )?;
    Ok(ExitCode::Success)
}

/// This branch's claim token, for keying a verb-written record.
///
/// **The same resolution the reader makes** (`rules::recorder_records`), and a
/// free function rather than an inline call at each site because two writers
/// spelling one partition differently is the drift the partition exists to
/// close.
///
/// `None` is could-not-look — no receipt, or one naming no key — and the caller
/// keeps the unpartitioned path for it, so a branch with no claim writes exactly
/// where it always did.
fn claim_of(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    branch: &str,
) -> Option<String> {
    crate::claim::claimed_token(stores, files, &git_dir.join("batten-receipts"), branch)
}

/// The statuses a plan entry may carry.
///
/// The vocabulary four harnesses already converged on, which is what makes a
/// mirror possible in either direction — but the tokens are the ENGINE's, not any
/// host's, so a harness that spells them differently is translated at the mirror
/// rather than teaching this store a dialect.
const PLAN_STATUSES: [&str; 4] = ["pending", "in_progress", "completed", "deleted"];

/// Record this branch's plan: one `<id> <status>` line per entry.
///
/// MERGED BY ID, never replaced unless asked (CLOUD-2807): recording ten new
/// entries used to wipe the 28 already in the store, with exit 0 and no
/// output, and `plan declare held` reads that store, so a dropped entry was a
/// declared item silently no longer held. Each input line now sets its id's
/// status and every id it does not name is kept; `--replace` keeps the
/// whole-store rewrite for a deliberate one. One count line says what moved.
///
/// # Errors
///
/// A [`UsageError`] when a line is not `<id> <status>`, when a status is not one
/// of [`PLAN_STATUSES`], or when there is no branch to key on — a detached HEAD
/// has nothing to record against, exactly as the claim receipt has nothing to key
/// on there. An internal error when the store cannot be written.
pub fn run_plan(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    input: &mut crate::input::Input,
    replace: bool,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    let raw = verdict_lines(input)?;
    plan_validated(&raw)?;

    let git_dir = crate::git::store_git_dir(&cache.env(), root).map_err(|_| {
        UsageError::raise(
            "record plan: not a git repository, so there is nothing to key on".to_owned(),
        )
    })?;
    let Ok(Some(branch)) = git::current_branch(&cache.env(), root) else {
        return Err(UsageError::raise(
            "record plan: a detached HEAD has no branch to key the plan on".to_owned(),
        ));
    };
    let claim = claim_of(stores, files, &git_dir, &branch);
    let path = crate::recorder::record_path(&git_dir, "plan", &branch, claim.as_deref());
    let held = if replace {
        String::new()
    } else {
        files.source_text(&path).unwrap_or_default()
    };
    let merged = plan_merged(&held, &raw);
    store(files, &path, &merged.body)?;
    writeln!(
        out,
        "record plan: added {}, changed {}, kept {}",
        merged.added, merged.changed, merged.kept
    )?;
    Ok(ExitCode::Success)
}

/// A plan store with new lines merged in by id, and what the merge moved.
#[derive(Debug, PartialEq, Eq)]
struct PlanMerge {
    /// The store's new text: one `<id> <status>` line per entry.
    body: String,
    /// Ids the store did not hold.
    added: usize,
    /// Held ids whose status the input changed.
    changed: usize,
    /// Held ids the input left as they were, named or not.
    kept: usize,
}

/// `held` with each `incoming` line setting its id's status. Held entries keep
/// their order; new ids follow in input order; a repeated id takes its last
/// line. Blank lines are dropped.
fn plan_merged(held: &str, incoming: &str) -> PlanMerge {
    let entry = |line: &str| {
        let mut words = line.split_whitespace();
        Some((words.next()?.to_owned(), words.next()?.to_owned()))
    };
    let mut entries: Vec<(String, String)> = held.lines().filter_map(entry).collect();
    let mut news: Vec<(String, String)> = Vec::new();
    for (id, status) in incoming.lines().filter_map(entry) {
        match news.iter_mut().find(|(seen, _)| *seen == id) {
            Some(slot) => slot.1 = status,
            None => news.push((id, status)),
        }
    }
    let (mut added, mut changed) = (0, 0);
    for (id, status) in news {
        match entries.iter_mut().find(|(held_id, _)| *held_id == id) {
            Some(slot) if slot.1 != status => {
                slot.1 = status;
                changed += 1;
            }
            Some(_) => {}
            None => {
                entries.push((id, status));
                added += 1;
            }
        }
    }
    let kept = entries.len() - added - changed;
    let body = entries
        .iter()
        .fold(String::new(), |mut text, (id, status)| {
            let _ = writeln!(text, "{id} {status}");
            text
        });
    PlanMerge {
        body,
        added,
        changed,
        kept,
    }
}

/// Where `record named <family>` keeps `family` for `branch`: the same
/// claim-partitioned path its writer derives, so a reader cannot point at a
/// different file than the verb wrote.
#[must_use]
pub fn family_path(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    branch: &str,
    family: &str,
) -> PathBuf {
    let claim = claim_of(stores, files, git_dir, branch);
    crate::recorder::record_path(git_dir, family, branch, claim.as_deref())
}

/// The unit store of the repository checked out at `root` (CLOUD-2979), found
/// under the run's environment `env`:
/// `<common git dir>/batten-records/units.redb`. The common git dir, not the
/// per-worktree one, because every record is keyed by content or commit and
/// never by checkout, so a lap in a worktree reads the main checkout's records.
///
/// # Errors
///
/// `root` is not inside a git repository.
pub fn units_path(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Result<PathBuf> {
    // READ OFF GIT'S OWN FILES FIRST (CLOUD-2697), as `claim_text` already
    // does: a repository open loads git config, ~1.6 M Ir of a mint, to answer
    // what `.git` and `commondir` state directly. A root they cannot place (a
    // subdirectory, a bare repository) falls back to the discovery below.
    if let Some(git_dir) = git_dir_at(files, root) {
        let common = match files.source_text_at(git_dir.join("commondir")) {
            Ok(text) => git_dir.join(text.trim_end()),
            Err(_) => git_dir,
        };
        return Ok(common.join("batten-records").join("units.redb"));
    }
    let common = git::common_dir(env, root).context("units: locate the common git dir")?;
    let common = PathBuf::from(common);
    let common = if common.is_absolute() {
        common
    } else {
        root.join(common)
    };
    Ok(common.join("batten-records").join("units.redb"))
}

/// The unit store of the repository at `root`, or `None` where it is not a
/// repository or the store will not open: every caller treats that as a miss
/// and runs the work, so a missing store costs time, never a verdict.
#[must_use]
pub fn open_units(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
) -> Option<std::sync::Arc<batten_facts::unit_store::Units>> {
    try_open_units(stores, root).ok().flatten()
}

/// The unit store of the repository at `root`, keeping why it would not open
/// (CLOUD-2997): `Ok(None)` where `root` is no repository, so there is no
/// store to skip, and `Err` where the store exists to open and will not.
///
/// # Errors
///
/// The store's own open error, for the caller to name in its pointer line.
pub fn try_open_units(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
) -> Result<
    Option<std::sync::Arc<batten_facts::unit_store::Units>>,
    batten_facts::unit_store::OpenError,
> {
    let units = open_unarmed(stores, root)?;
    if let Some(units) = &units {
        stores.opened(root, units);
    }
    Ok(units)
}

/// The store at `root`, opened and labelled, with no publisher armed.
fn open_unarmed(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
) -> Result<
    Option<std::sync::Arc<batten_facts::unit_store::Units>>,
    batten_facts::unit_store::OpenError,
> {
    let (env, files) = (&stores.run_env(), stores.files());
    let Ok(path) = units_path(files, env, root) else {
        return Ok(None);
    };
    // ONE OPEN PER PROCESS: redb refuses a second open of the same file, and
    // the drainer (CLOUD-1544) reads the handle every caller writes through.
    // A TORN STORE IS DISCARDED, NEVER PARTLY READ (conformance X7): set
    // aside for a reader to inspect, never deleted, and a fresh store opened;
    // the next pull refetches the shared rows.
    let units = match stores.open(&path) {
        Err(batten_facts::unit_store::OpenError::Torn) => {
            let mut aside = path.as_os_str().to_owned();
            aside.push(".torn");
            let _ = files.rename(&path, &std::path::PathBuf::from(aside));
            let _ = files.remove_file(&batten_facts::unit_store::length_sidecar(&path));
            stores.open(&path)?
        }
        opened => opened?,
    };
    let (step, branch) = origin(files, env, root);
    units.set_origin(&step, &branch);
    // EVERY RECEIPT NAMES WHO MINTED IT (CLOUD-1544 V1): the engine build,
    // its stamp where it carries one and its version where not, and the
    // judging tool, the step the row is written under.
    units.set_minter(&minter(&step));
    Ok(Some(units))
}

/// [`try_open_units`]'s open, ARMING NOTHING: the store to read. A READ NEVER
/// ARMS THE PUBLISHER (18 Dec, AU14): the claim lookup a drainer made while
/// publishing opened the store through [`open_units`], which armed a second
/// drainer.
#[must_use]
pub fn open_units_to_read(
    stores: &dyn batten_facts::unit_store::Stores,
    root: &Path,
) -> Option<std::sync::Arc<batten_facts::unit_store::Units>> {
    open_unarmed(stores, root).ok().flatten()
}

/// The minter a row of this process records (CLOUD-1544 V1):
/// `engine <build> tool <step>`.
#[must_use]
pub fn minter(step: &str) -> String {
    let build =
        crate::engine::running_stamp().unwrap_or_else(|| format!("v{}", env!("CARGO_PKG_VERSION")));
    format!("engine {build} tool {step}")
}

/// Bring the store at or under `budget` bytes (CLOUD-2979): while it is over,
/// the (step, branch) group used least recently goes whole, in one
/// transaction, never `own_branch`'s. A `step` row a kept group's
/// `step_at_commit` row points at stays. No count, no clock, no landing: the
/// only order is the `GROUP` stamps. Best-effort and never a verdict: a
/// removed row only makes a unit run again. Returns how many groups went.
///
/// # Errors
///
/// The store's own failure; the caller says so once and carries on.
pub fn retain_recent(
    units: &batten_facts::unit_store::Units,
    budget: u64,
    own_branch: &str,
) -> Result<usize, batten_facts::unit_store::StoreError> {
    use batten_facts::unit_store::{STEP, STEP_AT_COMMIT};
    let mut removed = 0;
    while units.stored_bytes()? > budget {
        let groups = units.groups()?;
        let Some(((step, branch), _)) = groups
            .iter()
            .filter(|((_, branch), _)| branch != own_branch)
            .min_by_key(|(_, stamp)| **stamp)
        else {
            break;
        };
        let pointed: std::collections::BTreeSet<Vec<u8>> = units
            .scan(STEP_AT_COMMIT)?
            .into_iter()
            .filter(|row| !(row.step == *step && row.branch == *branch))
            .map(|row| row.value)
            .collect();
        let keep = |table: &str, key: &[u8]| {
            table == STEP
                && key
                    .iter()
                    .position(|byte| *byte == 0)
                    .is_some_and(|at| pointed.contains(&key[at + 1..]))
        };
        units.remove_group(step, branch, &keep)?;
        removed += 1;
        // K14, BETWEEN TWO GROUPS OF A RETENTION PASS (conformance X8).
        batten_ambient::stop::at(&units.env(), "K14");
    }
    Ok(removed)
}

/// The variable `run_land_lap` exports its branch in (CLOUD-2979): a lap's
/// worktree is detached by design, so its steps read the branch from here.
pub const LAP_BRANCH: &str = "BATTEN_LAP_BRANCH";

/// The (step, branch) a run's rows are stamped with (CLOUD-2979), read under
/// its environment `env`: the step from
/// [`batten_facts::unit_store::STEP_ENV`], the branch from [`LAP_BRANCH`] or
/// the checkout's own; [`batten_facts::unit_store::NO_ORIGIN`] for either
/// that is not there.
pub(crate) fn origin(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> (String, String) {
    let none = || batten_facts::unit_store::NO_ORIGIN.to_owned();
    let named = |name: &str| env.var(name).filter(|value| !value.is_empty());
    let step = named(batten_facts::unit_store::STEP_ENV).unwrap_or_else(none);
    let branch = named(LAP_BRANCH)
        .or_else(|| match head_branch(files, root) {
            Ok(read) => read,
            Err(()) => git::current_branch(env, root).ok().flatten(),
        })
        .unwrap_or_else(none);
    (step, branch)
}

/// The git dir of the checkout whose top is `root`, read off the filesystem:
/// `<root>/.git` when it is a directory, or the `gitdir:` a linked worktree's
/// `.git` file names. `None` where neither says, for the caller's discovery.
fn git_dir_at(files: &dyn crate::fsio::files::Files, root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if files.is_dir(&dot) {
        return Some(dot);
    }
    // THE GIT DIRECTORY ASKED AS A ROOT names itself, as every store read
    // through [`crate::git::store_git_dir`] asks it.
    if crate::git::is_own_git_dir(files, root) {
        return Some(root.to_path_buf());
    }
    let text = files.source_text_at(&dot).ok()?;
    let named = PathBuf::from(text.strip_prefix("gitdir:")?.trim());
    Some(if named.is_absolute() {
        named
    } else {
        root.join(named)
    })
}

/// The branch `HEAD` names at `root`, off the file (CLOUD-2697): `Ok(Some)`
/// for `ref: refs/heads/<name>`, `Ok(None)` for a detached object id, and
/// `Err` where the file does not settle it, for the repository read.
fn head_branch(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
) -> std::result::Result<Option<String>, ()> {
    let head = git_dir_at(files, root)
        .and_then(|git_dir| files.source_text_at(git_dir.join("HEAD")).ok())
        .ok_or(())?;
    let head = head.trim_end();
    if let Some(name) = head.strip_prefix("ref: refs/heads/") {
        return Ok(Some(name.to_owned()));
    }
    let detached =
        matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit());
    if detached { Ok(None) } else { Err(()) }
}

/// Whether a `step` row's key is a checkout's own slot (`<step>\0<family>@<git
/// dir>`, `step::slot_key`) rather than a content key, which is hex: state
/// of one checkout that is never published (CLOUD-3044, F5).
#[must_use]
pub fn is_checkout_slot(key: &[u8]) -> bool {
    key.iter()
        .position(|byte| *byte == 0)
        .is_some_and(|at| key[at + 1..].contains(&b'@'))
}

/// A step receipt's row key in the `step` table: `<step id> 0x00 <content
/// key>` (CLOUD-2979), so every receipt of a step shares one prefix and a
/// step id can never run into the key that follows it.
#[must_use]
pub fn receipt_key(step: &str, key: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(step.len() + 1 + key.len());
    bytes.extend_from_slice(step.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(key.as_bytes());
    bytes
}

/// The row a step receipt is stored at for `key` and `verdict` (`pass` or
/// `fail`), conformance A7: the address is (key, verdict), so a pass and a
/// failure for one key are both kept, and an identical pair is stored once.
#[must_use]
pub fn receipt_key_verdict(step: &str, key: &str, verdict: &str) -> Vec<u8> {
    let mut bytes = receipt_key(step, key);
    bytes.push(0);
    bytes.extend_from_slice(verdict.as_bytes());
    bytes
}

/// The bullets under a row body's "Mechanism (decided)" heading (CLOUD-2810).
///
/// The heading is matched by its words at any markdown level or in bold
/// (`## Mechanism (decided)`, `**Mechanism (decided)**`). A bullet is a line
/// beginning `* ` or `- ` at column zero; an indented line continues the bullet
/// above it, never a new one. The section ends at the next heading or bold line.
#[must_use]
pub fn mechanism_bullets(body: &str) -> usize {
    let heading = |line: &str| {
        line.trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .trim()
            .eq_ignore_ascii_case("Mechanism (decided)")
    };
    let mut lines = body.lines().skip_while(|line| !heading(line));
    if lines.next().is_none() {
        return 0;
    }
    lines
        .take_while(|line| !line.starts_with('#') && !line.starts_with("**"))
        .filter(|line| line.starts_with("* ") || line.starts_with("- "))
        .count()
}

/// Record each claimed row's decided-mechanism bullets as `pending` plan
/// entries keyed `<row>-<n>` (CLOUD-2810), so `plan declare held` holds the lap
/// until each is built, as it does for any entry.
///
/// An id the store already holds KEEPS ITS STATUS: re-claiming re-derives the
/// entries without reopening a completed one. Returns how many were added.
///
/// # Errors
///
/// An internal error when the store cannot be written.
pub fn plan_mechanisms(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    branch: &str,
    rows: &[(&str, &str)],
) -> Result<usize> {
    let incoming: String = rows
        .iter()
        .flat_map(|(id, body)| {
            (1..=mechanism_bullets(body)).map(move |n| format!("{id}-{n} pending\n"))
        })
        .collect();
    if incoming.is_empty() {
        return Ok(0);
    }
    let claim = claim_of(stores, files, git_dir, branch);
    let path = crate::recorder::record_path(git_dir, "plan", branch, claim.as_deref());
    let held = files.source_text(&path).unwrap_or_default();
    let held_ids: std::collections::BTreeSet<&str> = held
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let fresh: String = incoming
        .lines()
        .filter(|line| {
            line.split_whitespace()
                .next()
                .is_some_and(|id| !held_ids.contains(id))
        })
        .fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        });
    let merged = plan_merged(&held, &fresh);
    store(files, &path, &merged.body)?;
    Ok(merged.added)
}

/// Refuse a plan whose line is not `<id> <status>` or whose status is not one
/// of [`PLAN_STATUSES`] — before anything is keyed or written.
fn plan_validated(raw: &str) -> Result<()> {
    for (index, line) in raw.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(_id), Some(status)) = (words.next(), words.next()) else {
            return Err(UsageError::raise(format!(
                "plan line {} is not `<id> <status>`",
                index + 1
            )));
        };
        // THE TOKEN, NEVER THE LINE (rule 4). An entry's id is the agent's own
        // text and a status is a closed vocabulary, so the closed half is what a
        // diagnostic may echo.
        if !PLAN_STATUSES.contains(&status) {
            return Err(UsageError::raise(format!(
                "plan line {} carries an unknown status; one of {}",
                index + 1,
                PLAN_STATUSES.join(", ")
            )));
        }
    }
    Ok(())
}

// --- the two store families a task can reach (CLOUD-1713) --------------------
//
// Three programs (841 lines) each hand-rolled a durable keyed store under
// `.git/` while the engine shipped both shapes with no door to either. These are
// the doors: `keyed` is put/hit, `journal` is append-and-fold.
//
// THE COST CLASS IS NOT WIDENED, and this is the answer §2 asks for in one
// sentence: `check` is `Cost::Read` and structurally cannot spawn or write, so a
// record reaches a read-classed surface exactly as `validator-verdict-clean`'s
// already does — a SEPARATE PRODUCER VERB writes it, and `verify` runs that verb
// before the gates. The producer here is `record keyed` / `record journal`
// (`Effect::Write`); the consumer is `show record` / `show journal`
// (`Effect::Read`) or a fact. Nothing on the read path writes.

/// Where the keyed put/hit family stores its records.
pub(crate) const KEYED_STORE: &str = "batten-records";

/// Where the append-and-fold family stores its shards.
pub(crate) const JOURNAL_STORE: &str = "batten-journals";

/// A journal family's store directory under `git_dir` — the one spelling of
/// where `record journal` / `record fold` keep a family, so an in-process
/// writer (the reclaim census) lands where `record fold` reads.
pub(crate) fn journal_store(git_dir: &Path, family: &str) -> PathBuf {
    git_dir.join(JOURNAL_STORE).join(family)
}

/// The `--input <key>=<value>` tokens a `record` leaf was handed, as a map.
///
/// Shared by `record derive` and `record query` (CLOUD-843) rather than parsed
/// twice: both take the same flag spelling, and two parsers of one token shape
/// are two answers to whether `a=b=c` binds `a` — `verb` only names the leaf in
/// the refusal.
///
/// # Errors
///
/// A [`UsageError`] for a token carrying no `=`, for an empty key, and for a
/// key given twice — a repeated key is a caller who believes both values are in
/// effect, and silently keeping one would run the reading on an input nobody
/// asked for.
pub(crate) fn inputs_of(verb: &str, inputs: &[String]) -> Result<BTreeMap<String, String>> {
    let mut parsed = BTreeMap::new();
    for token in inputs {
        let Some((key, value)) = token.split_once('=') else {
            return Err(UsageError::raise(format!(
                "{verb}: `--input {token}` is not `<key>=<value>`"
            )));
        };
        if key.is_empty() {
            return Err(UsageError::raise(format!(
                "{verb}: an input with no key names nothing"
            )));
        }
        if parsed.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(UsageError::raise(format!(
                "{verb}: input `{key}` was given twice"
            )));
        }
    }
    Ok(parsed)
}

/// One required input, or a usage error naming what is missing.
fn required_input<'a>(
    inputs: &'a BTreeMap<String, String>,
    family: &str,
    key: &str,
) -> Result<&'a str> {
    inputs.get(key).map(String::as_str).ok_or_else(|| {
        UsageError::raise(format!(
            "record derive {family}: needs `--input {key}=<value>`"
        ))
    })
}

/// Refuse an input key the family does not read.
///
/// **A KEY NOBODY READS IS A USAGE ERROR, NEVER A SILENT DEFAULT**, and that is
/// the same property `--rule` has one verb over: a caller who misspells an input
/// would otherwise get a clean exit from a reading that ran on something else.
/// The failure would be invisible precisely because the record still got written.
fn only_these_inputs(
    inputs: &BTreeMap<String, String>,
    family: &str,
    accepted: &[&str],
) -> Result<()> {
    for key in inputs.keys() {
        if !accepted.contains(&key.as_str()) {
            return Err(UsageError::raise(format!(
                "record derive {family}: reads no input `{key}`"
            )));
        }
    }
    Ok(())
}

/// One declared `[[pattern]]` row, compiled.
///
/// NON-NEGOTIABLE RULE 1 IS WHY THIS EXISTS. Which package is the evaluator,
/// which crates bear IO, which need a platform SDK and which vendor what they
/// link are all CONSUMER facts, and a `const` here would put a consumer
/// identifier in the repo-agnostic core. They live in the one committed
/// authority instead, exactly as `run_closes` resolves its key grammar — with
/// the side benefit that the lists become reviewable data rather than constants
/// compiled into a binary (rule 3).
fn declared_pattern(
    patterns: &[crate::pattern::NamedPattern],
    family: &str,
    id: &str,
) -> Result<regex::Regex> {
    let row = patterns.iter().find(|row| row.id == id).ok_or_else(|| {
        UsageError::raise(format!(
            "record derive {family}: no `[[pattern]]` row declares `{id}`"
        ))
    })?;
    regex::Regex::new(&row.regex).map_err(|_| {
        UsageError::raise(format!(
            "record derive {family}: `[[pattern]]` row `{id}` will not compile"
        ))
    })
}

/// The `cargo metadata` document a graph-reading family takes on stdin.
///
/// COULD-NOT-LOOK IS A REFUSAL, NEVER AN EMPTY GRAPH. The producer writes
/// nothing when the document will not parse, because an absent record means
/// "the producer did not run" and must not be spelled the same way as a graph
/// that resolved and found nothing.
fn graph_on_stdin(
    input: &mut crate::input::Input,
    family: &str,
    document: Option<&str>,
) -> Result<crate::cargo_graph::Graph> {
    let raw = document_or_stdin(input, document)?;
    let meta: batten_facts::json::Value = batten_facts::json::from_str(&raw).map_err(|_| {
        UsageError::raise(format!(
            "record derive {family}: stdin is not a `cargo metadata` document"
        ))
    })?;
    Ok(crate::cargo_graph::Graph::from_metadata(&meta))
}

/// The `cargo metadata` document a graph-reading family reads: on stdin, or
/// resolved here when the caller names `resolve` (CLOUD-1991).
///
/// # Why the resolution moved in
///
/// The two producer tasks were a `cargo metadata` spawn piped into this verb,
/// behind a fixture switch — shell whose only job was to connect one argv's
/// stdout to another's stdin. `resolve=<triple>` resolves the graph for that
/// platform (`--filter-platform`), and `resolve=any` for every platform, which
/// are the two questions the two families ask. Omitting it keeps the stdin
/// route, which is how a recorded graph still reaches the walk.
///
/// ALWAYS `--locked`: the question is about the COMMITTED resolution, and a
/// producer allowed to update the lockfile answers "what would upstream give me
/// today". The spawn is `crate::exec::piped_argv`'s, the placed adapter, so
/// the inventory does not grow; `cargo` is the toolchain's own name and names no
/// consumer.
///
/// COULD-NOT-LOOK IS AN INTERNAL ERROR (exit `3`), never an empty graph: a
/// resolution that failed or answered something unparseable writes nothing, so
/// the module reads an absent record as "the producer did not run".
fn graph_for(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    inputs: &BTreeMap<String, String>,
    family: &str,
    document: Option<&str>,
) -> Result<crate::cargo_graph::Graph> {
    let Some(platform) = inputs.get("resolve") else {
        return graph_on_stdin(input, family, document);
    };
    if platform.trim().is_empty() {
        return Err(UsageError::raise(format!(
            "record derive {family}: `--input resolve=` names no platform; a target triple, or `any`"
        )));
    }
    let mut argv: Vec<String> = ["cargo", "metadata", "--locked", "--format-version", "1"]
        .iter()
        .map(|word| (*word).to_owned())
        .collect();
    if platform != "any" {
        argv.push("--filter-platform".to_owned());
        argv.push(platform.clone());
    }
    let Some((0, raw)) =
        crate::exec::piped_argv(cache, root, &argv, "", crate::exec::Diagnostics::Drop, &[])
    else {
        return Err(anyhow::anyhow!(
            "record derive {family}: could not look: `cargo metadata` did not resolve the graph; nothing recorded"
        ));
    };
    let meta: batten_facts::json::Value = batten_facts::json::from_str(&raw).map_err(|_| {
        anyhow::anyhow!(
            "record derive {family}: could not look: `cargo metadata` answered no document; nothing recorded"
        )
    })?;
    Ok(crate::cargo_graph::Graph::from_metadata(&meta))
}

// The resolution's mutation rows. Each is caught by the compiled case it names,
// which drives a scratch crate through the real `cargo`.

/// Derive one family's record from its input and write it.
///
/// The engine applies the READING; the effects that produced the input stay in
/// the producer task (house-style §5), with one exception a family opts into:
/// `--input resolve=` asks a graph-reading family to resolve its own
/// `cargo metadata` document (CLOUD-1991).
///
/// # Errors
///
/// A [`UsageError`] for an unknown family, a malformed or missing input, a
/// family that is not a single path component, a repository with no branch to
/// key on, or a tree that is not a repository; an internal error when the store
/// cannot be written, or when a requested resolution could not look.
pub fn run_derive(
    cache: &crate::run_cache::ParseCache,
    input: &mut crate::input::Input,
    family: &str,
    inputs: &[String],
    overrides: &Overrides,
    out: &mut dyn std::io::Write,
) -> Result<ExitCode> {
    let inputs = inputs_of("record derive", inputs)?;
    // THE TRACKER FAMILIES ARE CLEARED BEFORE ANY OF THEM IS READ (CLOUD-843).
    // One preset row decides over all five, so a record another tracker question
    // left on this branch would otherwise answer beside this one — and a reading
    // that refuses would leave its own previous record answering as current.
    // Clearing first makes both absences true: the store holds this answer or
    // nothing.
    // `released` is the preset's sixth family and is cleared with the five, for
    // the same reason: one row decides over all of them.
    if clears_tracker_siblings(family) {
        for sibling in crate::tracker_reading::FAMILIES
            .iter()
            .chain(&[crate::released::FAMILY])
        {
            clear_named(
                cache.cwd(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                "record derive",
                sibling,
            )?;
        }
    }
    let derived = derive_reading(cache, cache.cwd(), input, family, &inputs, overrides, None)?;
    let family = safe_component("family", family)?;
    store_derived(
        &cache.env(),
        cache.stores(),
        cache.files(),
        cache.cwd(),
        &family,
        &derived,
    )?;
    emit_derived(&derived, out)
}

/// Whether deriving `family` clears every tracker sibling first: the five
/// tracker families and `released`, which one preset row decides over together.
fn clears_tracker_siblings(family: &str) -> bool {
    crate::tracker_reading::is_family(family) || family == crate::released::FAMILY
}

/// The input a reading consumes: the document a caller already holds, or stdin.
///
/// `record derive` reads its document from stdin because the producer that
/// wrote it ran in a task. `record probe` runs the producer itself and hands its
/// output here instead, so the reading is one function over either source.
fn document_or_stdin(input: &mut crate::input::Input, document: Option<&str>) -> Result<String> {
    match document {
        Some(given) => Ok(given.to_owned()),
        None => verdict_lines(input),
    }
}

/// The input key a probe's exit status is supplied under.
const PROBE_STATUS: &str = "status";

/// Run a probe command and derive a family's reading from what it answered
/// (CLOUD-843, retiring `[tasks.evaluator-io-record]`).
///
/// [`run_derive`] with the producer moved IN: the command's exit status is the
/// `status` input and its combined output is the document, so a caller needs no
/// temporary file, no captured status and no pipe. The reading, the store and
/// the emitted tokens are `record derive`'s own.
///
/// # Errors
///
/// A [`UsageError`] for a `status` the caller tried to supply (it is the
/// command's to answer), an empty command, an unknown family or a malformed
/// input; an internal error for a command that will not start or a store that
/// cannot be written. NOTHING is written on any error, so a stale record is
/// never refreshed by a probe that did not run.
pub fn run_probe(
    cache: &crate::run_cache::ParseCache,
    input: &mut crate::input::Input,
    family: &str,
    inputs: &[String],
    command: &[String],
    overrides: &Overrides,
    out: &mut dyn std::io::Write,
) -> Result<ExitCode> {
    let mut inputs = inputs_of("record probe", inputs)?;
    if inputs.contains_key(PROBE_STATUS) {
        return Err(UsageError::raise(
            "record probe: `status` is the command's own exit, never an input",
        ));
    }
    let family = safe_component("family", family)?;
    let ran = crate::probe::run(cache, command)?;
    inputs.insert(PROBE_STATUS.to_owned(), ran.status.to_string());
    let derived = derive_reading(
        cache,
        cache.cwd(),
        input,
        &family,
        &inputs,
        overrides,
        Some(&ran.log),
    )?;
    store_derived(
        &cache.env(),
        cache.stores(),
        cache.files(),
        cache.cwd(),
        &family,
        &derived,
    )?;
    emit_derived(&derived, out)
}

/// The family whose reading is a session's judged turn (CLOUD-843, retiring
/// `[tasks.finding-sink-check]`).
///
/// Its own name here for the reason every family arm below carries one: the
/// reading is this engine's, and the consumer names the rule that decides.
const TURN_FAMILY: &str = "turn-writes";

/// What `record decide` wrote before the caller decides over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The reading is recorded.
    Recorded,
    /// The reading is recorded and holds no turn, so there is nothing to judge.
    Empty,
    /// Nothing could be read, and any stale record is removed, so the module is
    /// silent. The reason is a fixed pointer, never a byte of the input.
    Abstained(&'static str),
}

/// Derive one family's reading and write it WITHOUT emitting it, for a caller
/// that decides over it next (`record decide`).
///
/// **Silent on stdout, unlike `record derive`, and that is the point.** A
/// `stop` handler's stdout on a passing exit is advisory text the host shows,
/// so a reading echoed there would be said on every turn. The decision's own
/// output is the only thing this verb says.
///
/// **Transient**: the dispatcher removes the record once the decision is made
/// ([`clear_named`]), so a reading never answers a later `check` or `enforce`.
///
/// # Errors
///
/// As [`run_derive`]: a [`UsageError`] for an unknown family, a malformed input
/// or a tree with no branch to key on; an internal error for an unwritable store.
pub fn decide_record(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    family: &str,
    inputs: &[String],
    overrides: &Overrides,
) -> Result<Decision> {
    let inputs = inputs_of("record decide", inputs)?;
    let family = safe_component("family", family)?;
    if family != TURN_FAMILY {
        let derived = derive_reading(cache, root, input, &family, &inputs, overrides, None)?;
        store_named(
            cache.cwd(),
            &cache.env(),
            cache.stores(),
            cache.files(),
            "record decide",
            &family,
            &derived,
        )?;
        return Ok(Decision::Recorded);
    }
    // OUTSIDE A CHECKOUT THERE IS NO STORE TO DECIDE OVER, and a `stop` handler
    // runs wherever the session stands: could-not-look, which the handler door
    // reads as a pass, never a usage error said on every turn.
    if crate::git::store_git_dir(&cache.env(), root).is_err() {
        return Ok(Decision::Abstained(
            "not a git repository, so no record store",
        ));
    }
    // NOR IS A DIRECTORY WITH NO AUTHORITY OF ITS OWN, one level in. The store
    // check above discovers upward and configuration never does (house style
    // §8), so a session standing in a subdirectory of a checkout resolves the
    // defaults, which declare none of this reading's rows — and the reading
    // below then fails as a usage error on every turn. Measured on this
    // repository's own `finding-sink` handler once the session's working
    // directory moved into `crates/batten/tests/it` (CLOUD-2059).
    // THE STORE IS STILL REACHABLE from here, unlike the arm above, so a record a
    // run from the root left is cleared, as the no-transcript arm below clears
    // it: an abstention must not leave an older reading answering. Where HEAD
    // names no commit there is no key, so nothing was ever written under one,
    // and the abstention stands rather than becoming that key's usage error.
    if overrides.config_from.is_none()
        && overrides.config_in.is_none()
        && !cache
            .files()
            .meta(Path::new(crate::config_model::CONFIG_FILE))
            .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
    {
        if let Ok(path) = named_path(
            &cache.env(),
            cache.stores(),
            cache.files(),
            root,
            "record decide",
            &family,
        ) {
            remove_stale(cache.files(), &path)?;
        }
        return Ok(Decision::Abstained(
            "no committed authority in this directory",
        ));
    }
    match turn_reading(cache, root, input, &family, &inputs, overrides)? {
        None => {
            clear_named(
                cache.cwd(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                "record decide",
                &family,
            )?;
            Ok(Decision::Abstained("no readable transcript"))
        }
        Some((body, turns)) => {
            store_named(
                cache.cwd(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                "record decide",
                &family,
                &body,
            )?;
            Ok(if turns == 0 {
                Decision::Empty
            } else {
                Decision::Recorded
            })
        }
    }
}

/// The judged turn's reading, or `None` where the transcript could not be read.
///
/// Every input names a consumer fact (non-negotiable rule 1): `citation` and
/// `key` are `[[pattern]]` row ids — the second must carry a `key` group —
/// `fields` the comma-separated input fields a direct call names its row by,
/// `receipt` the read-receipt family, and `field` the 1-indexed field of it that
/// holds the row's column.
///
/// # Errors
///
/// A [`UsageError`] for a missing, unaccepted or malformed input, or an
/// undeclared pattern row.
fn turn_reading(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    family: &str,
    inputs: &BTreeMap<String, String>,
    overrides: &Overrides,
) -> Result<Option<(String, usize)>> {
    only_these_inputs(
        inputs,
        family,
        &["citation", "key", "fields", "receipt", "field"],
    )?;
    let config = resolve::resolve(cache, root, overrides)?;
    let citation = declared_pattern(
        &config.patterns,
        family,
        required_input(inputs, family, "citation")?,
    )?;
    let key_row = required_input(inputs, family, "key")?;
    let key = declared_pattern(&config.patterns, family, key_row)?;
    if !key.capture_names().any(|name| name == Some("key")) {
        return Err(UsageError::raise(format!(
            "record derive {family}: `[[pattern]]` row `{key_row}` has no `key` group"
        )));
    }
    let fields: Vec<String> = required_input(inputs, family, "fields")?
        .split(',')
        .map(str::trim)
        .filter(|field| !field.is_empty())
        .map(str::to_owned)
        .collect();
    let receipt = safe_component("receipt", required_input(inputs, family, "receipt")?)?;
    let raw = required_input(inputs, family, "field")?;
    let field: usize = raw.parse().ok().filter(|field| *field > 0).ok_or_else(|| {
        UsageError::raise(format!(
            "record derive {family}: field `{raw}` is not a 1-indexed field number"
        ))
    })?;
    let stdin = verdict_lines(input)?;
    let Some(path) = crate::turn::transcript_of(&stdin) else {
        return Ok(None);
    };
    let Ok(body) = cache.files().source_text(&path) else {
        return Ok(None);
    };
    let vocabulary = crate::turn::Vocabulary {
        citation: &citation,
        key: &key,
        fields: &fields,
    };
    let crate::turn::Reading::Read(turn) = crate::turn::read(&body, &vocabulary) else {
        return Ok(None);
    };
    let git_dir = crate::git::store_git_dir(&cache.env(), root).ok();
    let rendered = crate::turn::render(&turn, &|row: &str| {
        crate::turn::column(cache.files(), git_dir.as_deref(), &receipt, field, row)
    });
    Ok(Some((rendered, turn.turns)))
}

/// The READING for one family, from its declared inputs and whatever is on stdin.
///
/// Split out of [`run_derive`] because the two halves grow at different rates:
/// this one gains an arm per producer, and the store-and-emit tail below it is
/// fixed. Nothing here spawns except the one resolution `graph_for` owns —
/// house-style §5 keeps a producer's effects in the task, and what arrives is
/// otherwise already a reading's worth of input.
///
/// # Errors
///
/// A [`UsageError`] for an unknown family, or a malformed, missing or
/// unaccepted input.
///
/// `document` is the input a family reads from stdin when the caller already
/// holds it — `record probe`'s captured output — and `None` reads stdin.
pub fn derive_reading(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    family: &str,
    inputs: &BTreeMap<String, String>,
    overrides: &Overrides,
    document: Option<&str>,
) -> Result<String> {
    let derived = match family {
        "evaluator-io-probe" => {
            only_these_inputs(inputs, family, &["status", "test"])?;
            let raw = required_input(inputs, family, "status")?;
            let status: i32 = raw.parse().map_err(|_| {
                UsageError::raise(format!(
                    "record derive {family}: status `{raw}` is not a whole number"
                ))
            })?;
            let test = required_input(inputs, family, "test")?;
            let log = document_or_stdin(input, document)?;
            format!(
                "{}\n",
                crate::probe_verdict::verdict(status, &log, test).token()
            )
        }
        "signing-posture" => {
            // NO INPUTS SINCE CLOUD-843. The task body that ran `git config` and
            // handed the two values over retired; the engine reads them through
            // gix itself, which is a read of this checkout rather than a spawn, so
            // house-style §5's reason for keeping the gathering outside is gone.
            // An input here is a caller still speaking the retired contract, and
            // it is refused rather than silently ignored.
            only_these_inputs(inputs, family, &[])?;
            let posture =
                crate::signer_posture::read(&cache.env(), cache.files(), root).map_err(|_| {
                    UsageError::raise(format!(
                        "record derive {family}: not a git repository, so the signer posture could \
                     not be read. Nothing recorded."
                    ))
                })?;
            crate::signer_posture::record(&posture)
        }
        "transcript-corpus" => {
            only_these_inputs(inputs, family, &["root", "threshold", "exclude"])?;
            let root = required_input(inputs, family, "root")?;
            let raw = required_input(inputs, family, "threshold")?;
            let threshold: usize = raw.parse().map_err(|_| {
                UsageError::raise(format!(
                    "record derive {family}: threshold `{raw}` is not a whole number"
                ))
            })?;
            let root = Path::new(root);
            if !cache.files().is_dir(root) {
                // THE QUESTION COULD NOT BE ASKED. Write NOTHING — an absent
                // record is "the producer did not run", which must never be
                // spelled the same way as a root that was walked and held no
                // transcripts.
                return Err(UsageError::raise(format!(
                    "record derive {family}: no transcript root to walk"
                )));
            }
            // ABSENT AND PRESENT-BUT-EMPTY ARE DIFFERENT CLAIMS, which is the
            // whole reason this is an `Option` rather than a defaulted string: a
            // caller naming no exclusion is saying nothing, and a caller naming
            // the empty string is saying "exclude nothing". `--input exclude=`
            // is the second, and omitting the flag is the first.
            let exclude = inputs.get("exclude").map(String::as_str);
            let sessions = crate::transcript::census(cache.files(), root, exclude);
            format!("sessions {sessions}\nthreshold {threshold}\n")
        }
        "evaluator-closure" => {
            evaluator_closure_reading(cache, root, input, inputs, family, overrides, document)?
        }
        "macos-link" => {
            macos_link_reading(cache, root, input, inputs, family, overrides, document)?
        }
        "crate-reach" => crate_reach_reading(cache, input, inputs, family, document)?,
        // The `tracker-hygiene` preset's five readings (CLOUD-843). The module
        // owns the reading; this arm hands it the consumer's pattern table, the
        // checkout it walks, and stdin — nothing here spawns.
        // CLOUD-843's retirement of `[tasks.released]`: the tag's range and the
        // composed board gate, read in process. A terminal on stdin is the
        // retired body's `[[ -t 0 ]]`: no payloads, so the tag's refs alone.
        crate::released::FAMILY => {
            let config = resolve::resolve(cache, root, overrides)?;
            let stdin = match document {
                Some(given) => given.to_owned(),
                None if input.is_terminal() => String::new(),
                None => verdict_lines(input)?,
            };
            crate::released::reading(
                cache,
                inputs,
                config.board.as_ref(),
                &config.patterns,
                root,
                &stdin,
            )?
        }
        tracker if crate::tracker_reading::is_family(tracker) => {
            let config = resolve::resolve(cache, root, overrides)?;
            let stdin = document_or_stdin(input, document)?;
            crate::tracker_reading::reading(cache, tracker, inputs, &config.patterns, root, &stdin)?
        }
        // AN UNKNOWN FAMILY IS A USAGE ERROR, never a record written under a name
        // nothing reads. A producer whose family was renamed would otherwise go on
        // writing happily into a key no module has looked at since.
        _ => {
            return Err(UsageError::raise(format!(
                "record derive: no reading is declared for family `{family}`"
            )));
        }
    };
    Ok(derived)
}

/// The evaluator's own sub-closure, and which crates in it bear IO (CLOUD-831).
///
/// THE ROW IDS ARE THE PRODUCER'S, NOT THIS MODULE'S (non-negotiable rule 1).
/// `roots` and `bears` name `[[pattern]]` rows, and which rows a repository
/// declares is a consumer fact — a literal here would be this consumer's config
/// key compiled into the repo-agnostic core, which is the thing
/// [`declared_pattern`]'s own doc comment says must not happen. The caller names
/// them, exactly as `DERIVE_INPUT` describes: the keys a family accepts are that
/// family's own contract.
///
/// # Errors
///
/// A [`UsageError`] for a missing or unaccepted input, an undeclared
/// `[[pattern]]` row, or stdin that is not a `cargo metadata` document; an
/// internal error when a `resolve` the engine ran could not look.
fn evaluator_closure_reading(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    inputs: &BTreeMap<String, String>,
    family: &str,
    overrides: &Overrides,
    document: Option<&str>,
) -> Result<String> {
    only_these_inputs(inputs, family, &["roots", "bears", "resolve"])?;
    let config = resolve::resolve(cache, root, overrides)?;
    let evaluator = declared_pattern(
        &config.patterns,
        family,
        required_input(inputs, family, "roots")?,
    )?;
    let bears_io = declared_pattern(
        &config.patterns,
        family,
        required_input(inputs, family, "bears")?,
    )?;
    let graph = graph_for(cache, root, input, inputs, family, document)?;

    // THE SCOPE IS THE EVALUATOR'S SUB-CLOSURE, NOT THE WORKSPACE'S, and
    // that was measured before it was written because the obvious
    // spelling is wrong: walking from the workspace members instead
    // reached 281 packages, including two direct dependencies of the
    // consumer itself entering by paths with nothing to do with the
    // evaluator. The wider spelling fired on all five lockfile-touching
    // commits reachable from HEAD and every firing was a false positive.
    let roots = graph.roots_matching(|name| evaluator.is_match(name));
    let reading = if roots.is_empty() {
        // NOT A PASS. The evaluator vanishing from the graph means the
        // question could not be asked, and reporting "nothing found"
        // there is the vacuous pass this repository names CLOUD-251.
        "absent\n".to_owned()
    } else {
        let reached = graph.reachable(roots);
        let mut lines = format!("closure {}\n", reached.len());
        // A CRATE OR A CRATE'S RESOLVED FEATURE (CLOUD-2907). `regorus`'s
        // `http` is `[]`: it adds no package, so a walk over names alone cannot
        // see it, while the resolve's own feature list on the node is what the
        // final build compiles with. `<crate>/<feature>` is matched by the same
        // pattern, so the shipped build is judged without compiling a variant.
        let mut found: Vec<String> = Vec::new();
        for (name, id) in graph.named_in_order(&reached) {
            if bears_io.is_match(name) {
                found.push(name.to_owned());
            }
            for feature in graph.features_of(id) {
                let gated = format!("{name}/{feature}");
                if bears_io.is_match(&gated) {
                    found.push(gated);
                }
            }
        }
        found.dedup();
        for name in found {
            lines.push_str("crate ");
            lines.push_str(&name);
            lines.push('\n');
        }
        lines
    };
    Ok(reading)
}

/// Which workspace packages each workspace package reaches (CLOUD-2798).
///
/// One `reach <package> <reached,…>` line per member, both sorted, the reached
/// list holding only OTHER workspace members in the activated graph
/// ([`crate::cargo_graph`]'s activation rule). `crate reach unsafe` compares
/// each line with that package's `crate-allow-<package>` pattern, so a
/// `Cargo.toml` edge that regrows a cycle across a crate split is refused. No
/// package name is written here: the members are the graph's own (rule 1).
///
/// # Errors
///
/// A [`UsageError`] for an unaccepted input or stdin that is not a `cargo
/// metadata` document; an internal error when a `resolve` the engine ran could
/// not look.
fn crate_reach_reading(
    cache: &crate::run_cache::ParseCache,
    input: &mut crate::input::Input,
    inputs: &BTreeMap<String, String>,
    family: &str,
    document: Option<&str>,
) -> Result<String> {
    only_these_inputs(inputs, family, &["resolve"])?;
    let graph = graph_for(cache, cache.cwd(), input, inputs, family, document)?;
    let members: BTreeMap<String, String> = graph
        .member_roots()
        .into_iter()
        .filter_map(|id| graph.name_of(&id).map(|name| (name.to_owned(), id)))
        .collect();
    let member_ids: std::collections::BTreeSet<&str> =
        members.values().map(String::as_str).collect();
    let mut lines = String::new();
    for (name, id) in &members {
        let reached: std::collections::BTreeSet<&str> = graph
            .reachable([id.clone()])
            .iter()
            .filter(|other| other.as_str() != id && member_ids.contains(other.as_str()))
            .filter_map(|other| graph.name_of(other))
            .collect();
        lines.push_str("reach ");
        lines.push_str(name);
        if !reached.is_empty() {
            lines.push(' ');
            lines.push_str(&reached.into_iter().collect::<Vec<_>>().join(","));
        }
        lines.push('\n');
    }
    Ok(lines)
}

/// What this tree BUILDS, and which of it needs a platform SDK to link.
///
/// [`evaluator_closure_reading`]'s sibling, and the two differ only in their
/// ROOTS and in what they look for once there — which is the whole reason
/// [`crate::cargo_graph`] exists rather than a walk per caller. Its `framework`
/// and `vendored` row ids are the producer's for that function's reason.
///
/// # Errors
///
/// A [`UsageError`] for an unaccepted input, an undeclared `[[pattern]]` row, or
/// stdin that is not a `cargo metadata` document; an internal error when a
/// `resolve` the engine ran could not look.
fn macos_link_reading(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    inputs: &BTreeMap<String, String>,
    family: &str,
    overrides: &Overrides,
    document: Option<&str>,
) -> Result<String> {
    only_these_inputs(inputs, family, &["framework", "vendored", "resolve"])?;
    let config = resolve::resolve(cache, root, overrides)?;
    let framework = declared_pattern(
        &config.patterns,
        family,
        required_input(inputs, family, "framework")?,
    )?;
    let vendored = declared_pattern(
        &config.patterns,
        family,
        required_input(inputs, family, "vendored")?,
    )?;
    let graph = graph_for(cache, root, input, inputs, family, document)?.shipped();

    // THE WALK STARTS AT THE WORKSPACE MEMBERS, because the question is
    // about every package this tree releases — unlike `evaluator-closure`,
    // whose question is about one package's sub-closure. SHIPPED: the artifact
    // is what is linked without an SDK, and test binaries never are, so a
    // member's dev-dependencies are not followed. LINKED, not merely
    // reachable: a proc-macro or build-only subgraph runs on the host and links
    // nothing into the macOS artifact.
    let built = graph.linked(graph.member_roots());
    let mut lines = format!("scanned {}\n", built.len());
    for (name, id) in graph.named_in_order(&built) {
        match graph.links_of(id) {
            // RULE 1's PROXY, minus the crates it is wrong about. A crate
            // that VENDORS AND COMPILES the library it names reaches no
            // platform framework — measured, after this gate refused a
            // tree the linker then built with no SDK present. An UNKNOWN
            // `links` crate is still a finding, so this narrows the gate
            // rather than opening it.
            Some(library) if !vendored.is_match(name) => {
                lines.push_str("links ");
                lines.push_str(name);
                lines.push(' ');
                lines.push_str(library);
                lines.push('\n');
            }
            _ if framework.is_match(name) => {
                lines.push_str("framework ");
                lines.push_str(name);
                lines.push('\n');
            }
            _ => {}
        }
    }
    Ok(lines)
}

/// The derived reading of `family` stored for this branch, as
/// [`store_derived`] wrote it; `None` where none is stored or none can be keyed.
/// What a step row that `replays` the family carries in its receipt (CLOUD-2789).
#[must_use]
pub(crate) fn stored_derived(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    family: &str,
) -> Option<String> {
    let git_dir = crate::git::store_git_dir(env, root).ok()?;
    let branch = crate::lap_tree::record_key(files, env, root).ok()?;
    let claim = claim_of(stores, files, &git_dir, &branch);
    files
        .source_text(&crate::recorder::record_path(
            &git_dir,
            family,
            &branch,
            claim.as_deref(),
        ))
        .ok()
}

/// Store `derived` as `family`'s reading for this branch: a hit replaying the
/// lines its receipt carries (CLOUD-2789), through the one writer.
///
/// # Errors
///
/// As [`store_derived`].
pub(crate) fn restore_derived(
    cwd: &Path,
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    family: &str,
    derived: &str,
) -> Result<()> {
    let family = safe_component("family", family)?;
    store_derived(env, stores, files, cwd, &family, derived)
}

/// Write a derived reading into the policy-readable store for this branch.
///
/// # Errors
///
/// A [`UsageError`] for a tree that is not a repository or a detached HEAD with
/// no branch to key on; an internal error when the store cannot be written.
fn store_derived(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    family: &str,
    derived: &str,
) -> Result<()> {
    let git_dir = crate::git::store_git_dir(env, root).map_err(|_| {
        UsageError::raise(
            "record derive: not a git repository, so there is nothing to key on".to_owned(),
        )
    })?;
    let Ok(branch) = crate::lap_tree::record_key(files, env, root) else {
        return Err(UsageError::raise(
            "record derive: HEAD resolves to no commit, so there is nothing to key the record on"
                .to_owned(),
        ));
    };
    let claim = claim_of(stores, files, &git_dir, &branch);
    store(
        files,
        &crate::recorder::record_path(&git_dir, family, &branch, claim.as_deref()),
        derived,
    )
}

/// Emit the derived reading on the data channel.
///
/// # Errors
///
/// An internal error when the output channel cannot be written.
fn emit_derived(derived: &str, out: &mut dyn std::io::Write) -> Result<ExitCode> {
    // THE DERIVED RECORD GOES TO STDOUT TOO, and it stays pointer-only doing it:
    // what is emitted is the READING — a bounded set of tokens this verb
    // computed — never a byte of the input it read. That distinction is why
    // `record named` prints nothing and this does: `named` cannot tell a verdict
    // from a payload, because it never looked at one.
    //
    // It matters beyond symmetry. A producer task composes: a caller that
    // branches on the reading it just derived reads it here, and a verb that
    // swallowed its own answer would force the caller to read the record store
    // back — a second reader of a path `recorder::record_path` is the one
    // authority on.
    out.write_all(derived.as_bytes())?;
    Ok(ExitCode::Success)
}

/// Record one named family under this branch, read from stdin.
///
/// **The POLICY-readable store, which is a different store from the two below.**
/// `record keyed`/`record journal` write task stores that `record show`/`record
/// fold` read back; this writes through [`crate::recorder::record_path`], which
/// is the store [`crate::facts::Fact::Records`] projects onto
/// `input.tree.records.<family>`. A module reads what this writes; nothing reads
/// what those write except the task that wrote it. Keeping them apart is why
/// this is a third verb rather than a flag on one of them: the two stores have
/// different keys, different readers and different lifetimes.
///
/// **One verb, not one per measurement** (CLOUD-1717). Nine programs in that wave
/// are measurements rather than gates — the `gh` call stays outside per
/// house-style §5 and only the adjudication moves in — so each needs a producer
/// that writes a record a module can read. Nine bespoke verbs would be nine
/// spellings of `run_plan` with the validation removed, which is the duplication
/// the retirement campaign exists to delete rather than to relocate.
///
/// **NO VALIDATION OF THE LINES, deliberately.** [`run_plan`] refuses an unknown
/// status because a plan entry has a closed vocabulary this binary owns. A
/// measurement's shape is the module's business, and a second reading here would
/// be the two-authorities-over-one-fact defect: the module already has to decide
/// what a malformed line means, and a writer that pre-judged it would make the
/// module's own arm unreachable.
///
/// # Errors
///
/// A [`UsageError`] when the family is not a single path component, when the
/// repository has no branch to key on, or when this is not a git repository; an
/// internal error when the store cannot be written.
pub fn run_named(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    input: &mut crate::input::Input,
    family: &str,
) -> Result<ExitCode> {
    let family = safe_component("family", family)?;
    let raw = verdict_lines(input)?;
    store_named(
        cache.cwd(),
        &cache.env(),
        stores,
        files,
        "record named",
        &family,
        &raw,
    )?;
    Ok(ExitCode::Success)
}

/// The path one named family's record lives at for this branch.
///
/// **The one composition of that path for every verb that writes the policy
/// store** (CLOUD-843). `record named` read its body from stdin and composed the
/// path inline; `record query` computes its body in process, and a second inline
/// composition would be a second spelling of the key the projection reads — the
/// drift CLOUD-1300's claim partition exists to close.
///
/// # Errors
///
/// A [`UsageError`] naming `verb` when this is not a git repository or HEAD
/// resolves to no commit, so there is nothing to key on.
fn named_path(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    verb: &str,
    family: &str,
) -> Result<PathBuf> {
    let git_dir = crate::git::store_git_dir(env, root).map_err(|_| {
        UsageError::raise(format!(
            "{verb}: not a git repository, so there is nothing to key on"
        ))
    })?;
    let Ok(branch) = crate::lap_tree::record_key(files, env, root) else {
        return Err(UsageError::raise(format!(
            "{verb}: HEAD resolves to no commit, so there is nothing to key the record on"
        )));
    };
    let claim = claim_of(stores, files, &git_dir, &branch);
    Ok(crate::recorder::record_path(
        &git_dir,
        family,
        &branch,
        claim.as_deref(),
    ))
}

/// Write one named family's record for this branch, whole.
///
/// `family` must already be a single path component; the callers hold it to
/// [`safe_component`] first, which is where a bad name is a usage error.
///
/// # Errors
///
/// As [`named_path`], and an internal error when the store cannot be written.
pub(crate) fn store_named(
    cwd: &Path,
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    verb: &str,
    family: &str,
    body: &str,
) -> Result<()> {
    store(
        files,
        &named_path(env, stores, files, cwd, verb, family)?,
        body,
    )
}

/// Read one named family's record for this branch back, or `None` where none
/// was written (CLOUD-843).
///
/// **The same path [`store_named`] writes**, so a producer that fans out over an
/// earlier producer's rows reads exactly what the projection hands a module —
/// never a second composition of the key.
///
/// # Errors
///
/// As [`named_path`], and an internal error when a record exists and will not
/// read — which is not the same answer as one that is absent.
pub(crate) fn load_named(
    cwd: &Path,
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    verb: &str,
    family: &str,
) -> Result<Option<String>> {
    let path = named_path(env, stores, files, cwd, verb, family)?;
    match files.source_text(&path) {
        Ok(body) => Ok(Some(body)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("read the record {}", path.display())),
    }
}

/// Remove one named family's record for this branch, where one exists.
///
/// **For a producer that could not look** (CLOUD-843). An absent record is how
/// could-not-look reads on the policy surface, and a producer that failed while
/// a previous run's record still sat in the store would leave that record
/// answering as the current reading — a module cannot tell a stale window from
/// a fresh one, because the clock is not on its surface. Removing it makes the
/// absence true. A record that was never there is already absent, so that is not
/// an error.
///
/// # Errors
///
/// As [`named_path`], and an internal error when an existing record cannot be
/// removed.
pub(crate) fn clear_named(
    cwd: &Path,
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    verb: &str,
    family: &str,
) -> Result<()> {
    remove_stale(files, &named_path(env, stores, files, cwd, verb, family)?)
}

/// Remove this branch's record in each of `families` whose line is of `kind`
/// (CLOUD-2418).
///
/// **FOR A PRODUCER THAT MADE ITS OWN READING FALSE.** `engine update` moves the
/// pin an `engine-fresh` line judged, and the family that line lives in is the
/// consumer's name: the caller passes the families its config declares, and the
/// line's first column says which of them hold this kind. Each is cleared at its
/// own [`named_path`], so no other branch's or family's record can match.
///
/// # Errors
///
/// As [`named_path`], and an internal error when a matching record cannot be
/// removed.
pub(crate) fn clear_kind<'a>(
    cwd: &Path,
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    verb: &str,
    kind: &str,
    families: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let line = format!("{kind}\t");
    for family in families {
        // A FAMILY READ OFF THE RAW CONFIG is held to the grammar validation
        // holds it to, so it can never name a path outside the store.
        let path = named_path(
            env,
            stores,
            files,
            cwd,
            verb,
            &safe_component("record family", family)?,
        )?;
        if files
            .open(&path)
            .is_ok_and(|stream| crate::fsio::stream::begins_with_of(stream, line.as_bytes()))
        {
            remove_stale(files, &path)?;
        }
    }
    Ok(())
}

/// The lock `record decide` holds from its first write to its last clear, under
/// `$GIT_DIR` beside the records it guards.
const DECIDE_LOCK: &str = "batten-record-decide.lock";

/// Hold [`DECIDE_LOCK`] until the returned file drops, or `None` outside a
/// repository, where there is no record to guard.
///
/// **ONE DECIDE AT A TIME PER CLONE** (CLOUD-2069). A decide writes the reading,
/// judges it, and clears it, through one per-branch file keyed by family and
/// claim but never by invocation. Three doors remove that file: the post-decision
/// clear, the no-transcript arm, and the no-authority arm. So one invocation could
/// delete another's reading between its write and its judgement, and the absent
/// record then judged as could-not-look: a pass. Holding this lock across the
/// whole decide makes the write, the judgement and the clear one step to every
/// other decide.
///
/// IT WAITS, AND SAYS SO FIRST. Losing the race and abstaining would be the
/// same fail-open by another route, so a contended caller waits — on the
/// holder's release, through [`batten_ambient::lock_wait`], never a blocking `flock`
/// (CLOUD-2789). The line it writes before waiting is a pointer and the only
/// output contention ever produces, and it is what lets a case observe the
/// wait without timing it. A decide this thread already holds is refused
/// rather than waited on: the holder would be the waiter.
///
/// # Errors
///
/// An internal error when the lock file cannot be opened, the lock call
/// fails, or this thread already holds it.
pub(crate) fn hold_decide(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    family: &str,
    err: &mut dyn Write,
) -> Result<Option<crate::fsio::files::Held>> {
    let Ok(git_dir) = crate::git::store_git_dir(&cache.env(), root) else {
        return Ok(None);
    };
    let path = git_dir.join(DECIDE_LOCK);
    // ONCE, however many times the wait parks: a spurious wake parks again.
    let mut said = None;
    let mut announce = || {
        if said.is_none() {
            said = Some(writeln!(
                err,
                "batten: record decide {family}: waiting on a concurrent decide"
            ));
        }
    };
    // THE WAIT'S ENTRY IS RECORDED (CLOUD-2970 part 9).
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        root,
        "decide-lock",
    );
    let held = cache
        .files()
        .lock(&path, &mut announce)
        .with_context(|| format!("take the decide lock {}", path.display()))?;
    said.transpose()?;
    Ok(Some(held))
}

/// Remove the record at `path`, where an absent one is already the answer.
fn remove_stale(files: &dyn crate::fsio::files::Files, path: &Path) -> Result<()> {
    match files.remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => {
            Err(error).with_context(|| format!("remove the stale record {}", path.display()))
        }
    }
}

/// The record path for one (family, key) pair.
///
/// Keyed by a digest of the key rather than by the key itself, on
/// [`crate::review::record_path`]'s reason one store over: the key is a caller's
/// string and may be any length or hold any byte, and a digest is a filename on
/// every platform. The key is not recoverable from the path, which is the
/// pointer-only posture rule 4 asks for anyway.
fn keyed_path(git_dir: &Path, family: &str, key: &str) -> PathBuf {
    git_dir
        .join(KEYED_STORE)
        .join(family)
        .join(crate::tools::digest(key.as_bytes()))
}

/// One keyed record's value, or `None` where it is absent or unreadable.
///
/// **The in-process door onto the store `record keyed`/`record show` spell on
/// argv** (CLOUD-843). `batten step` keys its receipts here, and composing the
/// path a second time beside [`keyed_path`] would be a second spelling of the key
/// the two verbs share. `family` must already be a single path component.
pub(crate) fn keyed_read(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    family: &str,
    key: &str,
) -> Option<String> {
    files.source_text(&keyed_path(git_dir, family, key)).ok()
}

/// Write one keyed record's value whole, through the same store as
/// [`run_keyed`]. `family` must already be a single path component.
///
/// # Errors
///
/// An internal error when the store cannot be written.
pub(crate) fn keyed_write(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    family: &str,
    key: &str,
    value: &str,
) -> Result<()> {
    store(files, &keyed_path(git_dir, family, key), value)
}

/// Remove one keyed record, where an absent one is already the answer.
///
/// # Errors
///
/// An internal error when a present record cannot be removed.
pub(crate) fn keyed_remove(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    family: &str,
    key: &str,
) -> Result<()> {
    remove_stale(files, &keyed_path(git_dir, family, key))
}

/// The directory one group of a grouped family occupies.
///
/// A GROUPED FAMILY holds many records per group, one per key (CLOUD-2784): a
/// step's receipts, one per key it passed under, so a return to a tree it
/// already judged finds its receipt. Both components are digests, on
/// [`keyed_path`]'s reason.
fn keyed_group_dir(git_dir: &Path, family: &str, group: &str) -> PathBuf {
    git_dir
        .join(KEYED_STORE)
        .join(family)
        .join(crate::tools::digest(group.as_bytes()))
}

/// The record path for one (family, group, key) triple.
pub(crate) fn keyed_group_path(git_dir: &Path, family: &str, group: &str, key: &str) -> PathBuf {
    keyed_group_dir(git_dir, family, group).join(crate::tools::digest(key.as_bytes()))
}

/// Write one grouped record's value whole, waiting for no disk: a group holds
/// a live lap's counters, which a power loss ends with the lap, and an all-hit
/// lap of 79 steps rewrote them 711 times (CLOUD-2904).
///
/// # Errors
///
/// An internal error when the store cannot be written.
pub(crate) fn keyed_group_write(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    family: &str,
    group: &str,
    key: &str,
    value: &str,
) -> Result<()> {
    let path = keyed_group_path(git_dir, family, group, key);
    store_as(files, &path, value, crate::durable::Persist::Atomic)
}

/// Every record of one group, as (file name, value) pairs. An unreadable entry
/// is left out: it is no receipt, and eviction ranks only what it can read.
pub(crate) fn keyed_group_entries(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    family: &str,
    group: &str,
) -> Vec<(String, String)> {
    let dir = keyed_group_dir(git_dir, family, group);
    let Ok(names) = files.list(&dir) else {
        return Vec::new();
    };
    names
        .into_iter()
        .filter_map(|name| {
            let value = files.source_text(&dir.join(&name)).ok()?;
            Some((name, value))
        })
        .collect()
}

/// Remove one grouped record by its file name, as [`keyed_group_entries`]
/// names it. An absent one is already the answer.
///
/// # Errors
///
/// An internal error when a present record cannot be removed.
pub(crate) fn keyed_group_remove(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    family: &str,
    group: &str,
    name: &str,
) -> Result<()> {
    remove_stale(files, &keyed_group_dir(git_dir, family, group).join(name))
}

/// Put one value into the keyed family, read from stdin.
///
/// # Errors
///
/// A [`UsageError`] when the family or key is not a single path component; an
/// internal error when the store cannot be written.
pub fn run_keyed(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    input: &mut crate::input::Input,
    family: &str,
    key: &str,
) -> Result<ExitCode> {
    let family = safe_component("family", family)?;
    let value = verdict_lines(input)?;
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    store(files, &keyed_path(&git_dir, &family, key), &value)?;
    Ok(ExitCode::Success)
}

/// Append one record to the journal family, read from stdin.
///
/// **Reuses [`crate::journal::append_line`] rather than opening a file here**,
/// which is CLOUD-1713's §2 in one call: the durability barrier, the one-writer
/// shard rule and the persist-before-emit order all live in that function, and a
/// second append path beside it is precisely the defect this row removes.
///
/// The shard is per worktree, via [`crate::journal::shard_id`] — `reclaim-census`
/// keyed its single shard by boot id instead, which is a caller's choice of key
/// rather than a different mechanism.
///
/// # Errors
///
/// A [`UsageError`] when the family is not a single path component or the record
/// is blank — an empty append is a caller with nothing to say, and recording it
/// would put a record in the log that no fold can distinguish from a torn one.
/// An internal error when the shard cannot be written or synced.
pub fn run_journal(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    input: &mut crate::input::Input,
    family: &str,
) -> Result<ExitCode> {
    let family = safe_component("family", family)?;
    let record = verdict_lines(input)?;
    let record = record.trim();
    if record.is_empty() {
        return Err(UsageError::raise(String::from(
            "the record is empty; an empty append is not a record",
        )));
    }
    if record.contains('\n') {
        return Err(UsageError::raise(String::from(
            "a record is one line; a multi-line append would fold back as several records",
        )));
    }
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    let store_dir = journal_store(&git_dir, &family);
    let shard = crate::journal::shard_id(root);
    crate::journal::append_line(cache, &store_dir, &shard, record)?;
    Ok(ExitCode::Success)
}

/// Read one keyed record back: `hit` and the value, or `miss`.
///
/// **A miss is exit 0 and the discrimination comes off STDOUT**, which is
/// `checks-green`'s shape and is deliberate. The engine's contract makes exit 2 a
/// VIOLATION, and a cache miss is not a violation — it is the ordinary answer that
/// says *run the step*. A caller reading only the code holds either way; the one
/// caller that needs the difference reads the line.
///
/// # Errors
///
/// A [`UsageError`] when the family or key is not a single path component; an
/// internal error when the git directory cannot be resolved.
pub fn run_keyed_show(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    family: &str,
    key: &str,
    out: &mut dyn std::io::Write,
) -> Result<ExitCode> {
    let family = safe_component("family", family)?;
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    match files.source_text(&keyed_path(&git_dir, &family, key)) {
        Ok(value) => {
            writeln!(out, "hit")?;
            write!(out, "{value}")?;
        }
        // ABSENT IS A MISS, and it is the only reading here: a record that exists
        // and holds nothing is a hit carrying an empty value, because the producer
        // chose to record that.
        Err(_) => writeln!(out, "miss")?,
    }
    Ok(ExitCode::Success)
}

/// Fold a journal family: `nothing`, the records, or `unreadable <path>`.
///
/// # Errors
///
/// A [`UsageError`] when the family is not a single path component; an internal
/// error when the git directory cannot be resolved.
pub fn run_journal_show(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    family: &str,
    out: &mut dyn std::io::Write,
) -> Result<ExitCode> {
    let family = safe_component("family", family)?;
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    let store_dir = journal_store(&git_dir, &family);
    match crate::journal::fold_lines(cache, &store_dir) {
        crate::journal::Fold::Nothing => writeln!(out, "nothing")?,
        crate::journal::Fold::Records(records) => {
            for record in records {
                writeln!(out, "{record}")?;
            }
        }
        // A PATH IS A POINTER (§6 names `path:line` outright), so naming the
        // store a reader could not open is rule 4 satisfied rather than breached.
        crate::journal::Fold::Unreadable(path) => writeln!(out, "unreadable {}", path.display())?,
    }
    Ok(ExitCode::Success)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    /// Fails by: a checkout's slot published as a receipt, or a content or
    /// verdict key withheld as a slot.
    #[test]
    fn only_a_checkout_slot_key_is_withheld() {
        assert!(super::is_checkout_slot(b"f-a\0pending@/tmp/x/.git"));
        assert!(!super::is_checkout_slot(&super::receipt_key("f-a", "0a1b")));
        assert!(!super::is_checkout_slot(&super::receipt_key_verdict(
            "f-a", "0a1b", "pass"
        )));
        assert!(!super::is_checkout_slot(b"no-separator@x"));
    }

    use super::*;
    #[cfg(test)]
    /// A committed repository carrying `files`, entered as this case's working
    /// directory. nextest runs each case in its own process, so the move is
    /// this case's; its state root is contained for the same reason.
    fn enter_repo(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = crate::scratch::scratch(name);
        crate::testing::contain_state(&dir.join("state"));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for (path, body) in files {
            let at = repo.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, body).unwrap();
        }
        let tracked: Vec<String> = files.iter().map(|(path, _)| (*path).to_owned()).collect();
        crate::gitwrite::commit_paths(&repo, &tracked, "fixture").unwrap();
        repo
    }

    /// A run standing in `repo`, wherever the test's process stands.
    fn standing_in(repo: &Path) -> crate::run_cache::ParseCache {
        crate::run_cache::ParseCache::off().with_cwd(repo).unwrap()
    }

    #[test]
    fn the_unit_store_lives_in_the_common_git_dir() {
        let repo = enter_repo("units-path", &[("a", "a")]);
        let path = units_path(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &repo,
        )
        .unwrap();
        assert!(
            path.ends_with(".git/batten-records/units.redb"),
            "{}",
            path.display()
        );
        assert!(path.is_absolute(), "{}", path.display());
    }

    /// CLOUD-2979: retention removes the least recently used group first and
    /// stops once the store fits, never the lap's own branch, and keeps a
    /// `step` row a kept group's `step_at_commit` row points at.
    /// Fails by: size read from the file's length (redb never shrinks it, so
    /// every group would go), the highest stamp removed first, the own branch
    /// removed, or a pointed-at row dropped with its group.
    #[test]
    fn retention_removes_the_least_recently_used_group_until_the_store_fits() {
        use batten_facts::unit_store::{STEP, STEP_AT_COMMIT};
        let repo = enter_repo("retain-recent", &[("a", "a")]);
        let units = open_units(&batten_facts::unit_store::OnDisk, &repo).unwrap();
        let fill = |step: &str, branch: &str, n: u8| {
            units.set_origin(step, branch);
            for i in 0..n {
                let key = receipt_key(step, &format!("k{i}"));
                units.put(STEP, &key, &[i; 4096], "c").unwrap();
            }
        };
        fill("old", "x", 8);
        fill("mid", "y", 8);
        fill("own", "lap", 8);
        // `mid` points at one of `old`'s receipts, which must outlive `old`.
        units.set_origin("mid", "y");
        units.put(STEP_AT_COMMIT, b"at", b"k3", "c").unwrap();
        let held = units.stored_bytes().unwrap();
        assert_eq!(
            retain_recent(&units, held, "lap").unwrap(),
            0,
            "already fits"
        );
        assert_eq!(retain_recent(&units, held - 1, "lap").unwrap(), 1);
        let groups = units.groups().unwrap();
        let has = |step: &str| groups.keys().any(|(name, _)| name == step);
        assert!(!has("old") && has("mid") && has("own"), "{groups:?}");
        assert!(
            units
                .get(STEP, &receipt_key("old", "k3"))
                .unwrap()
                .is_some(),
            "the pointed-at receipt is kept"
        );
        assert_eq!(
            retain_recent(&units, 1, "lap").unwrap(),
            1,
            "never the lap's branch"
        );
        let left = units.groups().unwrap();
        assert_eq!(
            left.keys()
                .map(|(step, _)| step.as_str())
                .collect::<Vec<_>>(),
            ["own"]
        );
    }

    fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// The error a derive answered, as text, or `None` where it answered.
    fn refusal<T>(result: Result<T>) -> Option<String> {
        result.err().map(|error| error.to_string())
    }

    const UNDECLARED: &str = "no reading is declared";

    const PATTERNS: &str = "version = 1\n\n\
        [[pattern]]\nid = \"cite\"\nregex = 'K-[0-9]+'\n\n\
        [[pattern]]\nid = \"bare\"\nregex = 'K-[0-9]+'\n\n\
        [[pattern]]\nid = \"key\"\nregex = '(?P<key>K-[0-9]+)'\n\n\
        [[pattern]]\nid = \"fw\"\nregex = '^fw$'\n\n\
        [[pattern]]\nid = \"vend\"\nregex = '^vend$'\n";

    /// Fails by: a name-only line admitted, or a line with more than one token
    /// refused.
    #[test]
    fn a_verdict_line_needs_a_name_and_a_token() {
        assert!(validated("a pass\n\nb fail extra\n").is_ok());
        assert!(validated("a pass\nlonely\n").is_err());
    }

    /// Fails by: a pick with an empty half accepted.
    #[test]
    fn a_pick_names_two_non_empty_keys() {
        assert_eq!(pick_keys("arm=p50"), Some(("arm", "p50")));
        assert_eq!(pick_keys("=p50"), None);
        assert_eq!(pick_keys("arm="), None);
        assert_eq!(pick_keys("arm"), None);
    }

    /// Fails by: a note for nothing dropped, or none for something dropped.
    #[test]
    fn a_dropped_name_is_counted_only_when_one_was() {
        assert_eq!(dropped_note(0), None);
        assert!(dropped_note(1).is_some_and(|note| note.contains(" 1 check-run")));
    }

    /// Fails by: a path outside `tests/` or of another extension counted as a
    /// bats suite, or an empty profile named.
    #[test]
    fn a_bats_suite_and_a_profile_are_read_exactly() {
        assert!(is_bats_suite("tests/a.bats"));
        assert!(is_bats_suite("tests/A.BATS"));
        assert!(!is_bats_suite("other/a.bats"));
        assert!(!is_bats_suite("tests/a.sh"));
        assert_eq!(profile_or_default(None), "default");
        assert_eq!(profile_or_default(Some(String::new())), "default");
        assert_eq!(profile_or_default(Some("ci".to_owned())), "ci");
    }

    /// Fails by: a known status refused, or an unknown one admitted.
    #[test]
    fn a_plan_line_carries_a_known_status() {
        assert!(plan_validated("a pending\n\nb completed\n").is_ok());
        assert!(plan_validated("a bogus\n").is_err());
        assert!(plan_validated("a\n").is_err());
    }

    /// Fails by: an id the input does not name dropped, a named one not
    /// updated, or a count that disagrees with what moved (CLOUD-2807).
    #[test]
    fn a_merge_keeps_every_id_the_input_does_not_name() {
        let merged = plan_merged(
            "a completed\nb pending\nc pending\n",
            "b completed\nc pending\nd pending\nd in_progress\n",
        );
        assert_eq!(
            merged,
            PlanMerge {
                body: "a completed\nb completed\nc pending\nd in_progress\n".to_owned(),
                added: 1,
                changed: 1,
                kept: 2,
            }
        );
        assert_eq!(plan_merged("", "x pending\n").body, "x pending\n");
    }

    /// Fails by: a non-tracker family clearing the tracker records, or a
    /// tracker family not clearing them.
    #[test]
    fn only_the_tracker_families_clear_their_siblings() {
        assert!(clears_tracker_siblings("done"));
        assert!(clears_tracker_siblings(crate::released::FAMILY));
        assert!(!clears_tracker_siblings("signing-posture"));
    }

    /// Fails by: any one escape admitted as a component, or a clean one
    /// refused.
    #[test]
    fn a_component_refuses_every_escape() {
        for bad in ["", " ", ".", "..", "a/b", "a\\b", "a\0b"] {
            assert!(safe_component("family", bad).is_err(), "{bad:?}");
        }
        assert_eq!(safe_component("family", " ok ").unwrap(), "ok");
    }

    /// Fails by: an input the family does not read admitted.
    #[test]
    fn an_unread_input_is_refused() {
        assert!(only_these_inputs(&inputs(&[("x", "1")]), "f", &["x"]).is_ok());
        assert!(only_these_inputs(&inputs(&[("y", "1")]), "f", &["x"]).is_err());
    }

    /// Fails by: a declared family admitted whatever it names.
    #[test]
    fn a_declared_family_is_refused_for_each_ill_formed_shape() {
        let family = |record: &str, writer: &str| Declared {
            record: record.to_owned(),
            writer: writer.to_owned(),
        };
        assert!(validate(&[family("branch-age", "mise run age")], &[]).is_ok());
        assert!(validate(&[family("claim", "w")], &[]).is_err());
        assert!(validate(&[family("a/b", "w")], &[]).is_err());
        assert!(validate(&[family("f", " ")], &[]).is_err());
        assert!(validate(&[family("f", "w"), family("f", "w")], &[]).is_err());
    }

    /// Fails by: a store spelled anywhere but under its own family directory.
    #[test]
    fn the_task_stores_are_spelled_under_the_git_dir() {
        let git_dir = Path::new("g");
        assert_eq!(
            journal_store(git_dir, "fam"),
            git_dir.join("batten-journals").join("fam")
        );
        assert!(keyed_path(git_dir, "fam", "k").starts_with(git_dir.join("batten-records/fam")));
    }

    /// Fails by: a keyed value that does not round-trip, or an absent key read
    /// as present.
    #[test]
    fn a_keyed_value_round_trips_and_an_absent_one_is_none() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("record-keyed-roundtrip");
        assert_eq!(keyed_read(&files, &git_dir, "fam", "k"), None);
        keyed_write(&files, &git_dir, "fam", "k", "value\n").unwrap();
        assert_eq!(
            keyed_read(&files, &git_dir, "fam", "k"),
            Some("value\n".to_owned())
        );
        assert_eq!(keyed_read(&files, &git_dir, "fam", "other"), None);
    }

    /// Fails by: a branch's claim not partitioning the record it keys.
    #[test]
    fn a_claim_is_read_off_the_branch_receipt() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::default();
        let git_dir = Path::new("/repo/.git");
        assert_eq!(
            claim_of(&batten_facts::unit_store::OnDisk, &files, git_dir, "work/a"),
            None
        );
        let receipts = git_dir.join("batten-receipts");
        files.create_dir_all(&receipts).unwrap();
        files
            .replace(
                &receipts.join(crate::claim::receipt_name("work/a")),
                b"CLOUD-2 CLOUD-1\n",
            )
            .unwrap();
        assert_eq!(
            claim_of(&batten_facts::unit_store::OnDisk, &files, git_dir, "work/a"),
            Some("CLOUD-1-CLOUD-2".to_owned())
        );
    }

    /// A record verb writes through the run's filesystem: the value lands in
    /// the store it is handed, and the disk under the same repository holds
    /// nothing.
    ///
    /// Fails by: `store` writing the disk beside the filesystem it is handed.
    #[test]
    fn a_keyed_record_lands_only_in_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let root = crate::scratch::scratch("record-keyed-held");
        crate::gitwrite::init_on_main(&root).unwrap();
        let files = crate::fsio::memory::Memory::default();
        let mut input = crate::input::Input::new(Some("engine x\n".to_owned()), None, None);
        run_keyed(
            &crate::run_cache::ParseCache::off(),
            &files,
            &root,
            &mut input,
            "fam",
            "k",
        )
        .unwrap();
        let path = keyed_path(
            &crate::git::store_git_dir(&batten_ambient::host::HostEnv::default(), &root).unwrap(),
            "fam",
            "k",
        );
        assert_eq!(files.source_text(&path).unwrap(), "engine x\n");
        assert!(crate::fsio::disk::Disk.source_text(&path).is_err());
    }

    /// Fails by: a stale record that will not remove reported as removed.
    #[test]
    fn a_stale_record_that_cannot_be_removed_is_an_error() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::default();
        let dir = Path::new("/store");
        files.create_dir_all(dir).unwrap();
        assert!(remove_stale(&files, &dir.join("absent")).is_ok());
        assert!(remove_stale(&files, dir).is_err());
    }

    /// A NAMED RECORD IS PLACED UNDER THE RUN'S CEILING (26 Dec, ring RC2,
    /// CLOUD-2904): the store a named record is keyed into is found by the
    /// environment handed in, whatever the process's environment holds.
    ///
    /// Fails by: `named_path` handing git the process slot instead of the
    /// environment it is handed — the fenced read then walks past its ceiling
    /// and files the record in a repository its run cannot see. Red only with
    /// both of its reads planted: either one alone still errors, the other
    /// read fenced.
    #[test]
    fn a_named_record_is_placed_under_the_runs_ceiling() {
        let root = crate::scratch::scratch("record-named-ceiling");
        crate::gitwrite::init_on_main(&root).unwrap();
        crate::gitwrite::commit_paths(&root, &[], "fixture").unwrap();
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        );
        let stores = batten_facts::unit_store::InMemory::default();
        let files = crate::fsio::memory::Memory::default();
        assert!(
            named_path(&open, &stores, &files, &nested, "v", "fam").is_ok(),
            "the premise: an unfenced run places the record"
        );
        assert!(
            named_path(&fenced, &stores, &files, &nested, "v", "fam").is_err(),
            "the run's own ceiling fences the repository"
        );
    }

    /// Fails by: a derived reading that is not written where the named store
    /// reads, an absent record read as present, or an unreadable one read as
    /// absent.
    #[test]
    fn a_derived_reading_is_read_back_from_the_named_store() {
        use crate::fsio::files::Files as _;
        let repo = enter_repo("record-named-store", &[("README", "x\n")]);
        let files = crate::fsio::memory::Memory::default();
        assert_eq!(
            load_named(
                &repo,
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                "v",
                "fam"
            )
            .unwrap(),
            None
        );
        store_derived(
            &batten_ambient::host::HostEnv::default(),
            &batten_facts::unit_store::OnDisk,
            &files,
            &repo,
            "fam",
            "reading 1\n",
        )
        .unwrap();
        assert_eq!(
            load_named(
                &repo,
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                "v",
                "fam"
            )
            .unwrap(),
            Some("reading 1\n".to_owned())
        );
        let written = named_path(
            &batten_ambient::host::HostEnv::default(),
            &batten_facts::unit_store::OnDisk,
            &files,
            &repo,
            "v",
            "fam",
        )
        .unwrap();
        assert!(
            crate::fsio::disk::Disk.source_text(&written).is_err(),
            "the record is the run's filesystem's alone"
        );
        // A directory where the record should be will not read: that is an
        // error, never an absence.
        files
            .create_dir_all(
                &named_path(
                    &batten_ambient::host::HostEnv::default(),
                    &batten_facts::unit_store::OnDisk,
                    &files,
                    &repo,
                    "v",
                    "hollow",
                )
                .unwrap(),
            )
            .unwrap();
        assert!(
            load_named(
                &repo,
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                "v",
                "hollow"
            )
            .is_err()
        );
    }

    /// Fails by: a record of the kind judged off the disk, so the one in the
    /// run's filesystem is never cleared, or a record of another kind cleared.
    #[test]
    fn clearing_a_kind_judges_the_records_in_the_filesystem_it_is_handed() {
        use crate::fsio::files::Files as _;
        let repo = enter_repo("record-clear-kind", &[("README", "x\n")]);
        let files = crate::fsio::memory::Memory::default();
        let at = |family: &str| {
            named_path(
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &repo,
                "v",
                family,
            )
            .unwrap()
        };
        for (family, body) in [("a", "stale\tx\n"), ("b", "fresh\ty\n")] {
            files.create_dir_all(at(family).parent().unwrap()).unwrap();
            files.replace(&at(family), body.as_bytes()).unwrap();
        }
        clear_kind(
            &repo,
            &batten_ambient::host::HostEnv::default(),
            &batten_facts::unit_store::OnDisk,
            &files,
            "v",
            "stale",
            ["a", "b"],
        )
        .unwrap();
        assert!(
            files.source_text(&at("a")).is_err(),
            "the stale kind is cleared"
        );
        assert_eq!(files.source_text(&at("b")).unwrap(), "fresh\ty\n");
    }

    /// Fails by: the clean-answer check reading the disk instead of the
    /// filesystem it was handed, or skipping a validator whose argv moved or
    /// whose last answer was not `0`.
    #[test]
    fn a_clean_answer_is_judged_in_the_filesystem_it_is_handed() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::default();
        let (record, receipt) = (Path::new("/g/tools/k"), Path::new("/g/asked/k"));
        assert!(!already_clean(&files, record, receipt, "argv"));
        files.create_dir_all(Path::new("/g/tools")).unwrap();
        files.create_dir_all(Path::new("/g/asked")).unwrap();
        files.replace(record, b"exit 0\n").unwrap();
        files.replace(receipt, b"argv").unwrap();
        assert!(already_clean(&files, record, receipt, "argv"));
        assert!(!already_clean(&files, record, receipt, "moved"));
        files.replace(record, b"exit 1\n").unwrap();
        assert!(!already_clean(&files, record, receipt, "argv"));
    }

    /// Fails by: a decided mechanism planned onto the disk instead of the
    /// filesystem it was handed, or a second plan re-adding what is held.
    #[test]
    fn decided_mechanisms_are_planned_in_the_filesystem_they_are_handed() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::default();
        let git_dir = Path::new("/repo/.git");
        let rows = [("CLOUD-1", "## Mechanism (decided)\n\n- one\n- two\n")];
        let added = plan_mechanisms(
            &batten_facts::unit_store::OnDisk,
            &files,
            git_dir,
            "feature",
            &rows,
        )
        .unwrap();
        let path = family_path(
            &batten_facts::unit_store::OnDisk,
            &files,
            git_dir,
            "feature",
            "plan",
        );
        let held = files.source_text(&path).unwrap();
        assert_eq!(added, 2);
        assert!(held.contains("CLOUD-1-1 pending"), "{held}");
        assert!(
            crate::fsio::disk::Disk.source_text(&path).is_err(),
            "the plan is the run's filesystem's alone"
        );
        assert_eq!(
            plan_mechanisms(
                &batten_facts::unit_store::OnDisk,
                &files,
                git_dir,
                "feature",
                &rows
            )
            .unwrap(),
            0
        );
    }

    /// Fails by: a keyed or grouped record written, listed, read or removed off
    /// the disk instead of the filesystem it was handed.
    #[test]
    fn a_keyed_record_lives_in_the_filesystem_it_is_handed() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::default();
        let git_dir = Path::new("/repo/.git");
        assert_eq!(keyed_read(&files, git_dir, "fam", "k"), None);
        keyed_write(&files, git_dir, "fam", "k", "v1\n").unwrap();
        assert_eq!(
            keyed_read(&files, git_dir, "fam", "k"),
            Some("v1\n".to_owned())
        );
        assert!(
            crate::fsio::disk::Disk
                .source_text(&keyed_path(git_dir, "fam", "k"))
                .is_err(),
            "the record is the run's filesystem's alone"
        );
        keyed_remove(&files, git_dir, "fam", "k").unwrap();
        assert_eq!(keyed_read(&files, git_dir, "fam", "k"), None);
        let waited = files.waited();
        assert_eq!(waited, 1, "a keyed record waits for the disk");
        keyed_group_write(&files, git_dir, "lap", "41", "a", "one\n").unwrap();
        keyed_group_write(&files, git_dir, "lap", "41", "b", "two\n").unwrap();
        assert_eq!(files.waited(), waited, "a lap's counter waits for none");
        let mut entries = keyed_group_entries(&files, git_dir, "lap", "41");
        entries.sort();
        let values: Vec<&str> = entries.iter().map(|(_, value)| value.as_str()).collect();
        assert_eq!(values.len(), 2);
        assert!(values.contains(&"one\n") && values.contains(&"two\n"));
        for (name, _) in &entries {
            keyed_group_remove(&files, git_dir, "lap", "41", name).unwrap();
        }
        assert!(keyed_group_entries(&files, git_dir, "lap", "41").is_empty());
    }

    /// Fails by: an unknown family let into the tracker arm, which resolves the
    /// config and reads stdin before it too refuses the family.
    #[test]
    fn an_unknown_family_is_refused_before_any_config_is_read() {
        let repo = enter_repo("record-derive-unknown", &[("batten.toml", "version = [\n")]);
        assert!(
            refusal(derive_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "nope",
                &inputs(&[]),
                &Overrides::default(),
                None
            ))
            .is_some_and(|error| error.contains(UNDECLARED))
        );
    }

    /// Fails by: a declared family's arm missing, or an undeclared family
    /// answered by some other family's reading.
    #[test]
    fn every_declared_family_has_a_reading_and_no_other_does() {
        let repo = enter_repo("record-derive-arms", &[("batten.toml", PATTERNS)]);
        let none = Overrides::default();
        assert!(
            derive_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "evaluator-io-probe",
                &inputs(&[("status", "0"), ("test", "t")]),
                &none,
                Some(""),
            )
            .is_ok()
        );
        assert!(
            derive_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "signing-posture",
                &inputs(&[]),
                &none,
                None
            )
            .is_ok()
        );

        let transcripts = repo.parent().unwrap().join("transcripts");
        std::fs::create_dir_all(&transcripts).unwrap();
        let corpus = derive_reading(
            &standing_in(&repo),
            &repo,
            &mut crate::input::Input::new(Some(String::new()), None, None),
            "transcript-corpus",
            &inputs(&[("root", transcripts.to_str().unwrap()), ("threshold", "3")]),
            &none,
            None,
        )
        .unwrap();
        assert!(corpus.starts_with("sessions ") && corpus.ends_with("threshold 3\n"));
        let unwalkable = repo.parent().unwrap().join("no-such-root");
        assert!(
            refusal(derive_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "transcript-corpus",
                &inputs(&[("root", unwalkable.to_str().unwrap()), ("threshold", "3")]),
                &none,
                None,
            ))
            .is_some_and(|error| error.contains("no transcript root"))
        );

        for family in [crate::released::FAMILY, "done"] {
            assert!(
                !refusal(derive_reading(
                    &standing_in(&repo),
                    &repo,
                    &mut crate::input::Input::new(Some(String::new()), None, None),
                    family,
                    &inputs(&[]),
                    &none,
                    None
                ))
                .is_some_and(|error| error.contains(UNDECLARED)),
                "{family} has a reading"
            );
        }
        assert!(
            refusal(derive_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "nope",
                &inputs(&[]),
                &none,
                None
            ))
            .is_some_and(|error| error.contains(UNDECLARED))
        );
    }

    /// Fails by: a member's own name in its reach, an external package listed,
    /// a transitive member missed, or the lines out of sorted order (CLOUD-2798).
    #[test]
    fn the_crate_reach_reading_lists_each_members_reached_members_sorted() {
        let repo = enter_repo("record-crate-reach", &[("batten.toml", PATTERNS)]);
        let package = |name: &str, deps: &[&str]| {
            batten_facts::json::json!({
                "id": format!("{name} 1.0.0"),
                "name": name,
                "dependencies": deps.iter().map(|dep| batten_facts::json::json!({ "name": dep })).collect::<Vec<_>>(),
            })
        };
        let node = |name: &str, deps: &[&str]| {
            batten_facts::json::json!({
                "id": format!("{name} 1.0.0"),
                "features": [],
                "deps": deps
                    .iter()
                    .map(|dep| batten_facts::json::json!({ "pkg": format!("{dep} 1.0.0") }))
                    .collect::<Vec<_>>(),
            })
        };
        // `top` reaches `mid` directly and `low` through it; `ext` is not a
        // member and is never listed.
        let meta = batten_facts::json::json!({
            "packages": [
                package("top", &["mid", "ext"]),
                package("mid", &["low"]),
                package("low", &[]),
                package("ext", &[]),
            ],
            "resolve": { "nodes": [
                node("top", &["mid", "ext"]),
                node("mid", &["low"]),
                node("low", &[]),
                node("ext", &[]),
            ] },
            "workspace_members": ["top 1.0.0", "mid 1.0.0", "low 1.0.0"],
        });
        let reading = derive_reading(
            &standing_in(&repo),
            &repo,
            &mut crate::input::Input::new(Some(String::new()), None, None),
            "crate-reach",
            &inputs(&[]),
            &Overrides::default(),
            Some(&meta.to_string()),
        )
        .unwrap();
        assert_eq!(reading, "reach low\nreach mid low\nreach top low,mid\n");
    }

    /// Fails by: a vendored `links` crate reported, an unvendored one missed,
    /// or a framework crate matched by anything but its pattern.
    #[test]
    fn the_macos_link_reading_names_exactly_what_needs_an_sdk() {
        let repo = enter_repo("record-macos-link", &[("batten.toml", PATTERNS)]);
        let package = |name: &str, links: Option<&str>| {
            let mut package = batten_facts::json::json!({
                "id": format!("{name} 1.0.0"),
                "name": name,
                "dependencies": [],
            });
            if let Some(links) = links {
                package["links"] = batten_facts::json::json!(links);
            }
            package
        };
        let leaves = ["sys", "vend", "fw", "plain"];
        let mut app = package("app", None);
        app["dependencies"] = leaves
            .iter()
            .map(|name| batten_facts::json::json!({ "name": name }))
            .collect();
        let mut nodes = vec![batten_facts::json::json!({
            "id": "app 1.0.0",
            "features": [],
            "deps": leaves
                .iter()
                .map(|name| batten_facts::json::json!({ "pkg": format!("{name} 1.0.0") }))
                .collect::<Vec<_>>(),
        })];
        nodes.extend(leaves.iter().map(
            |name| batten_facts::json::json!({ "id": format!("{name} 1.0.0"), "features": [], "deps": [] }),
        ));
        let meta = batten_facts::json::json!({
            "packages": [
                app,
                package("sys", Some("ssl")),
                package("vend", Some("z")),
                package("fw", None),
                package("plain", None),
            ],
            "resolve": { "nodes": nodes },
            "workspace_members": ["app 1.0.0"],
        });
        let reading = derive_reading(
            &standing_in(&repo),
            &repo,
            &mut crate::input::Input::new(Some(String::new()), None, None),
            "macos-link",
            &inputs(&[("framework", "fw"), ("vendored", "vend")]),
            &Overrides::default(),
            Some(&meta.to_string()),
        )
        .unwrap();
        assert!(reading.starts_with("scanned 5\n"), "{reading}");
        let lines: Vec<&str> = reading.lines().skip(1).collect();
        let mut sorted = lines.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec!["framework fw", "links sys ssl"], "{reading}");
    }

    /// Fails by: a key row with no `key` group admitted, or a zero field
    /// number read as a field.
    #[test]
    fn a_turn_reading_refuses_a_keyless_row_and_a_zero_field() {
        let repo = enter_repo("record-turn-reading", &[("batten.toml", PATTERNS)]);
        let none = Overrides::default();
        let asked = |key: &str, field: &str| {
            inputs(&[
                ("citation", "cite"),
                ("key", key),
                ("fields", "id"),
                ("receipt", "read"),
                ("field", field),
            ])
        };
        assert!(
            refusal(turn_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "turn",
                &asked("bare", "1"),
                &none
            ))
            .is_some_and(|error| error.contains("has no `key` group"))
        );
        assert!(
            refusal(turn_reading(
                &standing_in(&repo),
                &repo,
                &mut crate::input::Input::new(Some(String::new()), None, None),
                "turn",
                &asked("key", "0"),
                &none
            ))
            .is_some_and(|error| error.contains("1-indexed"))
        );
    }

    /// Fails by: the bats lane writing the corpus when asked only to print it,
    /// or printing when asked to write.
    #[test]
    fn the_bats_corpus_is_printed_or_written_as_asked() {
        let repo = enter_repo(
            "record-suites",
            &[("tests/a.bats", "@test \"a\" { true; }\n")],
        );
        let cache = standing_in(&repo);
        let report = repo.join(crate::suites::REPORT);
        std::fs::create_dir_all(report.parent().unwrap()).unwrap();
        std::fs::write(
            &report,
            "<testsuites>\n<testsuite name=\"a.bats\" tests=\"1\" time=\"1.5\">\n</testsuite>\n</testsuites>\n",
        )
        .unwrap();
        let corpus = crate::suites::corpus_path(&repo);

        let (mut out, mut err) = (Vec::new(), Vec::new());
        run_suites(
            &cache,
            &crate::fsio::disk::Disk,
            &repo,
            false,
            &mut out,
            &mut err,
        )
        .unwrap();
        assert!(!out.is_empty());
        assert!(!corpus.exists());

        let (mut out, mut err) = (Vec::new(), Vec::new());
        run_suites(
            &cache,
            &crate::fsio::disk::Disk,
            &repo,
            true,
            &mut out,
            &mut err,
        )
        .unwrap();
        assert!(out.is_empty());
        assert!(corpus.is_file());
    }

    /// Fails by: a run standing in a linked worktree, as every lap does,
    /// judging the checkout's report instead of its own tree's.
    #[test]
    fn a_linked_worktree_judges_its_own_report() {
        let repo = enter_repo("record-suites-linked", &[("a", "a")]);
        let env = batten_ambient::host::HostEnv::default();
        let head = crate::git::head_commit(&env, &repo).unwrap();
        let common = crate::git::git_dir(&env, &repo).unwrap();
        let linked = repo.with_extension("linked");
        crate::gitwrite::link_detached(&env, &common, &linked, &head, "record-linked").unwrap();
        for (tree, case) in [(&repo, "checkout::case"), (&linked, "linked::case")] {
            let report = tree
                .join(crate::suites::NEXTEST_REPORT_DIR)
                .join("default")
                .join(crate::suites::NEXTEST_REPORT_FILE);
            std::fs::create_dir_all(report.parent().unwrap()).unwrap();
            std::fs::write(
                &report,
                format!("<testcase name=\"{case}\" classname=\"batten::it\" time=\"0.5\"/>\n"),
            )
            .unwrap();
        }

        let (mut out, mut err) = (Vec::new(), Vec::new());
        run_suites(
            &standing_in(&linked),
            &crate::fsio::disk::Disk,
            &linked,
            false,
            &mut out,
            &mut err,
        )
        .unwrap();

        let printed = String::from_utf8(out).unwrap();
        assert!(printed.contains("linked"), "{printed}");
        assert!(!printed.contains("checkout"), "{printed}");
    }

    /// Fails by: a group's records not listed (eviction ranks nothing and
    /// the store grows a receipt per key), listed under another name than the
    /// one `keyed_group_remove` takes, or another group's listed with them.
    #[test]
    fn a_groups_records_are_listed_by_the_name_that_removes_them() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("record-keyed-group");
        keyed_group_write(&files, &git_dir, "fam", "g", "k1", "one").unwrap();
        keyed_group_write(&files, &git_dir, "fam", "g", "k2", "two").unwrap();
        keyed_group_write(&files, &git_dir, "fam", "other", "k3", "three").unwrap();
        let mut listed = keyed_group_entries(&files, &git_dir, "fam", "g");
        listed.sort();
        let mut expected = vec![
            (crate::tools::digest(b"k1"), String::from("one")),
            (crate::tools::digest(b"k2"), String::from("two")),
        ];
        expected.sort();
        assert_eq!(listed, expected);
        keyed_group_remove(&files, &git_dir, "fam", "g", &crate::tools::digest(b"k1")).unwrap();
        assert_eq!(keyed_group_entries(&files, &git_dir, "fam", "g").len(), 1);
    }

    /// Fails by: a `--config-in` authority ignored because the working
    /// directory holds no `batten.toml` of its own, so the reading abstains
    /// where the named authority should be read. With no inputs, reading it
    /// stops at the first one the family requires.
    #[test]
    fn a_named_authority_is_read_where_the_directory_holds_none() {
        let authority = crate::scratch::scratch("decide-config-in-authority").join("repo");
        std::fs::create_dir_all(&authority).unwrap();
        std::fs::write(
            authority.join(crate::config_model::CONFIG_FILE),
            "version = 1\n",
        )
        .unwrap();
        crate::gitwrite::commit_paths(
            &authority,
            &[crate::config_model::CONFIG_FILE.to_owned()],
            "authority",
        )
        .unwrap();
        let repo = enter_repo("decide-config-in", &[("README.md", "x\n")]);
        assert!(
            !repo.join(crate::config_model::CONFIG_FILE).exists(),
            "the premise: no authority here"
        );
        let overrides = Overrides {
            config_in: Some(authority.display().to_string()),
            ..Overrides::default()
        };
        let said = decide_record(
            &standing_in(&repo),
            &repo,
            &mut crate::input::Input::new(Some(String::new()), None, None),
            TURN_FAMILY,
            &[],
            &overrides,
        )
        .map(|decision| format!("{decision:?}"))
        .unwrap_err()
        .to_string();
        assert!(said.contains("--input citation="), "{said}");
    }
}
